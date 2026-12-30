//! 0.3.2 AT2 (ATTACH-STEER-IMAGES.md §10.3): opening a chat written before 0.3.2 gives a client
//! references to its pictures, never their base64.

mod common;

use base64::Engine as _;
use common::*;
use hae_core::blobs::Blobs;
use hae_core::{Session, SessionStore};
use hae_protocol::Message;
use hae_protocol::wire::SessionOpenParams;
use serde_json::json;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01";

#[tokio::test]
async fn an_old_chats_snapshot_has_references_and_no_bytes() {
    let env = env(vec![]);
    let store = SessionStore {
        dir: env.dir.path().join("data/sessions"),
    };
    let data = base64::engine::general_purpose::STANDARD.encode(PNG);
    let old = Session {
        id: "ses_old".into(),
        agent: "build".into(),
        provider: "nvidia".into(),
        model: "m".into(),
        project: Some(env.project()),
        messages: vec![
            Message::user("look"),
            Message::Tool {
                tool_call_id: "c".into(),
                content: "a picture".into(),
                is_error: false,
                metadata: json!({"title": "a.png", "image": {"media_type": "image/png", "data": data}}),
            },
        ],
        ..Session::default()
    };
    store.save(&old).unwrap();
    let client = connect(&env.slots, browser());
    let params = SessionOpenParams {
        resume: Some("ses_old".into()),
        ..new_session()
    };
    let (open, _rx) = open(&env.slots, &client, params).await;
    let image = match &open.snapshot.history[1] {
        Message::Tool { metadata, .. } => metadata["image"].clone(),
        other => panic!("{other:?}"),
    };
    assert!(image.get("data").is_none(), "{image}");
    let (_, bytes) = Blobs::beside(&store)
        .open("ses_old", image["sha256"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, PNG);
}
