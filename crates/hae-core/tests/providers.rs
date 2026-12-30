//! PV1 (docs/research/providers.md §4.2-4.5): model references `provider/model` route each
//! request to its provider; a subagent runs on another provider than its parent; `/model` and
//! fallbacks take references; the session stores the provider.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_core::{Session, SessionStore};
use hae_protocol::{Op, TurnEnd};
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError};
use serde_json::json;

/// Routes by `ChatRequest::provider`, like `ProviderSet`.
struct Router(HashMap<&'static str, Arc<ScriptedProvider>>);

impl Provider for Router {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        match self.0.get(request.provider.as_str()) {
            Some(p) => p.stream_chat(request),
            None => Box::pin(async move {
                Err(ProviderError::BadRequest {
                    message: format!("no provider {}", request.provider),
                })
            }),
        }
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[tokio::test]
async fn subagent_runs_on_another_provider() {
    let task = json!({"description": "Review", "subagent_type": "review", "prompt": "Review in this project."});
    let nvidia = ScriptedProvider::new(vec![
        calls(&[("t1", "task", &task.to_string())]),
        text("Finished."),
    ]);
    let openrouter = ScriptedProvider::new(vec![text("no bugs")]);
    let dir = tempfile::tempdir().unwrap();
    let config = json!({"agent": {"review": {
        "mode": "subagent", "description": "Reviews.", "model": "openrouter/anthropic/claude-x",
    }}});
    let mut deps = deps(dir.path(), nvidia.clone(), fake_tools(), config);
    deps.provider = Arc::new(Router(HashMap::from([
        ("nvidia", nvidia.clone()),
        ("openrouter", openrouter.clone()),
    ])));
    let mut h = Harness::from_deps(deps, nvidia.clone(), dir).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");

    let main = nvidia.requests();
    assert_eq!(main.len(), 2);
    assert!(main.iter().all(|r| r.provider == "nvidia"));
    assert_eq!(main[0].model, "nvidia/nemotron-3-ultra-550b-a55b");
    let child = openrouter.requests();
    assert_eq!(child.len(), 1);
    assert_eq!(
        (child[0].provider.as_str(), child[0].model.as_str()),
        ("openrouter", "anthropic/claude-x")
    );
    // Nemotron tuning stays on the provider it was measured on.
    assert_eq!((child[0].temperature, child[0].reasoning.on), (None, None));
}

#[tokio::test]
async fn model_references_and_the_session_provider() {
    let config = json!({"model": "ollama/qwen3:8b", "providers": {"ollama": {}}});
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), config).await;
    h.turn("one").await;
    let session = h.store().load(&h.session_id).unwrap();
    assert_eq!(
        (session.provider.as_str(), session.model.as_str()),
        ("ollama", "qwen3:8b")
    );

    h.send(Op::SetModel {
        model: "nvidia/meta/llama-3.3-70b-instruct".into(),
        thinking: None,
        reasoning_budget: None,
    })
    .await;
    let events = h.turn("two").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    let requests = h.provider.requests();
    assert_eq!(
        (requests[0].provider.as_str(), requests[0].model.as_str()),
        ("ollama", "qwen3:8b")
    );
    assert_eq!(
        (requests[1].provider.as_str(), requests[1].model.as_str()),
        ("nvidia", "meta/llama-3.3-70b-instruct")
    );
    let session = h.store().load(&h.session_id).unwrap();
    assert_eq!(
        (session.provider.as_str(), session.model.as_str()),
        ("nvidia", "meta/llama-3.3-70b-instruct")
    );
}

#[tokio::test]
async fn fallback_moves_to_another_provider() {
    let config = json!({"fallback_models": ["openrouter/x/y"]});
    let gone = Reply::Error(ProviderError::ModelUnavailable {
        model: "nvidia/nemotron-3-ultra-550b-a55b".into(),
        status: 410,
        message: "end of life".into(),
    });
    let mut h = Harness::start(vec![gone, text("ok")], fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    let requests = h.provider.requests();
    assert_eq!(
        (requests[1].provider.as_str(), requests[1].model.as_str()),
        ("openrouter", "x/y")
    );
    let session = h.store().load(&h.session_id).unwrap();
    assert_eq!(session.provider, "openrouter");
}

/// A session file of format 1 (no `provider`) loads on `nvidia` and resumes there.
#[tokio::test]
async fn format_1_session_loads_on_nvidia() {
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let old = json!({
        "id": "ses_old", "title": null, "agent": "build",
        "model": "nvidia/nemotron-3.5-super-vl-120b-a12b", "thinking": true,
        "messages": [], "summary_index": null, "todos": [],
        "last_usage": {"prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "total_tokens": 0},
        "total_usage": {"prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "total_tokens": 0},
        "created_at": 1, "updated_at": 1
    });
    std::fs::write(sessions.join("ses_old.json"), old.to_string()).unwrap();
    let store = SessionStore { dir: sessions };
    let session: Session = store.load("ses_old").unwrap();
    assert_eq!(session.provider, "nvidia");
    assert_eq!(session.model, "nvidia/nemotron-3.5-super-vl-120b-a12b");

    let provider = ScriptedProvider::new(vec![text("hi")]);
    let mut resumed = deps(dir.path(), provider.clone(), fake_tools(), json!({}));
    resumed.resume = Some("ses_old".into());
    let mut h = Harness::from_deps(resumed, provider, dir).await;
    h.turn("again").await;
    let request = &h.provider.requests()[0];
    assert_eq!(
        (request.provider.as_str(), request.model.as_str()),
        ("nvidia", "nvidia/nemotron-3.5-super-vl-120b-a12b")
    );
    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(h.dir.path().join("sessions/ses_old.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["format_version"], 2);
    assert_eq!(saved["provider"], "nvidia");
}
