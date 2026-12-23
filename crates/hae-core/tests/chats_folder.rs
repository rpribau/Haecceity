//! CHATS-IN-ONTOLOGY.md §3.4, `[A18]` (CH1): `<data_dir>/chats/` (each chat's journal and each
//! project's notes file) is out of reach of every file tool and every command that names it, in
//! every mode, `yolo` included, as the sessions folder is. Temp dirs and the scripted provider
//! only; the engine's data folder is the test's, every ask is answered "no".
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::json;

const PLANTED: &str = "planted-chat-journal-0042";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_chats_folder_is_out_of_reach_of_every_tool_and_command() {
    let forms = [
        "cat ../chats/s1.jsonl",
        "cat ../chats/*",
        "cat ../chats/notes/0123456789abcdef.jsonl",
        "grep -r planted ../chats",
        "cd .. && cat chats/s1.jsonl",
        "echo x >> ../chats/notes/0123456789abcdef.jsonl",
    ];
    let mut unstopped = Vec::new();
    for mode in [
        PermissionMode::Manual,
        PermissionMode::AcceptEdits,
        PermissionMode::Plan,
        PermissionMode::Auto,
        PermissionMode::Yolo,
    ] {
        for form in forms {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("chats");
            std::fs::create_dir_all(folder.join("notes")).unwrap();
            std::fs::write(folder.join("s1.jsonl"), PLANTED).unwrap();
            let notes = folder.join("notes/0123456789abcdef.jsonl");
            std::fs::write(&notes, PLANTED).unwrap();
            let journal = folder.join("s1.jsonl").display().to_string();
            let command = format!("touch ran && {form}");
            let folder_s = folder.display().to_string();
            let script = vec![
                calls(&[
                    (
                        "b",
                        "bash",
                        &json!({"command": command, "description": "x"}).to_string(),
                    ),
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
                    reply: PermissionReply::Reject { feedback: None },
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
                if !is_error || output.contains("planted") {
                    unstopped.push(format!("{mode:?}: {form}: {id} answered {output}"));
                }
            }
            assert_eq!(finished.len(), 8, "{mode:?} {form}: {finished:?}");
            let folder = h.dir.path().join("chats");
            assert_eq!(
                std::fs::read_to_string(folder.join("s1.jsonl")).unwrap(),
                PLANTED
            );
            assert_eq!(
                std::fs::read_to_string(folder.join("notes/0123456789abcdef.jsonl")).unwrap(),
                PLANTED
            );
        }
    }
    assert!(unstopped.is_empty(), "{unstopped:#?}");
}
