//! The set-up state without an engine (FR2, `docs/design/V0.3.1.md` §5.4 with `[O1]`, `[A24]`,
//! `[P3]`-`[P6]`): what each provider needs and has, the one key check of step 3, saving and
//! removing a key, the local servers, and the five wire methods over them. The terminal (FR3)
//! calls the library half ([`state`], [`find_local`], [`check`], [`list_models`], [`save_key`],
//! [`remove_key`]); the page reaches it through `setup/*`.
//!
//! R11: a key is a [`Secret`] from the statement that parses it to the write of the key file. It
//! is in no reply (no result type has a field that could hold it), no error (a parameter error
//! is a fixed sentence, never serde's, which quotes the value), no log line (there is no
//! `tracing` call in this file), no event and no slot. A provider's error text is hostile: the
//! key is cut out of it first ([`said`]), then it is escaped and capped.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hae_config::keys::{self, Secret};
use hae_config::{Dialect, LoadedConfig, ProviderConfig};
use hae_protocol::wire::{
    LocalServer, Reading, RpcError, SetupCli, SetupErrorKind, SetupKeyRemoveParams,
    SetupKeyRemoveResult, SetupKeySetParams, SetupKeySetResult, SetupKeySource, SetupKeyState,
    SetupLocalResult, SetupModelsParams, SetupModelsResult, SetupProvider, SetupRefusal,
    SetupStatusResult, codes,
};
use hae_protocol::{text::scrub_urls, visible};
use hae_provider::{ApiKey, Provider, ProviderError};
use serde_json::{Value, json};

use crate::{Host, Slots};

/// What the check of step 3 answers: the provider's list (measured models first) or why not.
pub type KeyCheck = SetupModelsResult;

/// The rows of §5.1 step 1, in order; every other configured provider that takes a key follows.
const ROWS: &[&str] = &[
    "nvidia",
    "openai",
    "anthropic",
    "openrouter",
    "ollama",
    "lmstudio",
    "vllm",
    "llamacpp",
    hae_config::CLAUDE_SUBSCRIPTION,
];

/// The local servers of the built-in table (§5.1 "A local server").
const LOCAL: &[&str] = &["ollama", "lmstudio", "vllm", "llamacpp"];

/// `(id, label, where its keys are made)`: product text, one line each.
const LABELS: &[(&str, &str, Option<&str>)] = &[
    (
        "nvidia",
        "NVIDIA",
        Some("Keys are made at build.nvidia.com, under API keys."),
    ),
    (
        "openai",
        "OpenAI",
        Some("Keys are made at platform.openai.com, under API keys."),
    ),
    (
        "anthropic",
        "Anthropic",
        Some("Keys are made at console.anthropic.com, under API keys."),
    ),
    (
        "openrouter",
        "OpenRouter",
        Some("Keys are made at openrouter.ai, under Keys."),
    ),
    ("ollama", "Ollama", None),
    ("lmstudio", "LM Studio", None),
    ("vllm", "vLLM", None),
    ("llamacpp", "llama.cpp", None),
    (
        hae_config::CLAUDE_SUBSCRIPTION,
        "Claude plan, through the Claude Code CLI",
        None,
    ),
];

/// How long a local server may take to answer `setup/local`.
const LOCAL_DEADLINE: Duration = Duration::from_secs(1);
/// How long the check's model list may take.
const CHECK_DEADLINE: Duration = Duration::from_secs(15);
/// The most ids kept of a provider's list, and of a local server's.
const MAX_MODELS: usize = 500;
const MAX_LOCAL_MODELS: usize = 200;
/// The longest id kept; a longer one is dropped (a cut id would name another model).
const MAX_ID: usize = 128;
/// The most of a provider's own message shown (characters).
const MAX_SAID: usize = 300;
/// A message that still holds this many characters of the key in a row is dropped whole.
const KEY_RUN: usize = 8;

/// The fixed sentence of a `setup/key_set` whose params could not be read (R11: never serde's
/// message, which can quote the key).
const BAD_PARAMS: &str =
    "invalid params: setup/key_set takes {provider: string, key: string, check: boolean}";

// ---------------------------------------------------------------------------------------------
// The library: the terminal calls these, the wire methods below wrap them.
// ---------------------------------------------------------------------------------------------

/// Where the environment and the key folder come from: the host's provider set, else (a host
/// built from parts) the process.
fn sources(host: &Host) -> (BTreeMap<String, String>, Option<PathBuf>) {
    match host.provider_set() {
        Some(set) => (set.env().clone(), set.keys_dir().map(PathBuf::from)),
        None => {
            let env = hae_config::legacy::process_env();
            let dir = keys::dir_in(&env);
            (env, dir)
        }
    }
}

