//! T15-002: a stream that goes idle is a transient transport failure. The step is retried with
//! the partial output of the stalled attempt dropped, and a stall in a stream that already
//! carries a tool call is not retried.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Message, TurnEnd};
use hae_provider::ProviderEvent;
use serde_json::json;

const PARTIAL: &str = "Let me create the file:";

fn config(max_retries: u32) -> serde_json::Value {
    json!({"provider": {"max_retries": max_retries}})
}

fn idle_message() -> String {
    format!("stream idle for {IDLE_MS} ms")
}

/// `(attempt, message)` of each `Retrying` event.
fn retries(events: &[AgentEvent]) -> Vec<(u32, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Retrying {
                attempt, message, ..
            } => Some((*attempt, message.clone())),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn stalled_stream_is_retried_and_its_partial_text_is_dropped() {
    let stall = Reply::IdleAfter(vec![ProviderEvent::TextDelta(PARTIAL.into())]);
    let script = vec![
        stall,
        calls(&[("c1", "echo", r#"{"text":"file"}"#)]),
        text("done"),
    ];
    let mut h = Harness::start(script, fake_tools(), config(1)).await;
    let events = h.turn("write the file").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(retries(&events), [(1, idle_message())], "{events:?}");

    let requests = h.provider.requests();
    assert_eq!(requests.len(), 3);
    assert!(
        !format!("{:?}", requests[1].messages).contains(PARTIAL),
        "the retry must not see the stalled attempt: {:#?}",
        requests[1].messages
    );

    let session = h.store().load(&h.session_id).unwrap();
    assert!(
        !session.messages.iter().any(|m| matches!(
            m,
            Message::Assistant { content: Some(c), .. } if c.contains(PARTIAL)
        )),
        "{:#?}",
        session.messages
    );
    assert_eq!(
        session
            .messages
            .iter()
            .filter(|m| matches!(m, Message::Tool { .. }))
            .count(),
        1,
        "the second attempt's tool call ran: {:#?}",
        session.messages
    );
}

#[tokio::test]
async fn stream_stalled_on_every_attempt_fails_after_the_retry_limit() {
    let stall = || Reply::IdleAfter(vec![ProviderEvent::TextDelta(PARTIAL.into())]);
    let mut h = Harness::start(vec![stall(), stall(), stall()], fake_tools(), config(1)).await;
    let events = h.turn("write the file").await;
    assert_eq!(
        finish_reason(&events),
        TurnEnd::Failed {
            message: idle_message()
        },
        "{events:?}"
    );
    assert_eq!(retries(&events).len(), 1, "{events:?}");
    assert_eq!(h.provider.requests().len(), 2);
}

#[tokio::test]
async fn stall_after_a_tool_call_in_the_same_stream_is_not_retried() {
    let call = ProviderEvent::ToolCall(call("c1", "echo", r#"{"text":"a"}"#));
    let script = vec![Reply::IdleAfter(vec![call]), text("never sent")];
    let mut h = Harness::start(script, fake_tools(), config(1)).await;
    let events = h.turn("go").await;
    assert_eq!(
        finish_reason(&events),
        TurnEnd::Failed {
            message: idle_message()
        },
        "{events:?}"
    );
    assert!(retries(&events).is_empty(), "{events:?}");
    assert_eq!(h.provider.requests().len(), 1);
}

#[tokio::test]
async fn stall_in_a_later_step_is_retried_after_an_earlier_tool_ran() {
    let script = vec![
        calls(&[("c1", "echo", r#"{"text":"a"}"#)]),
        Reply::IdleAfter(vec![ProviderEvent::TextDelta(PARTIAL.into())]),
        text("done"),
    ];
    let mut h = Harness::start(script, fake_tools(), config(1)).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(retries(&events).len(), 1, "{events:?}");
    assert_eq!(h.provider.requests().len(), 3);
}
