//! MC3: `/mcp` in the engine (list, reconnect, enable, disable) against the stdio fixture of
//! `hae-mcp` (`target/<profile>/examples/fixture_server`, built by `cargo test --workspace`).
#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::*;
use hae_protocol::{AgentEvent, McpStatus, Op, TrustDecision, TrustKind};
use serde_json::json;

fn fixture() -> String {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/fixture_server");
    assert!(
        path.exists(),
        "build the MCP fixture first (cargo test --workspace builds it): {}",
        path.display()
    );
    path.display().to_string()
}

fn config() -> serde_json::Value {
    json!({"mcp": {"fx": {"type": "local", "command": [fixture()]}}})
}

async fn start(dir: tempfile::TempDir, project_server: bool) -> Harness {
    let provider = ScriptedProvider::new(vec![]);
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), config());
    deps.start_mcp = true;
    if project_server {
        deps.config.project_mcp_servers.insert("fx".into());
    }
    Harness::from_deps(deps, provider, dir).await
}

/// `/<name> <args>`: its reply text, after any events before it.
async fn command(h: &mut Harness, name: &str, args: &str) -> String {
    h.send(Op::Command {
        name: name.into(),
        args: args.into(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply { text, .. } = recv(&mut h.handle).await {
            return text;
        }
    }
}

/// `/mcp <args>`: its reply `(text, is_error)`; no ask may come (TR2: project servers are
/// pending trust items, decided with `Op::TrustDecide`). Also returns every other event seen.
async fn mcp(h: &mut Harness, args: &str) -> ((String, bool), Vec<AgentEvent>) {
    h.send(Op::Command {
        name: "mcp".into(),
        args: args.into(),
    })
    .await;
    let mut seen = Vec::new();
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::CommandReply { text, is_error, .. } => return ((text, is_error), seen),
            AgentEvent::PermissionRequested { request } => panic!("unexpected ask: {request:?}"),
            other => seen.push(other),
        }
    }
}

/// Every file under `dir`, with its bytes.
fn snapshot(dir: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(snapshot(&path));
        } else {
            out.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_and_disable_survives_a_restart_without_touching_the_config() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("hae.jsonc"), r#"{"mcp": {}}"#).unwrap();
    let before = snapshot(&project);

    let mut h = start(dir, false).await;
    let (listed, _) = mcp(&mut h, "").await;
    assert!(!listed.1);
    assert!(
        listed
            .0
            .starts_with("fx (local): connected, 6 tools\n  tools: fx_echo, fx_fail, fx_pid"),
        "{}",
        listed.0
    );

    let reply = mcp(&mut h, "disable fx").await.0;
    assert_eq!(
        reply,
        ("fx: disabled (remembered for this project)".into(), false)
    );
    assert_eq!(mcp(&mut h, "").await.0.0, "fx (local): disabled");
    // `/tools` and `/doctor` agree with it.
    let tools = command(&mut h, "tools", "").await;
    assert!(tools.contains("  fx  disabled"), "{tools}");
    let doctor = command(&mut h, "doctor", "").await;
    assert!(
        doctor.contains("mcp fx") && doctor.contains("disabled"),
        "{doctor}"
    );

    // A new session in the same data directory starts it disabled.
    let dir = h.shutdown().await;
    let state = std::fs::read_to_string(dir.path().join("mcp-state.json")).unwrap();
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    assert_eq!(
        state[project.to_string_lossy().as_ref()],
        json!({"fx": false})
    );
    let mut h = start(dir, false).await;
    assert_eq!(mcp(&mut h, "").await.0.0, "fx (local): disabled");

    // Enable starts it now and is remembered as well.
    let reply = mcp(&mut h, "enable fx").await.0;
    assert_eq!(
        reply,
        ("fx: enabled (remembered for this project)".into(), false)
    );
    assert!(
        mcp(&mut h, "")
            .await
            .0
            .0
            .starts_with("fx (local): connected, 6 tools")
    );
    assert!(command(&mut h, "tools", "").await.contains("  fx  6 tools"));
    let doctor = command(&mut h, "doctor", "").await;
    assert!(doctor.contains("connected, 6 tools"), "{doctor}");
    let reply = mcp(&mut h, "reconnect fx").await.0;
    assert_eq!(reply, ("fx: reconnecting".into(), false));
    assert!(
        mcp(&mut h, "")
            .await
            .0
            .0
            .starts_with("fx (local): connected, 6 tools")
    );
    let dir = h.shutdown().await;
    assert_eq!(
        snapshot(&dir.path().join("project")),
        before,
        "the project changed"
    );
}