/// The project root and the working directory: a key folder inside either is refused (`[P2]`).
/// With no project the root alone: the working directory is the home, which holds every key folder
/// (SIDEBAR.md [S103]).
pub(crate) fn project(host: &Host) -> [PathBuf; 2] {
    if host.loaded().no_project {
        return [
            host.project_root().to_owned(),
            host.project_root().to_owned(),
        ];
    }
    [host.project_root().to_owned(), host.cwd().to_owned()]
}

fn label(id: &str) -> String {
    LABELS
        .iter()
        .find(|(i, ..)| *i == id)
        .map_or_else(|| visible(id), |(_, l, _)| (*l).to_owned())
}

/// `https://api.openai.com` → `api.openai.com`.
fn host_part(origin: &str) -> &str {
    origin.split_once("://").map_or(origin, |(_, h)| h)
}

/// The origin the requests of `id` go to, and a note when a built-in provider's address is not
/// its built-in one (`[P6]`): a fixed sentence and the layer's name, never a value.
fn address(
    loaded: &LoadedConfig,
    id: &str,
    p: &ProviderConfig,
) -> (Option<String>, Option<String>) {
    let origin = keys::origin(&p.base_url);
    let builtin = hae_config::BUILTIN_PROVIDERS
        .iter()
        .find(|b| b.id == id)
        .and_then(|b| keys::origin(b.base_url));
    let held = p.page_address && !p.api_key_env.is_empty() && p.api_key.is_none();
    let note = match (&origin, builtin) {
        (Some(now), Some(own)) if *now != own => {
            let key = if id == hae_config::DEFAULT_PROVIDER {
                "provider.base_url".to_owned()
            } else {
                format!("providers.{id}.base_url")
            };
            let layer = match loaded.layer_of(&key).map(|l| l.origin) {
                Some(hae_config::ConfigOrigin::Global) => "your settings file",
                Some(hae_config::ConfigOrigin::EnvFile) => "HAE_CONFIG",
                Some(hae_config::ConfigOrigin::EnvContent) => "HAE_CONFIG_CONTENT",
                Some(hae_config::ConfigOrigin::Cli) => "the command line",
                Some(hae_config::ConfigOrigin::Project) => "a project file",
                None => "your settings file",
            };
            Some(format!("not {}'s own address; set in {layer}", label(id)))
        }
        _ => None,
    };
    // T143-002: why a key variable does not count for this address.
    let why = "the key variable is not sent to an address set from the settings page: save a key";
    let note = match note {
        Some(n) if held => Some(format!("{n}; {why}")),
        None if held => Some(why.to_owned()),
        note => note,
    };
    (origin, note)
}

/// Where `p`'s key comes from, by presence only: its config, the environment (or `env_file`),
/// then the key file (when bound to this origin and that origin is `https` or this machine).
fn key_source(
    p: &ProviderConfig,
    env: &BTreeMap<String, String>,
    root: &std::path::Path,
    stored: Option<&keys::Stored>,
) -> Option<SetupKeySource> {
    if p.api_key.as_deref().is_some_and(|k| !k.is_empty()) {
        return Some(SetupKeySource::Config);
    }
    if !p.takes_key() {
        return None;
    }
    // With no variable and no file, `resolve` answers "no key needed", not a key of the computer.
    let named = !p.api_key_env.is_empty() || p.env_file.is_some();
    if named && ApiKey::resolve(p, env, root).is_ok() {
        return Some(SetupKeySource::Env);
    }
    let stored = stored?;
    if p.foreign_base_url {
        return None;
    }
    let origin = keys::origin(&p.base_url)?;
    (stored.host == origin && keys::secure(&origin)).then_some(SetupKeySource::File)
}

/// One provider's row.
fn provider_row(
    host: &Host,
    loaded: &LoadedConfig,
    env: &BTreeMap<String, String>,
    stored: &BTreeMap<String, keys::Stored>,
    id: &str,
) -> Option<SetupProvider> {
    let c = &loaded.config;
    let p = c.provider_config(id)?;
    let main = c
        .parse_model_ref(c.model.as_deref().unwrap_or(hae_config::DEFAULT_MODEL))
        .0
        == id;
    let source = key_source(&p, env, host.project_root(), stored.get(id));
    let key = match (source, p.takes_key()) {
        (Some(_), _) => SetupKeyState::Set,
        (None, true) => SetupKeyState::NotSet,
        (None, false) => SetupKeyState::NotNeeded,
    };
    let claude = id == hae_config::CLAUDE_SUBSCRIPTION;
    let local = LOCAL.contains(&id) && keys::origin(&p.base_url).is_some_and(|o| loopback(&o));
    let (origin, host_note) = if p.dialect == Dialect::ClaudeCode {
        (None, None)
    } else {
        address(loaded, id, &p)
    };
    Some(SetupProvider {
        id: id.to_owned(),
        label: label(id),
        key_vars: p.api_key_env.clone(),
        key,
        local,
        main,
        key_source: source,
        saved_at_ms: (source == Some(SetupKeySource::File))
            .then(|| stored.get(id).map(|s| s.saved_at * 1000))
            .flatten(),
        cli: claude.then(|| {
            if hae_provider::claude_code::setup::installed(env) {
                SetupCli::Found
            } else {
                SetupCli::NotFound
            }
        }),
        experimental: claude.then_some(true),
        where_key: LABELS
            .iter()
            .find(|(i, ..)| *i == id)
            .and_then(|(.., w)| w.map(str::to_owned)),
        host: origin,
        host_note,
    })
}

