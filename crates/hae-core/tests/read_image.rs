//! T76-001: a picture `read` attaches stays in the history for a model that reads images, and in
//! no event; a model that does not gets the refusal.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Message};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01";

/// The tool result the model's second request carries, and the call's event metadata.
async fn read_png(model: &str) -> (String, Value, Value) {
    let mut h = Harness::start(
        vec![
            calls(&[("r", "read", r#"{"filePath":"a.png"}"#)]),
            text("done"),
        ],
        ToolRegistry::with_builtins(),
        json!({ "model": model, "providers": { "anthropic": {} } }),
    )
    .await;
    std::fs::write(h.project().join("a.png"), PNG).unwrap();
    let shown = h
        .turn("go")
        .await
        .into_iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished { metadata, .. } => Some(metadata),
            _ => None,
        })
        .unwrap();
    let request = h.provider.requests().remove(1);
    let (content, metadata) = request
        .messages
        .into_iter()
        .find_map(|m| match m {
            Message::Tool {
                content, metadata, ..
            } => Some((content, metadata)),
            _ => None,
        })
        .unwrap();
    (content, metadata, shown)
}

#[tokio::test]
async fn a_vision_model_gets_the_picture_and_events_do_not() {
    let (content, metadata, shown) = read_png("anthropic/claude-haiku-4-5").await;
    assert!(content.contains("<type>image</type>"), "{content}");
    assert_eq!(metadata["image"]["media_type"], "image/png");
    assert!(metadata["image"]["data"].is_string());
    assert!(shown.get("image").is_none(), "{shown}");
}

#[tokio::test]
async fn another_model_gets_the_refusal() {
    let (content, metadata, _) = read_png("nvidia/nemotron-3-ultra-550b-a55b").await;
    assert!(content.contains("cannot read images"), "{content}");
    assert!(metadata.get("image").is_none(), "{metadata}");
}
