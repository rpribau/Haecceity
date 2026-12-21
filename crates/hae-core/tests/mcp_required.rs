//! MC2 `required`: a required MCP server of yours that fails ends the turn with its reason before
//! the model is asked; a project config cannot make a server required (a repository cannot stop
//! your session).

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionReply, TurnEnd};
use serde_json::json;

fn missing(required: bool) -> serde_json::Value {
    json!({"mcp": {"docs": {
        "type": "local", "command": ["hae-no-such-program-x"], "required": required
    }}})
}

#[tokio::test]
async fn a_failed_required_server_ends_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("answer")]);
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), missing(true));
    deps.start_mcp = true;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let events = h.turn("hi").await;
    let TurnEnd::Failed { message } = finish_reason(&events) else {
        panic!("{events:?}");
    };
    assert!(
        message.starts_with("required MCP server not connected: docs: cannot start"),
        "{message}"
    );
    assert!(h.provider.requests().is_empty(), "the model was asked");
}

#[tokio::test]
async fn a_failed_optional_server_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("answer")]);
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), missing(false));
    deps.start_mcp = true;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let events = h.turn("hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}

/// Trust: `required` in a project config is ignored, even once the user approved the server.
#[tokio::test]
async fn a_project_server_is_never_required() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("answer")]);
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), missing(true));
    deps.start_mcp = true;
    deps.config.project_mcp_servers.insert("docs".into());
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let events = h
        .turn_with("hi", |e| match e {
            AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Once,
            }],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
}