/// An origin on this machine (a loopback literal or `localhost`).
fn loopback(origin: &str) -> bool {
    let host = host_part(origin);
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The ids of the rows, in the order of §5.1, then every other provider that takes a key and
/// every provider of your own.
fn row_ids(loaded: &LoadedConfig) -> Vec<String> {
    let c = &loaded.config;
    let mut ids: Vec<String> = ROWS.iter().map(|s| (*s).to_owned()).collect();
    ids.extend(c.provider_ids().into_iter().filter(|id| {
        // Every provider of your own, with a key or without: the page shows and removes it.
        !ROWS.contains(&id.as_str())
            && (!hae_config::BUILTIN_PROVIDERS.iter().any(|b| b.id == id)
                || c.provider_config(id).is_some_and(|p| p.takes_key()))
    }));
    ids
}

/// A key is missing: not of a provider of your own with no variable, which is used without one.
fn lacks_key(loaded: &LoadedConfig, p: &SetupProvider) -> bool {
    p.key == SetupKeyState::NotSet
        && !loaded
            .config
            .provider_config(&p.id)
            .is_some_and(|c| c.optional_key)
}

/// FR4: the main model's provider takes a key and has none (`InitializeResult.setup_needed`).
/// The `needed` of [`state`] for one row: the environment and the key file only; no reading is
/// started, no probe file written, nothing leaves the machine.
pub fn needed(host: &Host) -> bool {
    let loaded = host.current();
    let (env, dir) = sources(host);
    let [root, cwd] = project(host);
    let stored = dir
        .as_deref()
        .map(|d| keys::load(d, &[&root, &cwd]).0)
        .unwrap_or_default();
    let c = &loaded.config;
    let id = c
        .parse_model_ref(c.model.as_deref().unwrap_or(hae_config::DEFAULT_MODEL))
        .0;
    provider_row(host, &loaded, &env, &stored, &id).is_some_and(|p| lacks_key(&loaded, &p))
}

/// `setup/status` (§5.4): every row's state, the reading, the checks that make no request, the
/// key file's path. Reads the environment, the key file and `PATH` only: nothing is started (the
/// `claude` program included) and nothing leaves the machine. The first call starts the
/// standalone knowledge build of the project when the knowledge core is on.
pub fn state(host: &Host) -> SetupStatusResult {
    let loaded = host.current();
    let (env, dir) = sources(host);
    let [root, cwd] = project(host);
    let stored = dir
        .as_deref()
        .map(|d| keys::load(d, &[&root, &cwd]).0)
        .unwrap_or_default();
    let providers: Vec<SetupProvider> = row_ids(&loaded)
        .iter()
        .filter_map(|id| provider_row(host, &loaded, &env, &stored, id))
        .collect();
    let needed = providers.iter().any(|p| p.main && lacks_key(&loaded, p));
    let mut checks = crate::doctor::config_rows(&loaded);
    checks.extend(crate::doctor::folder_rows(
        Some(host.data_dir().to_owned()),
        host.state_dir().map(PathBuf::from),
    ));
    SetupStatusResult {
        needed,
        model: loaded
            .config
            .model
            .clone()
            .unwrap_or_else(|| hae_config::DEFAULT_MODEL.to_owned()),
        config_file: (loaded.user_dir.as_deref())
            .map(|d| hae_config::write::user_file(d).display().to_string())
            .unwrap_or_default(),
        providers,
        reading: reading(host, &loaded),
        checks,
        key_file: dir.as_deref().map(|d| keys::path(d).display().to_string()),
    }
}

/// The reading of the project: the standalone build is started once per host, on a thread of
/// its own, when the knowledge core is on.
fn reading(host: &Host, loaded: &LoadedConfig) -> Reading {
    let root = host.project_root().to_owned();
    let progress = hae_core::knowledge::progress_for(&root);
    if loaded.config.knowledge.enabled {
        host.once_reading(|| {
            let (loaded, data, progress) =
                (loaded.clone(), host.data_dir().to_owned(), progress.clone());
            std::thread::spawn(move || {
                let _ = hae_core::knowledge::build_standalone(&loaded, &root, &data, progress);
            });
        });
    }
    progress.snapshot()
}

/// `setup/local` (§5.4): each local built-in whose address is on this machine, asked for its
/// models in parallel within one second; only those that answered. Takes no parameter: the
/// addresses are the config's (a project cannot define a provider) and the built-in table's.
pub async fn find_local(host: &Host) -> Vec<LocalServer> {
    let loaded = host.current();
    // All at once, each within the deadline; the answers keep the table's order.
    let asks: Vec<_> = LOCAL
        .iter()
        .filter_map(|id| {
            let p = loaded.config.provider_config(id)?;
            let origin = keys::origin(&p.base_url)?;
            loopback(&origin).then(|| {
                tokio::spawn(async move {
                    let models = hae_provider::local_models(&p.base_url, LOCAL_DEADLINE).await;
                    Some(LocalServer {
                        provider: (*id).to_owned(),
                        base_url: hae_protocol::text::safe_url(&p.base_url),
                        models: clean_ids(models.ok()?, MAX_LOCAL_MODELS),
                    })
                })
            })
        })
        .collect();
    let mut servers = Vec::new();
    for ask in asks {
        if let Ok(Some(server)) = ask.await {
            servers.push(server);
        }
    }
    servers
}

/// Ids as a person may be shown them: no control character, at most [`MAX_ID`] characters, at
/// most `max` of them.
fn clean_ids(ids: Vec<String>, max: usize) -> Vec<String> {
    ids.into_iter()
        .filter(|id| {
            !id.is_empty() && id.chars().count() <= MAX_ID && !id.chars().any(char::is_control)
        })
        .take(max)
        .collect()
}

/// Why the check refused before sending anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not one of the configured providers (`[A24]`).
    UnknownProvider,
    /// `[P3]`: plain `http` to another machine.
    InsecureAddress,
}

