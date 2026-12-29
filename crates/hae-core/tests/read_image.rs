//! T76-001: a picture `read` attaches stays in the history for a model that reads images, and its
//! bytes in no event; a model that does not gets the refusal. 0.3.2 AT2 (ATTACH-STEER-IMAGES.md
//! §10.2, `[A20]`): the picture is a blob and the session file its reference, the move of the
//! pictures a 0.3.1 chat holds inline, and what may never be lost by it.

mod common;

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use hae_core::blobs::Blobs;
use hae_core::{Session, SessionStore};
use hae_protocol::{AgentEvent, Message, Op, Picture, ToolCall};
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
async fn the_event_carries_the_reference_and_never_the_bytes() {
    let (content, metadata, shown) = read_png("anthropic/claude-haiku-4-5").await;
    assert!(content.contains("<type>image</type>"), "{content}");
    assert_eq!(metadata["image"]["media_type"], "image/png");
    assert!(metadata["image"]["data"].is_string());
    let picture: Picture = serde_json::from_value(shown["image"].clone()).unwrap();
    assert_eq!((picture.width, picture.height), (1, 1));
    assert_eq!(picture.bytes, PNG.len() as u64);
    assert_eq!(picture.sha256.len(), 64);
    assert!(shown["image"].get("data").is_none(), "{shown}");
}

#[tokio::test]
async fn another_model_gets_the_refusal() {
    let (content, metadata, _) = read_png("nvidia/nemotron-3-ultra-550b-a55b").await;
    assert!(content.contains("cannot read images"), "{content}");
    assert!(metadata.get("image").is_none(), "{metadata}");
}

/// The `n`th different picture.
fn png(n: u8) -> Vec<u8> {
    [PNG, &[n]].concat()
}

fn vision() -> Value {
    json!({ "model": "anthropic/claude-haiku-4-5", "providers": { "anthropic": {} } })
}

/// The tool results' `metadata.image` of `messages`, in order.
fn images(messages: &[Message]) -> Vec<Value> {
    (messages.iter())
        .filter_map(|m| match m {
            Message::Tool { metadata, .. } => metadata.get("image").cloned(),
            _ => None,
        })
        .collect()
}

fn blob_files(dir: &Path, session: &str) -> Vec<PathBuf> {
    std::fs::read_dir(dir.join("blobs").join(session))
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().path())
        .collect()
}

