//! T17-001: a rate-limited request is waited out. `Retry-After` is waited for (at most 120 s per
//! wait), other rate-limit retries follow the backoff, and the waiting stops once a request has
//! spent 15 minutes on rate limits. The clock is paused, so the waits cost no real time.

mod common;

use std::time::Duration;

use common::*;
use hae_protocol::{AgentEvent, Op, TurnEnd};
use hae_provider::ProviderError;
use serde_json::json;

fn rate_limited(retry_after: Option<Duration>) -> Reply {
    Reply::Error(ProviderError::RateLimited {
        message: "Too Many Requests".into(),
        retry_after,
    })
}

/// `(attempt, delay_ms)` of each `Retrying` event.
fn retries(events: &[AgentEvent]) -> Vec<(u32, u64)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Retrying {
                attempt, delay_ms, ..
            } => Some((*attempt, *delay_ms)),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn retry_after_is_waited_for_then_the_request_succeeds() {
    let script = vec![rate_limited(Some(Duration::from_secs(7))), text("ok")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let start = tokio::time::Instant::now();
    let events = turn_untimed(&mut h, "hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(retries(&events), [(1, 7_000)]);
    assert_eq!(start.elapsed(), Duration::from_secs(7));
}

#[tokio::test(start_paused = true)]
async fn retry_after_above_the_cap_is_waited_for_120_seconds() {
    let script = vec![rate_limited(Some(Duration::from_secs(600))), text("ok")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let start = tokio::time::Instant::now();
    let events = turn_untimed(&mut h, "hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(retries(&events), [(1, 120_000)]);
    assert_eq!(start.elapsed(), Duration::from_secs(120));
}

#[tokio::test(start_paused = true)]
async fn rate_limits_longer_than_the_attempt_limit_are_waited_out() {
    // `max_retries` is 2 here; five rate limits in a row still succeed.
    let mut script: Vec<Reply> = (0..5).map(|_| rate_limited(None)).collect();
    script.push(text("ok"));
    let mut h = Harness::start(
        script,
        fake_tools(),
        json!({"provider": {"max_retries": 2}}),
    )
    .await;
    let events = turn_untimed(&mut h, "hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    let retries = retries(&events);
    assert_eq!(
        retries.iter().map(|r| r.0).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    // Backoff: 2 s, 4 s, 8 s, 16 s, then the 30 s cap.
    assert!((2_000..=2_500).contains(&retries[0].1), "{retries:?}");
    assert_eq!(retries[4].1, 30_000, "{retries:?}");
    assert_eq!(h.provider.requests().len(), 6);
}

#[tokio::test(start_paused = true)]
async fn a_rate_limit_that_never_stops_fails_after_the_budget() {
    let script: Vec<Reply> = (0..100).map(|_| rate_limited(None)).collect();
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let start = tokio::time::Instant::now();
    let events = turn_untimed(&mut h, "hi").await;
    let TurnEnd::Failed { message } = finish_reason(&events) else {
        panic!("expected a failed turn: {events:?}");
    };
    assert_eq!(message, "rate limited: Too Many Requests (waited 900 s)");
    assert_eq!(start.elapsed(), Duration::from_secs(15 * 60));
    let waited: u64 = retries(&events).iter().map(|r| r.1).sum();
    assert_eq!(waited, 15 * 60 * 1_000);
    assert!(h.provider.requests().len() < 100, "stopped by the budget");
}

#[tokio::test(start_paused = true)]
async fn other_retryable_errors_keep_the_attempt_limit() {
    let server_error = || {
        Reply::Error(ProviderError::Server {
            status: 500,
            message: "boom".into(),
        })
    };
    let script = vec![
        server_error(),
        server_error(),
        server_error(),
        text("unused"),
    ];
    let mut h = Harness::start(
        script,
        fake_tools(),
        json!({"provider": {"max_retries": 2}}),
    )
    .await;
    let events = turn_untimed(&mut h, "hi").await;
    assert_eq!(
        finish_reason(&events),
        TurnEnd::Failed {
            message: "server error (500): boom".into()
        },
        "{events:?}"
    );
    assert_eq!(retries(&events).len(), 2);
    assert_eq!(h.provider.requests().len(), 3);
}

/// The wait is cancellable like the backoff it replaces: an interrupt ends the turn at once.
#[tokio::test(start_paused = true)]
async fn interrupt_during_a_rate_limit_wait_ends_the_turn() {
    let script = vec![rate_limited(Some(Duration::from_secs(120))), text("unused")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h
        .turn_with("hi", |e| match e {
            AgentEvent::Retrying { .. } => vec![Op::Interrupt],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted, "{events:?}");
    assert_eq!(h.provider.requests().len(), 1);
}
