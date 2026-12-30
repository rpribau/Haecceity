//! `ProviderSet` (PV1): routing by `ChatRequest::provider`, the dialect switch, each provider's
//! own key, keyless providers, and errors for an unusable provider. Local mock servers only.

use std::collections::BTreeMap;

use futures::StreamExt;
use hae_config::Config;
use hae_protocol::Message;
use hae_provider::anthropic::ANTHROPIC_VERSION;
use hae_provider::{ChatRequest, Provider, ProviderError, ProviderSet};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn request(provider: &str, model: &str) -> ChatRequest {
    ChatRequest {
        provider: provider.into(),
        model: model.into(),
        messages: vec![Message::user("hi")],
        ..ChatRequest::default()
    }
}

fn set(config: serde_json::Value, env: &[(&str, &str)]) -> ProviderSet {
    let config: Config = serde_json::from_value(config).unwrap();
    let env: BTreeMap<String, String> = env
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    ProviderSet::new(&config, &env, ".".into())
}

#[tokio::test]
async fn anthropic_dialect_and_keys_per_provider() {
    let anthropic = MockServer::start().await;
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/anthropic/text.sse"
    ))
    .unwrap();
    Mock::given(method("POST"))
        .and(path("/messages"))
        .and(header("x-api-key", "ant-dummy"))
        .and(header("anthropic-version", ANTHROPIC_VERSION))
        .respond_with(ResponseTemplate::new(200).set_body_raw(text, "text/event-stream"))
        .mount(&anthropic)
        .await;
    let nvidia = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("authorization", "Bearer nv-dummy"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw("data: [DONE]\n\n", "text/event-stream"),
        )
        .mount(&nvidia)
        .await;
    let providers = set(
        serde_json::json!({
            "provider": {"base_url": nvidia.uri(), "requests_per_minute": 0},
            "providers": {"anthropic": {"base_url": anthropic.uri()}},
        }),
        &[
            ("NVIDIA_API_KEY", "nv-dummy"),
            ("ANTHROPIC_API_KEY", "ant-dummy"),
        ],
    );
    let events: Vec<_> = providers
        .stream_chat(request("anthropic", "claude-opus-5-5"))
        .await
        .unwrap()
        .collect()
        .await;
    assert!(events.iter().all(Result::is_ok), "{events:?}");
    let _ = providers
        .stream_chat(request("", "nvidia/nemotron-3-ultra-550b-a55b"))
        .await
        .unwrap()
        .collect::<Vec<_>>()
        .await;
    for (server, other) in [(&anthropic, "nv-dummy"), (&nvidia, "ant-dummy")] {
        let received = server.received_requests().await.unwrap();
        assert_eq!(received.len(), 1);
        let headers = format!("{:?}", received[0].headers);
        assert!(!headers.contains(other), "{headers}");
    }
}

#[tokio::test]
async fn unusable_providers_fail_clearly() {
    let providers = set(serde_json::json!({}), &[]);
    assert!(matches!(
        providers.get("custom"),
        Err(ProviderError::Config { message, .. }) if message.contains("providers.custom.base_url")
    ));
    assert!(matches!(
        providers.get("nope"),
        Err(ProviderError::Config { .. })
    ));
    assert_eq!(
        providers.get("openrouter").err(),
        Some(ProviderError::MissingApiKey {
            tried: vec!["OPENROUTER_API_KEY".into()]
        })
    );
    // A keyless provider needs nothing.
    assert!(providers.get("ollama").is_ok());
}

/// PV2 discovery: Ollama's `/api/show` and OpenRouter's `/models` describe a model; other
/// providers and failures give nothing.
#[tokio::test]
async fn discovery_reads_what_the_server_reports() {
    let ollama = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/show"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "model_info": {"general.architecture": "qwen3", "qwen3.context_length": 40960},
            "capabilities": ["completion", "tools"],
        })))
        .mount(&ollama)
        .await;
    let openrouter = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": [
                {"id": "acme/coder-1", "context_length": 131072,
                 "top_provider": {"max_completion_tokens": 8192},
                 "supported_parameters": ["tools", "temperature"]},
                {"id": "acme/must-reason", "reasoning": {"mandatory": true}},
            ]})),
        )
        .mount(&openrouter)
        .await;
    let providers = set(
        serde_json::json!({"providers": {
            "ollama": {"base_url": format!("{}/v1", ollama.uri())},
            "openrouter": {"base_url": openrouter.uri()},
            // Port 9 (discard): nothing listens, whatever runs on this machine.
            "lmstudio": {"base_url": "http://127.0.0.1:9/v1"},
        }}),
        &[],
    );
    let p = providers.discover("ollama", "qwen3:8b").await.unwrap();
    assert_eq!((p.context_window, p.tools), (Some(40_960), Some(true)));
    assert_eq!(p.sources, ["discovered"]);
    let p = providers
        .discover("openrouter", "acme/coder-1")
        .await
        .unwrap();
    assert_eq!(
        (p.context_window, p.output_cap, p.tools),
        (Some(131_072), Some(8_192), Some(true))
    );
    assert_eq!(p.effort_none, None);
    // T105-001: a model that must reason refuses effort `none`.
    let p = providers.discover("openrouter", "acme/must-reason").await;
    assert_eq!(p.unwrap().effort_none, Some(false));
    assert!(providers.discover("openrouter", "missing").await.is_none());
    assert!(providers.discover("nvidia", "x").await.is_none());
    assert!(
        providers.discover("lmstudio", "x").await.is_none(),
        "nothing listening"
    );
}

