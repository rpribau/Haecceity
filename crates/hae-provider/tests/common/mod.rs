//! Shared helpers: a provider pointed at a local mock server.
#![allow(dead_code)]

use futures::StreamExt;
use hae_config::ProviderConfig;
use hae_protocol::Message;
use hae_provider::{ApiKey, ChatRequest, NvidiaProvider, Provider, ProviderError, ProviderEvent};

pub const MODEL: &str = "nvidia/nemotron-3-ultra-550b-a55b";

pub fn key() -> ApiKey {
    let config = ProviderConfig {
        api_key: Some("test-key".into()),
        ..ProviderConfig::default()
    };
    ApiKey::resolve(&config, &Default::default(), std::path::Path::new(".")).unwrap()
}

pub fn provider(base_url: &str, idle_ms: u64) -> NvidiaProvider {
    let config = ProviderConfig {
        base_url: base_url.to_owned(),
        stream_idle_timeout_ms: idle_ms,
        requests_per_minute: None,
        ..ProviderConfig::default()
    };
    NvidiaProvider::new(&config, key()).unwrap()
}

pub fn request() -> ChatRequest {
    ChatRequest {
        model: MODEL.into(),
        messages: vec![Message::User {
            content: "Reply with the single word: pong".into(),
        }],
        ..ChatRequest::default()
    }
}

pub fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Serve `body` as an SSE response to any chat-completions POST.
pub async fn sse_server(body: String) -> wiremock::MockServer {
    use wiremock::matchers::{method, path};
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_raw(body, "text/event-stream"))
        .mount(&server)
        .await;
    server
}

/// Stream a fixture through the real client and collect every item.
pub async fn collect(fixture_name: &str) -> Vec<Result<ProviderEvent, ProviderError>> {
    collect_body(fixture(fixture_name)).await
}

/// Stream an SSE body through the real client and collect every item.
pub async fn collect_body(body: String) -> Vec<Result<ProviderEvent, ProviderError>> {
    let server = sse_server(body).await;
    let stream = provider(&server.uri(), 5_000)
        .stream_chat(request())
        .await
        .unwrap();
    stream.collect().await
}

pub fn events(items: Vec<Result<ProviderEvent, ProviderError>>) -> Vec<ProviderEvent> {
    items.into_iter().map(Result::unwrap).collect()
}
