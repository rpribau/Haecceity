//! [`ProviderSet`]: every configured provider behind one [`Provider`], routed by
//! [`ChatRequest::provider`] (docs/research/providers.md §4.3, PV1).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::FutureExt;
use futures::future::BoxFuture;
use hae_config::{Config, DEFAULT_PROVIDER, Dialect};
use serde_json::Value;

use crate::{
    ApiKey, ChatRequest, EventStream, ModelProfile, NvidiaProvider, Provider, ProviderError,
};

/// Builds each provider on first use with its own key and base URL, so a key only ever goes to
/// the provider it was configured for, and a provider nobody uses needs no key.
pub struct ProviderSet {
    config: Config,
    env: BTreeMap<String, String>,
    project_root: PathBuf,
    /// FR5: the data folder whose key file `get` reads; `None` reads no file.
    keys: Option<PathBuf>,
    built: Mutex<HashMap<String, Arc<dyn Provider>>>,
}

impl ProviderSet {
    /// `env` is where `api_key_env` names are looked up (the process environment).
    pub fn new(config: &Config, env: &BTreeMap<String, String>, project_root: PathBuf) -> Self {
        Self {
            config: config.clone(),
            env: env.clone(),
            project_root,
            keys: None,
            built: Mutex::default(),
        }
    }

    /// FR5: read the key file of the data folder `data_dir` when a provider is built (after its
    /// config and environment). Read when needed, never cached, so a key saved after a
    /// `MissingApiKey` is found by the next `get`.
    pub fn with_keys(mut self, data_dir: Option<PathBuf>) -> Self {
        self.keys = data_dir;
        self
    }

    /// The environment keys are read from (FR2's set-up: presence only, never a value shown).
    pub fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }

    /// The data folder whose key file is read ([`ProviderSet::with_keys`]).
    pub fn keys_dir(&self) -> Option<&std::path::Path> {
        self.keys.as_deref()
    }

    /// Drops the built provider `id` (empty: the default), so the next `get` builds it again with
    /// the key that applies then.
    pub fn forget(&self, id: &str) {
        let id = if id.is_empty() { DEFAULT_PROVIDER } else { id };
        self.built.lock().unwrap().remove(id);
    }

    /// Provider `id` (empty: the default), built and cached on first use.
    pub fn get(&self, id: &str) -> Result<Arc<dyn Provider>, ProviderError> {
        let id = if id.is_empty() { DEFAULT_PROVIDER } else { id };
        if let Some(p) = self.built.lock().unwrap().get(id) {
            return Ok(p.clone());
        }
        let error = |message: &str| ProviderError::Config {
            provider: id.to_owned(),
            message: message.to_owned(),
        };
        let config = self
            .config
            .provider_config(id)
            .ok_or_else(|| error("no such provider"))?;
        if config.base_url.is_empty() && config.dialect == Dialect::OpenaiChat {
            return Err(error(&format!("set providers.{id}.base_url")));
        }
        // `env_file` is only ever set for `nvidia` (the `provider` block of your own config).
        let takes_key = !(config.api_key_env.is_empty() && config.env_file.is_none());
        let stored = match &self.keys {
            Some(data) if takes_key => hae_config::keys::load(data, &[&self.project_root])
                .0
                .remove(id),
            _ => None,
        };
        let key = ApiKey::resolve_with(&config, &self.env, &self.project_root, stored.as_ref())?;
        let provider: Arc<dyn Provider> = match config.dialect {
            Dialect::OpenaiChat => Arc::new(NvidiaProvider::new(&config, key)?),
            Dialect::AnthropicMessages => {
                Arc::new(crate::anthropic::AnthropicProvider::new(&config, key)?)
            }
            Dialect::ClaudeCode => {
                // Every other provider's key, and the whole config, never reach the `claude` child.
                let mut strip: Vec<String> = self.config.provider_key_names().into_iter().collect();
                strip.push("HAE_CONFIG_CONTENT".to_owned());
                strip.push("SENTINEL_CONFIG_CONTENT".to_owned()); // the old name (hae_config::legacy)
                Arc::new(crate::ClaudeCodeProvider::new(&config, &self.env, &strip))
            }
        };
        self.built
            .lock()
            .unwrap()
            .insert(id.to_owned(), provider.clone());
        Ok(provider)
    }
}

