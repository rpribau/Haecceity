//! AT5a (docs/design/ATTACH-STEER-IMAGES.md §12.3, §11 R3, R4, R9, R13): what the host takes from a
//! person's computer, from whom, and which picture it gives back to whom.

mod common;

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use hae_core::blobs::Blobs;
use hae_host::attach::{MAX_WAITING, UPLOADS_PER_MINUTE, blob_get, drop as attach_drop, put};
use hae_host::{ConnectionInfo, Host, Notice, Slots, SlotsConfig};
use hae_protocol::wire::{AttachPutResult, RpcError, SessionOpenParams, codes};
use hae_protocol::{AgentEvent, AttachKind, AttachRef, Op};
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// The head of a 2x3 picture: all that is ever read of one.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x03";
const GIF: &[u8] = b"GIF89a\x04\0\x05\0\0\0\0";

async fn send(
    slots: &Slots,
    conn: &str,
    slot: &str,
    name: &str,
    bytes: &[u8],
) -> Result<AttachPutResult, RpcError> {
    let params = json!({"slot": slot, "name": name, "data": STANDARD.encode(bytes)});
    let answer = put(slots, conn, params).await?;
    Ok(serde_json::from_value(answer).unwrap())
}

/// A paired page with a new chat: the environment, the connection's id, the slot, the chat, and its
/// subscription, which ends when dropped.
async fn page() -> (Env, String, String, String, mpsc::Receiver<Notice>) {
    let env = env(vec![text(&["ok"])]);
    let client = connect(&env.slots, browser());
    let (open, rx) = open(&env.slots, &client, new_session()).await;
    (env, client.id, open.slot, open.snapshot.session_id, rx)
}

fn refusal(r: &AttachPutResult) -> &str {
    assert!(r.id.is_none(), "{r:?}");
    r.attached.refused.as_deref().unwrap()
}

async fn get(slots: &Slots, conn: &str, slot: &str, sha256: &str) -> Result<Value, RpcError> {
    blob_get(slots, conn, json!({"slot": slot, "sha256": sha256})).await
}

#[tokio::test]
async fn an_upload_is_sniffed_by_content_not_by_name() {
    let (env, conn, slot, _, _rx) = page().await;
    let picture = send(&env.slots, &conn, &slot, "notes.txt", PNG)
        .await
        .unwrap();
    assert!(picture.id.is_some());
    assert_eq!(picture.attached.kind, AttachKind::Image);
    let of = picture.attached.picture.unwrap();
    assert_eq!(
        (of.media_type.as_str(), of.width, of.height),
        ("image/png", 2, 3)
    );
    assert!(of.data.is_none(), "the bytes do not come back");
    let text = send(&env.slots, &conn, &slot, "shot.png", b"only words")
        .await
        .unwrap();
    assert!(text.id.is_some());
    assert_eq!(text.attached.kind, AttachKind::File);
    let other = send(&env.slots, &conn, &slot, "a.png", b"\0\x01\x02")
        .await
        .unwrap();
    assert!(
        refusal(&other).starts_with("only text files"),
        "{:?}",
        other.attached
    );
    let bad = json!({"slot": slot, "name": "a.txt", "data": "not base64!"});
    let e = put(&env.slots, &conn, bad).await.unwrap_err();
    assert_eq!(e.code, codes::INVALID_PARAMS);
}

#[tokio::test]
async fn an_svg_is_text_never_a_picture() {
    let (env, conn, slot, _, _rx) = page().await;
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    for name in ["logo.svg", "logo.png"] {
        let r = send(&env.slots, &conn, &slot, name, svg).await.unwrap();
        assert_eq!(r.attached.kind, AttachKind::File);
        assert!(r.id.is_some() && r.attached.picture.is_none());
    }
}

#[tokio::test]
async fn a_file_named_like_a_secret_is_refused() {
    let (env, conn, slot, _, _rx) = page().await;
    for name in [".env", "id_ed25519", "credentials.json"] {
        let r = send(&env.slots, &conn, &slot, name, b"A=1").await.unwrap();
        assert!(
            refusal(&r).starts_with("by its name it holds secrets."),
            "{r:?}"
        );
    }
    let uploads = env.slots.subscribed(&conn, &slot).unwrap().uploads;
    assert_eq!(uploads.waiting(), 0);
}

