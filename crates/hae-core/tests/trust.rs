//! Trust layer (T24-001): a project config layer cannot approve its own code. Project MCP
//! servers and a project command's `` !`cmd` `` are pending trust items (TR2) that only
//! `Op::TrustDecide` or a rule from a non-project layer approves; config files ask before the
//! model edits them.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use common::*;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, SessionStore};
use hae_protocol::{AgentEvent, McpStatus, Op, PermissionReply, TrustDecision, TurnEnd};
use hae_tools::ToolRegistry;
use serde_json::json;

/// `dir/global` as the global config dir (holding `global`, if any) and `dir/project` a git repo
/// holding `project` as its `hae.jsonc`.
fn load(dir: &Path, global: Option<serde_json::Value>, project: serde_json::Value) -> LoadedConfig {
    load_with(dir, global, project, None)
}

/// [`load`] plus `content` as `HAE_CONFIG_CONTENT`.
fn load_with(
    dir: &Path,
    global: Option<serde_json::Value>,
    project: serde_json::Value,
    content: Option<serde_json::Value>,
) -> LoadedConfig {
    let root = dir.join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(root.join("hae.jsonc"), project.to_string()).unwrap();
    if let Some(global) = global {
        std::fs::write(dir.join("global/hae.jsonc"), global.to_string()).unwrap();
    }
    let mut env = BTreeMap::new();
    if let Some(content) = content {
        env.insert("HAE_CONFIG_CONTENT".to_owned(), content.to_string());
    }
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env,
        cli_overrides: None,
    })
    .unwrap()
}

async fn start(
    dir: &Path,
    config: LoadedConfig,
    script: Vec<Reply>,
    tools: ToolRegistry,
) -> Harness {
    let tmp = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools,
        start_mcp: true,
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
    Harness::from_deps(deps, provider, tmp).await
}

/// Events until `stop` holds for one (included), at most 10 s.
async fn until(h: &mut Harness, stop: impl Fn(&AgentEvent) -> bool) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let event = recv(&mut h.handle).await;
            let done = stop(&event);
            events.push(event);
            if done {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out; events so far: {events:?}"));
    events
}

fn server() -> serde_json::Value {
    json!({"proj": {"type": "local", "command": ["/nonexistent/hae-test-server"]}})
}

/// The first event that decides the project server: `Pending`, or a start without approval.
fn mcp_decided(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::McpStatusChanged { status, .. } if *status != McpStatus::Disabled)
}

/// The pending item announced (the permission and patterns of its dialog); a trust ask through
/// `PermissionRequested` would be a dialog opening by itself and fails the test (TR2).
fn mcp_ask(events: &[AgentEvent]) -> Option<(String, Vec<String>)> {
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::PermissionRequested { .. })),
        "{events:?}"
    );
    trust_pending(events)
        .into_iter()
        .next()
        .map(|r| (r.permission, r.patterns))
}

/// The first permission ask (an ordinary one: the config-file edit).
fn first_ask(events: &[AgentEvent]) -> Option<(String, Vec<String>)> {
    events.iter().find_map(|e| match e {
        AgentEvent::PermissionRequested { request } => {
            Some((request.permission.clone(), request.patterns.clone()))
        }
        _ => None,
    })
}

/// The server's status is `Pending` in `events`.
fn mcp_pending(events: &[AgentEvent]) -> bool {
    events.iter().any(|e| {
        matches!(e, AgentEvent::McpStatusChanged { server, status }
            if server == "proj" && *status == McpStatus::Pending)
    })
}

#[tokio::test]
async fn project_permission_allow_does_not_approve_project_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        None,
        json!({"mcp": server(), "permission": "allow"}),
    );
    let mut h = start(dir.path(), config, Vec::new(), fake_tools()).await;
    let events = until(&mut h, mcp_decided).await;
    assert_eq!(
        mcp_ask(&events),
        Some(("mcp_project_server".into(), vec!["proj".into()])),
        "{events:?}"
    );
    assert!(mcp_pending(&events), "{events:?}");
}

#[tokio::test]
async fn project_agent_allow_does_not_approve_project_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        None,
        json!({"mcp": server(), "agent": {"build": {"permission": {"mcp_project_server": "allow"}}}}),
    );
    let mut h = start(dir.path(), config, Vec::new(), fake_tools()).await;
    let events = until(&mut h, mcp_decided).await;
    assert_eq!(
        mcp_ask(&events),
        Some(("mcp_project_server".into(), vec!["proj".into()])),
        "{events:?}"
    );
    assert!(mcp_pending(&events), "{events:?}");
}

