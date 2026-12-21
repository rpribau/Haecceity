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
        messages: vec![Message::User {
            content: "hi".into(),
        }],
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
    assert!(providers.discover("openrouter", "missing").await.is_none());
    assert!(providers.discover("nvidia", "x").await.is_none());
    assert!(
        providers.discover("lmstudio", "x").await.is_none(),
        "nothing listening"
    );
}