impl Provider for ProviderSet {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        async move { self.get(&request.provider)?.stream_chat(request).await }.boxed()
    }

    /// The default provider's list; `hae models --provider` uses [`ProviderSet::get`].
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        async move { self.get("")?.list_models().await }.boxed()
    }

    fn scratch(&self, provider: &str, chat: &str) -> Option<PathBuf> {
        let config = self.config.provider_config(provider)?;
        (config.dialect == Dialect::ClaudeCode)
            .then(|| self.get(provider).ok()?.scratch(provider, chat))?
    }

    fn chat_ended(&self, chat: &str) {
        // One that was never built gave no folder.
        let built: Vec<_> = self.built.lock().unwrap().values().cloned().collect();
        built.iter().for_each(|provider| provider.chat_ended(chat));
    }

    fn discover(&self, provider: &str, model: &str) -> BoxFuture<'_, Option<ModelProfile>> {
        let config = self.config.provider_config(provider);
        let (provider, model) = (provider.to_owned(), model.to_owned());
        async move {
            let base = config?.base_url.trim_end_matches('/').to_owned();
            discover(&provider, &base, &model).await
        }
        .boxed()
    }
}

/// How long discovery may take before it is skipped.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(5);

/// Ask the servers that tell the truth about a model (providers.md §4.4 (3)); `None` for
/// every other provider and on any failure. No key is sent: these endpoints need none.
async fn discover(provider: &str, base: &str, model: &str) -> Option<ModelProfile> {
    // No redirects here either: discovery asks only the configured server (T43-002).
    let builder = reqwest::Client::builder()
        .timeout(DISCOVERY_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    let http = crate::build_client(builder).ok()?;
    let root = base.strip_suffix("/v1").unwrap_or(base);
    let get = |url: String| async { http.get(url).send().await.ok()?.json::<Value>().await.ok() };
    let profile = match provider {
        // `POST /api/show`: `model_info["<arch>.context_length"]`, `capabilities`.
        "ollama" => {
            let response = http
                .post(format!("{root}/api/show"))
                .json(&serde_json::json!({ "model": model }))
                .send()
                .await
                .ok()?;
            let v: Value = response.json().await.ok()?;
            let window = v["model_info"].as_object().and_then(|info| {
                info.iter()
                    .find(|(k, _)| k.ends_with(".context_length"))
                    .and_then(|(_, n)| n.as_u64())
            });
            let tools = v["capabilities"]
                .as_array()
                .map(|c| c.iter().any(|x| x == "tools"));
            ModelProfile {
                context_window: window,
                tools,
                ..ModelProfile::default()
            }
        }
        // `GET /api/v0/models/<id>`: `max_context_length`.
        "lmstudio" => {
            let v = get(format!("{root}/api/v0/models/{model}")).await?;
            ModelProfile {
                context_window: v["max_context_length"].as_u64(),
                ..ModelProfile::default()
            }
        }
        // `GET /models`: `context_length`, `top_provider.max_completion_tokens`,
        // `supported_parameters`, `reasoning.mandatory` (the model refuses effort `none`).
        "openrouter" => {
            let v = get(format!("{base}/models")).await?;
            let row = v["data"].as_array()?.iter().find(|m| m["id"] == model)?;
            ModelProfile {
                context_window: row["context_length"].as_u64(),
                output_cap: row["top_provider"]["max_completion_tokens"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok()),
                tools: row["supported_parameters"]
                    .as_array()
                    .map(|p| p.iter().any(|x| x == "tools")),
                effort_none: (row["reasoning"]["mandatory"] == true).then_some(false),
                ..ModelProfile::default()
            }
        }
        _ => return None,
    };
    (profile != ModelProfile::default()).then(|| ModelProfile {
        sources: vec!["discovered"],
        ..profile
    })
}
