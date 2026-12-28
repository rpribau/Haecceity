//! CM1 (RS2 PA1): `/status`, `/usage` (`/cost`), `/context` and `/export` through a running
//! engine. `/stop` and `/queue` are the TUI's (`hae-tui` tests).

mod common;

use std::sync::Arc;

use common::*;
use hae_protocol::{AgentEvent, Op};
use serde_json::json;

fn command(name: &str, args: &str) -> Op {
    Op::Command {
        name: name.into(),
        args: args.into(),
    }
}

async fn reply(h: &mut Harness) -> (String, String, bool) {
    loop {
        if let AgentEvent::CommandReply {
            name,
            text,
            is_error,
            ..
        } = recv(&mut h.handle).await
        {
            return (name, text, is_error);
        }
    }
}

async fn ask(h: &mut Harness, name: &str, args: &str) -> (String, bool) {
    h.send(command(name, args)).await;
    let (_, text, error) = reply(h).await;
    (text, error)
}

#[tokio::test]
async fn status_usage_and_context_answer_while_a_turn_runs() {
    let wait = Arc::new(WaitTool::default());
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![
        text("warm"),
        calls(&[("w1", "wait", "{}")]),
        text("done"),
    ]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        registry(vec![wait.clone()]),
        json!({}),
    );
    let mut h = Harness::from_deps(deps, provider, dir).await;
    // usage is reported after a step: the first turn gives the numbers the second one shows
    let warm = h.turn("warm up").await;
    let window = warm
        .iter()
        .find_map(|e| match e {
            AgentEvent::UsageUpdated { context_window, .. } => Some(*context_window),
            _ => None,
        })
        .unwrap();
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    loop {
        if let AgentEvent::ToolCallStarted { .. } = recv(&mut h.handle).await {
            break;
        }
    }
    // the turn is blocked in `wait`: the info commands still answer
    let (text, error) = ask(&mut h, "status", "").await;
    assert!(!error, "{text}");
    assert!(
        text.starts_with(&format!("session: {}\n", h.session_id)),
        "{text}"
    );
    assert!(text.contains("\nmode: auto\n"), "{text}");
    // the status line's number: 100 tokens of the last step
    let gauge = format!("100 / {window} tokens ({}%)", 100 * 100 / window);
    assert!(text.contains(&format!("\ncontext: {gauge}\n")), "{text}");
    assert_eq!(
        ask(&mut h, "context", "").await,
        (format!("context: {gauge}"), false)
    );
    let (text, error) = ask(&mut h, "cost", "").await;
    assert!(!error, "{text}");
    assert!(
        text.starts_with("session: 50 in, 50 out (0 reasoning), 100 total\n"),
        "{text}"
    );
    assert!(text.ends_with("cost not available (no price table for the provider yet)"));
    h.send(Op::Interrupt).await;
    h.collect(&mut |_| Vec::new()).await;
    h.shutdown().await;
}

#[tokio::test]
async fn usage_adds_up_the_session() {
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), json!({})).await;
    h.turn("one").await;
    h.turn("two").await;
    let (text, error) = ask(&mut h, "usage", "").await;
    assert!(!error);
    assert!(
        text.starts_with(
            "session: 100 in, 100 out (0 reasoning), 200 total\nlast step: 50 in, 50 out"
        ),
        "{text}"
    );
    h.shutdown().await;
}

#[tokio::test]
async fn export_writes_once_inside_the_working_directory() {
    let mut h = Harness::start(vec![text("the answer")], fake_tools(), json!({})).await;
    h.turn("the question").await;
    let file = h.project().join(format!("hae-{}.md", h.session_id));
    let (text, error) = ask(&mut h, "export", "").await;
    assert!(!error, "{text}");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("## User\n\nthe question\n"), "{written}");
    assert!(
        written.contains("## Assistant\n\nthe answer\n"),
        "{written}"
    );
    // never overwritten
    let (text, error) = ask(&mut h, "export", "").await;
    assert!(error && text.contains("exists"), "{text}");
    // a relative path may not leave the working directory
    let (text, error) = ask(&mut h, "export", "../out.md").await;
    assert!(
        error && text.contains("outside the working directory"),
        "{text}"
    );
    assert!(!h.dir.path().join("out.md").exists());
    // json is the session as saved
    let (text, error) = ask(&mut h, "export", "json").await;
    assert!(!error, "{text}");
    let json = h.project().join(format!("hae-{}.json", h.session_id));
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap();
    assert_eq!(value["id"], h.session_id.as_str());
    h.shutdown().await;
}
