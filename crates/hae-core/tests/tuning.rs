//! Nemotron tuning round 1 (docs/eval/baseline.md, recommendations 3, 5 and 8) and T6-001
//! (empty answers and pseudo tool-call markup).

mod common;

use common::*;
use hae_protocol::{AgentEvent, FinishReason, Message, Op, PermissionReply, ReminderKind, TurnEnd};
use hae_provider::ProviderEvent;
use serde_json::json;

const REMINDER: &str = "You described a next step but did not call a tool.";
const MARKUP: &str = "<execute_bash>\nls -R\n</execute_bash>";
const LIGHTNING: &str = "nvidia/nemotron-3.5-lightning-30b-a3b";

fn reminders(messages: &[Message]) -> usize {
    messages
        .iter()
        .filter(|m| matches!(m, Message::User { content, .. } if content.contains(REMINDER)))
        .count()
}

#[tokio::test]
async fn announced_intent_gets_one_reminder_then_the_turn_ends() {
    let script = vec![text("Let me read the file."), text("Let me read the file.")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("fix it").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let requests = h.provider.requests();
    assert_eq!(
        requests.len(),
        2,
        "one reminder, then the second answer ends the turn"
    );
    assert_eq!(reminders(&requests[0].messages), 0);
    assert_eq!(reminders(&requests[1].messages), 1);
    assert!(matches!(
        requests[1].messages.last(),
        Some(Message::User { content, .. }) if content.starts_with("<system-reminder>")
    ));
}

#[tokio::test]
async fn announced_intent_then_tool_call_continues_the_turn() {
    let script = vec![
        text("I will run the tests."),
        calls(&[("c1", "echo", r#"{"text":"ok"}"#)]),
        text("Done."),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 3);
}

#[tokio::test]
async fn a_final_answer_gets_no_reminder() {
    let mut h = Harness::start(vec![text("All tests pass.")], fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 1);
}

#[tokio::test]
async fn interleaved_identical_failures_trip_the_doom_loop_guard() {
    // `{}` misses echo's required `text`, so it fails every time.
    let bad = "{}";
    let script = vec![
        calls(&[("c1", "echo", bad)]),
        calls(&[("c2", "echo", r#"{"text":"a"}"#)]),
        calls(&[("c3", "echo", bad)]),
        calls(&[("c4", "echo", r#"{"text":"b"}"#)]),
        calls(&[("c5", "echo", bad)]),
        text("Changed approach."),
    ];
    let feedback = "change your approach";
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h
        .turn_with("loop", |e| match e {
            AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject {
                    feedback: Some(feedback.into()),
                },
            }],
            _ => vec![],
        })
        .await;
    let asks: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].permission, "doom_loop");
    assert_eq!(asks[0].tool_call_id.as_deref(), Some("c5"));
    assert_eq!(asks[0].metadata["failures"], 2);
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let last = h.provider.requests().pop().unwrap();
    assert_eq!(
        tool_results(&last).last(),
        Some(&("c5".to_owned(), feedback.to_owned()))
    );
}

#[tokio::test]
async fn interleaved_identical_successes_do_not_trip_the_guard() {
    let same = r#"{"text":"x"}"#;
    let script = vec![
        calls(&[("c1", "echo", same)]),
        calls(&[("c2", "echo", r#"{"text":"y"}"#)]),
        calls(&[("c3", "echo", same)]),
        calls(&[("c4", "echo", r#"{"text":"y"}"#)]),
        calls(&[("c5", "echo", same)]),
        text("done"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::PermissionRequested { .. }))
    );
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}

async fn budget(config: serde_json::Value) -> Option<u32> {
    let mut h = Harness::start(vec![text("ok")], fake_tools(), config).await;
    h.turn("hi").await;
    h.provider.requests()[0].reasoning.budget
}

#[tokio::test]
async fn lightning_has_no_default_reasoning_budget_but_config_sets_one() {
    // Tuning round 1 A/B: no budget beat 2048 (docs/eval/tuning1-ab.md).
    assert_eq!(budget(json!({ "model": LIGHTNING })).await, None);
    assert_eq!(budget(json!({})).await, None, "Ultra (default) has none");
    let ov = json!({ "model": LIGHTNING, "models": { LIGHTNING: { "reasoning_budget": 512 } } });
    assert_eq!(budget(ov).await, Some(512));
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

#[tokio::test]
async fn empty_answer_gets_one_reminder_and_the_loop_continues() {
    let script = vec![
        text(""),
        calls(&[("c1", "echo", r#"{"text":"a"}"#)]),
        text("done"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let requests = h.provider.requests();
    assert_eq!(
        requests.len(),
        3,
        "reminder, then the tool call, then the answer"
    );
    assert!(matches!(
        requests[1].messages.last(),
        Some(Message::User { content, .. }) if content.contains("was empty")
    ));
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::EmptyAnswer]);
}

#[tokio::test]
async fn thought_only_step_is_an_empty_answer() {
    // The provider routes a `<|channel>thought … <channel|>` block to reasoning (T9-002), so the
    // step has no content. It gets the empty-answer reminder like any other empty step.
    let thought_only = Reply::Events(vec![
        ProviderEvent::ReasoningDelta("\nThe user wants a tool.".into()),
        ProviderEvent::Finish(FinishReason::Stop),
    ]);
    let script = vec![
        thought_only,
        calls(&[("c1", "echo", r#"{"text":"a"}"#)]),
        text("done"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::EmptyAnswer]);
}

#[tokio::test]
async fn markup_answer_gets_the_function_calling_reminder() {
    let script = vec![text(MARKUP), text("done")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 2);
    assert!(matches!(
        requests[1].messages.last(),
        Some(Message::User { content, .. })
            if content.contains("function-calling interface") && content.contains("not as text")
    ));
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::Markup]);
}

#[tokio::test]
async fn second_markup_answer_ends_the_turn() {
    let script = vec![text(MARKUP), text(MARKUP), text("never reached")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 2, "one reminder per turn");
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::Markup]);
}

#[tokio::test]
async fn one_reminder_per_turn_across_kinds() {
    let script = vec![text(""), text(MARKUP)];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 2);
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::EmptyAnswer]);
}

#[tokio::test]
async fn normal_final_answer_emits_no_reminder_event() {
    let answer = "Nemotron emits `<tool_call>` tags. All tests pass.";
    let mut h = Harness::start(vec![text(answer)], fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 1);
    assert!(reminder_kinds(&events).is_empty());
}

#[tokio::test]
async fn announced_intent_emits_a_reminder_event() {
    let script = vec![text("Let me read the file."), text("Done.")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(reminder_kinds(&events), vec![ReminderKind::AnnouncedIntent]);
}