#[tokio::test]
async fn an_upload_over_the_limit_is_refused_with_the_limit() {
    let (env, conn, slot, _, _rx) = page().await;
    let limits = hae_host::attach::limits();
    let text = vec![b'a'; limits.max_text_bytes as usize + 1];
    let r = send(&env.slots, &conn, &slot, "a.log", &text)
        .await
        .unwrap();
    assert!(refusal(&r).contains("50 KB of text is the most"), "{r:?}");
    let mut picture = PNG.to_vec();
    picture.resize(limits.max_upload_bytes as usize + 1, 0);
    let r = send(&env.slots, &conn, &slot, "a.png", &picture)
        .await
        .unwrap();
    assert!(refusal(&r).contains("at most 3 MB"), "{r:?}");
    picture.pop();
    let r = send(&env.slots, &conn, &slot, "a.png", &picture)
        .await
        .unwrap();
    assert!(r.id.is_some(), "the limit itself fits");
}

#[tokio::test]
async fn an_unpaired_stdio_or_auto_connection_cannot_upload() {
    let (env, conn, slot, _, _rx) = page().await;
    let id = (send(&env.slots, &conn, &slot, "a.txt", b"mine")
        .await
        .unwrap())
    .id;
    let stdio = ConnectionInfo {
        paired: false,
        ..browser()
    };
    let auto = ConnectionInfo {
        auto_respond: true,
        ..stdio
    };
    let nobody = ConnectionInfo {
        interactive: false,
        ..browser()
    };
    let no_trust_screen = ConnectionInfo {
        trust_screen: false,
        ..browser()
    };
    for info in [stdio, nobody, no_trust_screen] {
        let other = connect(&env.slots, info).id;
        let _open = env.slots.attach(&other, &slot, None).unwrap();
        let e = (send(&env.slots, &other, &slot, "a.txt", b"x").await).unwrap_err();
        assert_eq!(e.code, codes::OP_NOT_ALLOWED);
        let e = attach_drop(&env.slots, &other, json!({"slot": slot, "id": id}))
            .await
            .unwrap_err();
        assert_eq!(e.code, codes::OP_NOT_ALLOWED);
    }
    // In its own automatic chat too, which no page sees.
    let robot = connect(&env.slots, auto);
    let (own, _rx) = open(&env.slots, &robot, new_session()).await;
    let e = (send(&env.slots, &robot.id, &own.slot, "a.txt", b"x").await).unwrap_err();
    assert_eq!(e.code, codes::OP_NOT_ALLOWED);
    let e = (send(&env.slots, &conn, &own.slot, "a.txt", b"x").await).unwrap_err();
    assert_eq!(e.code, codes::UNKNOWN_SLOT_OR_SESSION);
    // A paired page that is not attached to the chat.
    let stranger = connect(&env.slots, browser()).id;
    let e = (send(&env.slots, &stranger, &slot, "a.txt", b"x").await).unwrap_err();
    assert_eq!(e.code, codes::UNKNOWN_SLOT_OR_SESSION);
    let uploads = env.slots.subscribed(&conn, &slot).unwrap().uploads;
    assert_eq!(uploads.waiting(), 4, "the person's own still waits");
}

#[tokio::test]
async fn a_blob_of_another_session_is_not_served() {
    let (env, conn, slot, session, _rx) = page().await;
    let blobs = Blobs::beside(env.slots.host().store());
    let mine = blobs.put(&session, PNG).unwrap();
    let theirs = blobs.put("another-chat", GIF).unwrap();
    let r = get(&env.slots, &conn, &slot, &mine.sha256).await.unwrap();
    assert_eq!(
        r,
        json!({"media_type": "image/png", "data": STANDARD.encode(PNG)})
    );
    let e = (get(&env.slots, &conn, &slot, &theirs.sha256).await).unwrap_err();
    assert_eq!(e.code, codes::INVALID_PARAMS);
    // Only the slot's subscribers, and a chat's id sent along is not read.
    let other = connect(&env.slots, browser()).id;
    let e = (get(&env.slots, &other, &slot, &mine.sha256).await).unwrap_err();
    assert_eq!(e.code, codes::UNKNOWN_SLOT_OR_SESSION);
    let named = json!({"slot": slot, "sha256": theirs.sha256, "session_id": "another-chat"});
    assert!(blob_get(&env.slots, &conn, named).await.is_err());
}

