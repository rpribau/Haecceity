//! CM6 (RS2 PB1): `/new` (`/clear`, `/reset`), `/resume`, `/rename`, `/branch` and `/compact
//! <focus>` in a live engine. A switched session is set up as a start sets one up: one test per
//! item (permission rules and "always" approvals, plan reminders, trace file, ledger, MCP servers
//! kept running, verdict, `ask_user`, `session_start` hooks), and no running turn is dropped.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use hae_core::Ledger;
use hae_protocol::{AgentEvent, McpStatus, Message, Op, PermissionMode, PermissionReply};
use serde_json::json;

const ON: &str = "Plan mode is on. You are planning, not doing.";

fn command(name: &str, args: &str) -> Op {
    Op::Command {
        name: name.into(),
        args: args.into(),
    }
}

/// Send `op` (a session switch) and read up to its `SessionStarted`: `(new id, messages shown)`.
async fn switch(h: &mut Harness, op: Op) -> (String, Vec<Message>) {
    h.send(op).await;
    let mut shown = None;
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::SessionLoaded { messages, .. } => shown = Some(messages),
            AgentEvent::SessionStarted { session_id, .. } => {
                return (
                    session_id,
                    shown.expect("SessionLoaded before SessionStarted"),
                );
            }
            AgentEvent::CommandReply {
                is_error: true,
                text,
                ..
            } => panic!("{text}"),
            _ => {}
        }
    }
}

/// The user texts of request `i`.
fn users(h: &Harness, i: usize) -> Vec<String> {
    h.provider.requests()[i]
        .messages
        .iter()
        .filter_map(|m| match m {
            Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn new_starts_an_empty_session_and_resume_brings_the_old_one_back() {
    let mut h = Harness::start(
        vec![text("a"), text("b"), text("c")],
        fake_tools(),
        json!({}),
    )
    .await;
    let first = h.session_id.clone();
    h.turn("one").await;
    for alias in ["clear", "reset"] {
        // every alias answers; an empty session is not saved, so only the first switch counts
        let (id, shown) = switch(&mut h, command(alias, "")).await;
        assert_ne!(id, first);
        assert!(shown.is_empty());
    }
    let (second, _) = switch(&mut h, command("new", "")).await;
    h.turn("two").await;
    assert!(
        users(&h, 1).iter().all(|u| !u.contains("one")),
        "{:?}",
        users(&h, 1)
    );
    // the old session is saved as it was
    let old = h.store().load(&first).unwrap();
    assert!(
        old.messages
            .iter()
            .any(|m| matches!(m, Message::User { content, .. } if content == "one"))
    );
    let (id, shown) = switch(&mut h, command("resume", &first)).await;
    assert_eq!(id, first);
    assert!(
        shown
            .iter()
            .any(|m| matches!(m, Message::User { content, .. } if content == "one"))
    );
    h.turn("three").await;
    let seen = users(&h, 2).join("\n");
    assert!(
        seen.contains("one") && seen.contains("three") && !seen.contains("two"),
        "{seen}"
    );
    // and the second one is resumable too
    assert!(h.store().load(&second).is_ok());
    h.shutdown().await;
}

#[tokio::test]
async fn rename_sets_the_saved_title_and_branch_continues_in_a_copy() {
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), json!({})).await;
    let first = h.session_id.clone();
    h.turn("one").await;
    h.send(command("rename", "parser work")).await;
    let (copy, shown) = switch(&mut h, command("branch", "")).await;
    assert_eq!(
        h.store().load(&first).unwrap().title.as_deref(),
        Some("parser work")
    );
    assert_ne!(copy, first);
    assert_eq!(shown.len(), h.store().load(&first).unwrap().messages.len());
    h.turn("two").await;
    let copy = h.store().load(&copy).unwrap();
    assert_eq!(copy.title.as_deref(), Some("parser work (branch)"));
    // the turn went to the copy only
    let has_two = |s: &hae_core::Session| {
        s.messages
            .iter()
            .any(|m| matches!(m, Message::User { content, .. } if content.contains("two")))
    };
    assert!(has_two(&copy) && !has_two(&h.store().load(&first).unwrap()));
    h.shutdown().await;
}

#[tokio::test]
async fn compact_focus_reaches_the_summary_request() {
    let mut h = Harness::start(vec![text("a"), text("summary")], fake_tools(), json!({})).await;
    h.turn("one").await;
    h.send(Op::CompactFocus {
        focus: "the parser".into(),
    })
    .await;
    loop {
        if let AgentEvent::CompactionFinished = recv(&mut h.handle).await {
            break;
        }
    }
    let request = users(&h, 1).join("\n");
    assert!(request.contains("focus on: the parser"), "{request}");
    h.shutdown().await;
}

#[tokio::test]
async fn an_old_session_file_loads() {
    let mut h = Harness::start(vec![], fake_tools(), json!({})).await;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ses_v1.json");
    std::fs::create_dir_all(h.store().dir).unwrap();
    std::fs::copy(fixture, h.store().dir.join("ses_v1.json")).unwrap();
    let (id, shown) = switch(
        &mut h,
        Op::LoadSession {
            id: "ses_v1".into(),
        },
    )
    .await;
    assert_eq!(id, "ses_v1");
    assert!(!shown.is_empty());
    // an unknown id is an error and changes nothing
    h.send(Op::LoadSession {
        id: "ses_none".into(),
    })
    .await;
    loop {
        if let AgentEvent::Error { message } = recv(&mut h.handle).await {
            assert!(
                message.starts_with("cannot load session ses_none"),
                "{message}"
            );
            break;
        }
    }
    h.shutdown().await;
}

/// Permission rules hold in the new session; its asks carry its id; "always" is not carried over.
#[tokio::test]
async fn permission_rules_and_ids_follow_and_always_approvals_do_not() {
    let ask = || calls(&[("a", "ask", r#"{"pattern": "x"}"#)]);
    let mut h = Harness::start(
        vec![ask(), text("a"), ask(), text("b")],
        fake_tools(),
        json!({"permission": {"ask": "ask"}}),
    )
    .await;
    let always = |event: &AgentEvent| match event {
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Always,
        }],
        _ => Vec::new(),
    };
    let asked = |events: &[AgentEvent]| -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::PermissionRequested { request } => Some(request.session_id.clone()),
                _ => None,
            })
            .collect()
    };
    let events = h.turn_with("go", always).await;
    assert_eq!(asked(&events), [h.session_id.clone()]);
    let (second, _) = switch(&mut h, Op::NewSession).await;
    let events = h.turn_with("go", always).await;
    assert_eq!(asked(&events), [second], "asked again, with the new id");
    h.shutdown().await;
}

