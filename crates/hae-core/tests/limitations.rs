//! Declared engine limitations, checked against what the user saw.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Message, Op, TurnEnd};
use hae_provider::ProviderEvent;
use serde_json::json;

/// T1-009: text streamed before an interrupt is shown to the user but dropped from the
/// history, so the next turn's model never sees what it already said.
#[tokio::test]
async fn interrupt_keeps_the_partial_answer_in_history() {
    let stall = Reply::Stall(vec![ProviderEvent::TextDelta(
        "Step 1: delete the build dir".into(),
    )]);
    let mut h = Harness::start(vec![stall, text("ok")], fake_tools(), json!({})).await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::TextDelta { .. } => vec![Op::Interrupt],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    h.turn("why did you stop?").await;
    let second = &h.provider.requests()[1];
    assert!(
        second.messages.iter().any(|m| matches!(
            m,
            Message::Assistant { content: Some(c), .. } if c.contains("Step 1: delete the build dir")
        )),
        "{:#?}",
        second.messages
    );
}

#[tokio::test]
async fn interrupted_turn_leaves_a_valid_history() {
    let stall = Reply::Stall(vec![ProviderEvent::TextDelta("partial".into())]);
    let mut h = Harness::start(vec![stall, text("ok")], fake_tools(), json!({})).await;
    h.turn_with("go", |e| match e {
        AgentEvent::TextDelta { .. } => vec![Op::Interrupt],
        _ => vec![],
    })
    .await;
    assert_eq!(finish_reason(&h.turn("again").await), TurnEnd::Completed);
    let session = h.store().load(&h.session_id).unwrap();
    // every assistant tool call has its tool result
    let calls: usize = session
        .messages
        .iter()
        .map(|m| match m {
            Message::Assistant { tool_calls, .. } => tool_calls.len(),
            _ => 0,
        })
        .sum();
    let results = session
        .messages
        .iter()
        .filter(|m| matches!(m, Message::Tool { .. }))
        .count();
    assert_eq!(calls, results);
}
