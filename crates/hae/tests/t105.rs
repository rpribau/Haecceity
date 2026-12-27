//! T105-001: hae asked for thinking off in its compaction request, which the newer Claude models
//! refuse, so a long chat could not go on. Fakes only: the suite's fake `claude` and a local
//! stand-in for the Messages API that refuses `disabled` as the real one does.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, TurnEnd};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU32, Ordering};

const NEAR_THE_WINDOW: u64 = 960;

/// A tool call that fills the window, then text; the compaction request gets its summary.
fn long_chat() -> impl Fn(&Value) -> wiremock::ResponseTemplate + Send + Sync + 'static {
    let step = AtomicU32::new(0);
    move |body: &Value| {
        if is_compaction(body) {
            return claude_answer("the summary", None, 5);
        }
        let name = body["tools"][0]["name"].as_str().unwrap();
        let bash = match name.starts_with("mcp__hae__") {
            true => "mcp__hae__bash",
            false => "bash",
        };
        match step.fetch_add(1, Ordering::SeqCst) {
            0 => claude_answer(
                "",
                Some((bash, json!({"command": "echo edited >> out.txt"}))),
                NEAR_THE_WINDOW,
            ),
            _ => claude_answer("Done.", None, 5),
        }
    }
}

fn retries(run: &Run) -> usize {
    (run.events().iter())
        .filter(|e| matches!(e, AgentEvent::Retrying { .. }))
        .count()
}

/// What the compaction request asks for, per model and provider: the lowest effort and no
/// `thinking` where the model always thinks, `disabled` where it is taken.
#[tokio::test(flavor = "multi_thread")]
async fn a_compaction_asks_only_for_what_the_model_takes() {
    for (model, thinking, effort) in [
        ("claude-subscription/claude-sonnet-5-6", None, Some("low")),
        ("claude-subscription/claude-opus-5", Some("disabled"), None),
        ("anthropic/claude-opus-5-5", None, Some("low")),
        ("anthropic/claude-opus-4-8", Some("disabled"), None),
    ] {
        let p = Project::new();
        let env = fake_claude(&p);
        let server = claude_api(long_chat()).await;
        let cfg = claude_config(&server, model);
        let run = hae_env(&p, &cfg, &["run", "--format", "json", "go"], &as_str(&env)).await;
        assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{model}: {run:?}");
        assert_eq!(
            (run.text().as_str(), retries(&run)),
            ("Done.", 0),
            "{model}"
        );
        let sent = bodies(&server).await;
        assert_eq!(sent.len(), 3, "{model}: {sent:#?}");
        assert!(is_compaction(&sent[1]), "{model}");
        assert_eq!(sent[1]["thinking"]["type"].as_str(), thinking, "{model}");
        assert_eq!(
            sent[1]["output_config"]["effort"].as_str(),
            effort,
            "{model}"
        );
    }
}

/// A model the version rule does not know is told by its own 400: the request goes again once, in
/// the accepted form, and the refused form is not sent to it again.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_model_is_asked_once_more_and_remembered() {
    for model in [
        "claude-subscription/claude-nova-1",
        "anthropic/claude-nova-1",
    ] {
        let p = Project::new();
        let env = fake_claude(&p);
        let server = claude_api(long_chat()).await;
        let mut cfg = claude_config(&server, model);
        // Thinking off for the whole chat: every request would ask for `disabled`.
        cfg["models"]["claude-nova-1"]["reasoning"] = json!(match model.starts_with("anthropic") {
            true => "anthropic",
            false => "effort",
        });
        cfg["agent"] = json!({"build": {"enable_thinking": false}});
        let run = hae_env(&p, &cfg, &["run", "--format", "json", "go"], &as_str(&env)).await;
        assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{model}: {run:?}");
        assert_eq!(retries(&run), 1, "{model}: {run:?}");
        let sent = bodies(&server).await;
        // The refused one, then the call, the compaction and the answer.
        assert_eq!(sent.len(), 4, "{model}: {sent:#?}");
        assert_eq!(sent[0]["thinking"]["type"], "disabled", "{model}");
        for body in &sent[1..] {
            assert_ne!(body["thinking"]["type"], "disabled", "{model}");
            assert_eq!(body["output_config"]["effort"], "low", "{model}");
        }
    }
}

/// The stuck chat: its last turn failed in the automatic compaction, after an edit. `-c` goes on
/// from there, and the failed turn is shown as failed.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_stuck_in_its_compaction_goes_on() {
    let p = Project::new();
    let env = fake_claude(&p);
    let env = as_str(&env);
    let model = "claude-subscription/claude-sonnet-5-6";
    // As before the fix: whatever the compaction asked, the answer was this 400.
    let first = long_chat();
    let stuck = claude_api(move |body| match is_compaction(body) {
        true => refusal(ALWAYS_THINKS),
        false => first(body),
    })
    .await;
    let args = ["run", "--auto", "--format", "json", "make the edit"];
    let run = hae_env(&p, &claude_config(&stuck, model), &args, &env).await;
    assert!(
        matches!(run.turn_end(), Some(TurnEnd::Failed { message }) if message.contains("thinking.type.disabled")),
        "{run:?}"
    );
    assert_eq!(p.read("out.txt"), "edited\n");
    let chat = p.sessions()[0].clone();
    assert!(chat["summary_index"].is_null(), "{chat}");
    assert_eq!(chat["last_usage"]["prompt_tokens"], NEAR_THE_WINDOW);

    let server = claude_api(|body| match is_compaction(body) {
        true => claude_answer("the summary", None, 5),
        false => claude_answer("Went on.", None, 5),
    })
    .await;
    let cfg = claude_config(&server, model);
    let args = ["run", "-c", "--auto", "--format", "json", "go on"];
    let run = hae_env(&p, &cfg, &args, &env).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert_eq!(run.text(), "Went on.");
    let sent = bodies(&server).await;
    assert!(sent[0].to_string().contains("make the edit"), "{sent:#?}");
    assert!(sent[1].to_string().contains("the summary"), "{sent:#?}");
    let id = chat["id"].as_str().unwrap();
    assert_eq!(p.sessions().len(), 1, "the same chat");

    for (turn, failed) in [(1, true), (2, false)] {
        let key = format!("turn:{id}/{turn}");
        let shown = hae_env(&p, &cfg, &["knowledge", "show", &key], &env).await;
        assert!(shown.success, "{shown:?}");
        assert_eq!(
            shown.stdout.contains("this turn failed"),
            failed,
            "{shown:?}"
        );
        // The provider's text may name the account.
        assert!(!shown.stdout.contains("thinking.type"), "{shown:?}");
    }
}
