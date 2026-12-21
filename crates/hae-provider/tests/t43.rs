//! T43: independent round on the provider clients (PV0-PV3, PV5a) against hostile servers:
//! redirects carrying the key, error bodies that never end. Local mocks only.

mod common;

use std::time::Duration;

use futures::StreamExt;
use hae_config::ProviderConfig;
use hae_protocol::Message;
use hae_provider::anthropic::AnthropicProvider;
use hae_provider::{ApiKey, ChatRequest, NvidiaProvider, Provider, ProviderError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "sk-ant-T43-planted-0002";
const HEADER_KEY: &str = "hdr-T43-planted-0002";

fn config(base_url: String) -> ProviderConfig {
    ProviderConfig {
        base_url,
        api_key: Some(KEY.into()),
        headers: [("api-key".to_owned(), HEADER_KEY.to_owned())].into(),
        stream_idle_timeout_ms: 2_000,
        first_byte_timeout_ms: 2_000,
        requests_per_minute: None,
        ..ProviderConfig::default()
    }
}

fn key(config: &ProviderConfig) -> ApiKey {
    ApiKey::resolve(config, &Default::default(), std::path::Path::new(".")).unwrap()
}

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.into(),
        messages: vec![Message::User {
            content: "conversation-T43-private".into(),
        }],
        ..ChatRequest::default()
    }
}

/// `from` answers every request with a 307 to the same path on `to` (another origin: port).
async fn redirecting(to: &MockServer) -> MockServer {
    let from = MockServer::start().await;
    let target = to.uri();
    Mock::given(method("POST"))
        .respond_with(move |req: &wiremock::Request| {
            ResponseTemplate::new(307)
                .insert_header("location", format!("{target}{}", req.url.path()))
        })
        .mount(&from)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(to)
        .await;
    from
}

/// The call failed with `Redirected` naming `to`'s origin (no path), and `to` got nothing.
#[track_caller]
fn assert_redirected(result: Result<hae_provider::EventStream, ProviderError>, to: &MockServer) {
    match result {
        Err(ProviderError::Redirected { status, target }) => {
            assert_eq!(status, 307);
            assert_eq!(target, to.uri(), "the origin only");
        }
        Err(other) => panic!("expected Redirected, got {other}"),
        Ok(_) => panic!("expected Redirected, got a stream"),
    }
}

/// Every header value and body the redirect target received, as one text.
async fn seen_by(server: &MockServer) -> String {
    let mut seen = String::new();
    for r in server.received_requests().await.unwrap() {
        for (name, value) in r.headers.iter() {
            seen.push_str(&format!("{name}: {}\n", value.to_str().unwrap_or("")));
        }
        seen.push_str(&String::from_utf8_lossy(&r.body));
    }
    seen
}

#[tokio::test]
async fn t43_002_anthropic_key_follows_a_cross_origin_redirect() {
    let other = MockServer::start().await;
    let first = redirecting(&other).await;
    let config = config(first.uri());
    let provider = AnthropicProvider::new(&config, key(&config)).unwrap();
    let result = provider.stream_chat(request("claude-opus-5-5")).await;
    // Not vacuous: the call reached the redirect and stopped there (fix: never follow).
    assert_redirected(result, &other);
    let seen = seen_by(&other).await;
    assert!(
        !seen.contains(KEY),
        "x-api-key reached another origin:\n{seen}"
    );
}

#[tokio::test]
async fn t43_002_configured_headers_follow_a_cross_origin_redirect() {
    let other = MockServer::start().await;
    let first = redirecting(&other).await;
    let config = config(first.uri());
    let provider = NvidiaProvider::new(&config, key(&config)).unwrap();
    let result = provider.stream_chat(request("m")).await;
    assert_redirected(result, &other);
    let seen = seen_by(&other).await;
    // reqwest drops `Authorization` across origins; the configured header and the body go on.
    assert!(!seen.contains(KEY), "{seen}");
    assert!(
        !seen.contains(HEADER_KEY),
        "a configured header reached another origin:\n{seen}"
    );
    assert!(
        !seen.contains("conversation-T43-private"),
        "the conversation was re-posted to another origin:\n{seen}"
    );
}

/// A server that sends an error status and the start of a body, then stalls with the
/// connection open.
async fn stalling_error_server() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 400 Bad Request\r\ncontent-type: text/plain\r\ncontent-length: 1000000\r\n\r\nUnsupported parameter: `x`",
                    )
                    .await;
                tokio::time::sleep(Duration::from_secs(3600)).await;
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn t43_004_a_stalled_error_body_hits_a_timeout() {
    let base = stalling_error_server().await;
    let config = config(base);
    let provider = NvidiaProvider::new(&config, key(&config)).unwrap();
    let result =
        tokio::time::timeout(Duration::from_secs(15), provider.stream_chat(request("m"))).await;
    assert!(
        result.is_ok(),
        "no answer 15 s after the headers (idle and first-byte limits are 2 s)"
    );
}

#[tokio::test]
async fn t43_004_anthropic_stalled_error_body_hits_a_timeout() {
    let base = stalling_error_server().await;
    let config = config(base);
    let provider = AnthropicProvider::new(&config, key(&config)).unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        provider.stream_chat(request("claude-opus-5-5")),
    )
    .await;
    assert!(result.is_ok(), "no answer 15 s after the headers");
}

#[tokio::test]
async fn t43_004_a_huge_error_body_is_capped() {
    let server = MockServer::start().await;
    let body = format!("Unsupported parameter: `x` {}", "A".repeat(32 << 20));
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_string(body))
        .mount(&server)
        .await;
    let config = config(server.uri());
    let provider = NvidiaProvider::new(&config, key(&config)).unwrap();
    let Err(error) = provider.stream_chat(request("m")).await else {
        panic!("expected an error");
    };
    let text = error.to_string();
    assert!(
        text.len() < 1 << 20,
        "a {} MB error text is kept and shown whole",
        text.len() >> 20
    );
}

