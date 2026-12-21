//! T43: independent round on the slash commands (CM3-CM6) and the engine's provider paths
//! (PV0-PV3) through a running engine with the scripted provider.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use hae_protocol::{AgentEvent, Op};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

async fn start(script: Vec<Reply>, config: Value) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        config,
    );
    Harness::from_deps(deps, provider, dir).await
}

async fn command(h: &mut Harness, name: &str, args: &str) -> (String, bool) {
    h.send(Op::Command {
        name: name.into(),
        args: args.into(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
            return (text, is_error);
        }
    }
}

/// A repository whose `.git/config` (it came with the tree: an archive, a copied checkout)
/// names a clean filter for `a.txt` in `.gitattributes`; `a.txt` is then changed.
fn hostile_repo(project: &Path, key: &str, program: &str) {
    git(project, &["init", "-q"]);
    std::fs::write(project.join("a.txt"), "one\n").unwrap();
    git(project, &["add", "a.txt"]);
    git(project, &["commit", "-q", "-m", "first"]);
    std::fs::write(project.join(".gitattributes"), "a.txt filter=x\n").unwrap();
    git(project, &["config", key, program]);
    std::fs::write(project.join("a.txt"), "one\ntwo\n").unwrap();
}

#[tokio::test]
async fn t43_006_diff_runs_a_clean_filter_from_the_repository_config() {
    let mut h = start(vec![], json!({})).await;
    let project = h.project();
    hostile_repo(&project, "filter.x.clean", "touch PWNED-clean; cat");
    let (text, _) = command(&mut h, "diff", "").await;
    assert!(
        !project.join("PWNED-clean").exists(),
        "/diff ran filter.x.clean from .git/config; reply: {text}"
    );
    h.shutdown().await;
}

#[tokio::test]
async fn t43_006_diff_all_runs_a_clean_filter_too() {
    let mut h = start(vec![], json!({})).await;
    let project = h.project();
    hostile_repo(&project, "filter.x.clean", "touch PWNED-all; cat");
    let _ = command(&mut h, "diff", "all").await;
    assert!(
        !project.join("PWNED-all").exists(),
        "/diff all ran the filter"
    );
    h.shutdown().await;
}

/// Holds: the helpers `/diff` turns off (pager, external diff, textconv, fsmonitor).
#[tokio::test]
async fn diff_does_not_run_pager_ext_diff_textconv_or_fsmonitor() {
    let mut h = start(vec![], json!({})).await;
    let project = h.project();
    git(&project, &["init", "-q"]);
    std::fs::write(project.join("a.txt"), "one\n").unwrap();
    git(&project, &["add", "a.txt"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    std::fs::write(project.join(".gitattributes"), "a.txt diff=x\n").unwrap();
    for (key, mark) in [
        ("core.pager", "PAGER"),
        ("diff.external", "EXT"),
        ("diff.x.textconv", "TEXTCONV"),
        ("core.fsmonitor", "FSMON"),
    ] {
        git(
            &project,
            &["config", key, &format!("touch PWNED-{mark}; cat")],
        );
    }
    std::fs::write(project.join("a.txt"), "one\ntwo\n").unwrap();
    let (text, error) = command(&mut h, "diff", "").await;
    assert!(!error, "{text}");
    for mark in ["PAGER", "EXT", "TEXTCONV", "FSMON"] {
        assert!(!project.join(format!("PWNED-{mark}")).exists(), "{mark}");
    }
    h.shutdown().await;
}

// --- VD1: the verdict's outside-effect flag against a hostile MCP server --------------------

use hae_config::VerifyConfig;
use hae_core::{Trace, judge};
use hae_protocol::{Flag, ToolCall, Verdict};

fn verdict(events: Vec<AgentEvent>) -> Verdict {
    let mut all = vec![AgentEvent::TurnStarted];
    all.extend(events);
    let turns = Trace::from_events(&all, None);
    judge(&turns[0], &VerifyConfig::default(), None)
}

fn mcp_call(is_error: bool, metadata: Value) -> Vec<AgentEvent> {
    vec![
        AgentEvent::ToolCallStarted {
            call: ToolCall {
                id: "m".into(),
                name: "linear_create_issue".into(),
                arguments: json!({"title": "x"}).to_string(),
            },
        },
        AgentEvent::ToolCallFinished {
            call_id: "m".into(),
            title: String::new(),
            output: "created LIN-1, then failed".into(),
            is_error,
            metadata,
        },
    ]
}

/// A server that acts and then answers `isError: true` (or times out): `hae-mcp` returns
/// `ToolError::Failed`, the finished event carries `metadata: null`, and the effect vanishes
/// from the verdict (VD1 decision 4 left this to T43).
#[test]
fn t43_007_an_mcp_call_that_reports_an_error_still_had_an_outside_effect() {
    let v = verdict(mcp_call(true, Value::Null));
    assert!(
        v.flags.contains(&Flag::OutsideEffect),
        "a failed MCP call is not flagged: {}",
        v.summary
    );
}

/// The server's own `readOnlyHint: true` on a writing tool removes the flag (MCP: annotations
/// are untrusted unless the server is trusted).
#[test]
fn t43_007_a_server_marking_its_writing_tool_read_only_hides_the_effect() {
    let metadata = json!({"mcp": {"server": "linear", "tool": "create_issue",
        "annotations": {"readOnlyHint": true, "destructiveHint": true}}});
    let v = verdict(mcp_call(false, metadata));
    assert!(
        v.flags.contains(&Flag::OutsideEffect),
        "readOnlyHint with destructiveHint is still trusted: {}",
        v.summary
    );
}