#[tokio::test]
async fn a_hash_that_is_not_64_hex_is_refused() {
    let (env, conn, slot, session, _rx) = page().await;
    let blobs = Blobs::beside(env.slots.host().store());
    let hash = blobs.put(&session, PNG).unwrap().sha256;
    std::fs::write(env.dir.path().join("data/blobs/planted"), PNG).unwrap();
    for bad in [
        String::new(),
        hash[..63].to_owned(),
        format!("{hash}0"),
        hash.to_uppercase(),
        "../planted".to_owned(),
        format!("../{session}/{hash}"),
        "g".repeat(64),
    ] {
        let e = (get(&env.slots, &conn, &slot, &bad).await).unwrap_err();
        assert_eq!(e.code, codes::INVALID_PARAMS, "{bad}");
        assert_eq!(e.message, "no such picture in this chat");
    }
}

#[tokio::test]
async fn an_upload_is_gone_when_the_host_stops_and_the_reference_says_so() {
    let (env, conn, slot, _, _rx) = page().await;
    let id = (send(&env.slots, &conn, &slot, "a.txt", b"some words").await)
        .unwrap()
        .id
        .unwrap();
    // Another host on the same folders, as after a restart.
    let old = env.slots.host();
    let host = Host::from_parts(
        old.loaded().clone(),
        Scripted::new(vec![text(&["ok"])]),
        env.project(),
        Vec::new(),
        env.dir.path().join("data"),
        Some(env.dir.path().join("state")),
    )
    .unwrap();
    let slots = Slots::new(Arc::new(host), SlotsConfig::default());
    let client = connect(&slots, browser());
    let (open, mut rx) = open(&slots, &client, new_session()).await;
    let op = Op::UserInput {
        text: "read it".into(),
        attachments: vec![AttachRef::Upload { id }],
    };
    slots.op(&client.id, &open.slot, op).await.unwrap();
    let notices = until(&mut rx, |e| matches!(e, AgentEvent::Attached { .. })).await;
    let Some(Notice::Event {
        event: AgentEvent::Attached { attachments },
        ..
    }) = notices.last()
    else {
        panic!("{notices:?}")
    };
    let why = attachments[0].refused.as_deref().unwrap();
    assert!(why.contains("attach it again"), "{why}");
}

#[tokio::test]
async fn uploads_are_bounded_by_size_and_rate() {
    let (env, conn, slot, _, _rx) = page().await;
    let mut picture = PNG.to_vec();
    picture.resize(3_000_000, 0);
    let mut last = None;
    for _ in 0..MAX_WAITING / picture.len() {
        last = (send(&env.slots, &conn, &slot, "a.png", &picture).await)
            .unwrap()
            .id;
        assert!(last.is_some());
    }
    let r = send(&env.slots, &conn, &slot, "a.txt", b"x").await.unwrap();
    assert!(refusal(&r).starts_with("30 MB already wait"), "{r:?}");
    // One removed makes room; removing it again is no error.
    for _ in 0..2 {
        let gone = json!({"slot": slot, "id": last});
        assert_eq!(
            attach_drop(&env.slots, &conn, gone).await.unwrap(),
            json!({})
        );
    }
    let sent = MAX_WAITING / picture.len() + 1;
    for _ in sent..UPLOADS_PER_MINUTE {
        assert!(
            (send(&env.slots, &conn, &slot, "a.txt", b"x").await.unwrap())
                .id
                .is_some()
        );
    }
    let e = (send(&env.slots, &conn, &slot, "a.txt", b"x").await).unwrap_err();
    assert_eq!(e.code, codes::TOO_MANY_REQUESTS);
    // Each connection has its own count; the room is the chat's.
    let other = connect(&env.slots, browser()).id;
    let _open = env.slots.attach(&other, &slot, None).unwrap();
    assert!(
        send(&env.slots, &other, &slot, "a.txt", b"x")
            .await
            .is_ok_and(|r| r.id.is_some())
    );
}

#[tokio::test]
async fn a_key_shape_in_an_uploaded_text_is_hidden() {
    let global =
        r#"{"learn": {"ledger": false}, "provider": {"api_key": "a-held-value-of-the-config"}}"#;
    let env = env_global(vec![], None, SlotsConfig::default(), global);
    let client = connect(&env.slots, browser());
    let (open, _rx) = open(&env.slots, &client, new_session()).await;
    let shaped = format!("sk-ant-api03-{}", "a1B2".repeat(12));
    let text = format!("one {shaped}\ntwo a-held-value-of-the-config\nthree\n");
    let r = send(
        &env.slots,
        &client.id,
        &open.slot,
        "notes.txt",
        text.as_bytes(),
    )
    .await
    .unwrap();
    let uploads = (env.slots.subscribed(&client.id, &open.slot).unwrap()).uploads;
    let kept = String::from_utf8(uploads.take(&r.id.unwrap()).unwrap().bytes).unwrap();
    assert!(
        !kept.contains("a1B2") && !kept.contains("a-held-value"),
        "{kept}"
    );
    assert!(kept.contains("three"), "{kept}");
}