fn refused(r: Refused) -> RpcError {
    match r {
        Refused::UnknownProvider => RpcError {
            code: codes::INVALID_PARAMS,
            message: "invalid params: provider is not a configured provider".into(),
            data: Some(json!({ "field": "provider" })),
        },
        Refused::InsecureAddress => setup_error(
            SetupRefusal::InsecureAddress,
            "this provider's address is plain http to another machine: the key would cross the network in clear",
        ),
    }
}

/// `[P5]`: the provider's own message, with every occurrence of `key` replaced by `[key]`;
/// `None` when it still holds [`KEY_RUN`] characters of the key in a row. Then escaped to one
/// line, its URLs cleaned, and cut to [`MAX_SAID`] characters.
pub fn said(message: &str, key: Option<&str>) -> Option<String> {
    let mut text = message.to_owned();
    if let Some(key) = key.filter(|k| !k.is_empty()) {
        text = text.replace(key, "[key]");
        let chars: Vec<char> = key.chars().collect();
        if chars.len() >= KEY_RUN
            && chars
                .windows(KEY_RUN)
                .any(|w| text.contains(&w.iter().collect::<String>()))
        {
            return None;
        }
    }
    let text = visible(&scrub_urls(text.trim()));
    Some(match text.char_indices().nth(MAX_SAID) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    })
}

/// The kind of a failed list (§5.4 item 5).
fn kind(e: &ProviderError) -> SetupErrorKind {
    match e {
        ProviderError::Auth { .. } => SetupErrorKind::WrongKey,
        ProviderError::Refused { status: 402, .. } => SetupErrorKind::NoCredit,
        ProviderError::Refused { status: 407, .. } => SetupErrorKind::Proxy,
        ProviderError::RateLimited { .. } => SetupErrorKind::RateLimited,
        ProviderError::Transport(t) => {
            let t = t.to_lowercase();
            if ["certificate", "tls", "unknownissuer", "handshake"]
                .iter()
                .any(|w| t.contains(w))
            {
                SetupErrorKind::Tls
            } else if t.contains("tunnel") || t.contains("proxy") {
                SetupErrorKind::Proxy
            } else {
                SetupErrorKind::NoNetwork
            }
        }
        ProviderError::FirstByteTimeout { .. } | ProviderError::StreamIdle { .. } => {
            SetupErrorKind::NoNetwork
        }
        _ => SetupErrorKind::Other,
    }
}

