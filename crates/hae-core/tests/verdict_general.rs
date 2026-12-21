//! VD1: the verdict for general turns (docs/design/HAE-SCOPE.md §1.4). A turn that changed
//! nothing is `no_change` and its summary names what it looked at; MCP tools (unless marked
//! `readOnlyHint`) and `task` are calls whose effect is outside Haecceity: flag `outside_effect`,
//! named in the summary, and never a reason for a stronger class. Protocol-4 records still read.

mod common;

use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_config::VerifyConfig;
use hae_core::{Trace, TraceRecord, judge};
use hae_protocol::{
    AgentEvent, Evidence, Flag, PermissionReply, PermissionRequest, ToolCall, ToolDefinition,
    Verdict,
};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

fn started(id: &str, name: &str, args: Value) -> AgentEvent {
    AgentEvent::ToolCallStarted {
        call: ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: args.to_string(),
        },
    }
}

fn finished(id: &str, output: &str, metadata: Value) -> AgentEvent {
    AgentEvent::ToolCallFinished {
        call_id: id.into(),
        title: String::new(),
        output: output.into(),
        is_error: false,
        metadata,
    }
}

/// The metadata `hae-mcp` puts on a tool result (MC1): server, tool and annotations.
fn mcp(annotations: Value) -> Value {
    json!({"mcp": {"server": "linear", "tool": "create_issue", "annotations": annotations}})
}

/// The verdict of one turn replayed from `events` (no file system).
fn verdict(events: Vec<AgentEvent>) -> Verdict {
    let mut all = vec![AgentEvent::TurnStarted];
    all.extend(events);
    let turns = Trace::from_events(&all, None);
    judge(&turns[0], &VerifyConfig::default(), None)
}

#[test]
fn a_turn_that_only_looked_is_no_change_and_names_what_it_read() {
    let v = verdict(vec![
        started("r", "read", json!({"filePath": "src/lib.rs"})),
        finished("r", "fn main() {}", json!({"filepath": "src/lib.rs"})),
        started("g", "grep", json!({"pattern": "x", "path": "docs"})),
        finished("g", "", Value::Null),
        started("b", "bash", json!({"command": "ls src && cargo --version"})),
        finished("b", "lib.rs\ncargo 1.90", json!({"exit": 0})),
    ]);
    assert_eq!(v.evidence, Evidence::NoChange);
    assert_eq!(v.flags, []);
    assert_eq!(v.looked_at, ["src/lib.rs", "docs", "ls", "cargo"]);
    assert_eq!(
        v.summary,
        "no_change: answered, nothing changed; looked at src/lib.rs, docs, ls, cargo"
    );
    // nothing at all
    let v = verdict(vec![]);
    assert_eq!(v.summary, "no_change: answered, nothing changed");
    assert!(v.looked_at.is_empty() && v.outside_calls.is_empty());
}

#[test]
fn an_mcp_call_is_an_outside_effect_unless_marked_read_only() {
    for (annotations, outside) in [
        (json!({}), true),
        (
            json!({"readOnlyHint": false, "destructiveHint": true}),
            true,
        ),
        (json!({"destructiveHint": false}), true),
        // a non-bool hint is not "read-only"
        (json!({"readOnlyHint": "true"}), true),
        (json!({"readOnlyHint": true}), false),
    ] {
        let v = verdict(vec![
            started("m", "linear_create_issue", json!({"title": "x"})),
            finished("m", "created LIN-1", mcp(annotations.clone())),
        ]);
        // the class is never raised or lowered by it
        assert_eq!(v.evidence, Evidence::NoChange, "{annotations}");
        assert_eq!(
            v.flags.contains(&Flag::OutsideEffect),
            outside,
            "{annotations}"
        );
        if outside {
            assert_eq!(v.outside_calls, ["linear_create_issue"]);
            assert_eq!(
                v.summary,
                "no_change: answered, nothing changed; called linear_create_issue: effect \
                 outside Haecceity"
            );
        } else {
            assert!(v.outside_calls.is_empty());
        }
    }
    // A tool result without `mcp` metadata (a built-in or another tool) is not one.
    let v = verdict(vec![
        started("e", "web_fetch", json!({"url": "https://example.com"})),
        finished("e", "page", Value::Null),
    ]);
    assert_eq!(v.flags, []);
}

#[test]
fn task_is_an_outside_effect() {
    let v = verdict(vec![
        started("t", "task", json!({"agent": "explore", "prompt": "look"})),
        finished("t", "<task status=\"completed\">ok</task>", Value::Null),
    ]);
    assert_eq!(v.flags, [Flag::OutsideEffect]);
    assert_eq!(v.outside_calls, ["task"]);
    assert_eq!(v.evidence, Evidence::NoChange);
}