#[tokio::test]
async fn plan_mode_and_its_reminder_carry_into_the_new_session() {
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), json!({})).await;
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    h.turn("one").await;
    assert!(users(&h, 0).join("").contains(ON));
    switch(&mut h, Op::NewSession).await;
    h.turn("two").await;
    assert!(
        users(&h, 1).join("").contains(ON),
        "the new session is told again"
    );
    h.shutdown().await;
}

#[tokio::test]
async fn each_session_gets_its_own_trace_file_and_verdict() {
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), json!({})).await;
    h.turn("one").await;
    let (second, _) = switch(&mut h, Op::NewSession).await;
    let events = h.turn("two").await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::TurnVerdict { .. })),
        "a verdict per turn"
    );
    let traces = h.dir.path().join("traces");
    let header = |id: &str| -> serde_json::Value {
        let text = std::fs::read_to_string(traces.join(format!("{id}.jsonl"))).unwrap();
        serde_json::from_str(text.lines().next().unwrap()).unwrap()
    };
    assert_eq!(header(&h.session_id)["session"], h.session_id.as_str());
    assert_eq!(header(&second)["session"], second.as_str());
    h.shutdown().await;
}

#[tokio::test]
async fn the_ledger_records_the_new_sessions_turns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.jsonl");
    let provider = ScriptedProvider::new(vec![text("a"), text("b")]);
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), json!({}));
    deps.ledger = Some(Ledger {
        path: path.clone(),
        mode: "tui".into(),
    });
    let mut h = Harness::from_deps(deps, provider, tempfile::tempdir().unwrap()).await;
    h.turn("one").await;
    let (second, _) = switch(&mut h, Op::NewSession).await;
    h.turn("two").await;
    let sessions: Vec<String> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|l| {
            serde_json::from_str::<serde_json::Value>(l).unwrap()["session"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(sessions, [h.session_id.clone(), second]);
    h.shutdown().await;
}

/// The fixture server of `hae-mcp` (built by `cargo test --workspace`).
fn mcp_fixture() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/fixture_server");
    assert!(
        path.exists(),
        "build the MCP fixture first: {}",
        path.display()
    );
    path
}

#[tokio::test]
async fn mcp_servers_keep_running_across_a_switch() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("a"), text("b")]);
    let fixture = mcp_fixture().display().to_string();
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        fake_tools(),
        json!({"mcp": {"fx": {"type": "local", "command": [fixture], "timeout_ms": 10000}}}),
    );
    deps.start_mcp = true;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    loop {
        if let AgentEvent::McpStatusChanged {
            status: McpStatus::Connected { .. },
            ..
        } = recv(&mut h.handle).await
        {
            break;
        }
    }
    h.turn("one").await;
    h.send(Op::NewSession).await;
    let mut restarted = false;
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::McpStatusChanged { .. } => restarted = true,
            AgentEvent::SessionStarted { .. } => break,
            _ => {}
        }
    }
    let events = h.turn("two").await;
    restarted |= events
        .iter()
        .any(|e| matches!(e, AgentEvent::McpStatusChanged { .. }));
    assert!(!restarted, "the server is not restarted");
    let tools: Vec<_> = h.provider.requests()[1]
        .tools
        .iter()
        .map(|t| t.name.clone())
        .collect();
    assert!(tools.contains(&"fx_echo".to_owned()), "{tools:?}");
    h.shutdown().await;
}

