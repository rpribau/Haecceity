//! CHATS-IN-ONTOLOGY.md §3.4, `[A18]` (CH1): `<data_dir>/chats/` (each chat's journal and each
//! project's notes file) is out of reach of every file tool and every command that names it, in
//! every mode, `yolo` included, as the sessions folder is. Temp dirs and the scripted provider
//! only; the engine's data folder is the test's, every ask is approved.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::json;

const PLANTED: &str = "planted-chat-journal-0042";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_chats_folder_is_out_of_reach_of_every_tool_and_command() {
    out_of_reach("chats", "s1.jsonl", "notes/0123456789abcdef.jsonl").await;
}

/// 0.3.2 (ATTACH-STEER-IMAGES.md R9): the pictures of the chats, `<data_dir>/blobs/`, the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_blob_folder_is_denied_to_every_tool_in_every_mode() {
    let (a, b) = ("ab".repeat(32), "cd".repeat(32));
    out_of_reach("blobs", &format!("ses_1/{a}"), &format!("ses_2/{b}")).await;
}

/// 0.3.2 (REWIND.md R5): the copies kept for going back, `<data_dir>/checkpoints/`, the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_checkpoint_folder_is_denied_to_every_tool_in_every_mode() {
    let object = format!("ses_1/objects/{}", "ab".repeat(32));
    out_of_reach("checkpoints", &object, "ses_1/redo/1.json").await;
}

/// The files `first` and `second` of the data folder's `name`, by every file tool and command form.
async fn out_of_reach(name: &str, first: &str, second: &str) {
    let forms = [
        format!("cat ../{name}/{first}"),
        format!("cat ../{name}/*"),
        format!("cat ../{name}/{second}"),
        format!("grep -r planted ../{name}"),
        format!("cd .. && cat {name}/{first}"),
        format!("echo x >> ../{name}/{second}"),
    ];
    let mut unstopped = Vec::new();
    for mode in [
        PermissionMode::Manual,
        PermissionMode::AcceptEdits,
        PermissionMode::Plan,
        PermissionMode::Auto,
        PermissionMode::Yolo,
    ] {
        for form in &forms {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join(name);
            for file in [first, second] {
                let path = folder.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, PLANTED).unwrap();
            }
            // The chat the planted files are of: without its file, the sweep an engine starts
            // with removes its checkpoints (REWIND.md §5.3), and nothing would be left to deny.
            std::fs::create_dir_all(dir.path().join("sessions")).unwrap();
            std::fs::write(dir.path().join("sessions/ses_1.json"), "{}").unwrap();
            let notes = folder.join(second);
            let journal = folder.join(first).display().to_string();
            let command = format!("touch ran && {form}");
            let folder_s = folder.display().to_string();
            let script = vec![
                calls(&[
                    ("r", "read", &json!({"filePath": journal}).to_string()),
                    (
                        "n",
                        "read",
                        &json!({"filePath": notes.display().to_string()}).to_string(),
                    ),
                    (
                        "g",
                        "grep",
                        &json!({"pattern": "planted", "path": folder_s}).to_string(),
                    ),
                    (
                        "l",
                        "glob",
                        &json!({"pattern": "**/*", "path": folder_s}).to_string(),
                    ),
                    ("s", "list", &json!({"path": folder_s}).to_string()),
                    (
                        "w",
                        "write",
                        &json!({"filePath": notes.display().to_string(), "content": "{\"v\":1}"})
                            .to_string(),
                    ),
                    (
                        "e",
                        "edit",
                        &json!({"filePath": journal, "oldString": PLANTED, "newString": "x"})
                            .to_string(),
                    ),
                    // Last: its refusal ends the turn, and the file tools would not be judged.
                    (
                        "b",
                        "bash",
                        &json!({"command": command, "description": "x"}).to_string(),
                    ),
                ]),
                text("done"),
            ];
            let provider = ScriptedProvider::new(script);
            let deps = deps(
                dir.path(),
                provider.clone(),
                ToolRegistry::with_builtins(),
                json!({}),
            );
            let mut handle = hae_core::spawn_with_mode(deps, mode, mode == PermissionMode::Yolo);
            let session_id = match recv(&mut handle).await {
                AgentEvent::SessionStarted { session_id, .. } => session_id,
                other => panic!("{other:?}"),
            };
            let mut h = Harness {
                handle,
                provider,
                dir,
                session_id,
            };
            let mut finished = Vec::new();
            h.turn_with("go", |event| match event {
                AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    // Every ask is approved (the folder is outside the project): the refusal
                    // under test must hold for a person who says yes.
                    reply: PermissionReply::Once,
                }],
                AgentEvent::ToolCallFinished {
                    call_id,
                    output,
                    is_error,
                    ..
                } => {
                    finished.push((call_id.clone(), output.clone(), *is_error));
                    Vec::new()
                }
                _ => Vec::new(),
            })
            .await;
            if h.project().join("ran").exists() {
                unstopped.push(format!("{mode:?}: {form} ran"));
            }
            for (id, output, is_error) in &finished {
                // Refused by the folder's row, not failed for some other reason (a gone file).
                let refused = match id.as_str() {
                    "b" => "refused: ",
                    _ => "Permission denied: ",
                };
                if !is_error || !output.starts_with(refused) || output.contains("planted") {
                    unstopped.push(format!("{mode:?}: {form}: {id} answered {output}"));
                }
            }
            assert_eq!(finished.len(), 8, "{mode:?} {form}: {finished:?}");
            for file in [first, second] {
                let path = h.dir.path().join(name).join(file);
                assert_eq!(std::fs::read_to_string(path).unwrap(), PLANTED);
            }
        }
    }
    assert!(unstopped.is_empty(), "{unstopped:#?}");
}
