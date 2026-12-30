//! `ask_user` wherever a person can answer (docs/design/V0.2.1-ASK-USER.md, package A1): offered
//! in every mode when the front end sets `EngineDeps::questions` (the TUI), never to `hae run`
//! outside plan mode, a subagent or `/learn`; a forced ask whose answer is text.
#![cfg(unix)]

mod common;

use common::*;
use hae_core::{Ledger, spawn_with_mode};
use hae_protocol::{
    AgentEvent, Evidence, Message, Op, PermissionAction, PermissionMode, PermissionReply,
    PermissionRule, Ruleset, TurnEnd,
};
use hae_provider::ChatRequest;
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const LINE: &str = "- Before you start, check the request: if it does not say what to build, where it goes, or what it must contain, call ask_user first (one question, 2 to 4 options). If it says all three, work on without asking.";

const MODES: [PermissionMode; 5] = [
    PermissionMode::Manual,
    PermissionMode::AcceptEdits,
    PermissionMode::Auto,
    PermissionMode::Yolo,
    PermissionMode::Plan,
];

/// A harness in `mode` (yolo allowed), `questions` as the TUI sets it, and `user` rules also in
/// the non-project floor.
async fn started(
    script: Vec<Reply>,
    config: Value,
    mode: PermissionMode,
    questions: bool,
    user: &[PermissionRule],
) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(dir.path(), provider.clone(), registry(), config);
    deps.questions = questions;
    deps.config.trusted_permission = Ruleset(user.to_vec());
    deps.ledger = Some(Ledger {
        path: dir.path().join("ledger.jsonl"),
        mode: "tui".into(),
    });
    let mut handle = spawn_with_mode(deps, mode, true);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    Harness {
        handle,
        provider,
        dir,
        session_id,
    }
}

fn registry() -> ToolRegistry {
    ToolRegistry::with_builtins()
}

fn tool_names(request: &ChatRequest) -> Vec<String> {
    request.tools.iter().map(|t| t.name.clone()).collect()
}

fn system(request: &ChatRequest) -> &str {
    match &request.messages[0] {
        Message::System { content } => content,
        other => panic!("{other:?}"),
    }
}

fn ask_user(id: &str, args: Value) -> Reply {
    calls(&[(id, "ask_user", &args.to_string())])
}

fn question() -> Value {
    json!({"question": "Which page?", "options": ["a", "b"]})
}

fn answer(text: &str) -> impl FnMut(&AgentEvent) -> Vec<Op> {
    let text = text.to_owned();
    move |event| match event {
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Reject {
                feedback: Some(text.clone()),
            },
        }],
        _ => Vec::new(),
    }
}

fn asked(events: &[AgentEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request.permission.clone()),
            _ => None,
        })
        .collect()
}

fn rule(permission: &str, action: PermissionAction) -> PermissionRule {
    PermissionRule {
        permission: permission.into(),
        pattern: "*".into(),
        action,
    }
}

/// With `questions` every mode offers the tool and the system prompt has the line; without it
/// only plan mode offers it, and no prompt has the line.
#[tokio::test]
async fn ask_user_offered_in_every_tui_mode() {
    for questions in [true, false] {
        for mode in MODES {
            let mut h = started(vec![text("ok")], json!({}), mode, questions, &[]).await;
            h.turn("hi").await;
            let request = h.provider.requests().remove(0);
            let offered = tool_names(&request).contains(&"ask_user".to_owned());
            assert_eq!(
                offered,
                questions || mode == PermissionMode::Plan,
                "{mode:?} questions={questions}"
            );
            assert_eq!(
                system(&request).contains(LINE),
                questions,
                "{mode:?} questions={questions}"
            );
        }
    }
}

