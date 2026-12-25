//! ST6a (SETTINGS-UI.md §9.1 "Thinking"): Settings › Models › "Thinking for new chats" writes
//! `models.<the model>.enable_thinking` and `.reasoning_budget` together, as `/effort`'s levels:
//! Off is `false` with no budget; Low and Medium are `true` with 1024 and 4096; High is `true`
//! with no budget; Extra high and Max are their budgets. §20 left open whether a new chat starts
//! at exactly that level for every kind of model: this is that check.

mod common;

use common::*;
use hae_provider::Effort;
use serde_json::{Value, json};

const NEMOTRON: &str = "nvidia/nemotron-3-ultra-550b-a55b";
/// An effort-kind model (`reasoning_effort`); its levels are off, low, medium and high.
const EFFORT: &str = "openai/gpt-5";

/// The first request of a new chat whose model has `entry` in the person's `models`.
async fn first_request(model: &str, entry: Value) -> hae_provider::ReasoningRequest {
    let config = json!({ "model": model, "models": { model: entry } });
    let mut h = Harness::start(vec![text("hi")], fake_tools(), config).await;
    h.turn("hello").await;
    h.provider.requests()[0].reasoning.clone()
}

#[tokio::test]
async fn nemotron_starts_at_each_level() {
    let off = first_request(NEMOTRON, json!({ "enable_thinking": false })).await;
    assert_eq!(off.on, Some(false));
    for budget in [1024, 4096] {
        let r = first_request(
            NEMOTRON,
            json!({ "enable_thinking": true, "reasoning_budget": budget }),
        )
        .await;
        assert_eq!((r.on, r.budget), (Some(true), Some(budget)), "{budget}");
    }
    let high = first_request(NEMOTRON, json!({ "enable_thinking": true })).await;
    assert_eq!((high.on, high.budget), (Some(true), None));
}

#[tokio::test]
async fn an_effort_model_starts_at_each_level() {
    let cases = [
        (
            json!({ "enable_thinking": true, "reasoning_budget": 1024 }),
            Some(Effort::Low),
        ),
        (
            json!({ "enable_thinking": true, "reasoning_budget": 4096 }),
            Some(Effort::Medium),
        ),
        (json!({ "enable_thinking": true }), Some(Effort::High)),
        // Off sends no effort here, as `/effort off` does (only OpenRouter and some profiles take `none`).
        (json!({ "enable_thinking": false }), None),
    ];
    for (entry, effort) in cases {
        let r = first_request(EFFORT, entry.clone()).await;
        assert_eq!(r.effort, effort, "{entry}");
    }
}