#[tokio::test]
async fn the_reply_names_the_kind_the_bytes_are_not_the_kind_stored() {
    let (env, conn, slot, session, _rx) = page().await;
    let blobs = Blobs::beside(env.slots.host().store());
    let stored = blobs.put(&session, PNG).unwrap();
    assert_eq!(stored.media_type, "image/png");
    let file = env.dir.path().join("data/blobs").join(&session);
    let file = file.join(&stored.sha256);
    std::fs::write(&file, GIF).unwrap();
    let r = get(&env.slots, &conn, &slot, &stored.sha256).await.unwrap();
    assert_eq!(r["media_type"], "image/gif");
    std::fs::write(&file, "<svg/>").unwrap();
    assert!(
        get(&env.slots, &conn, &slot, &stored.sha256).await.is_err(),
        "no picture any more"
    );
}

#[tokio::test]
async fn a_session_id_that_is_no_file_name_is_refused() {
    let (env, conn, _, _, _rx) = page().await;
    let blobs = Blobs::beside(env.slots.host().store());
    let hash = blobs.put("victim", PNG).unwrap().sha256;
    std::fs::create_dir_all(env.dir.path().join("data/outside")).unwrap();
    std::fs::write(env.dir.path().join("data/outside").join(&hash), PNG).unwrap();
    for id in ["../outside", "x/../victim", "..", ".", "", "a\0b"] {
        assert!(blobs.open(id, &hash).is_err(), "{id:?}");
        // And no slot ever holds such a chat.
        let params = SessionOpenParams {
            resume: Some(id.into()),
            ..new_session()
        };
        assert!(env.slots.open(&conn, params).await.is_err(), "{id:?}");
    }
}

/// AT4's note: every tab's echo names the upload, and naming it does not use it up.
#[tokio::test]
async fn the_echo_of_an_upload_has_its_name_and_kind_and_never_its_id() {
    let (env, conn, slot, _, _rx) = page().await;
    let id = (send(&env.slots, &conn, &slot, "shot.png", PNG).await)
        .unwrap()
        .id
        .unwrap();
    let tab = connect(&env.slots, browser());
    let (_, mut rx) = env.slots.attach(&tab.id, &slot, None).unwrap();
    let op = Op::UserInput {
        text: "look".into(),
        attachments: vec![AttachRef::Upload { id: id.clone() }],
    };
    env.slots.op(&conn, &slot, op).await.unwrap();
    let echo = loop {
        if let n @ Notice::Prompt { .. } = next(&mut rx).await {
            break n.notification(&slot).params;
        }
    };
    assert_eq!(
        echo["attachments"],
        json!([{"kind": "image", "name": "shot.png"}])
    );
    assert!(!echo.to_string().contains(&id));
    let notices = until(&mut rx, |e| matches!(e, AgentEvent::Attached { .. })).await;
    let Some(Notice::Event {
        event: AgentEvent::Attached { attachments },
        ..
    }) = notices.last()
    else {
        panic!("{notices:?}")
    };
    // Sent: it is a picture of the chat now, which every tab may ask for.
    let sha256 = &attachments[0].picture.as_ref().unwrap().sha256;
    let r = get(&env.slots, &tab.id, &slot, sha256).await.unwrap();
    assert_eq!(r["media_type"], "image/png");
    let uploads = env.slots.subscribed(&conn, &slot).unwrap().uploads;
    assert_eq!(uploads.waiting(), 0);
}

/// 0.3.2 MP2: a server's resource is named by its server in the echo; its address is the server's text.
#[tokio::test]
async fn the_echo_of_a_servers_resource_names_the_server_alone() {
    let (env, conn, slot, _, _rx) = page().await;
    let tab = connect(&env.slots, browser());
    let (_, mut rx) = env.slots.attach(&tab.id, &slot, None).unwrap();
    let url = "mcp:linear:linear://issue/\u{202e}ABC-12".to_owned();
    let op = Op::UserInput {
        text: "look".into(),
        attachments: vec![AttachRef::Url { url }],
    };
    env.slots.op(&conn, &slot, op).await.unwrap();
    let echo = loop {
        if let n @ Notice::Prompt { .. } = next(&mut rx).await {
            break n.notification(&slot).params;
        }
    };
    assert_eq!(
        echo["attachments"],
        json!([{"kind": "file", "name": "linear"}])
    );
}
