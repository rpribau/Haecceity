//! Second re-test of the T3-006 and T3-007 fixes (docs/bugs/T5-summary.md). Tests that fail
//! because of a new defect are ignored with their T5 id.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Message, Op, TurnEnd};
use hae_provider::ProviderEvent;
use serde_json::json;

fn shown_text(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn last_user(request: &hae_provider::ChatRequest) -> String {
    request
        .messages
        .iter()
        .rev()
        .find_map(|m| match m {
            Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap()
}

/// T3-007: Esc pressed twice in a row (a common double tap) still ends only the running turn.
#[tokio::test]
async fn double_interrupt_does_not_cancel_the_queued_prompt() {
    let stall = Reply::Stall(vec![ProviderEvent::TextDelta("working".into())]);
    let mut h = Harness::start(vec![stall, text("second answer")], fake_tools(), json!({})).await;
    let first = h
        .turn_with("first", |e| match e {
            AgentEvent::TextDelta { .. } => vec![
                Op::UserInput {
                    text: "second".into(),
                    attachments: Vec::new(),
                },
                Op::Interrupt,
                Op::Interrupt,
            ],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&first), TurnEnd::Interrupted);
    let second = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&second), TurnEnd::Completed, "{second:?}");
    assert_eq!(last_user(&h.provider.requests()[1]), "second");
}

/// T3-006: the last step's answer that only mentions the tag in prose (no markup block) is shown
/// whole. Here everything after an inline `<tool_call>` is cut.
#[tokio::test]
async fn max_steps_prose_mention_of_the_tag_is_kept() {
    let answer =
        "Nemotron emits `<tool_call>` tags for calls. Summary: fixed `from_roman`, tests pass.";
    let script = vec![calls(&[("c1", "echo", r#"{"text":"a"}"#)]), text(answer)];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::MaxSteps);
    assert_eq!(shown_text(&events), answer);
}