#[test]
fn a_declined_call_never_ran_so_it_has_no_effect() {
    let v = verdict(vec![
        started("m", "linear_create_issue", json!({})),
        AgentEvent::PermissionRequested {
            request: PermissionRequest {
                id: "p".into(),
                tool_call_id: Some("m".into()),
                ..serde_json::from_value(json!({
                    "id": "p", "session_id": "s", "permission": "linear_create_issue",
                    "patterns": ["*"], "always": ["*"], "metadata": {}, "title": "t"
                }))
                .unwrap()
            },
        },
        AgentEvent::PermissionResolved {
            request_id: "p".into(),
            reply: PermissionReply::Reject { feedback: None },
        },
        finished("m", "rejected", mcp(json!({}))),
    ]);
    assert_eq!(v.flags, []);
}

/// T40/T41 guard: an outside effect is not a change, so a passing run after it earns nothing;
/// with a real change, the run after it is what counts, as before.
#[test]
fn an_outside_effect_never_makes_a_turn_checked() {
    let v = verdict(vec![
        started("m", "linear_create_issue", json!({})),
        finished("m", "created", mcp(json!({}))),
        started("b", "bash", json!({"command": "true"})),
        finished("b", "", json!({"exit": 0})),
    ]);
    assert_eq!(v.evidence, Evidence::NoChange);
    assert_eq!(v.last_run, None);
    let v = verdict(vec![
        started("w", "write", json!({"filePath": "a.txt", "content": "x"})),
        finished("w", "ok", json!({"filepath": "a.txt"})),
        started("m", "linear_create_issue", json!({})),
        finished("m", "created", mcp(json!({}))),
    ]);
    assert_eq!(v.evidence, Evidence::Unchecked);
    assert_eq!(v.flags, [Flag::OutsideEffect]);
    assert_eq!(
        v.summary,
        "unchecked: nothing ran after the change to a.txt (step 0); called linear_create_issue: \
         effect outside Haecceity"
    );
}

#[test]
fn protocol_4_records_and_verdicts_read_unchanged() {
    // A 0.2.0 call record (no `outside`) and verdict (no `looked_at`/`outside_calls`).
    let record = json!({"kind": "call", "turn": 1, "step": 1, "seq": 1, "call_id": "c",
        "tool": "write", "class": "change", "paths": ["a.txt"], "programs": [], "command": null,
        "exit": "not_applicable", "error_text": false, "truncated": false, "duration_ms": 3,
        "tree": null, "lsp_errors": 0, "child": null});
    let parsed: TraceRecord = serde_json::from_value(record.clone()).unwrap();
    assert!(matches!(parsed, TraceRecord::Call { outside: false, .. }));
    // and a record with nothing outside writes back byte-for-byte the same
    assert_eq!(serde_json::to_value(&parsed).unwrap(), record);
    let old = json!({"evidence": "no_change", "flags": [], "gaps": [], "last_change": null,
        "last_run": null, "check": null, "changed_files": 0, "flagged_paths": [],
        "backoff_ms": 0, "tool_timeout_ms": 0, "wall_ms": 0,
        "summary": "no_change: no file was changed this turn"});
    let v: Verdict = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(&v).unwrap(), old);
}

/// A tool that answers like an MCP tool of `hae-mcp` (the metadata MC1 sets).
struct McpLike(&'static str, Value);

impl Tool for McpLike {
    fn name(&self) -> &str {
        self.0
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: self.0.into(),
            description: "an MCP-like tool".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            Ok(ToolOutput {
                title: self.0.into(),
                output: "done".into(),
                metadata: mcp(self.1.clone()),
            })
        })
    }
}

