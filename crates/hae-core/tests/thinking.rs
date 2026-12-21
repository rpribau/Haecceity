//! Thinking levels, engine side (U3, docs/design/V0.2-UX.md §C): the session's picker budget
//! reaches the request only when the model lists it in `verified_budgets`, survives Ctrl+T and resume, and the
//! events report it.

mod common;

use common::*;
use hae_config::DEFAULT_MODEL;
use hae_core::{Session, SessionStore};
use hae_protocol::{AgentEvent, Op};
use hae_provider::KNOWN_MODELS;
use serde_json::json;

/// A model the table does not know: no verified budget.
const UNLISTED: &str = "nvidia/nemotron-3-unlisted-test";
/// U0 (nemotron.md §4): 1024 and 4096 on Ultra, 1024 only on Super-VL, 4096 only on Omni.
const ULTRA: &str = "nvidia/nemotron-3-ultra-550b-a55b";
const SUPER_VL: &str = "nvidia/nemotron-3.5-super-vl-120b-a12b";
const OMNI: &str = "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning";

fn set_model(model: &str, thinking: Option<bool>, budget: Option<u32>) -> Op {
    Op::SetModel {
        model: model.into(),
        thinking,
        reasoning_budget: budget,
    }
}

/// The next `SettingsChanged`'s reported budget.
async fn settings_budget(h: &mut Harness) -> Option<u32> {
    loop {
        if let AgentEvent::SettingsChanged {
            reasoning_budget, ..
        } = recv(&mut h.handle).await
        {
            return reasoning_budget;
        }
    }
}

/// The `reasoning_budget` of the request a one-step turn sends.
async fn sent_budget(h: &mut Harness) -> Option<u32> {
    h.provider.push(text("ok"));
    h.turn("hi").await;
    h.provider.requests().last().unwrap().reasoning.budget
}

fn session(h: &Harness) -> Session {
    h.store().load(&h.session_id).unwrap()
}

/// The next `Error` event's message.
async fn error(h: &mut Harness) -> String {
    loop {
        if let AgentEvent::Error { message } = recv(&mut h.handle).await {
            return message;
        }
    }
}

#[tokio::test]
async fn thinking_verified_budgets_reach_the_request() {
    let mut h = Harness::start(Vec::new(), fake_tools(), json!({})).await;
    for (model, budget) in [(ULTRA, 1024), (ULTRA, 4096), (SUPER_VL, 1024), (OMNI, 4096)] {
        h.send(set_model(model, Some(true), Some(budget))).await;
        assert_eq!(settings_budget(&mut h).await, Some(budget), "{model}");
        assert_eq!(sent_budget(&mut h).await, Some(budget), "{model}");
    }
    // the table and this rule agree for every model
    for info in KNOWN_MODELS {
        assert!(
            info.verified_budgets
                .iter()
                .all(|b| [1024, 4096].contains(b))
        );
        assert!(info.supports_reasoning || info.verified_budgets.is_empty());
    }
}

#[tokio::test]
async fn thinking_unverified_pair_is_refused() {
    let mut h = Harness::start(Vec::new(), fake_tools(), json!({})).await;
    h.send(set_model(ULTRA, Some(true), Some(1024))).await;
    settings_budget(&mut h).await;
    sent_budget(&mut h).await;
    let before = session(&h);
    for (model, budget) in [
        (SUPER_VL, 4096),
        (OMNI, 1024),
        (UNLISTED, 1024),
        (ULTRA, 2048),
    ] {
        h.send(set_model(model, Some(true), Some(budget))).await;
        assert!(error(&mut h).await.contains("not verified"), "{model}");
        assert_eq!(session(&h), before, "nothing changes: {model} {budget}");
    }
    assert_eq!(sent_budget(&mut h).await, Some(1024));
}

#[tokio::test]
async fn thinking_model_switch_to_an_unverified_level_runs_at_high() {
    let mut h = Harness::start(Vec::new(), fake_tools(), json!({})).await;
    h.send(set_model(ULTRA, Some(true), Some(1024))).await;
    settings_budget(&mut h).await;
    // `/model <id>` by hand: Omni has no verified 1024, so it gets no budget and reports high
    h.send(set_model(OMNI, None, None)).await;
    assert_eq!(settings_budget(&mut h).await, None);
    assert_eq!(sent_budget(&mut h).await, None);
    assert_eq!(
        session(&h).reasoning_budget,
        Some(1024),
        "kept for the way back"
    );
    h.send(set_model(ULTRA, None, None)).await;
    assert_eq!(settings_budget(&mut h).await, Some(1024));
    assert_eq!(sent_budget(&mut h).await, Some(1024));
}