#[tokio::test]
async fn ask_user_is_offered_and_counted_afresh_in_the_new_session() {
    let question = || {
        calls(&[(
            "q",
            "ask_user",
            &json!({"question": "Which?", "options": ["a", "b"]}).to_string(),
        )])
    };
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![question(), text("a"), question(), text("b")]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        fake_tools(),
        json!({"knowledge": {"model": {"mode": "off"}}}),
    );
    deps.questions = true;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let answer = |event: &AgentEvent| match event {
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Reject {
                feedback: Some("a".into()),
            },
        }],
        _ => Vec::new(),
    };
    let asked = |events: &[AgentEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, AgentEvent::PermissionRequested { request } if request.permission == "ask_user"))
            .count()
    };
    assert_eq!(asked(&h.turn_with("go", answer).await), 1);
    switch(&mut h, Op::NewSession).await;
    assert_eq!(asked(&h.turn_with("go", answer).await), 1);
    h.shutdown().await;
}

#[tokio::test]
async fn session_start_hooks_run_for_the_new_session() {
    let mut h = Harness::start(
        vec![text("a")],
        fake_tools(),
        json!({"hooks": {"mark": {"event": "session_start", "command": "touch \"started-$HAE_SESSION_ID\""}}}),
    )
    .await;
    h.turn("one").await;
    assert!(
        h.project()
            .join(format!("started-{}", h.session_id))
            .exists()
    );
    let (second, _) = switch(&mut h, Op::NewSession).await;
    // the hooks run after `SessionStarted`, as at engine start
    loop {
        if let AgentEvent::HookFinished { .. } = recv(&mut h.handle).await {
            break;
        }
    }
    assert!(h.project().join(format!("started-{second}")).exists());
    h.shutdown().await;
}

/// T108-008: a mistyped `/team` verb gets its answer while the turn runs, not after it.
#[tokio::test]
async fn a_mistyped_team_verb_is_answered_while_a_turn_runs() {
    let wait = Arc::new(WaitTool::default());
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![calls(&[("w1", "wait", "{}")]), text("done")]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        registry(vec![wait.clone()]),
        json!({}),
    );
    let mut h = Harness::from_deps(deps, provider, dir).await;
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
    h.send(command("team", "snyc")).await;
    let answered = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let AgentEvent::CommandReply { is_error, .. } = recv(&mut h.handle).await {
                break is_error;
            }
        }
    })
    .await;
    assert_eq!(answered, Ok(true), "answered before the turn ended");
    if let Some(token) = wait.token.lock().unwrap().as_ref() {
        token.cancel();
    }
    h.shutdown().await;
}

/// `/new` sent while a turn runs waits for it (`Busy::Wait`): the turn ends and is saved in the
/// old session before the switch; nothing is dropped.
#[tokio::test]
async fn new_never_drops_a_running_turn() {
    let wait = Arc::new(WaitTool::default());
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![calls(&[("w1", "wait", "{}")]), text("done")]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        registry(vec![wait.clone()]),
        json!({}),
    );
    let mut h = Harness::from_deps(deps, provider, dir).await;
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
    h.send(command("new", "")).await;
    // the tool ends on its own (the token is cancelled from outside the engine)
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    if let Some(token) = wait.token.lock().unwrap().as_ref() {
        token.cancel();
    }
    let mut order = Vec::new();
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::TurnFinished { .. } => order.push("turn"),
            AgentEvent::CommandReply { .. } => order.push("reply"),
            AgentEvent::SessionStarted { .. } => break,
            _ => {}
        }
    }
    assert_eq!(order, ["turn", "reply"]);
    let old = h.store().load(&h.session_id).unwrap();
    assert!(
        old.messages
            .iter()
            .any(|m| matches!(m, Message::User { content, .. } if content == "go"))
    );
    h.shutdown().await;
}

/// T46-002: opening a saved chat, changing its model and leaving it sends nothing, so its
/// `updated_at` stays: the web sidebar does not list it under Today.
#[tokio::test]
async fn opening_and_leaving_a_chat_keeps_its_time() {
    let mut h = Harness::start(vec![], fake_tools(), json!({})).await;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ses_v1.json");
    std::fs::create_dir_all(h.store().dir).unwrap();
    std::fs::copy(fixture, h.store().dir.join("ses_v1.json")).unwrap();
    let before = h.store().load("ses_v1").unwrap().updated_at;
    switch(
        &mut h,
        Op::LoadSession {
            id: "ses_v1".into(),
        },
    )
    .await;
    h.send(Op::SetThinking { enabled: false }).await;
    switch(&mut h, Op::NewSession).await;
    let store = h.store();
    let _dir = h.shutdown().await;
    let after = store.load("ses_v1").unwrap();
    assert_eq!(after.updated_at, before);
    assert!(!after.thinking, "the setting was still saved");
}