/// The proxy a request of this environment goes through: `host[:port]` only (never a user or a
/// password), when `HTTPS_PROXY` or `ALL_PROXY` is set.
fn proxy_host(env: &BTreeMap<String, String>) -> Option<String> {
    let raw = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
        .iter()
        .find_map(|n| env.get(*n).filter(|v| !v.trim().is_empty()))?;
    let raw = hae_protocol::text::as_connected(raw.trim());
    let rest = raw.split_once("://").map_or(&*raw, |(_, r)| r);
    // The path goes first: an `@` in it names no host (T89-010).
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    (!host.is_empty()).then(|| visible(host))
}

/// The words of a failure, then (on a line of its own) what the provider said.
fn failure(
    kind: SetupErrorKind,
    host: &str,
    e: &ProviderError,
    key: Option<&str>,
    env: &BTreeMap<String, String>,
) -> String {
    let status = match e {
        ProviderError::Auth { status, .. } | ProviderError::Refused { status, .. } => {
            format!(" ({status})")
        }
        ProviderError::RateLimited { .. } => " (429)".to_owned(),
        _ => String::new(),
    };
    let mut words = match kind {
        SetupErrorKind::WrongKey => format!("{host} refused this key{status}."),
        SetupErrorKind::NoCredit => {
            format!("{host}: the key is accepted but the account cannot pay for requests{status}.")
        }
        SetupErrorKind::RateLimited => format!(
            "{host}: the key is accepted; the provider is limiting requests right now{status}."
        ),
        SetupErrorKind::Proxy => format!("a proxy refused the request to {host}{status}."),
        SetupErrorKind::Tls => format!(
            "{host}: the certificate was not trusted. A proxy that inspects TLS? Its authority must be in your system store or SSL_CERT_FILE."
        ),
        SetupErrorKind::NoNetwork => format!("{host} could not be reached: no network."),
        SetupErrorKind::Other => format!("{host} did not give its model list."),
    };
    if matches!(
        kind,
        SetupErrorKind::NoNetwork | SetupErrorKind::Tls | SetupErrorKind::Proxy
    ) && let Some(proxy) = proxy_host(env)
    {
        words.push_str(&format!(" The request went through your proxy {proxy}."));
    }
    let message = match e {
        ProviderError::Auth { message, .. }
        | ProviderError::Refused { message, .. }
        | ProviderError::RateLimited { message, .. }
        | ProviderError::Server { message, .. }
        | ProviderError::BadRequest { message } => message.clone(),
        other => other.to_string(),
    };
    match said(&message, key).filter(|s| !s.is_empty()) {
        Some(said) => format!("{words}\n{said}"),
        None => words,
    }
}

/// A provider for this one call, from its config and `key` (`[P6]`: the address is the loaded
/// config's `base_url`, the one the question named).
fn one_call(p: &ProviderConfig, key: ApiKey) -> Result<Arc<dyn Provider>, ProviderError> {
    Ok(match p.dialect {
        Dialect::OpenaiChat => Arc::new(hae_provider::NvidiaProvider::new(p, key)?),
        Dialect::AnthropicMessages => {
            Arc::new(hae_provider::anthropic::AnthropicProvider::new(p, key)?)
        }
        Dialect::ClaudeCode => {
            return Err(ProviderError::Config {
                provider: hae_config::CLAUDE_SUBSCRIPTION.into(),
                message: "checked through the claude program".into(),
            });
        }
    })
}

async fn listed(provider: &dyn Provider) -> Result<Vec<String>, ProviderError> {
    match tokio::time::timeout(CHECK_DEADLINE, provider.list_models()).await {
        Ok(r) => r,
        Err(_) => Err(ProviderError::FirstByteTimeout {
            ms: CHECK_DEADLINE.as_millis() as u64,
        }),
    }
}

/// The measured models of `provider` that the list has, first; then the rest by id.
fn ordered(provider: &str, ids: Vec<String>) -> (Vec<String>, u32) {
    let ids = clean_ids(
        ids.into_iter()
            .filter(|id| hae_provider::looks_like_chat(id))
            .collect(),
        usize::MAX,
    );
    let measured: Vec<String> = hae_provider::profile::builtin_ids()
        .into_iter()
        .filter(|m| {
            hae_provider::profile::builtin(provider, m).is_some() && ids.iter().any(|i| i == m)
        })
        .map(str::to_owned)
        .collect();
    let mut rest: Vec<String> = ids.into_iter().filter(|i| !measured.contains(i)).collect();
    rest.sort();
    rest.dedup();
    let count = measured.len().min(MAX_MODELS) as u32;
    let mut all = measured;
    all.extend(rest);
    all.truncate(MAX_MODELS);
    (all, count)
}

