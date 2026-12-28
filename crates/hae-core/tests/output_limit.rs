//! T19-001: a reply cut off at the output limit (finish reason `length`) is never a completed turn.
//! The text so far is kept and the model is asked to continue, at most 3 cut-off steps in a row;
//! a tool call cut off that way does not run.

mod common;

use common::*;
use hae_protocol::{AgentEvent, FinishReason, Message, ReminderKind, TurnEnd};
use hae_provider::ProviderEvent;
use serde_json::json;

/// A reply that stops at the output limit with `text`.
fn cut_off(text: &str) -> Reply {
    Reply::Events(vec![
        ProviderEvent::TextDelta(text.into()),
        ProviderEvent::Usage(usage(16_384)),
        ProviderEvent::Finish(FinishReason::Length),
    ])
}

#[tokio::test]
async fn cut_off_text_is_kept_the_model_continues_and_the_turn_completes() {
    let script = vec![cut_off("The answer is"), text(" 42.")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 2);
    let next = &requests[1].messages;
    assert!(
        next.iter().any(|m| matches!(
            m,
            Message::Assistant { content: Some(c), tool_calls, .. }
                if c == "The answer is" && tool_calls.is_empty()
        )),
        "the cut-off text is kept in the history: {next:?}"
    );
    assert!(
        matches!(next.last(), Some(Message::User { content, .. }) if content.contains("cut off at the output limit")),
        "the continuation message follows it: {next:?}"
    );
    assert_eq!(
        kinds(&events)
            .iter()
            .filter(|k| *k == "step_started")
            .count(),
        2
    );
}

#[tokio::test]
async fn three_cut_off_steps_in_a_row_end_the_turn_failed_not_completed() {
    let script = vec![
        cut_off("a"),
        cut_off("b"),
        cut_off("c"),
        text("never asked"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    match finish_reason(&events) {
        TurnEnd::Failed { message } => {
            assert!(message.contains("output limit"), "{message}");
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    assert_eq!(h.provider.requests().len(), 3, "no fourth request");
}

#[tokio::test]
async fn a_step_that_finishes_resets_the_cut_off_count() {
    let script = vec![
        cut_off("a"),
        cut_off("b"),
        calls(&[("e1", "echo", r#"{"text":"x"}"#)]),
        cut_off("c"),
        cut_off("d"),
        text("done"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 6);
}

#[tokio::test]
async fn a_tool_call_cut_off_at_the_limit_does_not_run() {
    let cut = calls_with(&[("c1", "echo", r#"{"text":"x"}"#)], FinishReason::Length);
    let mut h = Harness::start(vec![cut, text("ok")], fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(
        kinds(&events).iter().all(|k| k != "tool_call_started"),
        "the cut-off call was executed"
    );
    let requests = h.provider.requests();
    assert!(tool_results(&requests[1]).is_empty());
    assert!(requests[1].messages.iter().any(|m| matches!(
        m,
        Message::Assistant { tool_calls, .. } if tool_calls.is_empty()
    )));
}

#[tokio::test]
async fn a_cut_off_step_on_the_last_step_fails_the_turn() {
    let config = json!({"agent": {"build": {"steps": 1}}});
    let mut h = Harness::start(vec![cut_off("partial")], fake_tools(), config).await;
    let events = h.turn("hi").await;
    match finish_reason(&events) {
        TurnEnd::Failed { message } => assert!(message.contains("output limit"), "{message}"),
        other => panic!("expected Failed, got {other:?}"),
    }
}

/// T21-003: the continuation after a cut-off reply is a reminder, and the event stream says so.
#[tokio::test]
async fn a_cut_off_continuation_emits_a_cut_off_reminder() {
    let script = vec![cut_off("The answer is"), text(" 42.")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    let reminders: Vec<ReminderKind> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Reminder { kind } => Some(*kind),
            _ => None,
        })
        .collect();
    assert_eq!(reminders, vec![ReminderKind::CutOff]);
}
