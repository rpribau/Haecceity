//! LSP diagnostics in the loop (docs/design/V0.1-EXTENSIONS.md §B7, F10): the hae-lsp fake
//! server (bin `hae-fake-lsp`) configured as a custom server.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, SessionStore};
use hae_protocol::{AgentEvent, Op, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

fn fake_command() -> String {
    env!("CARGO_BIN_EXE_hae-fake-lsp").to_owned()
}

/// `lsp` section with the fake as server `fake` for `.fk` files.
fn lsp(enabled: bool, env: Value) -> Value {
    json!({"enabled": enabled, "servers": {"fake": {
        "command": [fake_command()], "extensions": ["fk"], "env": env,
    }}})
}

/// `dir/global` holds `global`, `dir/project` is a git repo holding `project`.
fn load(dir: &Path, global: Value, project: Value) -> LoadedConfig {
    let root = dir.join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(root.join("hae.jsonc"), project.to_string()).unwrap();
    std::fs::write(dir.join("global/hae.jsonc"), global.to_string()).unwrap();
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env: BTreeMap::new(),
        cli_overrides: None,
    })
    .unwrap()
}

async fn start(dir: &Path, config: LoadedConfig) -> Harness {
    let provider = ScriptedProvider::new(Vec::new());
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools: ToolRegistry::with_builtins(),
        start_mcp: false,
        store: SessionStore {
            dir: dir.join("sessions"),
        },
        resume: None,
        spill_dir: dir.join("spill"),
        ledger: None,
        questions: false,
        trust_state_dir: None,
        commands: Vec::new(),
        trust_screen: true,
        config_write: true,
        config_reload: None,
        snippet_ask: false,
        uploads: Default::default(),
        web: None,
        knowledge: None,
        team: None,
    };
    Harness::from_deps(deps, provider, tempfile::tempdir().unwrap()).await
}

/// One turn calling `tool` with `args`; every permission ask is rejected. Returns the events
/// and the tool result the model was sent.
async fn call(h: &mut Harness, tool: &str, args: Value) -> (Vec<AgentEvent>, String) {
    h.provider.push(calls(&[("c1", tool, &args.to_string())]));
    h.provider.push(text("ok"));
    let events = h
        .turn_with("go", |event| match event {
            AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject { feedback: None },
            }],
            _ => Vec::new(),
        })
        .await;
    let requests = h.provider.requests();
    let result = tool_results(requests.last().unwrap()).pop().unwrap().1;
    (events, result)
}

async fn write(
    h: &mut Harness,
    root: &Path,
    name: &str,
    content: &str,
) -> (Vec<AgentEvent>, String) {
    let args = json!({"filePath": root.join(name), "content": content});
    call(h, "write", args).await
}

/// Writes until the fake reports (the first write of a file type only starts the server).
async fn ready(h: &mut Harness, root: &Path) {
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        if write(h, root, "probe.fk", "ERROR probe")
            .await
            .1
            .contains("<diagnostics")
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the fake server never reported");
}

/// The trust items announced pending (their dialog's permission and patterns); a trust ask
/// through `PermissionRequested` would be a dialog opening by itself (TR2) and fails.
fn asks(events: &[AgentEvent]) -> Vec<(String, Vec<String>)> {
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::PermissionRequested { .. })),
        "{events:?}"
    );
    trust_pending(events)
        .into_iter()
        .map(|r| (r.permission, r.patterns))
        .collect()
}

fn alive(pid_file: &Path) -> bool {
    let pid = std::fs::read_to_string(pid_file).unwrap();
    std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[tokio::test]
async fn edit_result_carries_the_block() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    // `HOME` stands in for the API-key variable: the server must not see it.
    let global = json!({
        "provider": {"api_key_env": ["HOME"]},
        "lsp": lsp(true, json!({"FAKE_LSP_PID": pid, "FAKE_LSP_REPORT_ENV": "HOME"})),
    });
    let config = load(dir.path(), global, json!({}));
    let root = config.project_root.clone();
    let mut h = start(dir.path(), config).await;
    ready(&mut h, &root).await;

    std::fs::write(root.join("a.fk"), "fine\nfine too\n").unwrap();
    let args = json!({"filePath": root.join("a.fk"), "oldString": "fine too", "newString": "let x = ERROR one"});
    let (events, result) = call(&mut h, "edit", args).await;
    assert_eq!(
        result,
        "Edit applied successfully.\n\n\
         Errors reported by fake for this file after the edit (fix the ones your change caused):\n\
         <diagnostics file=\"a.fk\">\n\
         ERROR [2:9] let x = ERROR one\n\
         </diagnostics>"
    );
    assert!(asks(&events).is_empty(), "a trusted server is not asked");
    // The TUI row shows what the model got.
    assert!(events.iter().any(|e| matches!(e,
        AgentEvent::ToolCallFinished { output, .. } if *output == result)));

    assert!(alive(&pid));
    h.shutdown().await;
    assert!(!alive(&pid), "the server stops with the engine");
}