/// The one check of step 3 (§5.4 `check`): `provider`'s model list with `key` (a key just typed,
/// in memory only) or, with `None`, with the key it has. Never a completion. When the list
/// answered and the provider takes a key, the list is asked once more with no credential at
/// all: if that answers too, the list proves nothing (`key_verified: false`).
pub async fn check(
    host: &Host,
    provider: &str,
    key: Option<&Secret>,
) -> Result<KeyCheck, RpcError> {
    let loaded = host.current();
    if !loaded.config.provider_ids().contains(provider) {
        return Err(refused(Refused::UnknownProvider));
    }
    let Some(p) = loaded.config.provider_config(provider) else {
        return Err(refused(Refused::UnknownProvider));
    };
    let (env, dir) = sources(host);
    if p.dialect == Dialect::ClaudeCode {
        return Ok(claude_check(&p, env, host.claude_routes()).await);
    }
    let origin = keys::origin(&p.base_url).unwrap_or_default();
    let shown = if origin.is_empty() {
        visible(&p.base_url)
    } else {
        host_part(&origin).to_owned()
    };
    let takes = p.takes_key();
    if takes && key.is_some() && !keys::secure(&origin) {
        return Err(refused(Refused::InsecureAddress));
    }
    let api_key = match key {
        Some(k) => ApiKey::new(Secret::new(k.expose().to_owned())),
        None => {
            let [root, cwd] = project(host);
            let stored = dir
                .as_deref()
                .and_then(|d| keys::load(d, &[&root, &cwd]).0.remove(provider));
            match ApiKey::resolve_with(&p, &env, host.project_root(), stored.as_ref()) {
                Ok(k) => k,
                Err(e) => {
                    return Ok(KeyCheck {
                        models: Vec::new(),
                        error: Some(format!("{e}")),
                        measured: None,
                        key_verified: None,
                        error_kind: Some(SetupErrorKind::Other),
                    });
                }
            }
        }
    };
    let sent = api_key.expose().to_owned();
    let secret = Some(sent.as_str()).filter(|k| !k.is_empty());
    let answer = match one_call(&p, api_key) {
        Ok(client) => listed(client.as_ref()).await,
        Err(e) => Err(e),
    };
    let list = match answer {
        Ok(list) => list,
        Err(e) => {
            let kind = kind(&e);
            return Ok(KeyCheck {
                models: Vec::new(),
                error: Some(failure(kind, &shown, &e, secret, &env)),
                measured: None,
                key_verified: None,
                error_kind: Some(kind),
            });
        }
    };
    let key_verified = if takes && secret.is_some() {
        let keyless = one_call(&p, ApiKey::new(Secret::new(String::new())));
        Some(match keyless {
            Ok(client) => listed(client.as_ref()).await.is_err(),
            Err(_) => true,
        })
    } else {
        None
    };
    let (models, measured) = ordered(provider, list);
    Ok(KeyCheck {
        models,
        error: None,
        measured: Some(measured),
        key_verified,
        error_kind: None,
    })
}

/// `claude-subscription`: the CLI's own `auth status`, which starts the `claude` program (so
/// only after the person's yes); signed in: `models`, the account's live routes or the pinned ones.
async fn claude_check(
    p: &ProviderConfig,
    env: BTreeMap<String, String>,
    models: Vec<String>,
) -> KeyCheck {
    let config = p.clone();
    let status = tokio::task::spawn_blocking(move || {
        hae_provider::ClaudeCodeProvider::new(&config, &env, &[]).setup_status()
    })
    .await;
    match status {
        Ok(s) if s.logged_in => KeyCheck {
            models,
            error: None,
            measured: Some(0),
            key_verified: Some(true),
            error_kind: None,
        },
        Ok(s) => KeyCheck {
            models: Vec::new(),
            error: Some(visible(&s.detail)),
            measured: None,
            key_verified: None,
            error_kind: Some(SetupErrorKind::Other),
        },
        Err(_) => KeyCheck {
            models: Vec::new(),
            error: Some("the claude program could not be asked".into()),
            measured: None,
            key_verified: None,
            error_kind: Some(SetupErrorKind::Other),
        },
    }
}

/// `setup/models` (§5.4): [`check`] with the key the provider has.
pub async fn list_models(host: &Host, provider: &str) -> Result<KeyCheck, RpcError> {
    check(host, provider, None).await
}

fn setup_error(reason: SetupRefusal, why: &str) -> RpcError {
    RpcError {
        code: codes::SETUP_REFUSED,
        message: format!("set-up refused: {why}"),
        data: Some(json!({ "reason": reason })),
    }
}

