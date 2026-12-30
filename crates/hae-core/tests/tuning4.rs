//! Nemotron tuning round 4 (docs/eval/hard-baseline.md, items 1, 5 and 6): a final answer after a
//! failure or as degenerate text, a verification nudge after edits, repeated identical errors.

mod common;

use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_protocol::{AgentEvent, FinishReason, Message, ReminderKind, ToolDefinition, TurnEnd};
use hae_provider::ProviderEvent;
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};

/// A stand-in for a builtin: `{"error": e}` fails with `e`; otherwise returns `out`, with `exit`
/// in the metadata as `bash` does.
struct Fake(&'static str);

impl Tool for Fake {
    fn name(&self) -> &str {
        self.0
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: self.0.into(),
            description: format!("fake {}", self.0),
            parameters: json!({"type": "object"}),
        }
    }

    fn execute(&self, args: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            if let Some(e) = args["error"].as_str() {
                return Err(ToolError::Failed(e.to_owned()));
            }
            Ok(ToolOutput {
                title: self.0.into(),
                output: args["out"].as_str().unwrap_or("ok").to_owned(),
                metadata: json!({ "exit": args["exit"] }),
            })
        })
    }
}

fn tools() -> ToolRegistry {
    registry(vec![
        Arc::new(Fake("bash")),
        Arc::new(Fake("edit")),
        Arc::new(Fake("write")),
        Arc::new(Fake("read")),
    ])
}

fn reminder_kinds(events: &[AgentEvent]) -> Vec<ReminderKind> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Reminder { kind } => Some(*kind),
            _ => None,
        })
        .collect()
}