/// The TUI's first request, pinned as `extensions_off` pins the headless one: the messages
/// without the system prompt (machine-specific), the tool names, the `ask_user` definition and
/// the system prompt's `# Harness` list.
#[tokio::test]
async fn ask_user_tui_first_request() {
    let mut h = started(
        vec![text("ok")],
        json!({}),
        PermissionMode::Manual,
        true,
        &[],
    )
    .await;
    h.turn("hi").await;
    let request = h.provider.requests().remove(0);
    let system = system(&request);
    let harness =
        &system[system.find("# Harness").unwrap()..system.find("# Communication").unwrap()];
    let pinned = json!({
        "messages": request.messages.iter().filter(|m| !matches!(m, Message::System { .. })).collect::<Vec<_>>(),
        "tools": tool_names(&request),
        "ask_user": request.tools.iter().find(|t| t.name == "ask_user"),
        "harness": harness,
    });
    insta::assert_json_snapshot!("ask_user__tui_first_request", pinned);
}

/// In auto and yolo the question still reaches the user, under the user's `ask_user: allow`
/// too, and the answer is the tool result.
#[tokio::test]
async fn ask_user_asks_in_auto_and_yolo() {
    let allow = [rule("ask_user", PermissionAction::Allow)];
    for mode in [PermissionMode::Auto, PermissionMode::Yolo] {
        for (config, user) in [
            (json!({}), &[][..]),
            (json!({"permission": {"ask_user": "allow"}}), &allow[..]),
        ] {
            let script = vec![ask_user("q", question()), text("ok")];
            let mut h = started(script, config.clone(), mode, true, user).await;
            let events = h.turn_with("make a page", answer("b")).await;
            assert_eq!(asked(&events), ["ask_user"], "{mode:?} {config}");
            assert_eq!(finish_reason(&events), TurnEnd::Completed);
            assert_eq!(
                tool_results(&h.provider.requests()[1])[0].1,
                "The user answered: b"
            );
        }
    }
}

/// Three answered questions per turn outside plan mode; the 4th says what to do instead. An
/// invalid call does not count, a cancel ends the turn, and the next turn has three again.
#[tokio::test]
async fn ask_user_rate_guard_outside_plan() {
    let mut script = vec![ask_user(
        "bad",
        json!({"question": "x?", "options": ["one"]}),
    )];
    script
        .extend((0..4).map(|i| ask_user(&format!("q{i}"), json!({"question": format!("q{i}?")}))));
    // A turn ending on a failed call gets the failure reminder and one more step.
    script.push(calls(&[("l", "list", "{}")]));
    script.push(text("ok"));
    script.push(ask_user("c", question()));
    script.push(ask_user("n", question()));
    script.push(text("ok"));
    let mut h = started(
        script,
        json!({"knowledge": {"model": {"mode": "off"}}}),
        PermissionMode::Auto,
        true,
        &[],
    )
    .await;
    let events = h.turn_with("go", answer("yes")).await;
    assert_eq!(asked(&events), ["ask_user"; 3]);
    let results = tool_results(&h.provider.requests()[6]);
    assert!(
        results[0]
            .1
            .starts_with("The arguments provided to the tool are invalid")
    );
    assert_eq!(
        results[4].1,
        "enough questions: decide yourself, state the assumption in your answer, and continue"
    );
    let events = h
        .turn_with("again", |event| match event {
            AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject { feedback: None },
            }],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::PermissionRejected);
    let events = h.turn_with("third", answer("fine")).await;
    assert_eq!(asked(&events), ["ask_user"], "the counter starts again");
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}

/// `/learn`'s turn never sees the tool and a call is denied; a `task` child's request has none.
#[tokio::test]
async fn ask_user_hidden_from_learn_and_children() {
    let script = vec![text("ok"), ask_user("q", question()), text("added")];
    let mut h = started(script, json!({}), PermissionMode::Manual, true, &[]).await;
    h.turn("hi").await;
    h.send(Op::RunCommand {
        name: "learn".into(),
        arguments: String::new(),
        attachments: Vec::new(),
    })
    .await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(asked(&events).is_empty(), "{events:?}");
    let requests = h.provider.requests();
    assert!(!tool_names(&requests[1]).contains(&"ask_user".to_owned()));
    assert!(!system(&requests[1]).contains(LINE));
    assert_eq!(
        tool_results(&requests[2])[0].1,
        "Permission denied: ask_user *"
    );

    let config = json!({"agent": {"review": {"mode": "subagent", "description": "Reviews.", "prompt": "You review."}}});
    let task =
        json!({"description": "Review", "subagent_type": "review", "prompt": "Look in this project."}).to_string();
    let script = vec![
        calls(&[("t", "task", &task)]),
        text("child done"),
        text("done"),
    ];
    let mut h = started(script, config, PermissionMode::Manual, true, &[]).await;
    let events = h.turn_with("review it", answer("ok")).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    let requests = h.provider.requests();
    assert!(tool_names(&requests[0]).contains(&"ask_user".to_owned()));
    assert!(
        !tool_names(&requests[1]).contains(&"ask_user".to_owned()),
        "the child's request: {:?}",
        tool_names(&requests[1])
    );
}

