//! Hooks through `hae run --auto`: a global hook runs, a project hook is never approved by
//! `--auto` (docs/design/V0.1-EXTENSIONS.md §B4, E4).
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, TurnEnd};
use serde_json::json;

fn block_bash() -> serde_json::Value {
    json!({"hooks": {"no-bash": {
        "event": "pre_tool",
        "tools": ["bash"],
        "command": "echo 'bash is off' >&2; exit 2",
    }}})
}

#[tokio::test(flavor = "multi_thread")]
async fn global_pre_tool_hook_blocks_bash_under_auto() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("l", "bash", json!({"command": "ls"}))]),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, block_bash()),
        &["run", "--auto", "--format", "json", "run ls"],
    )
    .await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert!(run.events().iter().any(|e| matches!(
        e,
        AgentEvent::ToolCallFinished { output, is_error: true, .. }
            if output == "Blocked by hook no-bash: bash is off"
    )));
    assert!(run.permission_asks().is_empty(), "{run:?}");
}

/// TR2 (was `auto_rejects_a_project_hook`): under `--auto` a project hook is a pending item,
/// announced (`trust_pending` in JSON, a `[trust] pending` line in text) and never run; nothing
/// asks.
#[tokio::test(flavor = "multi_thread")]
async fn auto_leaves_a_project_hook_pending() {
    let p = Project::new();
    p.write("hae.jsonc", block_bash().to_string());
    let server = MockNvidia::start(vec![
        calls(&[("l", "bash", json!({"command": "echo listed"}))]),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "run ls"],
    )
    .await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert!(run.permission_asks().is_empty(), "{run:?}");
    assert!(
        run.events().iter().any(
            |e| matches!(e, AgentEvent::TrustPending { item, request, .. }
            if item.id == "no-bash"
                && request.patterns == ["echo 'bash is off' >&2; exit 2"])
        ),
        "{run:?}"
    );
    assert_eq!(run.tool_results().len(), 1, "{run:?}");
    assert!(!run.tool_results()[0].1, "{run:?}");

    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "go"]).await;
    assert!(
        run.stderr.contains("[trust] pending hook no-bash"),
        "{run:?}"
    );
    assert!(
        run.stderr.contains("echo 'bash is off' >&2; exit 2"),
        "the detail lines: {run:?}"
    );
}

/// F3: `extensions.project: false` in a trusted layer drops project hooks: nothing is asked and
/// the hook never runs.
#[tokio::test(flavor = "multi_thread")]
async fn extensions_project_false_drops_project_hooks() {
    let p = Project::new();
    p.write("hae.jsonc", block_bash().to_string());
    let server = MockNvidia::start(vec![
        calls(&[("l", "bash", json!({"command": "echo listed"}))]),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({"extensions": {"project": false}})),
        &["run", "--auto", "--format", "json", "run ls"],
    )
    .await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert!(run.permission_asks().is_empty(), "{run:?}");
    assert!(
        !run.events()
            .iter()
            .any(|e| matches!(e, AgentEvent::HookFinished { .. })),
        "{run:?}"
    );
    assert_eq!(
        run.tool_results(),
        [("listed\n".to_owned(), false)],
        "{run:?}"
    );
}