#[tokio::test]
async fn trusted_layer_allow_approves_project_mcp() {
    for (global, content) in [
        (
            Some(json!({"permission": {"mcp_project_server": "allow"}})),
            None,
        ),
        (
            None,
            Some(json!({"permission": {"mcp_project_server": "allow"}})),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = load_with(dir.path(), global, json!({"mcp": server()}), content);
        let mut h = start(dir.path(), config, Vec::new(), fake_tools()).await;
        let events = until(&mut h, mcp_decided).await;
        assert_eq!(mcp_ask(&events), None, "{events:?}");
        assert!(!mcp_pending(&events), "{events:?}");
    }
}

/// `/hello` from `layer` with a template that touches `ran`, run after every item announced at
/// start was decided `decision` (`None`: left pending). Returns the events from the start, and
/// whether the substitution ran.
async fn run_hello(
    project_layer: bool,
    decision: Option<TrustDecision>,
) -> (Vec<AgentEvent>, bool) {
    let dir = tempfile::tempdir().unwrap();
    let command = json!({"command": {"hello": {"template": "say: !`touch ran && echo hi`"}}});
    let config = if project_layer {
        load(dir.path(), None, command)
    } else {
        load(dir.path(), Some(command), json!({}))
    };
    let root = config.project_root.clone();
    let mut h = start(dir.path(), config, vec![text("ok")], fake_tools()).await;
    let mut events = settle_trust(&mut h, decision).await;
    h.send(Op::RunCommand {
        name: "hello".into(),
        arguments: String::new(),
        attachments: Vec::new(),
    })
    .await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let event = recv(&mut h.handle).await;
            let done = matches!(event, AgentEvent::TurnFinished { .. });
            events.push(event);
            if done {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out; events so far: {events:?}"));
    let ran = root.join("ran").exists();
    h.shutdown().await;
    (events, ran)
}

#[tokio::test]
async fn project_command_substitution_is_pending_and_does_not_run() {
    for decision in [None, Some(TrustDecision::Reject)] {
        let (events, ran) = run_hello(true, decision).await;
        assert_eq!(
            mcp_ask(&events),
            Some(("project_code".into(), vec!["touch ran && echo hi".into()])),
            "{events:?}"
        );
        assert!(!ran, "{events:?}");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { message }
                if message == "/hello needs approval: open /trust")),
            "{events:?}"
        );
        assert_eq!(finish_reason(&events), TurnEnd::PermissionRejected);
        // Nothing reached the model.
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, AgentEvent::StepStarted { .. }))
        );
    }
}

#[tokio::test]
async fn project_command_substitution_runs_once_approved() {
    let (events, ran) = run_hello(true, Some(TrustDecision::Session)).await;
    assert!(mcp_ask(&events).is_some(), "{events:?}");
    assert!(ran, "{events:?}");
}

#[tokio::test]
async fn global_command_substitution_runs_unasked() {
    let (events, ran) = run_hello(false, None).await;
    assert_eq!(mcp_ask(&events), None, "{events:?}");
    assert!(ran, "{events:?}");
}

#[tokio::test]
async fn editing_config_files_asks_under_build() {
    for path in [
        "hae.jsonc",
        "sub/hae.json",
        ".hae/learned.md",
        "sub/.hae/agents/build.md",
    ] {
        let mut h = Harness::start(
            vec![
                calls(&[(
                    "w",
                    "write",
                    &json!({"filePath": path, "content": "{}"}).to_string(),
                )]),
                text("done"),
            ],
            ToolRegistry::with_builtins(),
            json!({}),
        )
        .await;
        let events = h
            .turn_with("go", |e| match e {
                AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Reject {
                        feedback: Some("no".into()),
                    },
                }],
                _ => Vec::new(),
            })
            .await;
        assert_eq!(
            first_ask(&events),
            Some(("edit".into(), vec![path.into()])),
            "{path}: {events:?}"
        );
        assert!(!h.project().join(path).exists(), "{path}");
    }
    // Other files still write unasked.
    let mut h = Harness::start(
        vec![
            calls(&[(
                "w",
                "write",
                &json!({"filePath": "src/hae.rs", "content": "x"}).to_string(),
            )]),
            text("done"),
        ],
        ToolRegistry::with_builtins(),
        json!({}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(first_ask(&events), None, "{events:?}");
}