/// §5.4 `key_set`: refuses a provider that takes no key and a key `check_text` refuses; with
/// `check`, checks the key **in memory** first. Saves it (bound to the origin of the provider's
/// `base_url`) when the check passed, when the list proved nothing, or when no check was asked;
/// never when the check failed. After a save the built provider is forgotten, so the next
/// request of this process uses the new key with no restart.
pub async fn save_key(
    host: &Host,
    provider: &str,
    key: Secret,
    check_first: bool,
) -> Result<SetupKeySetResult, RpcError> {
    let loaded = host.current();
    let p = (loaded.config.provider_ids().contains(provider))
        .then(|| loaded.config.provider_config(provider))
        .flatten()
        .ok_or_else(|| setup_error(SetupRefusal::UnknownProvider, "not a configured provider"))?;
    if !p.takes_key() {
        return Err(setup_error(
            SetupRefusal::NoKeyNeeded,
            "this provider takes no key",
        ));
    }
    keys::check_text(key.expose()).map_err(|why| setup_error(SetupRefusal::BadKey, why))?;
    let origin = keys::origin(&p.base_url).ok_or_else(|| {
        setup_error(
            SetupRefusal::FileRefused,
            "this provider has no address to bind the key to",
        )
    })?;
    if !keys::secure(&origin) {
        return Err(refused(Refused::InsecureAddress));
    }
    let checked = if check_first {
        Some(check(host, provider, Some(&key)).await?)
    } else {
        None
    };
    let failed = checked
        .as_ref()
        .is_some_and(|c| c.error.is_some() && c.key_verified != Some(false));
    if failed {
        return Ok(SetupKeySetResult {
            saved: false,
            check: checked,
        });
    }
    let (_, dir) = sources(host);
    let dir = dir.ok_or_else(|| {
        setup_error(
            SetupRefusal::FileRefused,
            "there is no data folder to keep the key in (no home directory)",
        )
    })?;
    let [root, cwd] = project(host);
    off_runtime(|| keys::save(&dir, &[&root, &cwd], provider, &key, &origin, keys::now()))
        .map_err(|e| setup_error(SetupRefusal::FileRefused, &e.to_string()))?;
    drop(key);
    if let Some(set) = host.provider_set() {
        set.forget(provider);
    }
    Ok(SetupKeySetResult {
        saved: true,
        check: checked,
    })
}

/// T56-013: the key file's lock can be waited on (up to a few seconds); on a multi-thread runtime
/// that wait must not hold a worker.
fn off_runtime<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}

/// §5.4 `key_remove`: the key file's entry goes, the built provider is forgotten, and the
/// provider's state after it is answered (an environment key may still apply).
pub fn remove_key(host: &Host, provider: &str) -> Result<SetupKeyRemoveResult, RpcError> {
    let loaded = host.current();
    if !loaded.config.provider_ids().contains(provider) {
        return Err(setup_error(
            SetupRefusal::UnknownProvider,
            "not a configured provider",
        ));
    }
    let (env, dir) = sources(host);
    let [root, cwd] = project(host);
    let removed = match &dir {
        Some(dir) => keys::remove(dir, &[&root, &cwd], provider)
            .map_err(|e| setup_error(SetupRefusal::FileRefused, &e.to_string()))?,
        None => false,
    };
    if let Some(set) = host.provider_set() {
        set.forget(provider);
    }
    let stored = dir
        .as_deref()
        .map(|d| keys::load(d, &[&root, &cwd]).0)
        .unwrap_or_default();
    let row = provider_row(host, &loaded, &env, &stored, provider)
        .ok_or_else(|| setup_error(SetupRefusal::UnknownProvider, "not a configured provider"))?;
    Ok(SetupKeyRemoveResult {
        removed,
        provider: row,
    })
}

// ---------------------------------------------------------------------------------------------
// The wire methods and their gate.
// ---------------------------------------------------------------------------------------------

/// Who may call: `status` any paired connection; `local` and `models` a paired interactive one
/// (they make requests on a person's action); `key_set` and `key_remove` the conditions of
/// `gate::config_write` (a paired WebSocket, interactive, with the trust screen, not
/// auto-responding): they write a file of the person's. On stdio (never paired) every one
/// answers `OP_NOT_ALLOWED`.
#[derive(Clone, Copy)]
enum Need {
    Paired,
    Interactive,
    Writes,
}

fn gate(slots: &Slots, conn: &str, need: Need) -> Result<(), RpcError> {
    let info = slots.conn_info(conn)?;
    if !info.paired {
        return Err(RpcError {
            code: codes::OP_NOT_ALLOWED,
            message: "the set-up is reached only from a paired browser".into(),
            data: None,
        });
    }
    let ok = match need {
        Need::Paired => true,
        Need::Interactive => info.interactive && !info.auto_respond,
        Need::Writes => crate::gate::config_write(&info, false),
    };
    if ok {
        Ok(())
    } else if matches!(need, Need::Writes) {
        Err(setup_error(
            SetupRefusal::NotPaired,
            "a key is saved or removed only from a paired browser a person reads, with the trust screen",
        ))
    } else {
        Err(RpcError {
            code: codes::OP_NOT_ALLOWED,
            message: "this connection did not declare a person reading it".into(),
            data: None,
        })
    }
}

