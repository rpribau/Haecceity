//! PV0 (docs/research/providers.md §5): no model id is refused, an unknown model gets only the
//! fields every OpenAI-compatible server accepts, and a parameter the server rejects is dropped
//! after one retry with one notice.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, TurnEnd};
use hae_provider::ProviderError;
use serde_json::json;

/// No built-in profile and not in the models.dev snapshot: a truly unknown model (PV2).
const OTHER: &str = "acme/unlisted-chat-1";

fn rejected(names: &[&str]) -> Reply {
    let list = names
        .iter()
        .map(|n| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(", ");
    Reply::Error(ProviderError::UnsupportedParam {
        names: names.iter().map(|n| n.to_string()).collect(),
        message: format!("Validation: Unsupported parameter(s): {list}"),
    })
}

fn retry_messages(events: &[AgentEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Retrying { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn unknown_model_runs_with_safe_defaults() {
    let mut h = Harness::start(vec![text("hi")], fake_tools(), json!({"model": OTHER})).await;
    let events = h.turn("hello").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    let window = events.iter().find_map(|e| match e {
        AgentEvent::UsageUpdated { context_window, .. } => Some(*context_window),
        _ => None,
    });
    assert_eq!(window, Some(128_000));
    let req = &h.provider.requests()[0];
    assert_eq!(req.model, OTHER);
    assert_eq!(req.max_tokens, Some(16_384));
    assert_eq!(
        (
            req.reasoning.on,
            req.reasoning.budget,
            req.temperature,
            req.top_p,
            req.parallel_tool_calls
        ),
        (None, None, None, None, None),
        "no thinking field, no sampling, no parallel_tool_calls for an unknown model"
    );
}

#[tokio::test]
async fn unknown_model_overrides_are_sent() {
    let config = json!({
        "model": OTHER,
        "models": {OTHER: {"context_window": 32_000, "enable_thinking": false}},
    });
    let mut h = Harness::start(vec![text("hi")], fake_tools(), config).await;
    h.turn("hello").await;
    let req = &h.provider.requests()[0];
    // A quarter of the window, below the 16 384 default.
    assert_eq!(req.max_tokens, Some(8_000));
    assert_eq!(req.reasoning.on, Some(false));
}

#[tokio::test]
async fn any_model_can_be_picked() {
    let mut h = Harness::start(vec![text("hi")], fake_tools(), json!({})).await;
    h.send(Op::SetModel {
        model: "meta/llama-3.3-70b-instruct".into(),
        thinking: None,
        reasoning_budget: None,
    })
    .await;
    let events = h.turn("hello").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "{events:?}"
    );
    assert_eq!(
        h.provider.requests()[0].model,
        "meta/llama-3.3-70b-instruct"
    );
}

#[tokio::test(start_paused = true)]
async fn rejected_parameter_is_dropped_once_and_remembered() {
    let config = json!({"model": OTHER, "models": {OTHER: {"top_k": 40, "options": {"seed": 7}}}});
    let script = vec![rejected(&["top_k"]), text("one"), text("two")];
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = turn_untimed(&mut h, "first").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    let notices = retry_messages(&events);
    assert_eq!(notices.len(), 1, "{events:?}");
    assert!(
        notices[0].contains("retrying without `top_k`"),
        "{}",
        notices[0]
    );
    let events = turn_untimed(&mut h, "second").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert!(retry_messages(&events).is_empty(), "one notice per session");

    let requests = h.provider.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].top_k, Some(40));
    assert_eq!(requests[1].top_k, None);
    assert_eq!(requests[2].top_k, None, "remembered for the session");
    // Only the named field goes.
    assert!(
        requests
            .iter()
            .all(|r| r.extra.get("seed") == Some(&json!(7)))
    );
}

#[tokio::test(start_paused = true)]
async fn rejection_of_a_field_not_sent_fails_without_a_loop() {
    let config = json!({"model": OTHER, "models": {OTHER: {"top_k": 40}}});
    let script = vec![rejected(&["top_k"]), rejected(&["top_k", "logprobs"])];
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = turn_untimed(&mut h, "go").await;
    match finish_reason(&events) {
        TurnEnd::Failed { message } => assert!(message.contains("logprobs"), "{message}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(h.provider.requests().len(), 2);
}
