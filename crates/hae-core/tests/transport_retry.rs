//! T17-002: a transport error in the middle of a stream is handled like an idle stream (T15-002).
//! The step is retried with the partial output dropped, unless a tool call of the stream has
//! already arrived, in which case it is not retried.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Message, TurnEnd};
use hae_provider::{ProviderError, ProviderEvent};
use serde_json::json;

const PARTIAL: &str = "Partial plan";
const TRANSPORT: &str = "transport error: error decoding response body";

fn broken(events: Vec<ProviderEvent>) -> Reply {
    Reply::FailAfter(
        events,
        ProviderError::Transport("error decoding response body".into()),
    )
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

#[tokio::test(start_paused = true)]
async fn mid_stream_error_after_partial_reasoning_is_retried_and_its_output_dropped() {
    let script = vec![
        broken(vec![
            ProviderEvent::ReasoningDelta(PARTIAL.into()),
            ProviderEvent::TextDelta("Let me".into()),
        ]),
        calls(&[("c1", "echo", r#"{"text":"file"}"#)]),
        text("done"),
    ];
    let mut h = Harness::start(
        script,
        fake_tools(),
        json!({"provider": {"max_retries": 1}}),
    )
    .await;
    let events = turn_untimed(&mut h, "write the file").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(retries(&events), [(1, TRANSPORT.to_owned())], "{events:?}");

    let requests = h.provider.requests();
    assert_eq!(requests.len(), 3);
    assert!(
        !format!("{:?}", requests[1].messages).contains(PARTIAL),
        "the retry must not see the failed attempt: {:#?}",
        requests[1].messages
    );

    let session = h.store().load(&h.session_id).unwrap();
    let history = format!("{:?}", session.messages);
    assert!(!history.contains(PARTIAL), "{history}");
    assert!(!history.contains("Let me"), "{history}");
    assert_eq!(
        session
            .messages
            .iter()
            .filter(|m| matches!(m, Message::Tool { .. }))
            .count(),
        1,
        "the second attempt's tool call ran: {history}"
    );
}

#[tokio::test(start_paused = true)]
async fn mid_stream_error_after_a_tool_call_is_not_retried() {
    let started = ProviderEvent::ToolCall(call("c1", "echo", r#"{"text":"file"}"#));
    let mut h = Harness::start(
        vec![Reply::FailAfter(
            vec![started],
            ProviderError::Transport("reset".into()),
        )],
        fake_tools(),
        json!({"provider": {"max_retries": 3}}),
    )
    .await;
    let events = turn_untimed(&mut h, "write the file").await;
    assert_eq!(
        finish_reason(&events),
        TurnEnd::Failed {
            message: "transport error: reset".into()
        },
        "{events:?}"
    );
    assert!(retries(&events).is_empty(), "{events:?}");
    assert_eq!(h.provider.requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn mid_stream_error_in_a_later_step_is_retried_after_an_earlier_tool_ran() {
    let script = vec![
        calls(&[("c1", "echo", r#"{"text":"a"}"#)]),
        broken(vec![ProviderEvent::ReasoningDelta(PARTIAL.into())]),
        text("done"),
    ];
    let mut h = Harness::start(
        script,
        fake_tools(),
        json!({"provider": {"max_retries": 1}}),
    )
    .await;
    let events = turn_untimed(&mut h, "go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(retries(&events), [(1, TRANSPORT.to_owned())], "{events:?}");
    assert_eq!(h.provider.requests().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn mid_stream_errors_on_every_attempt_fail_after_the_retry_limit() {
    let script = vec![
        broken(vec![ProviderEvent::TextDelta("one".into())]),
        broken(vec![ProviderEvent::TextDelta("two".into())]),
        text("unused"),
    ];
    let mut h = Harness::start(
        script,
        fake_tools(),
        json!({"provider": {"max_retries": 1}}),
    )
    .await;
    let events = turn_untimed(&mut h, "go").await;
    assert_eq!(
        finish_reason(&events),
        TurnEnd::Failed {
            message: TRANSPORT.into()
        },
        "{events:?}"
    );
    assert_eq!(retries(&events).len(), 1);
    assert_eq!(h.provider.requests().len(), 2);
}