async fn run(script: Vec<Reply>) -> (Vec<AgentEvent>, Harness) {
    let mut h = Harness::start(script, tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    (events, h)
}

const FAILED_BUILD: &str =
    r#"{"out":"\nbuild.c:3: error: unknown type name 'bool'\nmore","exit":1}"#;

#[tokio::test]
async fn final_answer_after_a_failed_command_gets_a_reminder_and_the_loop_continues() {
    let script = vec![
        calls(&[("c1", "bash", FAILED_BUILD)]),
        text("Done."),
        calls(&[("c2", "bash", r#"{"exit":0}"#)]),
        text("Build passes."),
    ];
    let (events, h) = run(script).await;
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::FailedCommand]);
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 4, "the loop continued after the reminder");
    assert!(matches!(
        requests[2].messages.last(),
        Some(Message::User { content, .. }) if content.contains(
            "The last command failed: bash build.c:3: error: unknown type name 'bool'. Continue working"
        )
    ));
}

#[tokio::test]
async fn failed_command_reminder_fires_once_per_turn_even_after_another_kind() {
    let script = vec![
        calls(&[("c1", "read", r#"{"error":"File not found: a.c"}"#)]),
        text(""),
        text("Stopping: a.c does not exist."),
        text("I am stopping because a.c does not exist."),
    ];
    let (events, h) = run(script).await;
    assert_eq!(
        reminder_kinds(&events),
        vec![ReminderKind::EmptyAnswer, ReminderKind::FailedCommand]
    );
    assert_eq!(h.provider.requests().len(), 4);
}

/// T119-007: a search that found nothing is no failed command.
#[tokio::test]
async fn a_search_that_found_nothing_gets_no_reminder() {
    let script = vec![
        calls(&[(
            "c1",
            "bash",
            r#"{"command":"grep nothing README.md","exit":1}"#,
        )]),
        text("It is not there."),
    ];
    let (events, h) = run(script).await;
    assert_eq!(reminder_kinds(&events), vec![]);
    assert_eq!(h.provider.requests().len(), 2);
}

#[tokio::test]
async fn final_answer_after_a_passing_command_gets_no_reminder() {
    let script = vec![
        calls(&[("c1", "bash", FAILED_BUILD)]),
        calls(&[("c2", "bash", r#"{"out":"ok","exit":0}"#)]),
        text("Build passes."),
    ];
    let (events, h) = run(script).await;
    assert!(reminder_kinds(&events).is_empty());
    assert_eq!(h.provider.requests().len(), 3);
}

#[tokio::test]
async fn degenerate_answer_gets_a_reminder() {
    let salad = "Functions functions to must functions. 极端 функция";
    let (events, h) = run(vec![text(salad), text("All tests pass.")]).await;
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::Degenerate]);
    assert!(matches!(
        h.provider.requests()[1].messages.last(),
        Some(Message::User { content, .. }) if content.contains("not readable text")
    ));
}

/// A step with no text and no tool call, whose reasoning is `thought` (T13-001).
fn thought_only(thought: &str) -> Reply {
    Reply::Events(vec![
        ProviderEvent::ReasoningDelta(thought.into()),
        ProviderEvent::Finish(FinishReason::Stop),
    ])
}

#[tokio::test]
async fn gibberish_reasoning_without_text_gets_the_degenerate_reminder() {
    let gibberish = "Personal Treaty ,\\ intr 极端 функция _response";
    let mut h = Harness::start(
        vec![thought_only(gibberish), text("All tests pass.")],
        tools(),
        json!({}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::Degenerate]);
    assert!(matches!(
        h.provider.requests()[1].messages.last(),
        Some(Message::User { content, .. }) if content.contains("not readable text")
    ));
}

#[tokio::test]
async fn two_empty_steps_end_the_turn_as_failed() {
    let mut h = Harness::start(vec![text(""), text("")], tools(), json!({})).await;
    let events = h.turn("go").await;
    assert!(
        matches!(finish_reason(&events), TurnEnd::Failed { .. }),
        "{events:?}"
    );
    assert_eq!(h.provider.requests().len(), 2, "one reminder, then the end");
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::EmptyAnswer]);
}

#[tokio::test]
async fn degenerate_and_empty_reminders_each_come_once_per_turn() {
    let gibberish = "Personal Treaty ,\\ intr 极端 функция _response";
    let script = vec![
        thought_only(gibberish),
        thought_only(gibberish),
        text(""),
        text("never reached"),
    ];
    let mut h = Harness::start(script, tools(), json!({})).await;
    let events = h.turn("go").await;
    assert!(
        matches!(finish_reason(&events), TurnEnd::Failed { .. }),
        "{events:?}"
    );
    assert_eq!(h.provider.requests().len(), 3);
    assert_eq!(
        reminder_kinds(&events),
        vec![ReminderKind::Degenerate, ReminderKind::EmptyAnswer]
    );
}

/// One step of edits; each gets distinct arguments, so the doom-loop guard stays quiet.
fn edits(ids: &[&str]) -> Reply {
    let args: Vec<String> = ids
        .iter()
        .map(|id| json!({ "out": "Edit applied", "id": id }).to_string())
        .collect();
    let steps: Vec<_> = ids
        .iter()
        .zip(&args)
        .map(|(id, a)| (*id, "edit", a.as_str()))
        .collect();
    calls(&steps)
}

const NUDGE: &str = "5 edits since the last build or test run. Consider running it now.";

#[tokio::test]
async fn verify_nudge_fires_on_the_fifth_edit_without_bash_once_per_streak() {
    let script = vec![
        edits(&["e1", "e2"]),
        calls(&[("e3", "write", "{}")]),
        edits(&["e4"]),
        edits(&["e5"]),
        edits(&["e6", "e7", "e8", "e9", "e10"]),
        calls(&[("b1", "bash", r#"{"exit":0}"#)]),
        edits(&["f1", "f2", "f3", "f4", "f5"]),
        text("done"),
    ];
    let (events, h) = run(script).await;
    assert_eq!(
        reminder_kinds(&events),
        vec![ReminderKind::VerifyEdits, ReminderKind::VerifyEdits],
        "e5, then f5 after the bash call; not e10"
    );
    let last = h.provider.requests().pop().unwrap();
    let nudged: Vec<_> = tool_results(&last)
        .into_iter()
        .filter(|(_, c)| c.contains(NUDGE))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(nudged, ["e5", "f5"]);
}

#[tokio::test]
async fn verify_nudge_skipped_when_bash_intervenes_or_an_edit_fails() {
    let script = vec![
        edits(&["e1", "e2", "e3", "e4"]),
        calls(&[("b1", "bash", r#"{"exit":1}"#)]),
        edits(&["e5"]),
        calls(&[("x", "edit", r#"{"error":"no match"}"#)]),
        edits(&["e6", "e7", "e8"]),
        text("done"),
    ];
    let (events, _) = run(script).await;
    assert!(reminder_kinds(&events).is_empty());
}

const SAME: &str = "cc: error: unknown flag";

#[tokio::test]
async fn repeated_error_with_different_arguments_is_noted_on_the_third_result() {
    let script = vec![
        calls(&[(
            "c1",
            "bash",
            r#"{"out":"cc: error: unknown flag","exit":1,"n":1}"#,
        )]),
        calls(&[(
            "c2",
            "bash",
            r#"{"out":"cc: error: unknown flag","exit":1,"n":2}"#,
        )]),
        calls(&[(
            "c3",
            "bash",
            r#"{"out":"cc: error: unknown flag","exit":1,"n":3}"#,
        )]),
        calls(&[("c4", "bash", r#"{"exit":0}"#)]),
        text("done"),
    ];
    let (events, h) = run(script).await;
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::RepeatedError]);
    let results = tool_results(&h.provider.requests().pop().unwrap());
    let noted: Vec<_> = results
        .iter()
        .filter(|(_, c)| c.contains("same error although their arguments differed"))
        .map(|(id, c)| (id.as_str(), c.starts_with(SAME)))
        .collect();
    assert_eq!(noted, [("c3", true)]);
}

#[tokio::test]
async fn repeated_error_not_noted_when_errors_differ_or_a_call_succeeds() {
    let script = vec![
        calls(&[("c1", "read", r#"{"error":"File not found: a"}"#)]),
        calls(&[("c2", "read", r#"{"error":"File not found: b"}"#)]),
        calls(&[("c3", "read", r#"{"error":"File not found: c"}"#)]),
        calls(&[("d1", "read", r#"{"error":"boom","n":1}"#)]),
        calls(&[("d2", "read", r#"{"n":2}"#)]),
        calls(&[("d3", "read", r#"{"error":"boom","n":3}"#)]),
        calls(&[("d4", "read", r#"{"error":"boom","n":4}"#)]),
        calls(&[("ok", "read", "{}")]),
        text("done"),
    ];
    let (events, _) = run(script).await;
    assert!(reminder_kinds(&events).is_empty());
}

/// Errors count as the same when their first lines differ only in numbers: bash appends
/// `<exit code N>`, compilers and the edit tool cite line numbers and match counts.
#[tokio::test]
async fn repeated_error_ignores_numbers_and_lines_after_the_first() {
    let bash = |id, line, code| {
        let out = format!("x.c:{line}:5: error: format '%d' expects int\nmore\n<exit code {code}>");
        (id, "bash", json!({ "out": out, "exit": code }).to_string())
    };
    let edit = |id, n| {
        let e = format!(
            "Found multiple matches for oldString. It occurs {n} times.\n\nMatch at line {n}:"
        );
        (id, "edit", json!({ "error": e, "n": n }).to_string())
    };
    let steps = [
        bash("b1", 12, 1),
        bash("b2", 14, 2),
        bash("b3", 140, 1),
        edit("e1", 2),
        edit("e2", 3),
        edit("e3", 10),
    ];
    let mut script: Vec<_> = steps
        .iter()
        .map(|(id, tool, args)| calls(&[(*id, *tool, args.as_str())]))
        .collect();
    script.push(calls(&[("last", "bash", &bash("", 7, 1).2)]));
    script.push(text("done"));
    script.push(text("Stopping: it never compiles."));
    let (events, h) = run(script).await;
    assert_eq!(
        reminder_kinds(&events),
        vec![
            ReminderKind::RepeatedError,
            ReminderKind::RepeatedError,
            ReminderKind::FailedCommand
        ]
    );
    let requests = h.provider.requests();
    let noted: Vec<_> = tool_results(requests.last().unwrap())
        .into_iter()
        .filter(|(_, c)| c.contains("same error although their arguments differed"))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(noted, ["b3", "e3"]);
    // The quoted line is the compiler's, not the trailing `<exit code N>`.
    assert!(matches!(
        requests[requests.len() - 1].messages.last(),
        Some(Message::User { content, .. })
            if content.contains("failed: bash x.c:7:5: error: format '%d' expects int.")
    ));
}

/// One `bash` call with output `out` and exit code `exit`; `n` only makes the arguments differ.
fn bash_exit(id: &str, out: &str, exit: u32, n: u32) -> Reply {
    let args = json!({ "out": out, "exit": exit, "n": n }).to_string();
    calls(&[(id, "bash", args.as_str())])
}

/// A non-zero exit that printed nothing, as `grep` does with no match.
fn silent_exit(id: &str, n: u32) -> Reply {
    bash_exit(id, "(no output)\n<exit code 1>", 1, n)
}

/// T19-003: a non-zero exit with no output is an answer, not a repeated error.
#[tokio::test]
async fn repeated_error_not_noted_for_three_silent_non_zero_exits() {
    let script = vec![
        silent_exit("g1", 1),
        silent_exit("g2", 2),
        silent_exit("g3", 3),
        calls(&[("ok", "bash", r#"{"exit":0}"#)]),
        text("done"),
    ];
    let (events, _) = run(script).await;
    assert!(
        reminder_kinds(&events).is_empty(),
        "{:?}",
        reminder_kinds(&events)
    );
}

/// T19-003: a non-zero exit that printed its error still counts, whatever its exit code.
#[tokio::test]
async fn repeated_error_noted_for_three_non_zero_exits_that_printed_an_error() {
    let grep = |id, n| {
        let out = "grep: missing.txt: No such file or directory\n<exit code 2>";
        bash_exit(id, out, 2, n)
    };
    let script = vec![
        grep("m1", 1),
        grep("m2", 2),
        grep("m3", 3),
        calls(&[("ok", "bash", r#"{"exit":0}"#)]),
        text("done"),
    ];
    let (events, _) = run(script).await;
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::RepeatedError]);
}

/// T19-003: successful results never count, even when their text repeats.
#[tokio::test]
async fn repeated_error_not_noted_for_three_successful_results() {
    let ok = |id, n: u32| {
        calls(&[(
            id,
            "bash",
            &format!(r#"{{"out":"Found 3 matches","n":{n}}}"#),
        )])
    };
    let script = vec![ok("s1", 1), ok("s2", 2), ok("s3", 3), text("done")];
    let (events, _) = run(script).await;
    assert!(reminder_kinds(&events).is_empty());
}
