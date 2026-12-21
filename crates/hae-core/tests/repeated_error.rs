//! T21-002: `repeated_error` keys on the line that names the error. Three different Python
//! exceptions are not one error; the same exception three times is.

mod common;

use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_protocol::{AgentEvent, ReminderKind, ToolDefinition, TurnEnd};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

/// A stand-in for `bash`: returns `out` with `exit` in the metadata, as `bash` does.
struct Bash;

impl Tool for Bash {
    fn name(&self) -> &str {
        "bash"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "bash".into(),
            description: "fake bash".into(),
            parameters: json!({"type": "object"}),
        }
    }

    fn execute(&self, args: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            Ok(ToolOutput {
                title: "bash".into(),
                output: args["out"].as_str().unwrap_or("ok").to_owned(),
                metadata: json!({ "exit": args["exit"] }),
            })
        })
    }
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

/// What `bash` shows for a failed `python3 solve.py`: the traceback, then the exit code.
fn traceback(line: u32, exception: &str) -> String {
    format!(
        "Traceback (most recent call last):\n  File \"/app/solve.py\", line {line}, in <module>\n    main()\n{exception}\n<exit code 1>"
    )
}

fn failure(id: &str, out: String) -> Reply {
    let args = json!({"out": out, "exit": 1}).to_string();
    calls(&[(id, "bash", args.as_str())])
}

/// The three bash calls end with a passing one, so the final text carries no failure reminder.
async fn run(failures: Vec<Reply>) -> Vec<AgentEvent> {
    let mut script = failures;
    script.push(calls(&[("ok", "bash", r#"{"exit":0}"#)]));
    script.push(text("done"));
    let mut h = Harness::start(script, registry(vec![Arc::new(Bash)]), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    events
}

#[tokio::test]
async fn three_different_python_exceptions_are_not_a_repeated_error() {
    let events = run(vec![
        failure(
            "p1",
            traceback(
                12,
                "AttributeError: module 'chess' has no attribute 'piece'",
            ),
        ),
        failure(
            "p2",
            traceback(
                14,
                "TypeError: BaseBoard.pieces() missing 1 required positional argument",
            ),
        ),
        failure(
            "p3",
            traceback(
                20,
                "AttributeError: type object 'bool' has no attribute 'WHITE'",
            ),
        ),
    ])
    .await;
    assert!(
        reminder_kinds(&events).is_empty(),
        "{:?}",
        reminder_kinds(&events)
    );
}

#[tokio::test]
async fn the_same_python_exception_three_times_is_a_repeated_error() {
    let exception = "AttributeError: module 'chess' has no attribute 'piece'";
    let events = run(vec![
        failure("p1", traceback(12, exception)),
        failure("p2", traceback(14, exception)),
        failure("p3", traceback(20, exception)),
    ])
    .await;
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::RepeatedError]);
}