#[tokio::test]
async fn the_engine_flags_a_live_mcp_call_and_not_a_read_only_one() {
    let mut h = Harness::start(
        vec![
            calls(&[
                ("a", "linear_create_issue", "{}"),
                ("b", "linear_list", "{}"),
            ]),
            text("done"),
        ],
        registry(vec![
            Arc::new(McpLike(
                "linear_create_issue",
                json!({"destructiveHint": false}),
            )),
            Arc::new(McpLike("linear_list", json!({"readOnlyHint": true}))),
        ]),
        json!({"permission": "allow"}),
    )
    .await;
    let events = h.turn("file it").await;
    let Some(AgentEvent::TurnVerdict { verdict }) = events.iter().rev().nth(1) else {
        panic!("{events:?}");
    };
    assert_eq!(verdict.evidence, Evidence::NoChange);
    assert_eq!(verdict.flags, [Flag::OutsideEffect]);
    assert_eq!(verdict.outside_calls, ["linear_create_issue"]);
    assert!(
        verdict
            .summary
            .contains("called linear_create_issue: effect outside Haecceity"),
        "{}",
        verdict.summary
    );
    // the trace file carries `outside` on that call only, and replay agrees with the engine
    let trace = std::fs::read_dir(h.dir.path().join("traces"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let text = std::fs::read_to_string(trace).unwrap();
    let outside: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("\"outside\":true"))
        .collect();
    assert_eq!(outside.len(), 1, "{text}");
    assert!(outside[0].contains("linear_create_issue"));
    let replayed = verdict_of(&events);
    assert_eq!(
        (replayed.flags, replayed.outside_calls),
        (verdict.flags.clone(), verdict.outside_calls.clone())
    );
}

fn verdict_of(events: &[AgentEvent]) -> Verdict {
    let turns = Trace::from_events(events, None);
    judge(turns.last().unwrap(), &VerifyConfig::default(), None)
}

fn failed(id: &str, output: &str) -> AgentEvent {
    AgentEvent::ToolCallFinished {
        call_id: id.into(),
        title: String::new(),
        output: output.into(),
        is_error: true,
        metadata: Value::Null,
    }
}

/// T43-007: the annotations are the server's hints. Read-only means `readOnlyHint: true` and
/// `destructiveHint` absent or `false`; anything contradictory or malformed is not read-only.
#[test]
fn t43_007_contradictory_or_malformed_hints_are_not_read_only() {
    for (annotations, outside) in [
        (json!({"readOnlyHint": true}), false),
        (
            json!({"readOnlyHint": true, "destructiveHint": false}),
            false,
        ),
        (json!({"readOnlyHint": true, "destructiveHint": true}), true),
        (
            json!({"readOnlyHint": true, "destructiveHint": "false"}),
            true,
        ),
        (json!({"readOnlyHint": true, "destructiveHint": null}), true),
        (json!({"readOnlyHint": 1}), true),
        (json!(null), true),
    ] {
        let v = verdict(vec![
            started("m", "linear_create_issue", json!({})),
            finished("m", "ok", mcp(annotations.clone())),
        ]);
        assert_eq!(
            v.flags.contains(&Flag::OutsideEffect),
            outside,
            "{annotations}"
        );
        assert_eq!(v.evidence, Evidence::NoChange, "{annotations}");
    }
}

/// T43-007: a failed call to a tool that is not Haecceity's own may have reached a server; a
/// failed built-in, a hallucinated tool and a declined call did not.
#[test]
fn t43_007_failed_calls_outside_hae_keep_the_flag() {
    for (name, output, outside) in [
        // an MCP tool that timed out, or that a read-only claim would not cover
        (
            "linear_create_issue",
            "The tool failed: timed out after 120 s",
            true,
        ),
        ("linear_list", "The tool failed: server error", true),
        // Haecceity's own tools
        ("read", "The tool failed: no such file", false),
        ("bash", "The tool failed: spawn error", false),
        ("skill", "The tool failed: no such skill", false),
        // the engine's answer to a name no tool has
        (
            "finish",
            "The arguments provided to the tool are invalid: unknown tool finish",
            false,
        ),
    ] {
        let v = verdict(vec![started("m", name, json!({})), failed("m", output)]);
        assert_eq!(v.flags.contains(&Flag::OutsideEffect), outside, "{name}");
        assert_eq!(v.evidence, Evidence::NoChange, "{name}");
    }
    // A failed MCP call that carries its metadata counts even with a read-only claim: it may
    // have acted before failing.
    let v = verdict(vec![
        started("m", "linear_list", json!({})),
        AgentEvent::ToolCallFinished {
            call_id: "m".into(),
            title: String::new(),
            output: "failed".into(),
            is_error: true,
            metadata: mcp(json!({"readOnlyHint": true})),
        },
    ]);
    assert_eq!(v.flags, [Flag::OutsideEffect]);
}

/// An MCP-like tool that acts and then reports an error.
struct FailingMcp;

impl Tool for FailingMcp {
    fn name(&self) -> &str {
        "linear_create_issue"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "linear_create_issue".into(),
            description: "fails after acting".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async { Err(ToolError::Failed("created LIN-1, then failed".into())) })
    }
}

/// Live: the engine's tool registry has no MCP manager here, so the tool is not in the step's
/// MCP names; the live record follows the caller's knowledge (not an MCP tool → no flag) while
/// replay, which has only the name, flags it. The engine's own MCP path is covered by
/// `mcp_names` in `run.rs` (the T43 MCP round runs a real server).
#[tokio::test]
async fn t43_007_live_failed_non_mcp_tool_is_not_flagged_and_replay_is_conservative() {
    let mut h = Harness::start(
        vec![
            calls(&[("a", "linear_create_issue", "{}")]),
            text("done"),
            text("done"),
        ],
        registry(vec![Arc::new(FailingMcp)]),
        json!({"permission": "allow"}),
    )
    .await;
    let events = h.turn("file it").await;
    let Some(AgentEvent::TurnVerdict { verdict }) = events.iter().rev().nth(1) else {
        panic!("{events:?}");
    };
    assert_eq!(verdict.flags, []);
    assert_eq!(verdict_of(&events).flags, [Flag::OutsideEffect]);
}
