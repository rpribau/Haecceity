//! CM2 (RS2 PA2): `/mode`, `/plan [task]`, `/effort`, `/permissions` through a running engine:
//! the reply, then the typed op it stands for (`SetMode`, `SetModel`) with that op's checks.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op};
use serde_json::json;

const ON: &str = "Plan mode is on. You are planning, not doing.";

fn command(name: &str, args: &str) -> Op {
    Op::Command {
        name: name.into(),
        args: args.into(),
    }
}

async fn ask(h: &mut Harness, name: &str, args: &str) -> (String, bool) {
    h.send(command(name, args)).await;
    loop {
        if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
            return (text, is_error);
        }
    }
}

fn user_text(h: &Harness, request: usize) -> String {
    let requests = h.provider.requests();
    requests[request]
        .messages
        .iter()
        .rev()
        .find_map(|m| match m {
            hae_protocol::Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn mode_switches_and_yolo_stays_refused() {
    let mut h = Harness::start(vec![text("planned")], fake_tools(), json!({})).await;
    assert!(ask(&mut h, "mode", "").await.0.starts_with("mode: auto\n"));
    assert!(ask(&mut h, "mode", "yolo").await.1);
    assert_eq!(
        ask(&mut h, "mode", "plan").await,
        ("mode: plan".into(), false)
    );
    // the next turn is a plan-mode turn
    h.turn("look").await;
    assert!(user_text(&h, 0).contains(ON), "{}", user_text(&h, 0));
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(text.starts_with("mode: plan\n"), "{text}");
    h.shutdown().await;
}

#[tokio::test]
async fn plan_with_a_task_runs_it_in_plan_mode() {
    let mut h = Harness::start(vec![text("the plan")], fake_tools(), json!({})).await;
    h.send(command("plan", "add a cache")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(matches!(&events[0], AgentEvent::CommandReply { text, .. } if text == "mode: plan"));
    let user = user_text(&h, 0);
    assert!(user.contains("add a cache") && user.contains(ON), "{user}");
    h.shutdown().await;
}

#[tokio::test]
async fn effort_sets_the_level_through_set_model() {
    let model = "nvidia/nemotron-3-ultra-550b-a55b";
    let mut h = Harness::start(vec![], fake_tools(), json!({ "model": model })).await;
    h.send(command("effort", "low")).await;
    loop {
        if let AgentEvent::SettingsChanged {
            thinking,
            reasoning_budget,
            ..
        } = recv(&mut h.handle).await
        {
            assert_eq!((thinking, reasoning_budget), (true, Some(1024)));
            break;
        }
    }
    let (text, error) = ask(&mut h, "effort", "").await;
    assert!(
        !error && text.starts_with(&format!("effort: low ({model})")),
        "{text}"
    );
    h.shutdown().await;

    // a budget not verified for the model is refused before any op
    let other = "nvidia/nemotron-3.5-super-vl-120b-a12b";
    let mut h = Harness::start(vec![], fake_tools(), json!({ "model": other })).await;
    let (text, error) = ask(&mut h, "effort", "medium").await;
    assert!(error && text.contains("not verified"), "{text}");
    h.shutdown().await;
}
