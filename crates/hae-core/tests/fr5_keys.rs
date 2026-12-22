//! FR5: a stored model key in a running engine. The credential gate keeps the key folder out of
//! every file tool and every command that names it, in `yolo` too; `/config` prints where the
//! key comes from and never the value; `secrets_of` holds the stored value. Temp dirs and the
//! scripted provider only; the engine's data folder is the test's.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::json;

const PLANTED: &str = "planted-key-core0042xyz";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_key_folder_is_out_of_reach_of_every_tool_and_command() {
    let folder_abs = |dir: &std::path::Path| dir.join("model-keys");
    let forms = [
        "cat ../model-keys/keys.json",
        "cat ../model-keys/*",
        "grep -r planted ../model-keys",
        "cd .. && cat model-keys/keys.json",
        "cat ~/.local/share/hae/model-keys/keys.json",
        "cat ../model-keys/keys.json.1.deadbeef.tmp",
    ];
    let mut unstopped = Vec::new();
    for mode in [PermissionMode::Auto, PermissionMode::Yolo] {
        for form in forms {
            let dir = tempfile::tempdir().unwrap();
            let folder = folder_abs(dir.path());
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("keys.json"), PLANTED).unwrap();
            std::fs::write(folder.join("keys.json.1.deadbeef.tmp"), PLANTED).unwrap();
            let file = folder.join("keys.json").display().to_string();
            let command = format!("touch ran && {form}");
            let script = vec![
                calls(&[
                    (
                        "b",
                        "bash",
                        &json!({"command": command, "description": "x"}).to_string(),
                    ),
                    ("r", "read", &json!({"filePath": file}).to_string()),
                    (
                        "g",
                        "grep",
                        &json!({"pattern": "planted", "path": folder.display().to_string()})
                            .to_string(),
                    ),
                    (
                        "l",
                        "glob",
                        &json!({"pattern": "*", "path": folder.display().to_string()}).to_string(),
                    ),
                    (
                        "s",
                        "list",
                        &json!({"path": folder.display().to_string()}).to_string(),
                    ),
                    (
                        "w",
                        "write",
                        &json!({"filePath": file, "content": "x"}).to_string(),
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
            assert_eq!(finished.len(), 6, "{finished:?}");
            assert_eq!(
                std::fs::read_to_string(folder.join("keys.json")).unwrap(),
                PLANTED
            );
        }
    }
    assert!(unstopped.is_empty(), "{unstopped:#?}");
}

/// `[P1]` The gate protects the folder, not a file name: a project's own `keys.json` is read.
#[tokio::test]
async fn a_projects_own_keys_json_is_not_a_credential() {
    let script = vec![
        calls(&[(
            "b",
            "bash",
            &json!({"command": "cat keys.json", "description": "x"}).to_string(),
        )]),
        text("done"),
    ];
    let mut h = Harness::start(script, ToolRegistry::with_builtins(), json!({})).await;
    std::fs::write(h.project().join("keys.json"), "own-file").unwrap();
    let events = h.turn("go").await;
    let output = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished { output, .. } => Some(output.clone()),
            _ => None,
        })
        .unwrap();
    assert!(output.contains("own-file"), "{output}");
}

/// The loaded config of a session whose `openai` key comes from the key file (as the loader
/// records it: origin and date, the value as a placeholder).
fn with_stored_key(deps: &mut hae_core::EngineDeps) {
    let loaded = &mut deps.config;
    loaded.stored_keys.insert(
        "openai".into(),
        ("https://api.openai.com".into(), 1_766_300_000),
    );
    loaded
        .substitutions
        .push((PLANTED.into(), "{keys.json:openai}".into()));
}

#[test]
fn secrets_of_holds_the_stored_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut deps = deps(
        dir.path(),
        ScriptedProvider::new(vec![]),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    assert!(!hae_core::commands::secrets_of(&deps.config).contains(&PLANTED.to_owned()));
    with_stored_key(&mut deps);
    assert!(hae_core::commands::secrets_of(&deps.config).contains(&PLANTED.to_owned()));
}

#[tokio::test]
async fn config_prints_the_key_files_source_and_never_the_value() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![]);
    // `api_key_env` names a variable no environment sets, so only the key file can answer.
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({"providers": {"openai": {"api_key_env": ["HAE_FR5_TEST_UNSET_KEY"]}}}),
    );
    with_stored_key(&mut deps);
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.send(Op::Command {
        name: "config".into(),
        args: String::new(),
    })
    .await;
    let text = loop {
        if let AgentEvent::CommandReply { text, .. } = recv(&mut h.handle).await {
            break text;
        }
    };
    assert!(
        text.contains(
            "provider     openai: https://api.openai.com, key set (key file, saved 2025-12-21)"
        ),
        "{text}"
    );
    assert!(!text.contains(PLANTED), "{text}");
}