/// A chat as 0.3.1 wrote it, byte by byte its own JSON: one `read` result per entry of `data`,
/// the base64 inline.
fn plant(dir: &Path, data: &[String]) -> PathBuf {
    let mut messages = vec![json!({"role": "user", "content": "look at these"})];
    for (i, data) in data.iter().enumerate() {
        let call = ToolCall {
            id: format!("c{i}"),
            name: "read".into(),
            arguments: format!(r#"{{"filePath":"{i}.png"}}"#),
        };
        messages.push(json!(Message::Assistant {
            content: None,
            reasoning: None,
            tool_calls: vec![call],
        }));
        messages.push(json!({
            "role": "tool", "tool_call_id": format!("c{i}"),
            "content": format!("<type>image</type> {i}"),
            "metadata": {"title": format!("{i}.png"), "image": {"media_type": "image/png", "data": data}},
        }));
    }
    let mut session = json!(Session {
        id: "ses_old".into(),
        title: Some("Old".into()),
        agent: "build".into(),
        provider: "anthropic".into(),
        model: "claude-haiku-4-5".into(),
        project: Some(dir.join("project")),
        created_at: 1_000,
        updated_at: 2_000,
        ..Session::default()
    });
    session["messages"] = json!(messages);
    session["format_version"] = json!(2);
    let path = dir.join("sessions/ses_old.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, session.to_string()).unwrap();
    path
}

fn store_in(dir: &Path) -> SessionStore {
    SessionStore {
        dir: dir.join("sessions"),
    }
}

/// An engine that resumes the planted chat.
async fn resumed(dir: tempfile::TempDir, script: Vec<Reply>) -> Harness {
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        vision(),
    );
    deps.resume = Some("ses_old".into());
    Harness::from_deps(deps, provider, dir).await
}

/// Each picture of the chat `session` is a reference whose file holds `want`, in order.
fn assert_moved(dir: &Path, session: &str, want: &[Vec<u8>]) {
    let stored = store_in(dir).load(session).unwrap();
    let blobs = Blobs::beside(&store_in(dir));
    let images = images(&stored.messages);
    assert_eq!(images.len(), want.len());
    for (image, want) in images.iter().zip(want) {
        assert!(image.get("data").is_none(), "{image}");
        let (_, bytes) = blobs
            .open(session, image["sha256"].as_str().unwrap())
            .unwrap();
        assert_eq!(&bytes, want);
    }
}

#[tokio::test]
async fn a_read_picture_is_one_blob_and_the_session_holds_its_hash() {
    let mut h = Harness::start(
        vec![
            calls(&[("r", "read", r#"{"filePath":"a.png"}"#)]),
            text("done"),
        ],
        ToolRegistry::with_builtins(),
        vision(),
    )
    .await;
    std::fs::write(h.project().join("a.png"), PNG).unwrap();
    h.turn("go").await;
    let id = h.session_id.clone();
    let dir = h.shutdown().await;
    assert_eq!(blob_files(dir.path(), &id).len(), 1);
    assert_moved(dir.path(), &id, &[PNG.to_vec()]);
    let file = std::fs::read_to_string(dir.path().join(format!("sessions/{id}.json"))).unwrap();
    assert!(!file.contains(&STANDARD.encode(PNG)));
}

#[tokio::test]
async fn the_same_picture_twice_is_one_file() {
    let read = |id| calls(&[(id, "read", r#"{"filePath":"a.png"}"#)]);
    let mut h = Harness::start(
        vec![read("r1"), read("r2"), text("done")],
        ToolRegistry::with_builtins(),
        vision(),
    )
    .await;
    std::fs::write(h.project().join("a.png"), PNG).unwrap();
    h.turn("go").await;
    let id = h.session_id.clone();
    let dir = h.shutdown().await;
    assert_eq!(blob_files(dir.path(), &id).len(), 1);
    assert_moved(dir.path(), &id, &[PNG.to_vec(), PNG.to_vec()]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_hook_never_sees_a_picture() {
    let mut config = vision();
    config["hooks"] = json!({"h": {"event": "post_tool", "command": "cat > \"$PWD/hook.json\""}});
    let mut h = Harness::start(
        vec![
            calls(&[("r", "read", r#"{"filePath":"a.png"}"#)]),
            text("done"),
        ],
        ToolRegistry::with_builtins(),
        config,
    )
    .await;
    std::fs::write(h.project().join("a.png"), PNG).unwrap();
    h.turn("go").await;
    let seen = std::fs::read_to_string(h.project().join("hook.json")).unwrap();
    let seen: Value = serde_json::from_str(&seen).unwrap();
    let metadata = &seen["tool_response"]["metadata"];
    assert!(metadata["filepath"].is_string(), "{seen}");
    assert!(metadata.get("image").is_none(), "{seen}");
}

/// The blob folder cannot be made: the picture stays in the session file, the model gets it, the
/// person is told, and the event has no bytes.
#[tokio::test]
async fn a_read_picture_that_cannot_be_kept_stays_inline() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("blobs"), "in the way").unwrap();
    let provider = ScriptedProvider::new(vec![
        calls(&[("r", "read", r#"{"filePath":"a.png"}"#)]),
        text("done"),
    ]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        vision(),
    );
    let mut h = Harness::from_deps(deps, provider, dir).await;
    std::fs::write(h.project().join("a.png"), PNG).unwrap();
    let events = h.turn("go").await;
    let said = events.iter().any(|e| {
        matches!(e, AgentEvent::Error { message } if message.contains("stays in the session file"))
    });
    assert!(said, "{events:?}");
    assert!(!format!("{events:?}").contains(&STANDARD.encode(PNG)));
    let sent = images(&h.provider.requests()[1].messages);
    assert_eq!(sent[0]["data"], STANDARD.encode(PNG));
    let id = h.session_id.clone();
    let dir = h.shutdown().await;
    let stored = store_in(dir.path()).load(&id).unwrap();
    assert_eq!(images(&stored.messages)[0]["data"], STANDARD.encode(PNG));
}

#[tokio::test]
async fn a_session_written_before_0_3_2_moves_its_pictures_out_at_the_next_save() {
    let dir = tempfile::tempdir().unwrap();
    // The first twice: 38 results, 37 files.
    let pictures: Vec<Vec<u8>> = (0..37).chain([0]).map(png).collect();
    let data: Vec<String> = pictures.iter().map(|p| STANDARD.encode(p)).collect();
    let path = plant(dir.path(), &data);
    let before: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let h = resumed(dir, Vec::new()).await;
    let dir = h.shutdown().await;
    assert_moved(dir.path(), "ses_old", &pictures);
    assert_eq!(blob_files(dir.path(), "ses_old").len(), 37);
    // Nothing else of the chat changed: its text, its order, its time.
    let mut after: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for (now, old) in (after["messages"].as_array_mut().unwrap().iter_mut())
        .zip(before["messages"].as_array().unwrap())
    {
        if old["role"] == "tool" {
            assert_eq!(now["metadata"]["image"]["media_type"], "image/png");
            now["metadata"]["image"] = old["metadata"]["image"].clone();
        }
    }
    assert_eq!(after, before);

    // Opened again: the same file, byte for byte, and the same pictures.
    let first = std::fs::read(&path).unwrap();
    let dir = resumed(dir, Vec::new()).await.shutdown().await;
    assert_eq!(std::fs::read(&path).unwrap(), first);
    assert_moved(dir.path(), "ses_old", &pictures);
}

/// `/resume` of an old chat in a running engine: the front end gets references too.
#[tokio::test]
async fn a_switch_to_an_old_chat_moves_its_pictures_before_it_is_shown() {
    let mut h = Harness::start(Vec::new(), fake_tools(), vision()).await;
    plant(h.dir.path(), &[STANDARD.encode(PNG)]);
    h.send(Op::LoadSession {
        id: "ses_old".into(),
    })
    .await;
    let shown = loop {
        if let AgentEvent::SessionLoaded { messages, .. } = recv(&mut h.handle).await {
            break images(&messages);
        }
    };
    assert!(shown[0].get("data").is_none(), "{shown:?}");
    let dir = h.shutdown().await;
    assert_moved(dir.path(), "ses_old", &[PNG.to_vec()]);
}

/// `[A20]` rule 1: bad base64, something that is not one of the four kinds, one over the limit:
/// each stays as it was, the others move, and it is said once.
#[tokio::test]
async fn a_picture_that_cannot_be_moved_stays_inline() {
    let dir = tempfile::tempdir().unwrap();
    let large = [PNG, &vec![0; hae_core::blobs::MAX_BYTES][..]].concat();
    let data = [
        STANDARD.encode(PNG),
        "%% not base64 %%".to_owned(),
        STANDARD.encode("<svg/>"),
        STANDARD.encode(large),
    ];
    plant(dir.path(), &data);
    let mut h = resumed(dir, vec![text("ok")]).await;
    let events = h.turn("go on").await;
    let said = (events.iter())
        .filter(|e| matches!(e, AgentEvent::Error { message } if message.contains("3 of this chat's pictures stay")))
        .count();
    assert_eq!(said, 1, "{events:?}");
    let dir = h.shutdown().await;
    let stored = images(&store_in(dir.path()).load("ses_old").unwrap().messages);
    assert!(stored[0].get("data").is_none());
    for (i, data) in data.iter().enumerate().skip(1) {
        assert_eq!(
            stored[i],
            json!({"media_type": "image/png", "data": data}),
            "{i}"
        );
    }
}

/// The disk refuses every blob: the chat opens and is saved with every picture in it; once the
/// folder can be made, the next opening moves them.
#[tokio::test]
async fn a_move_that_fails_whole_loses_nothing_and_is_tried_at_the_next_opening() {
    let dir = tempfile::tempdir().unwrap();
    let pictures: Vec<Vec<u8>> = (0..3).map(png).collect();
    let data: Vec<String> = pictures.iter().map(|p| STANDARD.encode(p)).collect();
    plant(dir.path(), &data);
    std::fs::write(dir.path().join("blobs"), "in the way").unwrap();
    let mut h = resumed(dir, vec![text("ok")]).await;
    h.turn("go on").await;
    let dir = h.shutdown().await;
    let stored = images(&store_in(dir.path()).load("ses_old").unwrap().messages);
    let kept: Vec<&str> = stored.iter().map(|i| i["data"].as_str().unwrap()).collect();
    assert_eq!(kept, data);
    std::fs::remove_file(dir.path().join("blobs")).unwrap();
    let dir = resumed(dir, Vec::new()).await.shutdown().await;
    assert_moved(dir.path(), "ses_old", &pictures);
}

/// `[A20]` rule 2: the process dies in the middle of the move. The old file is whole; the half
/// that was written (a finished blob, one cut short, a temporary file) does no harm, and the next
/// opening moves everything.
#[tokio::test]
async fn a_crash_before_the_save_leaves_the_old_file_whole() {
    let dir = tempfile::tempdir().unwrap();
    let pictures: Vec<Vec<u8>> = (0..4).map(png).collect();
    let data: Vec<String> = pictures.iter().map(|p| STANDARD.encode(p)).collect();
    let path = plant(dir.path(), &data);
    let before = std::fs::read(&path).unwrap();
    let store = store_in(dir.path());
    // Everything moved in memory, never saved.
    let mut session = store.load("ses_old").unwrap();
    let stayed = store.move_pictures("ses_old", &mut session.messages);
    assert!(stayed.is_empty(), "{stayed:?}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let hashes = images(&session.messages);
    drop(session);
    let blob = |i: usize| {
        let name = hashes[i]["sha256"].as_str().unwrap();
        dir.path().join("blobs/ses_old").join(name)
    };
    std::fs::write(blob(1), &pictures[1][..9]).unwrap();
    std::fs::remove_file(blob(2)).unwrap();
    std::fs::write(
        dir.path().join("blobs/ses_old/.0123.tmp"),
        &pictures[2][..5],
    )
    .unwrap();
    std::fs::write(dir.path().join("sessions/.ses_old.json.tmp"), "{\"id\":").unwrap();

    let dir = resumed(dir, Vec::new()).await.shutdown().await;
    assert_moved(dir.path(), "ses_old", &pictures);
}

/// A file of the right name and size that holds something else is never trusted with the only
/// copy: the picture stays inline.
#[test]
fn a_picture_moves_only_when_its_file_reads_back_the_same() {
    let dir = tempfile::tempdir().unwrap();
    plant(dir.path(), &[STANDARD.encode(png(1))]);
    let store = store_in(dir.path());
    let good = Blobs::beside(&store).put("ses_old", &png(1)).unwrap();
    std::fs::write(dir.path().join("blobs/ses_old").join(&good.sha256), png(2)).unwrap();
    let mut session = store.load("ses_old").unwrap();
    let before = session.clone();
    assert_eq!(
        store.move_pictures("ses_old", &mut session.messages).len(),
        1
    );
    assert_eq!(session, before);
}

/// `[A20]` rule 4: a subagent's session is never saved, so its picture makes no blob; its model
/// still gets it.
#[tokio::test]
async fn a_childs_picture_makes_no_blob() {
    let mut config = vision();
    config["agent"] =
        json!({"look": {"mode": "subagent", "description": "Looks.", "prompt": "You look."}});
    let task = json!({"description": "Look", "subagent_type": "look", "prompt": "Look in this project at the picture a.png and report what it shows."})
        .to_string();
    let mut h = Harness::start(
        vec![
            calls(&[("t", "task", &task)]),
            calls(&[("r", "read", r#"{"filePath":"a.png"}"#)]),
            text("child done"),
            text("done"),
        ],
        ToolRegistry::with_builtins(),
        config,
    )
    .await;
    std::fs::write(h.project().join("a.png"), PNG).unwrap();
    let events = h.turn("go").await;
    let read = events.iter().find_map(|e| match e {
        AgentEvent::Subagent { event, .. } => match &**event {
            AgentEvent::ToolCallFinished { metadata, .. } => Some(metadata),
            _ => None,
        },
        _ => None,
    });
    assert!(read.unwrap().get("image").is_none(), "{read:?}");
    let sent = images(&h.provider.requests()[2].messages);
    assert_eq!(sent[0]["data"], STANDARD.encode(PNG), "{events:?}");
    assert!(!format!("{events:?}").contains(&STANDARD.encode(PNG)));
    let dir = h.shutdown().await;
    assert!(!dir.path().join("blobs").exists(), "{events:#?}");
}

/// `[A3]`: a picture no message refers to (0.3.1 saved the chat without it) stays on disk.
#[tokio::test]
async fn nothing_sweeps_the_blob_folder() {
    let dir = tempfile::tempdir().unwrap();
    plant(dir.path(), &[STANDARD.encode(PNG)]);
    let blobs = Blobs::beside(&store_in(dir.path()));
    let lonely = blobs.put("ses_old", &png(9)).unwrap();
    let other = blobs.put("ses_gone", &png(9)).unwrap();
    let mut h = resumed(dir, vec![text("ok")]).await;
    h.turn("go on").await;
    let _dir = h.shutdown().await;
    assert!(blobs.open("ses_old", &lonely.sha256).is_ok());
    assert!(blobs.open("ses_gone", &other.sha256).is_ok());
}

/// What the Anthropic dialect of 0.3.1 made of a tool result (`git show
/// v0.3.1:crates/hae-provider/src/anthropic.rs`, `sent_images` and `result_content`), kept here
/// as it was.
fn result_content_0_3_1(content: &str, metadata: &Value) -> Value {
    let send = metadata["image"]["data"].as_str().is_some();
    let image = &metadata["image"];
    if !image.is_object() {
        return json!(content);
    }
    if !send {
        return json!(format!(
            "{content}\n(The picture is no longer sent; read the file again to see it.)"
        ));
    }
    json!([
        { "type": "text", "text": content },
        { "type": "image", "source": {
            "type": "base64", "media_type": image["media_type"], "data": image["data"] } },
    ])
}

#[tokio::test]
async fn a_0_3_1_reader_of_the_new_file_sends_no_picture_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = plant(dir.path(), &[STANDARD.encode(PNG)]);
    let old: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let result = |file: &Value| {
        let m = &file["messages"][2];
        result_content_0_3_1(m["content"].as_str().unwrap(), &m["metadata"])
    };
    assert_eq!(result(&old)[1]["type"], "image");
    let dir = resumed(dir, Vec::new()).await.shutdown().await;
    let new: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(new["format_version"], 2);
    assert_eq!(
        result(&new),
        "<type>image</type> 0\n(The picture is no longer sent; read the file again to see it.)"
    );
    drop(dir);
}

#[tokio::test]
async fn the_newest_20_pictures_are_sent_and_an_older_one_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let data: Vec<String> = (0..21).map(|n| STANDARD.encode(png(n))).collect();
    plant(dir.path(), &data);
    let mut h = resumed(dir, vec![text("ok")]).await;
    h.turn("go on").await;
    let sent: Vec<Value> = (h.provider.requests()[0].messages.iter())
        .filter_map(|m| match m {
            Message::Tool {
                content, metadata, ..
            } => Some(result_content_0_3_1(content, metadata)),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 21);
    assert!(
        sent[0]
            .as_str()
            .unwrap()
            .contains("The picture is no longer sent"),
        "{}",
        sent[0]
    );
    for (sent, data) in sent.iter().zip(&data).skip(1) {
        assert_eq!(sent[1]["source"]["data"], *data);
    }
}

#[tokio::test]
async fn a_pruned_picture_stays_in_the_chat_and_is_not_sent() {
    // 40 pictures at 1600 tokens each: past what pruning protects and over its minimum.
    let dir = tempfile::tempdir().unwrap();
    let pictures: Vec<Vec<u8>> = (0..40).map(png).collect();
    let data: Vec<String> = pictures.iter().map(|p| STANDARD.encode(p)).collect();
    plant(dir.path(), &data);
    let provider = ScriptedProvider::new(vec![text("one"), text("two"), text("three")]);
    let mut config = vision();
    config["compaction"] = json!({"prune": true});
    let tools = ToolRegistry::with_builtins();
    let mut deps = deps(dir.path(), provider.clone(), tools, config);
    deps.resume = Some("ses_old".into());
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn("second").await;
    h.turn("third").await;
    h.turn("fourth").await;
    let sent = images(&h.provider.requests()[2].messages);
    let dir = h.shutdown().await;
    assert_moved(dir.path(), "ses_old", &pictures);
    let stored = images(&store_in(dir.path()).load("ses_old").unwrap().messages);
    let pruned = stored.iter().filter(|i| i["unsent"] == true).count();
    assert!((1..40).contains(&pruned), "{pruned}");
    assert_eq!(stored[0]["unsent"], true);
    // The request has no picture at all for a pruned result.
    assert_eq!(sent.len(), 40 - pruned);
}

/// `/branch` makes a chat of its own: the original forgotten, the copy still has its pictures.
#[tokio::test]
async fn a_branch_has_its_own_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let pictures: Vec<Vec<u8>> = (0..3).map(png).collect();
    let data: Vec<String> = pictures.iter().map(|p| STANDARD.encode(p)).collect();
    plant(dir.path(), &data);
    let mut h = resumed(dir, Vec::new()).await;
    h.send(Op::Command {
        name: "branch".into(),
        args: String::new(),
    })
    .await;
    let id = loop {
        if let AgentEvent::SessionLoaded { session_id, .. } = recv(&mut h.handle).await {
            break session_id;
        }
    };
    assert_ne!(id, "ses_old");
    let dir = h.shutdown().await;
    assert!(store_in(dir.path()).delete("ses_old").unwrap());
    assert!(blob_files(dir.path(), "ses_old").is_empty());
    assert_moved(dir.path(), &id, &pictures);
}

/// Stands for an MCP server's tool: its result as `hae-mcp` gives it.
struct ShotTool;

impl hae_tools::Tool for ShotTool {
    fn name(&self) -> &str {
        "web_shot"
    }

    fn definition(&self) -> hae_protocol::ToolDefinition {
        hae_protocol::ToolDefinition {
            name: "web_shot".into(),
            description: String::new(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(
        &self,
        _: Value,
        _: hae_tools::ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<hae_tools::ToolOutput, hae_tools::ToolError>> {
        Box::pin(async {
            let picture = Picture {
                media_type: "image/png".into(),
                width: 1,
                height: 1,
                bytes: PNG.len() as u64,
                sha256: String::new(),
                data: Some(STANDARD.encode(PNG)),
                unsent: false,
            };
            Ok(hae_tools::ToolOutput {
                title: "web_shot".into(),
                output: hae_mcp::picture_line(&picture),
                metadata: json!({"mcp": {"server": "web"}, "image": picture}),
            })
        })
    }
}

/// AT8: kept as a `read`'s is, with any model, whatever the case of the call's name: a blob, the
/// reference in the event and the session, and the bytes in no hook, event or session file.
#[cfg(unix)]
#[tokio::test]
async fn an_mcp_tools_picture_is_kept_as_a_reads() {
    let blind = json!({"model": "nvidia/nemotron-3-ultra-550b-a55b"});
    for (mut config, sees) in [(vision(), true), (blind, false)] {
        config["hooks"] =
            json!({"h": {"event": "post_tool", "command": "cat > \"$PWD/hook.json\""}});
        let mut h = Harness::start(
            vec![calls(&[("r", "Web_Shot", "{}")]), text("done")],
            registry(vec![std::sync::Arc::new(ShotTool)]),
            config,
        )
        .await;
        let events = h.turn("go").await;
        let shown = (events.iter())
            .find_map(|e| match e {
                AgentEvent::ToolCallFinished { metadata, .. } => Some(metadata["image"].clone()),
                _ => None,
            })
            .unwrap();
        let shown: Picture = serde_json::from_value(shown).unwrap();
        assert!(shown.data.is_none() && shown.sha256.len() == 64);
        let encoded = STANDARD.encode(PNG);
        assert!(!format!("{events:?}").contains(&encoded));
        let hook = std::fs::read_to_string(h.project().join("hook.json")).unwrap();
        assert!(hook.contains("web") && !hook.contains(&encoded), "{hook}");

        let sent = h.provider.requests().remove(1).messages;
        let result = (sent.iter())
            .find_map(|m| match m {
                Message::Tool { content, .. } => Some(content.clone()),
                _ => None,
            })
            .unwrap();
        if sees {
            assert_eq!(images(&sent)[0]["data"], encoded);
            assert!(result.starts_with("[picture: 1x1, image/png, "), "{result}");
        } else {
            assert!(images(&sent).is_empty());
            let said = "[picture: 1x1, not sent: this model does not read pictures]";
            assert!(result.starts_with(said), "{result}");
        }
        let id = h.session_id.clone();
        let dir = h.shutdown().await;
        assert_moved(dir.path(), &id, &[PNG.to_vec()]);
        let file = std::fs::read_to_string(dir.path().join(format!("sessions/{id}.json"))).unwrap();
        assert!(!file.contains(&encoded));
    }
}