/// The user's `"ask_user": "deny"` is the off switch: no tool, no line, a call is denied.
#[tokio::test]
async fn ask_user_denied_by_config_is_hidden() {
    let deny = [rule("ask_user", PermissionAction::Deny)];
    let script = vec![ask_user("q", question()), text("ok")];
    let mut h = started(
        script,
        json!({"permission": {"ask_user": "deny"}}),
        PermissionMode::Manual,
        true,
        &deny,
    )
    .await;
    let events = h.turn("go").await;
    assert!(asked(&events).is_empty());
    let requests = h.provider.requests();
    assert!(!tool_names(&requests[0]).contains(&"ask_user".to_owned()));
    assert!(!system(&requests[0]).contains(LINE));
    assert_eq!(
        tool_results(&requests[1])[0].1,
        "Permission denied: ask_user *"
    );
}

/// An answered question is not evidence of work: the turn is `no_change` and the trace records
/// the call as class `other`.
#[tokio::test]
async fn ask_user_is_not_evidence() {
    let script = vec![ask_user("q", question()), text("ok")];
    let mut h = started(script, json!({}), PermissionMode::Manual, true, &[]).await;
    let events = h.turn_with("go", answer("b")).await;
    let verdict = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.clone()),
            _ => None,
        })
        .expect("a verdict");
    assert_eq!(verdict.evidence, Evidence::NoChange);
    let trace = std::fs::read_to_string(
        h.dir
            .path()
            .join("traces")
            .join(format!("{}.jsonl", h.session_id)),
    )
    .unwrap();
    let call = trace
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|r| r["kind"] == "call" && r["tool"] == "ask_user")
        .unwrap_or_else(|| panic!("{trace}"));
    assert_eq!(call["class"], "other", "{call}");
}

/// A question cut off by an interrupt is `[Tool execution was interrupted]` in the session; on
/// resume the model sees it with no reminder.
#[tokio::test]
async fn ask_user_interrupted_is_neutral() {
    let script = vec![ask_user("q", question())];
    let mut h = started(script, json!({}), PermissionMode::Manual, true, &[]).await;
    let events = h
        .turn_with("go", |event| match event {
            AgentEvent::PermissionRequested { .. } => vec![Op::Interrupt],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    let id = h.session_id.clone();
    let dir = h.shutdown().await;
    let provider = ScriptedProvider::new(vec![text("again")]);
    let mut deps = deps(dir.path(), provider.clone(), registry(), json!({}));
    deps.questions = true;
    deps.resume = Some(id);
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn("continue").await;
    let request = h.provider.requests().remove(0);
    let results = tool_results(&request);
    assert_eq!(
        results,
        [(
            "q".to_owned(),
            "[Tool execution was interrupted]".to_owned()
        )]
    );
    assert!(
        !request.messages[1..]
            .iter()
            .any(|m| format!("{m:?}").contains("<system-reminder>")),
        "{:?}",
        request.messages
    );
}

/// T108-003: where a person can answer, plan mode still asks for approval and says nothing of a run
/// that ends with the plan.
#[tokio::test]
async fn a_plan_with_a_person_there_waits_for_approval() {
    let mut h = started(vec![text("ok")], json!({}), PermissionMode::Plan, true, &[]).await;
    h.turn("go").await;
    let request = h.provider.requests().remove(0);
    let sent = format!("{:?} {:?}", request.messages, request.tools);
    assert!(sent.contains("Plan mode is on") && sent.contains("wait for approval"));
    assert!(!sent.contains("Nobody is at the keyboard"), "{sent}");
}