/// FR5: the key file is read after the config, the environment and `env_file`, bound to the
/// origin of `base_url` and never for plain http to another machine.
mod key_file {
    use super::*;
    use hae_config::ProviderConfig;
    use hae_config::keys::{self, Secret, Stored};
    use hae_provider::ApiKey;

    const STORED: &str = "planted-key-stored0042";

    fn stored(host: &str) -> Stored {
        Stored {
            key: Secret::new(STORED.into()),
            host: host.into(),
            saved_at: 1,
        }
    }

    fn provider(base_url: &str) -> ProviderConfig {
        ProviderConfig {
            base_url: base_url.into(),
            api_key_env: vec!["OPENAI_API_KEY".into()],
            ..ProviderConfig::default()
        }
    }

    fn resolve(
        config: &ProviderConfig,
        env: &[(&str, &str)],
        root: &std::path::Path,
        s: &Stored,
    ) -> Result<String, ProviderError> {
        let env = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        ApiKey::resolve_with(config, &env, root, Some(s)).map(|k| k.expose().to_owned())
    }

    #[test]
    fn the_order_is_config_environment_env_file_then_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let s = stored("https://api.openai.com");
        let mut p = provider("https://api.openai.com/v1");
        assert_eq!(resolve(&p, &[], tmp.path(), &s).unwrap(), STORED);
        std::fs::write(tmp.path().join(".env"), "OPENAI_API_KEY=from-env-file\n").unwrap();
        p.env_file = Some(".env".into());
        assert_eq!(resolve(&p, &[], tmp.path(), &s).unwrap(), "from-env-file");
        let env = [("OPENAI_API_KEY", "from-environment")];
        assert_eq!(
            resolve(&p, &env, tmp.path(), &s).unwrap(),
            "from-environment"
        );
        p.api_key = Some("from-config".into());
        assert_eq!(resolve(&p, &env, tmp.path(), &s).unwrap(), "from-config");
        // A provider that takes no key never gets the stored one.
        let keyless = ProviderConfig {
            base_url: "https://api.openai.com/v1".into(),
            api_key_env: vec![],
            ..ProviderConfig::default()
        };
        assert_eq!(resolve(&keyless, &[], tmp.path(), &s).unwrap(), "");
    }

    #[test]
    fn another_origin_or_plain_http_leaves_the_stored_key_unused() {
        let root = std::path::Path::new(".");
        let s = stored("https://api.openai.com");
        for (base, why) in [
            (
                "https://proxy.example/v1",
                "saved for https://api.openai.com; this provider's address is now https://proxy.example: save the key again",
            ),
            (
                "http://api.openai.com/v1",
                "saved for https://api.openai.com; this provider's address is now http://api.openai.com",
            ),
            (
                "https://api.openai.com:8443/v1",
                "address is now https://api.openai.com:8443",
            ),
        ] {
            let Err(ProviderError::MissingApiKey { tried }) =
                resolve(&provider(base), &[], root, &s)
            else {
                panic!("{base}");
            };
            assert_eq!(tried[0], "OPENAI_API_KEY");
            assert!(
                tried[1].starts_with("keys.json (") && tried[1].contains(why),
                "{tried:?}"
            );
            assert!(!format!("{tried:?}").contains(STORED));
        }
        // Saved for plain http to another machine (a hand-edited file): never sent.
        let lan = stored("http://gateway.lan");
        let Err(ProviderError::MissingApiKey { tried }) =
            resolve(&provider("http://gateway.lan/v1"), &[], root, &lan)
        else {
            panic!();
        };
        assert!(tried[1].contains("plain http"), "{tried:?}");
        // Plain http to this machine is fine.
        let local = stored("http://127.0.0.1:8080");
        assert_eq!(
            resolve(&provider("http://127.0.0.1:8080/v1"), &[], root, &local).unwrap(),
            STORED
        );
    }

    #[tokio::test]
    async fn a_key_saved_after_a_missing_key_is_found_by_the_next_get_and_forget_rebuilds() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .and(header("authorization", format!("Bearer {STORED}").as_str()))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"data": [{"id": "m1"}]})),
            )
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("hae");
        let config: Config = serde_json::from_value(serde_json::json!({
            "providers": {"openai": {"base_url": server.uri()}},
        }))
        .unwrap();
        let set = ProviderSet::new(&config, &BTreeMap::new(), tmp.path().join("project"))
            .with_keys(Some(data.clone()));
        assert!(matches!(
            set.get("openai"),
            Err(ProviderError::MissingApiKey { .. })
        ));
        let origin = keys::origin(&server.uri()).unwrap();
        keys::save(
            &data,
            &[],
            "openai",
            &Secret::new(STORED.into()),
            &origin,
            1,
        )
        .unwrap();
        let built = set.get("openai").unwrap();
        assert_eq!(built.list_models().await.unwrap(), ["m1"]);
        // Built once and kept, until forgotten.
        keys::remove(&data, &[], "openai").unwrap();
        assert!(set.get("openai").is_ok());
        set.forget("openai");
        assert!(matches!(
            set.get("openai"),
            Err(ProviderError::MissingApiKey { .. })
        ));
        // `ProviderSet::new` alone reads no file.
        keys::save(
            &data,
            &[],
            "openai",
            &Secret::new(STORED.into()),
            &origin,
            1,
        )
        .unwrap();
        let plain = ProviderSet::new(&config, &BTreeMap::new(), tmp.path().join("project"));
        assert!(plain.get("openai").is_err());
    }

    /// P5: a provider of your own that names no variable takes the key saved for it, and only at
    /// the address it was saved for; with none saved, and with `[]`, nothing is sent.
    #[tokio::test]
    async fn a_key_saved_for_a_provider_of_your_own_is_sent_to_its_address_only() {
        let (own, other) = (MockServer::start().await, MockServer::start().await);
        for server in [&own, &other] {
            Mock::given(method("GET"))
                .and(path("/models"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(serde_json::json!({"data": [{"id": "m1"}]})),
                )
                .mount(server)
                .await;
        }
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("hae");
        let set = |entry: serde_json::Value| {
            let config: Config =
                serde_json::from_value(serde_json::json!({"providers": {"lab": entry}})).unwrap();
            ProviderSet::new(&config, &BTreeMap::new(), tmp.path().join("project"))
                .with_keys(Some(data.clone()))
        };
        let sent = |server: &MockServer| {
            let requests = futures::executor::block_on(server.received_requests()).unwrap();
            requests.last().map(|r| {
                r.headers
                    .get("authorization")
                    .map(|v| v.to_str().unwrap().to_owned())
            })
        };
        let here = serde_json::json!({"base_url": own.uri()});
        // None saved yet: the request goes with no key.
        set(here.clone())
            .get("lab")
            .unwrap()
            .list_models()
            .await
            .unwrap();
        assert!(!format!("{:?}", sent(&own)).contains(STORED));
        let origin = keys::origin(&own.uri()).unwrap();
        keys::save(&data, &[], "lab", &Secret::new(STORED.into()), &origin, 1).unwrap();
        set(here.clone())
            .get("lab")
            .unwrap()
            .list_models()
            .await
            .unwrap();
        assert_eq!(sent(&own), Some(Some(format!("Bearer {STORED}"))));
        // The same name at another address: refused, and that server hears nothing.
        let Err(ProviderError::MissingApiKey { tried }) =
            set(serde_json::json!({"base_url": other.uri()})).get("lab")
        else {
            panic!("another address was built");
        };
        assert!(tried[0].contains("saved for"), "{tried:?}");
        assert!(!format!("{tried:?}").contains(STORED));
        assert_eq!(sent(&other), None);
        // `[]` takes no key, whatever the file holds.
        set(serde_json::json!({"base_url": own.uri(), "api_key_env": []}))
            .get("lab")
            .unwrap()
            .list_models()
            .await
            .unwrap();
        assert!(!format!("{:?}", sent(&own)).contains(STORED));
    }
}
