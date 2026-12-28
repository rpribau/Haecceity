//! 0.3.2 AT1 (ATTACH-STEER-IMAGES.md D4, §10.2, R9): the pictures of a chat beside its session
//! file, what a request gets of them, and the engine's seams for attachments and Steer.

mod common;

use common::*;
use hae_core::blobs::{Blobs, picture_line};
use hae_core::{Session, SessionStore};
use hae_protocol::{AgentEvent, AttachKind, AttachRef, Attached, Message, Op, Picture};
use serde_json::json;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x01";

/// The `n`th different picture.
fn png(n: u8) -> Vec<u8> {
    [PNG, &[n]].concat()
}

fn store() -> (tempfile::TempDir, SessionStore, Blobs) {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().join("sessions"),
    };
    let blobs = Blobs::beside(&store);
    (dir, store, blobs)
}

/// A person's message with `pictures`, as AT3a stores it: one line of text each.
fn user(pictures: &[Picture]) -> Message {
    let lines: Vec<String> = (pictures.iter().enumerate())
        .map(|(i, p)| picture_line(i + 1, "a.png", p))
        .collect();
    let attachments = (pictures.iter())
        .map(|p| Attached {
            kind: AttachKind::Image,
            name: "a.png".into(),
            path: None,
            url: None,
            bytes: p.bytes,
            picture: Some(p.clone()),
            refused: None,
            note: None,
        })
        .collect();
    Message::User {
        content: format!("look\n{}\nend", lines.join("\n")),
        attachments,
        steer: false,
    }
}

fn tool(picture: serde_json::Value) -> Message {
    Message::Tool {
        tool_call_id: "c".into(),
        content: "a picture".into(),
        is_error: false,
        metadata: json!({"title": "a.png", "image": picture}),
    }
}

/// The base64 each picture of `message` carries.
fn data(message: &Message) -> Vec<Option<String>> {
    match message {
        Message::User { attachments, .. } => (attachments.iter())
            .map(|a| a.picture.as_ref().unwrap().data.clone())
            .collect(),
        Message::Tool { metadata, .. } => {
            vec![metadata["image"]["data"].as_str().map(str::to_owned)]
        }
        other => panic!("{other:?}"),
    }
}

fn content(message: &Message) -> &str {
    match message {
        Message::User { content, .. } => content,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_blob_is_written_once_private_and_named_by_its_hash() {
    let (dir, _, blobs) = store();
    let picture = blobs.put("ses_1", PNG).unwrap();
    assert_eq!(picture.media_type, "image/png");
    assert_eq!((picture.width, picture.height), (2, 1));
    assert_eq!(picture.bytes, PNG.len() as u64);
    assert_eq!(picture.data, None);
    let folder = dir.path().join("blobs/ses_1");
    let path = folder.join(&picture.sha256);
    assert_eq!(std::fs::read(&path).unwrap(), PNG);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let mode = |p: &std::path::Path| p.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.path().join("blobs")), 0o700);
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(&path), 0o600);
        let inode = path.metadata().unwrap().ino();
        assert_eq!(blobs.put("ses_1", PNG).unwrap(), picture);
        assert_eq!(path.metadata().unwrap().ino(), inode, "written once");
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    let (media_type, bytes) = blobs.open("ses_1", &picture.sha256).unwrap();
    assert_eq!((media_type, &bytes[..]), ("image/png", PNG));

    // Not a picture, too large, a name that is no hash, another chat's.
    assert!(blobs.put("ses_1", b"<svg/>").is_err());
    let large = [PNG, &vec![0; hae_core::blobs::MAX_BYTES][..]].concat();
    assert!(blobs.put("ses_1", &large).is_err());
    let upper = picture.sha256.to_uppercase();
    for name in ["", "../ses_1", &upper, &picture.sha256[1..]] {
        assert!(blobs.open("ses_1", name).is_err(), "{name}");
    }
    assert!(blobs.open("ses_2", &picture.sha256).is_err());
    for session in ["", "..", "../sessions", "a/b", "/tmp"] {
        assert!(blobs.put(session, PNG).is_err(), "{session}");
        assert!(blobs.remove_session(session).is_err(), "{session}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_the_blob_folder_is_refused() {
    use std::os::unix::fs::symlink;
    let (dir, _, blobs) = store();
    let picture = blobs.put("ses_1", PNG).unwrap();
    let path = dir.path().join("blobs/ses_1").join(&picture.sha256);
    let outside = dir.path().join("outside.png");
    std::fs::write(&outside, PNG).unwrap();
    std::fs::remove_file(&path).unwrap();
    symlink(&outside, &path).unwrap();
    assert!(blobs.open("ses_1", &picture.sha256).is_err());
    assert!(blobs.put("ses_1", PNG).is_err());

    // The chat's folder itself a link: nothing is read, written or removed through it.
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join(&picture.sha256), PNG).unwrap();
    symlink(&other, dir.path().join("blobs/ses_2")).unwrap();
    assert!(blobs.open("ses_2", &picture.sha256).is_err());
    assert!(blobs.put("ses_2", &png(1)).is_err());
    let _ = blobs.remove_session("ses_2");
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 1);
}

