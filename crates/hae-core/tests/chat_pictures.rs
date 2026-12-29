//! 0.3.2 AT9 (ATTACH-STEER-IMAGES.md D5, D6, §13.1): a person's picture and one the `read` tool
//! gave, from the file to the body a chat-completions server gets, for a model that reads pictures
//! and for one that does not. The model is scripted; the requests the engine made go through the
//! real dialect to a local mock.

mod common;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use hae_protocol::{AgentEvent, Op};
use hae_provider::{ApiKey, ChatRequest, NvidiaProvider, Provider as _};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const SHOT: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x01";
const READ: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x01";
const SEES: &str = "nvidia/nemotron-3.5-super-vl-120b-a12b";
const BLIND: &str = "nvidia/nemotron-3-ultra-550b-a55b";

/// The messages the server gets for `request`, without the system prompt.
async fn on_the_wire(request: ChatRequest) -> Vec<Value> {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::path("/chat/completions"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_raw("", "text/event-stream"))
        .mount(&server)
        .await;
    let config = hae_config::ProviderConfig {
        base_url: server.uri(),
        api_key: Some("test-key".into()),
        ..hae_config::ProviderConfig::default()
    };
    let key = ApiKey::resolve(&config, &Default::default(), std::path::Path::new(".")).unwrap();
    let provider = NvidiaProvider::new(&config, key).unwrap();
    let _ = provider.stream_chat(request).await;
    let body: Value = server.received_requests().await.unwrap()[0]
        .body_json()
        .unwrap();
    body["messages"].as_array().unwrap()[1..].to_vec()
}

fn urls(messages: &[Value]) -> Vec<&str> {
    (messages.iter())
        .filter_map(|m| m["content"].as_array())
        .flatten()
        .filter_map(|part| part["image_url"]["url"].as_str())
        .collect()
}

fn url(bytes: &[u8]) -> String {
    format!("data:image/png;base64,{}", STANDARD.encode(bytes))
}

async fn start(config: Value) -> Harness {
    let script = vec![
        calls(&[("r", "read", r#"{"filePath":"read.png"}"#)]),
        text("done"),
        text("ok"),
    ];
    let h = Harness::start(script, ToolRegistry::with_builtins(), config).await;
    std::fs::write(h.project().join("shot.png"), SHOT).unwrap();
    std::fs::write(h.project().join("read.png"), READ).unwrap();
    h
}

fn notes(events: &[AgentEvent]) -> Vec<Option<String>> {
    (events.iter())
        .filter_map(|e| match e {
            AgentEvent::Attached { attachments, .. } => Some(attachments),
            _ => None,
        })
        .flatten()
        .map(|a| a.note.clone())
        .collect()
}

#[tokio::test]
async fn a_picture_reaches_a_chat_completions_model_that_sees_and_not_one_that_does_not() {
    let mut h = start(json!({ "model": SEES })).await;
    let events = h.turn("look at @shot.png").await;
    assert_eq!(notes(&events), [None]);
    let sent = on_the_wire(h.provider.requests().remove(1)).await;
    assert_eq!(urls(&sent), [url(SHOT), url(READ)]);
    let roles: Vec<&str> = sent.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "assistant", "tool", "user"]);

    // The same chat on a model that sees none: names and words, and no byte of a picture.
    h.send(Op::SetModel {
        model: BLIND.into(),
        thinking: None,
        reasoning_budget: None,
    })
    .await;
    let events = h.turn("and @read.png").await;
    let not_sent = "not sent: this model does not read pictures";
    assert_eq!(notes(&events), [Some(not_sent.to_owned())]);
    let sent = on_the_wire(h.provider.requests().remove(2)).await;
    assert!(sent.iter().all(|m| !m["content"].is_array()), "{sent:?}");
    let all = json!(sent).to_string();
    assert!(!all.contains("base64"), "{all}");
    assert_eq!(all.matches(not_sent).count(), 3, "{all}");
}

/// `models.<key>.images` turns pictures on for a server nothing is known of, and off for a model
/// whose server refuses them.
#[tokio::test]
async fn the_persons_own_word_on_a_model_decides() {
    let own = |id: &str, images: bool| json!({ "model": id, "models": { id: { "images": images }}});
    let mut h = start(own("ollama/qwen3-vl:8b", true)).await;
    h.turn("look at @shot.png").await;
    let sent = on_the_wire(h.provider.requests().remove(1)).await;
    assert_eq!(urls(&sent), [url(SHOT), url(READ)]);

    let mut h = start(own(SEES, false)).await;
    h.turn("look at @shot.png").await;
    let sent = on_the_wire(h.provider.requests().remove(1)).await;
    assert_eq!(urls(&sent), [""; 0]);
    let refused = sent.last().unwrap()["content"].as_str().unwrap();
    assert!(refused.contains("cannot read images"), "{refused}");
}
