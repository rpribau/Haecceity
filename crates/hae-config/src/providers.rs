//! Built-in providers (data) and model references `provider/model` (docs/research/providers.md
//! §4.2, §4.8; owner questions Q1, Q2).

use std::collections::BTreeSet;

use crate::{Config, DEFAULT_BASE_URL, Dialect, ProviderConfig};

/// The provider of a model reference without a known provider segment.
pub const DEFAULT_PROVIDER: &str = "nvidia";

/// A provider shipped in the binary. `nvidia`'s row only names it: its settings are the
/// top-level `provider` block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinProvider {
    pub id: &'static str,
    pub dialect: Dialect,
    /// Empty: must be set in `providers.<id>.base_url`.
    pub base_url: &'static str,
    /// Empty: the provider needs no key (local servers).
    pub api_key_env: &'static [&'static str],
}

const fn row(
    id: &'static str,
    dialect: Dialect,
    base_url: &'static str,
    api_key_env: &'static [&'static str],
) -> BuiltinProvider {
    BuiltinProvider {
        id,
        dialect,
        base_url,
        api_key_env,
    }
}

const CHAT: Dialect = Dialect::OpenaiChat;

pub const BUILTIN_PROVIDERS: &[BuiltinProvider] = &[
    row(
        DEFAULT_PROVIDER,
        CHAT,
        DEFAULT_BASE_URL,
        &["NVIDIA_API_KEY"],
    ),
    row(
        "openrouter",
        CHAT,
        "https://openrouter.ai/api/v1",
        &["OPENROUTER_API_KEY"],
    ),
    row(
        "openai",
        CHAT,
        "https://api.openai.com/v1",
        &["OPENAI_API_KEY"],
    ),
    row("ollama", CHAT, "http://localhost:11434/v1", &[]),
    row("lmstudio", CHAT, "http://localhost:1234/v1", &[]),
    row("vllm", CHAT, "http://localhost:8000/v1", &[]),
    row("llamacpp", CHAT, "http://localhost:8080/v1", &[]),
    row("custom", CHAT, "", &[]),
    row(
        "anthropic",
        Dialect::AnthropicMessages,
        "https://api.anthropic.com/v1",
        &["ANTHROPIC_API_KEY"],
    ),
    // No key and no URL: the official `claude` CLI signs in with its own login (CS1).
    row(
        CLAUDE_SUBSCRIPTION,
        Dialect::ClaudeCode,
        "process://claude-subscription",
        &[],
    ),
];

/// The built-in provider that drives the official Claude Code CLI on the user's subscription.
pub const CLAUDE_SUBSCRIPTION: &str = "claude-subscription";

/// Secrets the Claude Code login may be held in (a `claude setup-token` token, gateway auth
/// headers, the upstream proxy's `user:password`). Treated as key variables: hidden from every
/// process Haecceity starts except the `claude` child, never expanded by a project config, and
/// redacted in replies and traces.
pub const CLAUDE_LOGIN_ENV: &[&str] = &[
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_CUSTOM_HEADERS",
    "CLAUDE_SUBSCRIPTION_DIRECTSDK_PROXY_AUTH",
];

/// Every built-in key variable: the rows' `api_key_env` and [`CLAUDE_LOGIN_ENV`].
pub fn builtin_key_names() -> impl Iterator<Item = String> {
    BUILTIN_PROVIDERS
        .iter()
        .flat_map(|b| b.api_key_env.iter())
        .chain(CLAUDE_LOGIN_ENV)
        .map(|n| (*n).to_owned())
}

impl Config {
    /// Every provider id: the built-ins and the `providers` keys.
    pub fn provider_ids(&self) -> BTreeSet<String> {
        BUILTIN_PROVIDERS
            .iter()
            .map(|b| b.id.to_owned())
            .chain(self.providers.keys().cloned())
            .collect()
    }