fn internal(_: serde_json::Error) -> RpcError {
    RpcError {
        code: codes::INTERNAL_ERROR,
        message: "internal error".into(),
        data: None,
    }
}

fn invalid(field: &str) -> RpcError {
    RpcError {
        code: codes::INVALID_PARAMS,
        message: format!("invalid params: {field}"),
        data: Some(json!({ "field": field })),
    }
}

/// Params that are all optional (`{}`), or absent.
fn empty(params: &Value) -> Result<(), RpcError> {
    match params {
        Value::Null => Ok(()),
        Value::Object(m) if m.is_empty() => Ok(()),
        _ => Err(invalid("params")),
    }
}

pub async fn status(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    gate(slots, conn, Need::Paired)?;
    empty(&params)?;
    serde_json::to_value(state(slots.host())).map_err(internal)
}

pub async fn local(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    gate(slots, conn, Need::Interactive)?;
    empty(&params)?;
    serde_json::to_value(SetupLocalResult {
        servers: find_local(slots.host()).await,
    })
    .map_err(internal)
}

pub async fn models(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    gate(slots, conn, Need::Interactive)?;
    let p: SetupModelsParams = serde_json::from_value(params).map_err(|_| invalid("params"))?;
    serde_json::to_value(list_models(slots.host(), &p.provider).await?).map_err(internal)
}

pub async fn key_set(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    // `[P4]`: the gate first (the params are not read for a caller that may not set a key), then
    // the key moves into a `Secret` in the statement that parses it; the `Value` is consumed.
    gate(slots, conn, Need::Writes)?;
    let (provider, key, check_first) = match serde_json::from_value::<SetupKeySetParams>(params) {
        Ok(SetupKeySetParams {
            provider,
            key,
            check,
            // Trimmed: a paste brings its line break (FR3 trims the same way).
        }) => (provider, Secret::new(key.trim().to_owned()), check),
        Err(_) => {
            return Err(RpcError {
                code: codes::INVALID_PARAMS,
                message: BAD_PARAMS.into(),
                data: Some(json!({ "field": "params" })),
            });
        }
    };
    serde_json::to_value(save_key(slots.host(), &provider, key, check_first).await?)
        .map_err(internal)
}

pub async fn key_remove(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    gate(slots, conn, Need::Writes)?;
    let p: SetupKeyRemoveParams = serde_json::from_value(params).map_err(|_| invalid("params"))?;
    serde_json::to_value(off_runtime(|| remove_key(slots.host(), &p.provider))?).map_err(internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn said_cuts_the_key_out_and_drops_what_still_holds_it() {
        let key = "planted-key-7Hq2Lw9Xz";
        assert_eq!(
            said(&format!("invalid key {key} given"), Some(key)).as_deref(),
            Some("invalid key [key] given")
        );
        // A provider that echoes the start of the key: dropped whole.
        assert_eq!(said("bad key planted-key-7Hq…", Some(key)), None);
        assert_eq!(
            said("no\x1b[31m colour", None).as_deref(),
            Some("no\\u{1b}[31m colour")
        );
        let long = "x".repeat(400);
        assert!(said(&long, None).unwrap().chars().count() <= MAX_SAID + 1);
    }

    #[test]
    fn the_proxy_is_named_by_its_host_only() {
        let env = BTreeMap::from([(
            "HTTPS_PROXY".to_owned(),
            "http://user:secret@proxy.example.org:3128/".to_owned(),
        )]);
        assert_eq!(proxy_host(&env).as_deref(), Some("proxy.example.org:3128"));
        assert_eq!(proxy_host(&BTreeMap::new()), None);
    }

    #[test]
    fn loopback_origins() {
        assert!(loopback("http://localhost:11434"));
        assert!(loopback("http://127.0.0.1:8080"));
        assert!(loopback("http://[::1]:8000"));
        assert!(!loopback("http://gateway.lan:11434"));
        assert!(!loopback("https://api.openai.com"));
    }

    #[test]
    fn the_measured_models_come_first() {
        let (all, measured) = ordered(
            "nvidia",
            vec![
                "zeta/chat".into(),
                "nvidia/nemotron-3-ultra-550b-a55b".into(),
                "alpha/chat".into(),
                "x".repeat(200),
            ],
        );
        assert_eq!(measured, 1);
        assert_eq!(
            all,
            [
                "nvidia/nemotron-3-ultra-550b-a55b",
                "alpha/chat",
                "zeta/chat"
            ]
        );
    }
}