#[tokio::test]
async fn thinking_high_keeps_configured_budget() {
    let config = json!({"models": {UNLISTED: {"reasoning_budget": 2000}}});
    let mut h = Harness::start(Vec::new(), fake_tools(), config).await;
    h.send(set_model(UNLISTED, Some(true), None)).await;
    assert_eq!(settings_budget(&mut h).await, None);
    assert_eq!(sent_budget(&mut h).await, Some(2000));
    // a session budget the model has not verified leaves the user's own in place
    h.send(set_model(ULTRA, Some(true), Some(4096))).await;
    settings_budget(&mut h).await;
    h.send(set_model(UNLISTED, None, None)).await;
    settings_budget(&mut h).await;
    assert_eq!(sent_budget(&mut h).await, Some(2000));
}

#[tokio::test]
async fn thinking_toggle_keeps_the_stored_budget() {
    let mut h = Harness::start(Vec::new(), fake_tools(), json!({})).await;
    sent_budget(&mut h).await; // an empty session is not saved
    h.send(set_model(DEFAULT_MODEL, Some(true), Some(4096)))
        .await;
    settings_budget(&mut h).await;
    h.send(Op::SetThinking { enabled: false }).await;
    settings_budget(&mut h).await;
    let off = session(&h);
    assert!(!off.thinking);
    assert_eq!(off.reasoning_budget, Some(4096));
    h.send(Op::SetThinking { enabled: true }).await;
    assert_eq!(
        settings_budget(&mut h).await,
        Some(4096),
        "medium is back after off"
    );
    let on = session(&h);
    assert!(on.thinking);
    assert_eq!(on.reasoning_budget, Some(4096));
}

#[tokio::test]
async fn thinking_untouched_by_set_model_without_a_level() {
    let mut h = Harness::start(Vec::new(), fake_tools(), json!({})).await;
    sent_budget(&mut h).await; // an empty session is not saved
    h.send(set_model(DEFAULT_MODEL, Some(false), Some(1024)))
        .await;
    settings_budget(&mut h).await;
    h.send(set_model(UNLISTED, None, None)).await;
    settings_budget(&mut h).await;
    let s = session(&h);
    assert_eq!(s.model, UNLISTED);
    assert!(!s.thinking);
    assert_eq!(s.reasoning_budget, Some(1024));
    // a rejected change (any model id is accepted since PV0, but an unverified budget is not)
    // changes nothing at all
    h.send(set_model("gpt-4", Some(true), Some(1024))).await;
    loop {
        if let AgentEvent::Error { .. } = recv(&mut h.handle).await {
            break;
        }
    }
    assert_eq!(session(&h), s);
}

#[tokio::test]
async fn thinking_session_started_carries_the_resumed_level() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().join("sessions"),
    };
    store
        .save(&Session {
            id: "ses_think".into(),
            agent: "build".into(),
            model: DEFAULT_MODEL.into(),
            thinking: false,
            reasoning_budget: Some(1024),
            ..Session::default()
        })
        .unwrap();
    let provider = ScriptedProvider::new(Vec::new());
    let mut resumed = deps(dir.path(), provider, fake_tools(), json!({}));
    resumed.resume = Some("ses_think".into());
    let mut handle = hae_core::spawn(resumed);
    match recv(&mut handle).await {
        AgentEvent::SessionStarted {
            thinking,
            reasoning_budget,
            ..
        } => {
            assert!(!thinking);
            assert_eq!(reasoning_budget, Some(1024));
        }
        other => panic!("expected SessionStarted, got {other:?}"),
    }
}

#[tokio::test]
async fn thinking_budget_not_reported_for_a_pinned_unverified_model() {
    let config = json!({"agent": {"build": {"model": OMNI}}});
    let mut h = Harness::start(Vec::new(), fake_tools(), config).await;
    h.send(set_model(DEFAULT_MODEL, Some(true), Some(1024)))
        .await;
    assert_eq!(settings_budget(&mut h).await, None);
    assert_eq!(sent_budget(&mut h).await, None);
    assert_eq!(h.provider.requests().last().unwrap().model, OMNI);
}

#[test]
fn thinking_budget_session_file_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().to_path_buf(),
    };
    let mut s = Session {
        id: "ses_rt".into(),
        ..Session::default()
    };
    store.save(&s).unwrap();
    let raw = std::fs::read_to_string(dir.path().join("ses_rt.json")).unwrap();
    assert!(!raw.contains("reasoning_budget"), "omitted when None");
    assert_eq!(store.load("ses_rt").unwrap(), s);
    s.reasoning_budget = Some(4096);
    store.save(&s).unwrap();
    assert_eq!(store.load("ses_rt").unwrap(), s);
    // a version-1 file written before the key existed loads at `high`
    let fixtures = SessionStore {
        dir: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"),
    };
    assert_eq!(fixtures.load("ses_v1").unwrap().reasoning_budget, None);
}