    /// The resolved settings of provider `id`, `None` when there is no such provider. `nvidia`
    /// starts from the `provider` block (today's settings, unchanged); another built-in from its
    /// row; a new one from no base URL and no key. Timeouts come from the `provider` block;
    /// headers, a literal key, `env_file` and the rate limit do not. `providers.<id>` wins.
    pub fn provider_config(&self, id: &str) -> Option<ProviderConfig> {
        let builtin = BUILTIN_PROVIDERS.iter().find(|b| b.id == id);
        let entry = self.providers.get(id);
        if builtin.is_none() && entry.is_none() {
            return None;
        }
        let mut config = if id == DEFAULT_PROVIDER {
            self.provider.clone()
        } else {
            ProviderConfig {
                dialect: builtin.map_or(Dialect::OpenaiChat, |b| b.dialect),
                base_url: builtin.map_or("", |b| b.base_url).to_owned(),
                api_key: None,
                api_key_env: builtin
                    .map_or(&[][..], |b| b.api_key_env)
                    .iter()
                    .map(|n| (*n).to_owned())
                    .collect(),
                env_file: None,
                headers: Default::default(),
                requests_per_minute: None,
                ..self.provider.clone()
            }
        };
        if let Some(e) = entry {
            macro_rules! overlay {
                ($($field:ident),*) => { $( if let Some(v) = &e.$field { config.$field = v.clone(); } )* };
            }
            overlay!(
                dialect,
                base_url,
                api_key_env,
                headers,
                connect_timeout_ms,
                first_byte_timeout_ms,
                stream_idle_timeout_ms,
                settings
            );
            if e.api_key.is_some() {
                config.api_key = e.api_key.clone();
            }
            if let Some(n) = e.requests_per_minute {
                config.requests_per_minute = Some(n);
            }
        }
        config.foreign_base_url = self.foreign_base_urls.contains(id);
        config.page_address = self.page_addresses.contains(id);
        config.optional_key = builtin.is_none()
            && config.dialect != Dialect::ClaudeCode
            && entry.is_some_and(|e| e.api_key_env.is_none());
        Some(config)
    }

    /// `(provider, model)` of a reference (Q1): `provider/model` when the first segment is a
    /// provider id, else the whole string on [`DEFAULT_PROVIDER`]. For `nvidia` a remainder
    /// without `/` keeps its vendor segment: `nvidia/nemotron-x` is model `nvidia/nemotron-x`,
    /// `nvidia/meta/llama-x` is model `meta/llama-x`.
    pub fn parse_model_ref(&self, reference: &str) -> (String, String) {
        match reference.split_once('/') {
            Some((first, rest)) if !rest.is_empty() && self.provider_ids().contains(first) => {
                if first == DEFAULT_PROVIDER && !rest.contains('/') {
                    (first.to_owned(), reference.to_owned())
                } else {
                    (first.to_owned(), rest.to_owned())
                }
            }
            _ => (DEFAULT_PROVIDER.to_owned(), reference.to_owned()),
        }
    }

    /// The shortest reference that [`Self::parse_model_ref`] reads back as `(provider, model)`.
    pub fn model_ref(&self, provider: &str, model: &str) -> String {
        let pair = (provider.to_owned(), model.to_owned());
        if provider == DEFAULT_PROVIDER && self.parse_model_ref(model) == pair {
            model.to_owned()
        } else {
            format!("{provider}/{model}")
        }
    }