#[test]
fn deleting_a_session_removes_its_blobs() {
    let (dir, store, blobs) = store();
    let mut ids = Vec::new();
    for id in ["ses_1", "ses_2"] {
        let session = Session {
            id: id.into(),
            ..Session::default()
        };
        store.save(&session).unwrap();
        blobs.put(&session.id, PNG).unwrap();
        ids.push(session.id);
    }
    assert!(store.delete(&ids[0]).unwrap());
    assert!(!dir.path().join("blobs").join(&ids[0]).exists());
    assert!(dir.path().join("blobs").join(&ids[1]).exists());
}

#[test]
fn a_request_gets_the_newest_twenty_pictures() {
    let (_dir, _, blobs) = store();
    let pictures: Vec<Picture> = (0..22)
        .map(|n| blobs.put("ses_1", &png(n)).unwrap())
        .collect();
    let stored = [
        user(&pictures[..3]),
        tool(json!(pictures[3])),
        user(&pictures[4..]),
    ];
    let mut copy = stored.to_vec();
    blobs.fill("ses_1", &mut copy, true);
    let sent = |m: &Message| data(m).iter().map(Option::is_some).collect::<Vec<_>>();
    assert_eq!(sent(&copy[0]), [false, false, true], "the oldest two stay");
    assert_eq!(sent(&copy[1]), [true]);
    assert!(sent(&copy[2]).iter().all(|s| *s));
    let first = content(&copy[0]);
    assert!(
        first.contains("[picture 1: \"a.png\", no longer sent]\n"),
        "{first}"
    );
    assert!(
        first.contains("[picture 3: \"a.png\", 2x1, image/png]\n"),
        "{first}"
    );
}

#[test]
fn a_model_that_reads_no_pictures_is_told_so() {
    let (_dir, _, blobs) = store();
    let picture = blobs.put("ses_1", PNG).unwrap();
    let mut copy = [
        user(std::slice::from_ref(&picture)),
        tool(json!(picture.clone())),
    ];
    blobs.fill("ses_1", &mut copy, false);
    assert_eq!(data(&copy[0]), [None]);
    assert_eq!(data(&copy[1]), [None]);
    assert_eq!(
        content(&copy[0]),
        "look\n[picture 1: \"a.png\", 2x1, not sent: this model does not read pictures]\nend"
    );
}

/// The picture of a chat written before 0.3.2 is inline and is sent as it is; one pruned or whose
/// file is gone is not sent.
#[test]
fn old_pruned_and_lost_pictures() {
    let (_dir, _, blobs) = store();
    let mut pruned = blobs.put("ses_1", PNG).unwrap();
    let lost = Picture {
        sha256: "ab".repeat(32),
        ..pruned.clone()
    };
    pruned.unsent = true;
    let mut copy = [
        tool(json!({"media_type": "image/png", "data": "QUJD"})),
        tool(json!(pruned.clone())),
        user(&[pruned, lost]),
    ];
    blobs.fill("ses_1", &mut copy, true);
    assert_eq!(data(&copy[0]), [Some("QUJD".to_owned())]);
    match &copy[1] {
        Message::Tool { metadata, .. } => assert_eq!(metadata, &json!({"title": "a.png"})),
        other => panic!("{other:?}"),
    }
    assert_eq!(data(&copy[2]), [None, None]);
    assert_eq!(content(&copy[2]).matches("no longer sent").count(), 2);
}

