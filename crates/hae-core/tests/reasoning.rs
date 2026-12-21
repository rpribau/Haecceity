//! PV3 (docs/research/providers.md §4.6): the session's thinking level reaches each model in its
//! own reasoning kind; the picker's `low`/`medium` budgets are the effort words.

mod common;

use common::*;
use hae_protocol::Op;
use hae_provider::{Effort, ReasoningKind, ReasoningRequest};
use serde_json::json;

async fn sent(
    model: &str,
    level: Option<(bool, Option<u32>)>,
    config: serde_json::Value,
) -> ReasoningRequest {
    let mut config = config;
    config["model"] = json!(model);
    let mut h = Harness::start(vec![text("ok")], fake_tools(), config).await;
    if let Some((thinking, budget)) = level {
        h.send(Op::SetModel {
            model: model.into(),
            thinking: Some(thinking),
            reasoning_budget: budget,
        })
        .await;
    }
    h.turn("go").await;
    h.provider.requests()[0].reasoning.clone()
}

#[tokio::test]
async fn each_kind_gets_the_level_in_its_own_form() {
    // OpenAI reasoning model (models.dev): `reasoning_effort`, `high` by default.
    let r = sent("openai/gpt-5", None, json!({})).await;
    assert_eq!(
        (r.kind, r.effort),
        (ReasoningKind::Effort, Some(Effort::High))
    );
    let r = sent("openai/gpt-5", Some((true, Some(1024))), json!({})).await;
    assert_eq!(r.effort, Some(Effort::Low));
    let r = sent("openai/gpt-5", Some((true, Some(4096))), json!({})).await;
    assert_eq!(r.effort, Some(Effort::Medium));
    // Off sends nothing unless the model is known to accept `none`.
    let r = sent("openai/gpt-5", Some((false, None)), json!({})).await;
    assert_eq!(r.effort, None);
    // OpenRouter: the reasoning object, `none` when off.
    let r = sent(
        "openrouter/acme/r1",
        Some((false, None)),
        json!({"models": {"openrouter/acme/r1": {"reasoning": "openrouter"}}}),
    )
    .await;
    assert_eq!(
        (r.kind, r.effort),
        (ReasoningKind::OpenRouter, Some(Effort::None))
    );
    // Anthropic: adaptive thinking on, disabled off (rendered by `anthropic.rs`).
    let r = sent("anthropic/claude-haiku-4-5", None, json!({})).await;
    assert_eq!(
        (r.kind, r.on, r.budget),
        (ReasoningKind::Anthropic, Some(true), None)
    );
    let r = sent("anthropic/claude-haiku-4-5", Some((false, None)), json!({})).await;
    assert_eq!(r.on, Some(false));
    // MiniMax on NVIDIA: the toggle, never a budget.
    let r = sent("minimaxai/minimax-m3.1-flash", None, json!({})).await;
    assert_eq!(
        (r.kind, r.on, r.budget),
        (ReasoningKind::Toggle, Some(true), None)
    );
    // Nemotron: unchanged (toggle and verified budget).
    let r = sent(
        "nvidia/nemotron-3-ultra-550b-a55b",
        Some((true, Some(1024))),
        json!({}),
    )
    .await;
    assert_eq!(
        (r.kind, r.on, r.budget),
        (ReasoningKind::Nemotron, Some(true), Some(1024))
    );
    // An unknown model: nothing; `<think>` tags when the user says so.
    let r = sent(
        "ollama/qwen3:8b",
        None,
        json!({"models": {"qwen3:8b": {"think_tags": true}}}),
    )
    .await;
    assert_eq!(
        (r.kind, r.on, r.effort, r.think_tags),
        (ReasoningKind::None, None, None, true)
    );
}

/// UIB1: Claude Code's `xhigh` and `max` reach the request on the routes that take them; a model
/// without them refuses the level and keeps its own (`high`).
#[tokio::test]
async fn xhigh_and_max_only_where_the_model_takes_them() {
    let r = sent(
        "claude-subscription/opus",
        Some((true, Some(16_384))),
        json!({}),
    )
    .await;
    assert_eq!(
        (r.kind, r.effort),
        (ReasoningKind::Effort, Some(Effort::XHigh))
    );
    let r = sent(
        "claude-subscription/opus",
        Some((true, Some(32_768))),
        json!({}),
    )
    .await;
    assert_eq!(r.effort, Some(Effort::Max));
    let r = sent("openai/gpt-5", Some((true, Some(32_768))), json!({})).await;
    assert_eq!(r.effort, Some(Effort::High));
    let r = sent(
        "claude-subscription/claude-haiku-4-5",
        Some((true, Some(16_384))),
        json!({}),
    )
    .await;
    assert_eq!(r.effort, Some(Effort::High));
}
