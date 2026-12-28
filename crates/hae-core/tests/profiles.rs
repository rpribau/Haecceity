//! PV2 (docs/research/providers.md §4.4-4.5): requests follow the model's profile; an unknown
//! model starts at a 128 000 window and learns the real one from the first overflow error.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use futures::future::BoxFuture;
use hae_protocol::{AgentEvent, TurnEnd};
use hae_provider::{ChatRequest, EventStream, ModelProfile, Provider, ProviderError};
use serde_json::json;

fn windows(events: &[AgentEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::UsageUpdated { context_window, .. } => Some(*context_window),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn unknown_model_learns_its_window_from_the_overflow_error() {
    let overflow = Reply::Error(ProviderError::ContextOverflow {
        message: "This model's maximum context length is 32768 tokens. However, you requested \
                  40000 tokens."
            .into(),
    });
    let script = vec![overflow, text("summary"), text("done")];
    let config = json!({"model": "ollama/qwen3:8b"});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    let requests = h.provider.requests();
    // First request: the 128 000 default; after the overflow, a quarter of the learned window.
    assert_eq!(requests[0].max_tokens, Some(16_384));
    assert_eq!(requests.last().unwrap().max_tokens, Some(8_192));
    assert_eq!(windows(&events).last(), Some(&32_768));
    // Saved for the next sessions, next to the session store.
    let saved = std::fs::read_to_string(h.dir.path().join("learned-limits.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["ollama/qwen3:8b"], 32_768);
}

#[tokio::test]
async fn an_overflow_without_a_number_halves_the_window() {
    let overflow = Reply::Error(ProviderError::ContextOverflow {
        message: "context window exceeded".into(),
    });
    let config = json!({"model": "ollama/qwen3:8b"});
    let mut h = Harness::start(vec![overflow, text("s"), text("ok")], fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(windows(&events).last(), Some(&64_000), "{events:?}");
}

/// A model measured on NVIDIA (providers.md §2.3): its profile's fields, and nothing it rejects.
#[tokio::test]
async fn measured_profile_shapes_the_request() {
    let config = json!({
        "model": "z-ai/glm-5.3-flash",
        "models": {"z-ai/glm-5.3-flash": {"reasoning_budget": 1024}},
    });
    let mut h = Harness::start(vec![text("hi")], fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(windows(&events), [1_000_000], "the models.dev window");
    let r = &h.provider.requests()[0];
    assert_eq!(r.parallel_tool_calls, Some(true));
    assert_eq!(
        r.reasoning.budget, None,
        "GLM answers 400 to reasoning_budget"
    );
    assert_eq!(r.first_byte_timeout_ms, Some(360_000));
    assert_eq!((r.temperature, r.reasoning.on), (None, None));
}

/// Answers `discover` for one model and counts the questions; otherwise scripted.
struct Discovering {
    inner: Arc<ScriptedProvider>,
    asked: Mutex<u32>,
}

impl Provider for Discovering {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        self.inner.stream_chat(request)
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        self.inner.list_models()
    }

    fn discover(&self, provider: &str, model: &str) -> BoxFuture<'_, Option<ModelProfile>> {
        *self.asked.lock().unwrap() += 1;
        let found = match (provider, model) {
            ("ollama", "qwen3:8b") => Some(ModelProfile {
                context_window: Some(40_960),
                sources: vec!["discovered"],
                ..ModelProfile::default()
            }),
            ("openrouter", "acme/must-reason") => Some(ModelProfile {
                effort_none: Some(false),
                ..ModelProfile::default()
            }),
            _ => None,
        };
        Box::pin(async move { found })
    }
}

#[tokio::test]
async fn discovery_is_asked_once_and_used() {
    let dir = tempfile::tempdir().unwrap();
    let inner = ScriptedProvider::new(vec![text("a"), text("b")]);
    let provider = Arc::new(Discovering {
        inner: inner.clone(),
        asked: Mutex::new(0),
    });
    let mut deps = deps(
        dir.path(),
        inner.clone(),
        fake_tools(),
        json!({"model": "ollama/qwen3:8b"}),
    );
    deps.provider = provider.clone();
    let mut h = Harness::from_deps(deps, inner, dir).await;
    let first = h.turn("one").await;
    h.turn("two").await;
    assert_eq!(windows(&first), [40_960]);
    assert_eq!(h.provider.requests()[0].max_tokens, Some(10_240));
    assert_eq!(*provider.asked.lock().unwrap(), 1);
}

/// T105-001: on OpenRouter a model that must reason refuses effort `none`, so the compaction
/// asks for `low`.
#[tokio::test]
async fn a_compaction_never_asks_a_model_that_must_reason_for_none() {
    let dir = tempfile::tempdir().unwrap();
    let inner = ScriptedProvider::new(vec![text("a"), text("the summary")]);
    let mut deps = deps(
        dir.path(),
        inner.clone(),
        fake_tools(),
        json!({
            "model": "openrouter/acme/must-reason",
            "models": {"openrouter/acme/must-reason": {"reasoning": "openrouter"}},
        }),
    );
    deps.provider = Arc::new(Discovering {
        inner: inner.clone(),
        asked: Mutex::new(0),
    });
    let mut h = Harness::from_deps(deps, inner, dir).await;
    h.turn("one").await;
    h.send(hae_protocol::Op::Compact).await;
    while !matches!(recv(&mut h.handle).await, AgentEvent::CompactionFinished) {}
    assert_eq!(
        h.provider.requests()[1].reasoning.effort,
        Some(hae_provider::Effort::Low)
    );
}