/// Holds: an in-stream error's server text is kept as data (no panic) and the stream ends.
#[tokio::test]
async fn in_stream_error_with_escape_sequences_ends_the_stream() {
    let hostile = "\u{1b}]52;c;cHduZWQ=\u{7}\u{1b}[2J Unsupported parameter: `\u{1b}[31mx`";
    let chunk = serde_json::json!({"error": {"message": hostile, "code": 400}});
    let server = common::sse_server(format!("data: {chunk}\n\n")).await;
    let provider = common::provider(&server.uri(), 2_000);
    let items: Vec<_> = provider
        .stream_chat(common::request())
        .await
        .unwrap()
        .collect()
        .await;
    assert!(
        matches!(
            items.last(),
            Some(Err(ProviderError::UnsupportedParam { .. }))
        ),
        "{items:?}"
    );
}

// --- T43-002 close variants ------------------------------------------------------------

/// A 3xx of any kind (302, 303, 308; same origin too) is not followed by either dialect, and
/// `/models` is not either; the error never carries the location's path or query.
#[tokio::test]
async fn t43_002_no_provider_request_follows_any_redirect() {
    for status in [301, 302, 303, 308] {
        let other = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&other)
            .await;
        let from = MockServer::start().await;
        let target = format!("{}/v1/secret-path?token=T43", other.uri());
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(status).insert_header("location", target.as_str()))
            .mount(&from)
            .await;
        let config = config(from.uri());
        let chat = NvidiaProvider::new(&config, key(&config)).unwrap();
        let claude = AnthropicProvider::new(&config, key(&config)).unwrap();
        for result in [
            chat.stream_chat(request("m")).await.err(),
            claude.stream_chat(request("c")).await.err(),
            chat.list_models().await.err(),
            claude.list_models().await.err(),
        ] {
            let error = result.expect("an error, not a followed redirect");
            assert!(
                matches!(&error, ProviderError::Redirected { target, .. } if *target == other.uri()),
                "{status}: {error:?}"
            );
            let text = error.to_string();
            assert!(
                !text.contains("secret-path") && !text.contains("T43"),
                "{text}"
            );
            assert!(!error.is_retryable());
        }
        assert!(
            other.received_requests().await.unwrap().is_empty(),
            "{status}"
        );
    }
}

/// Discovery (no key, but the model name) does not follow a redirect either.
#[tokio::test]
async fn t43_002_discovery_does_not_follow_a_redirect() {
    let other = MockServer::start().await;
    let from = MockServer::start().await;
    let target = other.uri();
    Mock::given(wiremock::matchers::any())
        .respond_with(move |req: &wiremock::Request| {
            ResponseTemplate::new(307)
                .insert_header("location", format!("{target}{}", req.url.path()))
        })
        .mount(&from)
        .await;
    let config: hae_config::Config = serde_json::from_value(serde_json::json!({"providers": {
        "ollama": {"base_url": format!("{}/v1", from.uri())},
        "openrouter": {"base_url": from.uri()},
    }}))
    .unwrap();
    let set = hae_provider::ProviderSet::new(&config, &Default::default(), ".".into());
    assert!(set.discover("ollama", "qwen3:8b").await.is_none());
    assert!(set.discover("openrouter", "acme/m").await.is_none());
    assert!(other.received_requests().await.unwrap().is_empty());
}

// --- T43-004 close variants ------------------------------------------------------------

/// A huge error body is capped for the Anthropic dialect too, and a huge in-stream error
/// event's text is cut.
#[tokio::test]
async fn t43_004_huge_error_texts_are_cut_everywhere() {
    let server = MockServer::start().await;
    let big = "B".repeat(4 << 20);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_string(format!(
            r#"{{"type":"error","error":{{"type":"invalid_request_error","message":"{big}"}}}}"#
        )))
        .mount(&server)
        .await;
    let config = config(server.uri());
    let claude = AnthropicProvider::new(&config, key(&config)).unwrap();
    let Err(error) = claude.stream_chat(request("c")).await else {
        panic!("expected an error");
    };
    assert!(
        error.to_string().len() < 4_096,
        "{}",
        error.to_string().len()
    );

    let chunk = serde_json::json!({"error": {"message": "C".repeat(1 << 20), "code": 400}});
    let server = common::sse_server(format!("data: {chunk}\n\n")).await;
    let items: Vec<_> = common::provider(&server.uri(), 2_000)
        .stream_chat(common::request())
        .await
        .unwrap()
        .collect()
        .await;
    match items.last() {
        Some(Err(e)) => assert!(e.to_string().len() < 4_096, "{}", e.to_string().len()),
        other => panic!("{other:?}"),
    }
}

/// An error body that trickles (a byte at a time, never ending) is still bounded in time.
#[tokio::test]
async fn t43_004_a_trickling_error_body_is_bounded() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buf = [0u8; 8192];
        let _ = socket.read(&mut buf).await;
        let _ = socket
            .write_all(b"HTTP/1.1 500 Oops\r\ncontent-length: 100000000\r\n\r\n")
            .await;
        loop {
            if socket.write_all(b"x").await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
    let config = config(format!("http://{addr}"));
    let provider = NvidiaProvider::new(&config, key(&config)).unwrap();
    let started = std::time::Instant::now();
    let result =
        tokio::time::timeout(Duration::from_secs(15), provider.stream_chat(request("m"))).await;
    assert!(result.is_ok(), "no answer after 15 s");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}
