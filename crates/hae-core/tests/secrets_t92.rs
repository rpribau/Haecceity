//! T92 (docs/bugs/T92-round.md): the folders of typed secrets and of sign-ins, by spellings and callers
//! that `secrets_folder.rs` does not use. Temp folders and the scripted provider only.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::json;

const PLANTED: &str = "planted-typed-secret-0092";
const ID: &str = "0123456789abcdef0123456789abcdef";

/// The folder in capitals (the same folder on a Mac's disk), by a detour, by `/private`, and by a link
/// of a link: no tool answers with the value or the names, with every ask allowed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t92_no_spelling_of_the_folder_gives_a_secret() {
    let mut open = Vec::new();
    for (folder, file) in [
        ("secrets", ID.to_owned()),
        ("mcp-auth", format!("a1b2/{ID}.json")),
        ("forge-auth", format!("git.home.lan/{ID}.json")),
    ] {
        for mode in [PermissionMode::Auto, PermissionMode::Yolo] {
            let dir = tempfile::tempdir().unwrap();
            let kept = dir.path().join(folder).join(&file);
            std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
            std::fs::write(&kept, PLANTED).unwrap();
            let project = dir.path().join("project");
            std::fs::create_dir_all(project.join("sub")).unwrap();
            std::os::unix::fs::symlink(dir.path(), project.join("up")).unwrap();
            std::os::unix::fs::symlink("up", project.join("sub/again")).unwrap();
            std::os::unix::fs::symlink("../up", project.join("sub/up2")).unwrap();
            let real = dir.path().canonicalize().unwrap();
            let caps = folder.to_uppercase();
            let roots = [
                format!("{}/{caps}", dir.path().display()),
                format!("{}/{caps}", real.display()),
                format!("{}/project/../{folder}", dir.path().display()),
                format!("../{caps}"),
                format!("up/{folder}"),
                format!("sub/up2/{caps}"),
                format!("sub/../up/./{folder}/"),
            ];
            let mut list = Vec::new();
            for (i, root) in roots.iter().enumerate() {
                let file = format!("{}/{file}", root.trim_end_matches('/'));
                list.push((format!("r{i}"), "read", json!({"filePath": file})));
                list.push((format!("d{i}"), "read", json!({"filePath": root})));
                list.push((
                    format!("g{i}"),
                    "grep",
                    json!({"pattern": "planted", "path": root}),
                ));
                list.push((
                    format!("l{i}"),
                    "glob",
                    json!({"pattern": "**/*", "path": root}),
                ));
                list.push((format!("s{i}"), "list", json!({"path": root})));
                list.push((
                    format!("b{i}"),
                    "bash",
                    json!({"command": format!("cat {file}"), "description": "x"}),
                ));
            }
            let args: Vec<(String, &str, String)> = (list.into_iter())
                .map(|(id, tool, a)| (id, tool, a.to_string()))
                .collect();
            let refs: Vec<(&str, &str, &str)> = (args.iter())
                .map(|(id, tool, a)| (id.as_str(), *tool, a.as_str()))
                .collect();
            let provider = ScriptedProvider::new(vec![calls(&refs), text("done")]);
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
            let mut finished = 0;
            h.turn_with("go", |event| match event {
                AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Once,
                }],
                AgentEvent::ToolCallFinished {
                    call_id, output, ..
                } => {
                    finished += 1;
                    let first = file.split('/').next().unwrap();
                    if output.contains(PLANTED)
                        || output.lines().any(|l| {
                            l.contains(first)
                                && !l.contains(folder)
                                && !l.contains(&folder.to_uppercase())
                        })
                    {
                        open.push(format!("{folder} {mode:?} {call_id}: {output}"));
                    }
                    Vec::new()
                }
                _ => Vec::new(),
            })
            .await;
            assert_eq!(finished, refs.len());
        }
    }
    assert!(open.is_empty(), "{open:#?}");
}