/// Trust: a rejected project server stays stopped after `/mcp reconnect` and `/mcp enable`,
/// and no choice is remembered.
#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_project_server_stays_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = start(dir, true).await;
    settle_trust(&mut h, Some(TrustDecision::Reject)).await;
    let (listed, _) = mcp(&mut h, "").await;
    assert_eq!(
        listed.0,
        "fx (local, project): not started (project server, not approved)"
    );
    let refused =
        "fx: a project server that is not approved in this session; /mcp does not start it";
    for action in ["reconnect fx", "enable fx", "disable fx"] {
        let (reply, events) = mcp(&mut h, action).await;
        assert_eq!(reply, (refused.to_owned(), true), "{action}");
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, AgentEvent::McpStatusChanged { status, .. }
                if *status != McpStatus::Disabled)),
            "{action}: {events:?}"
        );
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(event) = h.handle.events.try_recv() {
        assert!(
            !matches!(&event, AgentEvent::McpStatusChanged { status, .. }
                if matches!(status, McpStatus::Connecting | McpStatus::Connected { .. })),
            "{event:?}"
        );
    }
    let dir = h.shutdown().await;
    assert!(!dir.path().join("mcp-state.json").exists());
}

/// Trust: while it is pending (TR2: no ask, no process), `Op::McpRestart` (reconnect, enable)
/// does not start a project server; rejected afterwards, it stays stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_pending_project_server_stays_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = start(dir, true).await;
    let events = settle_trust(&mut h, None).await;
    let hash = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TrustPending { hash, .. } => Some(hash.clone()),
            _ => None,
        })
        .expect("the server is announced pending");
    for enabled in [None, Some(true)] {
        h.send(Op::McpRestart {
            server: "fx".into(),
            enabled,
        })
        .await;
        loop {
            match recv(&mut h.handle).await {
                AgentEvent::Error { message } => {
                    assert_eq!(
                        message,
                        "fx: a project server that is not approved in this session; it is not \
                         started (approve it with /trust)"
                    );
                    break;
                }
                AgentEvent::McpStatusChanged { status, .. }
                    if matches!(status, McpStatus::Connecting | McpStatus::Connected { .. }) =>
                {
                    panic!("the pending server changed: {status:?}")
                }
                _ => {}
            }
        }
    }
    // Still pending: rejecting it now leaves it stopped.
    h.send(Op::TrustDecide {
        kind: TrustKind::Mcp,
        id: "fx".into(),
        hash,
        decision: TrustDecision::Reject,
    })
    .await;
    let (listed, _) = mcp(&mut h, "").await;
    assert_eq!(
        listed.0,
        "fx (local, project): not started (project server, not approved)"
    );
    let dir = h.shutdown().await;
    assert!(!dir.path().join("mcp-state.json").exists());
}

/// An approved project server is reconnected like yours.
#[tokio::test(flavor = "multi_thread")]
async fn an_approved_project_server_can_be_reconnected() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = start(dir, true).await;
    settle_trust(&mut h, Some(TrustDecision::Session)).await;
    loop {
        if let AgentEvent::McpStatusChanged {
            status: McpStatus::Connected { .. },
            ..
        } = recv(&mut h.handle).await
        {
            break;
        }
    }
    let (listed, _) = mcp(&mut h, "").await;
    assert!(
        listed
            .0
            .starts_with("fx (local, project): connected, 6 tools"),
        "{}",
        listed.0
    );
    assert_eq!(
        mcp(&mut h, "reconnect fx").await.0,
        ("fx: reconnecting".into(), false)
    );
    h.shutdown().await;
}