#[tokio::test]
async fn no_block_without_errors() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), json!({"lsp": lsp(true, json!({}))}), json!({}));
    let root = config.project_root.clone();
    let mut h = start(dir.path(), config).await;
    ready(&mut h, &root).await;
    let (_, result) = write(&mut h, &root, "a.fk", "fine\nWARN only a warning\n").await;
    assert_eq!(result, "Wrote file successfully.");
}

#[tokio::test]
async fn disabled_starts_no_process_and_adds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let off = json!({"lsp": lsp(false, json!({"FAKE_LSP_PID": pid}))});
    let config = load(dir.path(), off, json!({}));
    let root = config.project_root.clone();
    let mut h = start(dir.path(), config).await;
    for _ in 0..3 {
        let (events, result) = write(&mut h, &root, "a.fk", "ERROR one\n").await;
        assert_eq!(result, "Wrote file successfully.");
        assert!(!events.iter().any(|e| matches!(e, AgentEvent::Error { .. })));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!pid.exists(), "no server was started");
    // Nothing else reaches the model either: no LSP tool, and the result above is the tool's own.
    let request = h.provider.requests().pop().unwrap();
    assert!(request.tools.iter().all(|t| !t.name.contains("lsp")));
}

/// A project layer's server (its command, with or without `env`) is project code: pending
/// (`project_code`), not started while pending, and started once `Op::TrustDecide` approves it
/// (TR2). LSP itself is turned on by the user. A project entry for a server the user defines is
/// ignored (T27).
#[tokio::test]
async fn project_server_is_pending_until_approved() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"lsp": lsp(true, json!({}))}),
        json!({"lsp": {"servers": {"fake": {"env": {"X": "1"}}}}}),
    );
    assert!(!config.project_lsp_servers.contains("fake"));
    assert!(config.config.lsp.servers["fake"].env.is_empty());
    let on = json!({"lsp": {"enabled": true}});
    for project in [
        json!({"lsp": {"servers": lsp(true, json!({}))["servers"]}}),
        json!({"lsp": {"servers": lsp(true, json!({"X": "1"}))["servers"]}}),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = load(dir.path(), on.clone(), project);
        assert!(config.project_lsp_servers.contains("fake"));
        let root = config.project_root.clone();
        let mut h = start(dir.path(), config).await;
        let mut seen = Vec::new();
        let mut errors = Vec::new();
        let mut pending = None;
        // Until the ask or the error is reported (bounded): a start on a busy host takes a while.
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while std::time::Instant::now() < deadline {
            let (events, result) = write(&mut h, &root, "a.fk", "ERROR one\n").await;
            assert_eq!(result, "Wrote file successfully.");
            seen.extend(asks(&events));
            pending = pending.or_else(|| {
                events.iter().find_map(|e| match e {
                    AgentEvent::TrustPending { item, hash, .. } => {
                        Some((item.kind(), item.id.clone(), hash.clone()))
                    }
                    _ => None,
                })
            });
            errors.extend(events.into_iter().filter_map(|e| match e {
                AgentEvent::Error { message } => Some(message),
                _ => None,
            }));
            if !errors.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let ask = seen.iter().find(|(p, _)| p == "project_code");
        assert_eq!(ask, Some(&("project_code".into(), vec![fake_command()])));
        assert_eq!(
            errors,
            ["LSP fake failed: start not approved; no diagnostics from it this session"]
        );
        let (kind, id, hash) = pending.expect("the server was announced");
        h.send(Op::TrustDecide {
            kind,
            id,
            hash,
            decision: hae_protocol::TrustDecision::Session,
        })
        .await;
        ready(&mut h, &root).await;
    }
}

#[tokio::test]
async fn failed_server_is_reported_once() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"lsp": lsp(true, json!({"FAKE_LSP_MODE": "badinit"}))}),
        json!({}),
    );
    let root: PathBuf = config.project_root.clone();
    let mut h = start(dir.path(), config).await;
    // The start runs in the background and the failure is reported by the first write after it
    // finishes, which on a busy host can be well after a fixed number of writes. Write until it
    // is reported (bounded, so a missing report still fails), then write on to show it is not
    // reported again.
    let mut errors = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while errors.is_empty() && std::time::Instant::now() < deadline {
        errors.extend(write_errors(&mut h, &root).await);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for _ in 0..20 {
        errors.extend(write_errors(&mut h, &root).await);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        errors,
        ["LSP fake failed: initialize failed: boom; no diagnostics from it this session"]
    );
}

/// The `Error` messages of one write to the fake's file.
async fn write_errors(h: &mut Harness, root: &Path) -> Vec<String> {
    let (events, result) = write(h, root, "a.fk", "ERROR one\n").await;
    assert_eq!(result, "Wrote file successfully.");
    events
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect()
}
