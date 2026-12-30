//! CM2 (RS2 PA2): `/mode`, `/plan [task]`, `/effort`, `/permissions` through a running engine:
//! the reply, then the typed op it stands for (`SetMode`, `SetModel`) with that op's checks.

mod common;

use common::*;
use hae_protocol::{AgentEvent, McpStatus, Op, PermissionReply, TrustDecision};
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

/// One turn with one `ask` call for `pattern`; every ask it makes is answered with `reply`.
/// How many it made.
async fn asked(h: &mut Harness, pattern: &str, reply: PermissionReply) -> usize {
    let arguments = json!({ "pattern": pattern }).to_string();
    h.provider.push(calls(&[("a", "ask", &arguments)]));
    h.provider.push(text("ok"));
    let mut asks = 0;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    h.collect(&mut |e| match e {
        AgentEvent::PermissionRequested { request } => {
            asks += 1;
            vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: reply.clone(),
            }]
        }
        _ => Vec::new(),
    })
    .await;
    asks
}

/// Another chat in the same engine, once it is there (`/permissions` answers beside the engine).
async fn new_chat(h: &mut Harness) {
    h.send(Op::NewSession).await;
    while !matches!(recv(&mut h.handle).await, AgentEvent::SessionStarted { .. }) {}
}

const NONE: &str = "nothing is allowed for this chat beyond the rules";
const CHAT: &str = "allowed for this chat (you answered \"always\"):\n";
const TRUST: &str =
    "allowed until Haecceity closes (you answered \"always\" to a trust question):\n";

/// An engine whose tool `ask` always asks, under `rules` for it.
async fn asking(rules: serde_json::Value) -> Harness {
    Harness::start(vec![], fake_tools(), json!({"permission": {"ask": rules}})).await
}

#[tokio::test]
async fn permissions_lists_what_was_answered_always() {
    let mut h = asking(json!("ask")).await;
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(text.ends_with(&format!("\n{NONE}")), "{text}");
    let hostile = "b\u{202e}*";
    assert_eq!(asked(&mut h, "a one", PermissionReply::Once).await, 1);
    assert_eq!(asked(&mut h, "a *", PermissionReply::Always).await, 1);
    assert_eq!(asked(&mut h, hostile, PermissionReply::Always).await, 1);
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(
        text.ends_with(&format!(
            "\n{CHAT}  1  ask a *\n  2  ask b\\u{{202e}}*\ntake one back with /permissions revoke \
             <n>, or all of them with /permissions revoke all"
        )),
        "{text}"
    );
    // a number is never given twice, so a row read earlier names the same answer or none
    assert!(!ask(&mut h, "permissions", "revoke 1").await.1);
    asked(&mut h, "c", PermissionReply::Always).await;
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(text.contains(&format!("{CHAT}  2  ask b")), "{text}");
    assert!(text.contains("\n  3  ask c\n"), "{text}");
    let (text, error) = ask(&mut h, "permissions", "revoke 1").await;
    assert!(error && text.starts_with("no answer 1 "), "{text}");
    for wrong in ["revoke", "revoke x", "revoke 2 3", "allow *"] {
        let (text, error) = ask(&mut h, "permissions", wrong).await;
        assert!(error && text.starts_with("usage: "), "{wrong}: {text}");
    }
    // another chat starts with none
    new_chat(&mut h).await;
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(text.ends_with(NONE), "{text}");
    h.shutdown().await;
}

#[tokio::test]
async fn revoke_makes_the_next_call_ask_again() {
    let mut h = asking(json!("ask")).await;
    assert_eq!(asked(&mut h, "x *", PermissionReply::Always).await, 1);
    assert_eq!(asked(&mut h, "x 1", PermissionReply::Once).await, 0);
    assert_eq!(
        ask(&mut h, "permissions", "revoke 1").await,
        (
            "revoked: ask x *; the next such call asks again".into(),
            false
        )
    );
    assert_eq!(asked(&mut h, "x 1", PermissionReply::Always).await, 1);
    // a narrower answer under a wider one: it is said that nothing asks yet
    assert_eq!(asked(&mut h, "*", PermissionReply::Always).await, 1);
    let (text, _) = ask(&mut h, "permissions", "revoke 2").await;
    assert!(text.ends_with("still allows such a call"), "{text}");
    assert!(!ask(&mut h, "permissions", "revoke all").await.1);
    assert_eq!(asked(&mut h, "x 1", PermissionReply::Once).await, 1);
    let (text, error) = ask(&mut h, "permissions", "revoke all").await;
    assert!(!error && text == NONE, "{text}");
    h.shutdown().await;
}

