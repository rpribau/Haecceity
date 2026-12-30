//! The advisory reminder (docs/design/V0.2-ROADMAP.md §B5, `verify.remind`): one
//! `<system-reminder>` when a turn about to end is `unchecked` or `failing` with no declared
//! check, then the turn ends; none with a declared check, for `no_change`, in a subagent, or
//! with the default `remind: false`.
#![cfg(unix)]

mod common;

use common::*;
use hae_core::estimate_tokens;
use hae_protocol::{AgentEvent, Evidence, Message, ReminderKind, TurnEnd};
use hae_provider::ChatRequest;
use serde_json::{Value, json};

fn verdict_reminders(events: &[AgentEvent]) -> usize {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                AgentEvent::Reminder {
                    kind: ReminderKind::Verdict
                }
            )
        })
        .count()
}

fn evidence(events: &[AgentEvent]) -> Evidence {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.evidence),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no verdict in {events:?}"))
}

fn last_user(request: &ChatRequest) -> String {
    match request.messages.last() {
        Some(Message::User { content, .. }) => content.clone(),
        other => panic!("not a user message: {other:?}"),
    }
}

fn config(verify: Value) -> Value {
    json!({"permission": "allow", "verify": verify})
}

const WRITE: (&str, &str, &str) = ("w", "write", r#"{"filePath":"src/lib.rs","content":"x"}"#);

#[tokio::test]
async fn unchecked_gets_one_reminder_then_the_turn_ends() {
    let mut h = Harness::start(
        vec![calls(&[WRITE]), text("done"), text("still done")],
        hae_tools::ToolRegistry::with_builtins(),
        config(json!({"remind": true})),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict_reminders(&events), 1, "{:?}", kinds(&events));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(evidence(&events), Evidence::Unchecked);
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 3);
    let text = last_user(&requests[2]);
    insta::assert_snapshot!("unchecked_reminder", text);
    assert!(estimate_tokens(&text) <= 45, "{}", estimate_tokens(&text));
}

#[tokio::test]
async fn failing_gets_one_reminder_then_the_turn_ends() {
    let mut h = Harness::start(
        vec![
            calls(&[WRITE]),
            // The time a model takes; the write lands in this call's tree delta, not the next one's.
            calls(&[("s", "bash", r#"{"command":"sleep 0.3"}"#)]),
            calls(&[(
                "b",
                "bash",
                r#"{"command":"sh -c 'echo boom >&2; exit 101'"}"#,
            )]),
            text("fixed"),
            // The 0.1 `FailedCommand` reminder asks first.
            text("it fails"),
            text("it still fails"),
        ],
        hae_tools::ToolRegistry::with_builtins(),
        config(json!({"remind": true})),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict_reminders(&events), 1, "{:?}", kinds(&events));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(evidence(&events), Evidence::Failing);
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 6);
    let text = last_user(&requests[5]);
    insta::assert_snapshot!("failing_reminder", text);
    assert!(estimate_tokens(&text) <= 45, "{}", estimate_tokens(&text));
}

/// Both texts with a typical path and program stay within the bound of the V8 row.
#[test]
fn both_texts_are_at_most_45_tokens() {
    let unchecked = "<system-reminder>\nNothing has run since the last change to src/lib.rs. Run the build or the tests now, or end the turn and say it is unchecked.\n</system-reminder>";
    let failing = "<system-reminder>\nThe last command after your last change failed: `cargo` exited 101. Fix it, or end the turn and say it fails.\n</system-reminder>";
    for text in [unchecked, failing] {
        assert!(estimate_tokens(text) <= 45, "{text}");
    }
}

#[tokio::test]
async fn no_reminder_with_a_declared_check() {
    let mut h = Harness::start(
        vec![calls(&[WRITE]), text("done"), text("unused")],
        hae_tools::ToolRegistry::with_builtins(),
        config(json!({"remind": true, "command": "exit 1"})),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict_reminders(&events), 0);
    assert_eq!(evidence(&events), Evidence::Failing);
    assert_eq!(h.provider.requests().len(), 2);
}

#[tokio::test]
async fn no_reminder_for_no_change() {
    let mut h = Harness::start(
        vec![text("nothing to do"), text("unused")],
        hae_tools::ToolRegistry::with_builtins(),
        config(json!({"remind": true})),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict_reminders(&events), 0);
    assert_eq!(evidence(&events), Evidence::NoChange);
    assert_eq!(h.provider.requests().len(), 1);
}

#[tokio::test]
async fn no_reminder_by_default() {
    let mut h = Harness::start(
        vec![calls(&[WRITE]), text("done"), text("unused")],
        hae_tools::ToolRegistry::with_builtins(),
        config(json!({})),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict_reminders(&events), 0);
    assert_eq!(evidence(&events), Evidence::Unchecked);
    assert_eq!(h.provider.requests().len(), 2);
}

/// The child of a `task` call gets no reminder; the parent, whose turn counts the child's
/// change, gets its one.
#[tokio::test]
async fn a_subagent_gets_no_reminder() {
    let task =
        json!({"description": "Edit", "subagent_type": "scout", "prompt": "Edit it in this project."}).to_string();
    let mut h = Harness::start(
        vec![
            calls(&[("t", "task", &task)]),
            calls(&[WRITE]),
            text("child done"),
            text("parent done"),
            text("parent still done"),
        ],
        hae_tools::ToolRegistry::with_builtins(),
        json!({
            "permission": "allow",
            "verify": {"remind": true},
            "agent": {"scout": {"mode": "subagent", "description": "Edits."}},
        }),
    )
    .await;
    let events = h.turn("go").await;
    let child = events
        .iter()
        .filter(|e| {
            matches!(e, AgentEvent::Subagent { event, .. }
                if matches!(**event, AgentEvent::Reminder { kind: ReminderKind::Verdict }))
        })
        .count();
    assert_eq!(child, 0, "{:?}", kinds(&events));
    assert_eq!(verdict_reminders(&events), 1, "{:?}", kinds(&events));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}