    /// The key variables of every provider (built-in rows and resolved configs).
    pub fn provider_key_names(&self) -> BTreeSet<String> {
        self.provider_ids()
            .iter()
            .filter_map(|id| self.provider_config(id))
            .flat_map(|c| c.api_key_env)
            .chain(builtin_key_names())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(json: serde_json::Value) -> Config {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn model_references() {
        let c = config(
            serde_json::json!({"providers": {"acme": {"base_url": "https://acme.test/v1"}}}),
        );
        let cases = [
            // Today's ids stay on nvidia, unchanged.
            (
                "nvidia/nemotron-3-ultra-550b-a55b",
                "nvidia",
                "nvidia/nemotron-3-ultra-550b-a55b",
            ),
            (
                "nvidia/meta/llama-3.3-70b-instruct",
                "nvidia",
                "meta/llama-3.3-70b-instruct",
            ),
            (
                "minimaxai/minimax-m3.1-flash",
                "nvidia",
                "minimaxai/minimax-m3.1-flash",
            ),
            ("qwen3-coder", "nvidia", "qwen3-coder"),
            (
                "openrouter/anthropic/claude-sonnet-5.5",
                "openrouter",
                "anthropic/claude-sonnet-5.5",
            ),
            ("openai/gpt-5", "openai", "gpt-5"),
            ("ollama/qwen3:8b", "ollama", "qwen3:8b"),
            ("anthropic/claude-opus-5-5", "anthropic", "claude-opus-5-5"),
            ("acme/qwen3-coder", "acme", "qwen3-coder"),
            (
                "nvidia/openai/gpt-oss-120b",
                "nvidia",
                "openai/gpt-oss-120b",
            ),
            ("openrouter/", "nvidia", "openrouter/"),
        ];
        for (reference, provider, model) in cases {
            let parsed = c.parse_model_ref(reference);
            assert_eq!(
                parsed,
                (provider.to_owned(), model.to_owned()),
                "{reference}"
            );
            assert_eq!(
                c.parse_model_ref(&c.model_ref(provider, model)),
                parsed,
                "{reference}"
            );
        }
        assert_eq!(
            c.model_ref("nvidia", "nvidia/nemotron-x"),
            "nvidia/nemotron-x"
        );
        assert_eq!(
            c.model_ref("nvidia", "openai/gpt-oss-120b"),
            "nvidia/openai/gpt-oss-120b"
        );
        assert_eq!(c.model_ref("nvidia", "qwen3"), "qwen3");
        assert_eq!(c.model_ref("ollama", "qwen3:8b"), "ollama/qwen3:8b");
        // An unknown first segment is not a provider.
        assert_eq!(c.parse_model_ref("acme2/x").0, "nvidia");
    }

    #[test]
    fn provider_settings_merge() {
        let c = config(serde_json::json!({
            "provider": {"api_key_env": ["NVIDIA_API_KEY", "key"], "stream_idle_timeout_ms": 9,
                         "headers": {"x-nv": "1"}, "requests_per_minute": 30},
            "providers": {
                "openrouter": {"requests_per_minute": 60},
                "ollama": {"base_url": "http://box:11434/v1"},
                "acme": {"base_url": "https://acme.test/v1", "api_key_env": ["ACME_KEY"],
                         "dialect": "anthropic_messages"},
            }
        }));
        let nvidia = c.provider_config("nvidia").unwrap();
        assert_eq!(nvidia.api_key_env, ["NVIDIA_API_KEY", "key"]);
        assert_eq!(nvidia.base_url, DEFAULT_BASE_URL);
        let or = c.provider_config("openrouter").unwrap();
        assert_eq!(or.base_url, "https://openrouter.ai/api/v1");
        assert_eq!(or.api_key_env, ["OPENROUTER_API_KEY"]);
        assert_eq!(or.requests_per_minute, Some(60));
        assert_eq!(
            or.stream_idle_timeout_ms, 9,
            "timeouts come from `provider`"
        );
        assert!(or.headers.is_empty(), "nvidia's headers stay with nvidia");
        let ollama = c.provider_config("ollama").unwrap();
        assert_eq!(ollama.base_url, "http://box:11434/v1");
        assert!(ollama.api_key_env.is_empty());
        assert_eq!(ollama.requests_per_minute, None);
        let acme = c.provider_config("acme").unwrap();
        assert_eq!(acme.dialect, Dialect::AnthropicMessages);
        assert_eq!(acme.api_key_env, ["ACME_KEY"]);
        assert_eq!(
            c.provider_config("anthropic").unwrap().dialect,
            Dialect::AnthropicMessages
        );
        assert!(c.provider_config("nope").is_none());
        // A provider of your own that names no variable takes a saved key; `[]` takes none, and a
        // built-in keeps its own rule.
        assert!(!acme.optional_key);
        let own = config(serde_json::json!({"providers": {
            "lab": {"base_url": "https://lab.test/v1"},
            "none": {"base_url": "https://none.test/v1", "api_key_env": []},
        }}));
        assert!(own.provider_config("lab").unwrap().takes_key());
        assert!(!own.provider_config("none").unwrap().takes_key());
        assert!(!own.provider_config("ollama").unwrap().takes_key());
        let names = c.provider_key_names();
        for n in [
            "NVIDIA_API_KEY",
            "key",
            "OPENROUTER_API_KEY",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "ACME_KEY",
        ] {
            assert!(names.contains(n), "{n}");
        }
    }

    #[test]
    fn claude_subscription_is_built_in_keyless_with_its_login_as_a_key_variable() {
        let c = config(serde_json::json!({"providers": {"claude-subscription": {
            "settings": {"max_concurrent": 2, "upstream_url": "https://gw.example/anthropic"}}}}));
        let p = c.provider_config(CLAUDE_SUBSCRIPTION).unwrap();
        assert_eq!(p.dialect, Dialect::ClaudeCode);
        assert!(
            p.api_key_env.is_empty(),
            "the CLI signs in, Haecceity holds no key"
        );
        assert_eq!(p.settings["max_concurrent"], 2);
        assert_eq!(
            c.parse_model_ref("claude-subscription/claude-opus-5-5[1m]"),
            (
                "claude-subscription".to_owned(),
                "claude-opus-5-5[1m]".to_owned()
            )
        );
        let names = Config::default().provider_key_names();
        for n in CLAUDE_LOGIN_ENV {
            assert!(names.contains(*n), "{n}");
        }
    }
}