#[tokio::test]
async fn revoke_loosens_nothing() {
    let rules = json!({"*": "ask", "no *": "deny", "yes *": "allow"});
    let mut h = asking(rules).await;
    asked(&mut h, "x", PermissionReply::Always).await;
    let (before, _) = ask(&mut h, "permissions", "").await;
    ask(&mut h, "permissions", "revoke all").await;
    let (after, _) = ask(&mut h, "permissions", "").await;
    let rules = |text: &str| text.split(CHAT).next().unwrap().to_owned();
    assert_eq!(after, format!("{}{NONE}", rules(&before)));
    // the deny refuses and the allow runs, neither with an ask
    for (pattern, runs) in [("no 1", false), ("yes 1", true)] {
        assert_eq!(asked(&mut h, pattern, PermissionReply::Once).await, 0);
        let requests = h.provider.requests();
        let (_, result) = tool_results(requests.last().unwrap()).pop().unwrap();
        assert_eq!(result == "done", runs, "{pattern}: {result}");
    }
    h.shutdown().await;
}

/// An engine of a project whose MCP server `fx` the person approved with `decision`, connected.
async fn with_a_project_server(decision: TrustDecision) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![]);
    let fixture = mcp_fixture().display().to_string();
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        fake_tools(),
        json!({
            "mcp": {"fx": {"type": "local", "command": [fixture], "timeout_ms": 10000}},
            "permission": {"ask": "ask"},
        }),
    );
    deps.start_mcp = true;
    deps.config.project_mcp_servers = ["fx".to_owned()].into();
    deps.trust_state_dir = Some(dir.path().join("state"));
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let events = settle_trust(&mut h, Some(decision)).await;
    assert_eq!(trust_pending(&events).len(), 1, "{events:?}");
    let connected = |e: &AgentEvent| {
        matches!(
            e,
            AgentEvent::McpStatusChanged {
                status: McpStatus::Connected { .. },
                ..
            }
        )
    };
    if !events.iter().any(connected) {
        while !connected(&recv(&mut h.handle).await) {}
    }
    h
}

const SERVER: &str = "MCP server \"fx\" of this project";

#[tokio::test]
async fn trust_answers_are_listed_apart_with_a_label_never_their_content() {
    let mut h = with_a_project_server(TrustDecision::Session).await;
    asked(&mut h, "x", PermissionReply::Always).await;
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(
        text.contains(&format!("\n{CHAT}  1  ask x\n{TRUST}  2  {SERVER}\n")),
        "{text}"
    );
    assert!(!text.contains("fixture_server"), "{text}");
    // it is not of this chat: another chat keeps it
    new_chat(&mut h).await;
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(!text.contains(CHAT), "{text}");
    assert!(text.contains(&format!("{TRUST}  2  {SERVER}\n")), "{text}");
    h.shutdown().await;

    // a remembered approval is the trust store's, which revoke does not touch
    let mut h = with_a_project_server(TrustDecision::Remember).await;
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(text.ends_with(NONE), "{text}");
    h.shutdown().await;
}

#[tokio::test]
async fn revoke_all_clears_trust_answers_too() {
    let mut h = with_a_project_server(TrustDecision::Session).await;
    asked(&mut h, "x", PermissionReply::Always).await;
    let (text, error) = ask(&mut h, "permissions", "revoke all").await;
    assert!(!error, "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].starts_with("revoked: ask x; "), "{text}");
    assert!(
        lines[1].starts_with(&format!("revoked: {SERVER}; ")),
        "{text}"
    );
    let (text, _) = ask(&mut h, "permissions", "").await;
    assert!(text.ends_with(NONE), "{text}");
    h.shutdown().await;
}

#[tokio::test]
async fn taking_a_trust_answer_back_stops_no_running_server_and_says_so() {
    let mut h = with_a_project_server(TrustDecision::Session).await;
    let (text, _) = ask(&mut h, "permissions", "revoke 1").await;
    assert_eq!(
        text,
        format!(
            "revoked: {SERVER}; its next start asks again. It is not stopped if it runs now: \
             /trust does that"
        )
    );
    let (text, _) = ask(&mut h, "mcp", "").await;
    assert!(text.contains("connected"), "{text}");
    asked(&mut h, "x", PermissionReply::Once).await;
    let requests = h.provider.requests();
    let tools = &requests.last().unwrap().tools;
    assert!(tools.iter().any(|t| t.name.starts_with("fx")), "{tools:?}");
    h.shutdown().await;
}
