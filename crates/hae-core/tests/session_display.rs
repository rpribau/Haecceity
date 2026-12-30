//! UI9: tool messages keep their display data (error flag, `{title, diff?}`) in the session file,
//! older files still load, and every mode change emits one `ModeChanged`.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_core::{SessionStore, spawn_with_mode};
use hae_protocol::{AgentEvent, Message, Op, PermissionMode, ToolDefinition};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};

/// The written fields of a 0.2.0 session (`v0.2.0:crates/nemo-core/src/session.rs`), and the
/// unversioned file of `session_format.rs`: both load with empty display data.
#[test]
fn older_session_files_load() {
    let fixtures = SessionStore {
        dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"),
    };
    for id in ["ses_v020", "ses_v1"] {
        let session = fixtures.load(id).unwrap();
        let tool = session
            .messages
            .iter()
            .find(|m| matches!(m, Message::Tool { .. }))
            .unwrap();
        assert!(
            matches!(
                tool,
                Message::Tool {
                    is_error: false,
                    metadata: Value::Null,
                    ..
                }
            ),
            "{id}: {tool:?}"
        );
    }
}

/// `diff {}` → a result with a diff in its metadata; `fail {}` → an error.
struct DiffTool;

impl Tool for DiffTool {
    fn name(&self) -> &str {
        "diff"
    }
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "diff".into(),
            description: "d".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }
    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async {
            Ok(ToolOutput {
                title: "a.txt".into(),
                output: "ok".into(),
                metadata: json!({"diff": "-old\n+new", "filepath": "/p/a.txt"}),
            })
        })
    }
}

struct FailTool;

impl Tool for FailTool {
    fn name(&self) -> &str {
        "fail"
    }
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "fail".into(),
            description: "f".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }
    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Err(ToolError::Failed("boom".into())) })
    }
}

#[tokio::test]
async fn new_sessions_keep_the_diff_and_the_error_flag() {
    let tools = registry(vec![Arc::new(DiffTool), Arc::new(FailTool)]);
    let mut h = Harness::start(
        vec![
            calls(&[("d", "diff", "{}"), ("f", "fail", "{}")]),
            text("done"),
        ],
        tools,
        json!({}),
    )
    .await;
    h.turn("go").await;
    let session = h.store().load(&h.session_id).unwrap();
    let tools: Vec<&Message> = session
        .messages
        .iter()
        .filter(|m| matches!(m, Message::Tool { .. }))
        .collect();
    assert!(
        matches!(tools[0], Message::Tool { is_error: false, metadata, .. }
            if *metadata == json!({"title": "a.txt", "diff": "-old\n+new"})),
        "{:?}",
        tools[0]
    );
    assert!(
        matches!(tools[1], Message::Tool { is_error: true, .. }),
        "{:?}",
        tools[1]
    );
    // The model's second request carries the results, not the display data (providers drop it).
    let second = serde_json::to_value(&h.provider.requests()[1].messages).unwrap();
    assert!(
        second.to_string().contains("-old\\n+new"),
        "kept in history"
    );
}

/// Collects events after `op` up to the reply of a `/memory` barrier (queued like `op`, so it
/// answers after it) and lists the `ModeChanged` modes.
async fn mode_events(h: &mut Harness, op: Op) -> Vec<PermissionMode> {
    h.send(op).await;
    h.send(Op::Command {
        name: "memory".into(),
        args: String::new(),
    })
    .await;
    let mut modes = Vec::new();
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::ModeChanged { mode } => modes.push(mode),
            AgentEvent::CommandReply { name, .. } if name == "memory" => return modes,
            _ => {}
        }
    }
}

async fn engine(script: Vec<Reply>, mode: PermissionMode) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    let mut handle = spawn_with_mode(deps, mode, false);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    Harness {
        handle,
        provider,
        dir,
        session_id,
    }
}

#[tokio::test]
async fn every_mode_change_emits_one_mode_changed() {
    let mut h = engine(Vec::new(), PermissionMode::Manual).await;
    let set = |mode| Op::SetMode {
        mode,
        approve: None,
    };
    let command = |name: &str, args: &str| Op::Command {
        name: name.into(),
        args: args.into(),
    };
    assert_eq!(
        mode_events(&mut h, set(PermissionMode::Auto)).await,
        [PermissionMode::Auto]
    );
    assert_eq!(
        mode_events(&mut h, set(PermissionMode::Auto)).await,
        [],
        "no change, no event"
    );
    assert_eq!(
        mode_events(&mut h, command("mode", "plan")).await,
        [PermissionMode::Plan]
    );
    assert_eq!(
        mode_events(&mut h, command("mode", "manual")).await,
        [PermissionMode::Manual]
    );
    assert_eq!(
        mode_events(&mut h, set(PermissionMode::Yolo)).await,
        [],
        "yolo without the flag is refused"
    );
    assert_eq!(
        mode_events(
            &mut h,
            Op::SetAgent {
                name: "plan".into()
            }
        )
        .await,
        [PermissionMode::Plan]
    );
}

#[tokio::test]
async fn a_plan_approval_emits_one_mode_changed() {
    let plan = json!({"plan": "1. do it"}).to_string();
    let mut h = engine(
        vec![calls(&[("p", "exit_plan", &plan)]), text("done")],
        PermissionMode::Plan,
    )
    .await;
    let events = h
        .turn_with("plan it", |event| match event {
            AgentEvent::PermissionRequested { request } if request.permission == "exit_plan" => {
                vec![Op::SetMode {
                    mode: PermissionMode::AcceptEdits,
                    approve: Some(request.id.clone()),
                }]
            }
            _ => Vec::new(),
        })
        .await;
    let modes: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::ModeChanged { mode } => Some(*mode),
            _ => None,
        })
        .collect();
    assert_eq!(modes, [PermissionMode::AcceptEdits]);
}

/// SUBAGENTS SA2 (§4.4): a `task` call's message keeps its child records (cleaned when written),
/// not the other metadata, so a reloaded transcript can rebuild the child's rows.
#[tokio::test]
async fn a_task_message_keeps_its_children() {
    let script = vec![
        calls(&[(
            "t",
            "task",
            r#"{"description":"find it","subagent_type":"explore","prompt":"Find the parser file in src."}"#,
        )]),
        calls(&[("g", "grep", r#"{"pattern":"fn parse"}"#)]),
        text("nothing"),
        text("done"),
    ];
    let mut h = Harness::start(
        script,
        ToolRegistry::with_builtins(),
        json!({"subagents": {"explore": "on"}}),
    )
    .await;
    h.turn("go").await;
    let session = h.store().load(&h.session_id).unwrap();
    let metadata = session
        .messages
        .iter()
        .find_map(|m| match m {
            Message::Tool {
                tool_call_id,
                metadata,
                ..
            } if tool_call_id == "t" => Some(metadata.clone()),
            _ => None,
        })
        .unwrap();
    let keys: Vec<&String> = metadata.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["title", "children"], "{metadata}");
    assert_eq!(metadata["title"], "explore: find it");
    let child = &metadata["children"][0];
    assert_eq!(child["agent"], "explore");
    assert_eq!(child["label"], "find it");
    assert_eq!(
        child["calls"],
        json!([{"tool": "grep", "arg": "fn parse", "error": false}])
    );
}