/// The engine sends the bytes to the provider and keeps the reference: nothing of the base64 is in
/// the session file.
#[tokio::test]
async fn the_engine_fills_the_request_and_not_the_session() {
    let mut h = Harness::start(
        vec![text("one"), text("two")],
        fake_tools(),
        json!({ "model": "anthropic/claude-haiku-4-5", "providers": { "anthropic": {} } }),
    )
    .await;
    h.turn("first").await;
    let dir = h.shutdown().await;
    let store = SessionStore {
        dir: dir.path().join("sessions"),
    };
    let id = store.list().unwrap().remove(0).id;
    let picture = Blobs::beside(&store).put(&id, PNG).unwrap();
    let mut session = store.load(&id).unwrap();
    session.messages.push(user(&[picture]));
    store.save(&session).unwrap();

    let provider = ScriptedProvider::new(vec![text("three")]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        fake_tools(),
        json!({ "model": "anthropic/claude-haiku-4-5", "providers": { "anthropic": {} } }),
    );
    deps.resume = Some(session.id);
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn("again").await;
    let sent = serde_json::to_string(&h.provider.requests()[0].messages).unwrap();
    assert!(sent.contains("iVBORw0KGgo"), "{sent}");
    let file = std::fs::read_to_string(h.store().dir.join(format!("{id}.json"))).unwrap();
    assert!(!file.contains("iVBORw0KGgo") && file.contains("\"sha256\""));
}

/// AT1's seam: every reference is refused in words, the turn runs, and the message says it.
#[tokio::test]
async fn a_reference_is_refused_and_said_until_at3a() {
    let mut h = Harness::start(vec![text("ok")], fake_tools(), json!({})).await;
    h.send(Op::UserInput {
        text: "look".into(),
        attachments: vec![AttachRef::Path {
            path: "a\u{1b}[31m.rs".into(),
        }],
    })
    .await;
    let events = h.collect(&mut |_| Vec::new()).await;
    let at = |want: &str| kinds(&events).iter().position(|k| k == want).unwrap();
    assert_eq!(at("attached"), at("turn_started") + 1, "{events:?}");
    let shown = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::Attached { attachments } => Some(attachments.clone()),
            _ => None,
        })
        .unwrap();
    assert!(shown[0].refused.is_some());
    assert!(!shown[0].name.contains('\u{1b}'), "{shown:?}");
    let id = h.session_id.clone();
    let store = h.store();
    let _dir = h.shutdown().await;
    let stored = store.load(&id).unwrap();
    let kept = stored.messages.iter().find_map(|m| match m {
        Message::User { attachments, .. } if !attachments.is_empty() => Some(attachments.clone()),
        _ => None,
    });
    assert_eq!(kept, Some(shown));
}

/// AT1's seam (AT4 cuts the turn): idle, a steer is a message; while a turn runs it is refused and
/// said, and the turn goes on.
#[tokio::test]
async fn a_steer_is_a_message_when_idle_and_refused_while_a_turn_runs() {
    let steer = |text: &str| Op::Steer {
        text: text.into(),
        attachments: Vec::new(),
    };
    let mut h = Harness::start(
        vec![
            text("idle"),
            calls(&[("a", "ask", r#"{"pattern":"x"}"#)]),
            text("done"),
        ],
        fake_tools(),
        json!({"permission": {"ask": "ask"}}),
    )
    .await;
    h.send(steer("hello")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&events), hae_protocol::TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 1);

    let mut said = Vec::new();
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { .. } => vec![steer("not that")],
            AgentEvent::Error { message } => {
                said.push(message.clone());
                vec![Op::Interrupt]
            }
            _ => Vec::new(),
        })
        .await;
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("steer is not available"), "{said:?}");
    assert_eq!(finish_reason(&events), hae_protocol::TurnEnd::Interrupted);
    let sent = serde_json::to_string(&h.provider.requests().last().unwrap().messages).unwrap();
    assert!(!sent.contains("not that"), "{sent}");
}
