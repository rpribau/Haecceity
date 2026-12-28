//! `/learn` and `.hae/learned.md` (design §B6 item 3): the hidden `learn` agent, its
//! consent ask, the session summary, and the 4 KiB cap of the loaded file.

mod common;

use common::*;
use hae_core::{Ledger, load_instructions};
use hae_protocol::{AgentEvent, Message, Op, PermissionReply, PermissionRequest, TurnEnd};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const LEARNED: &str = ".hae/learned.md";

fn learn() -> Op {
    Op::RunCommand {
        name: "learn".into(),
        arguments: String::new(),
        attachments: Vec::new(),
    }
}

fn write(id: &str, path: &str) -> (String, String, String) {
    let args = json!({"filePath": path, "content": "Run `make check` before committing.\n"});
    (id.into(), "write".into(), args.to_string())
}

/// A turn `hi` → `ok`, then `/learn` whose model writes `src/x.rs` and `learned.md` and runs
/// `bash`; every ask is answered `reply`. Returns the harness, the `/learn` events and the asks.
async fn learn_session(
    config: Value,
    reply: PermissionReply,
) -> (Harness, Vec<AgentEvent>, Vec<PermissionRequest>) {
    let owned: Vec<_> = [
        write("w1", "src/x.rs"),
        write("w2", LEARNED),
        (
            "b1".into(),
            "bash".into(),
            json!({"command": "true"}).to_string(),
        ),
    ]
    .into();
    let refs: Vec<(&str, &str, &str)> = owned
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    let script = vec![text("ok"), calls(&refs), text("added")];
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        config,
    );
    deps.ledger = Some(Ledger {
        path: dir.path().join("ledger.jsonl"),
        mode: "tui".into(),
    });
    let mut h = Harness::from_deps(deps, provider, dir).await;
    assert_eq!(finish_reason(&h.turn("hi").await), TurnEnd::Completed);
    h.send(learn()).await;
    let mut asks = Vec::new();
    let events = h
        .collect(&mut |e| match e {
            AgentEvent::PermissionRequested { request } => {
                asks.push(request.clone());
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: reply.clone(),
                }]
            }
            _ => Vec::new(),
        })
        .await;
    (h, events, asks)
}

/// `(output, is_error)` of the tool call `id`.
fn finished(events: &[AgentEvent], id: &str) -> (String, bool) {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id,
                output,
                is_error,
                ..
            } if call_id == id => Some((output.clone(), *is_error)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result for {id}: {events:?}"))
}

fn denied(events: &[AgentEvent], id: &str) -> bool {
    let (output, is_error) = finished(events, id);
    is_error && output.starts_with("Permission denied:")
}

fn last_user(h: &Harness) -> String {
    let requests = h.provider.requests();
    requests
        .last()
        .unwrap()
        .messages
        .iter()
        .rev()
        .find_map(|m| match m {
            Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap()
}

#[tokio::test]
async fn learn_edits_only_learned_md_after_an_ask() {
    let (h, events, asks) = learn_session(json!({}), PermissionReply::Once).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let message = last_user(&h);
    assert!(message.starts_with("Review this conversation"), "{message}");
    assert!(
        message.contains("The harness counted: 1 turns (1 completed), 1 steps;"),
        "{message}"
    );
    assert!(denied(&events, "w1"));
    assert!(denied(&events, "b1"));
    let (out, err) = finished(&events, "w2");
    assert!(!err, "learned.md is written: {out}");
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].permission, "edit");
    assert!(asks[0].patterns[0].ends_with(LEARNED), "{asks:?}");
    let project = h.project();
    assert!(!project.join("src/x.rs").exists());
    assert!(
        std::fs::read_to_string(project.join(LEARNED))
            .unwrap()
            .contains("make check")
    );
    let ledger = std::fs::read_to_string(h.dir.path().join("ledger.jsonl")).unwrap();
    let agents: Vec<String> = ledger
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["agent"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(agents, ["build", "learn"]);
    h.shutdown().await;
}

#[tokio::test]
async fn rejecting_the_ask_discards_the_lines() {
    let (h, events, asks) =
        learn_session(json!({}), PermissionReply::Reject { feedback: None }).await;
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert!(finished(&events, "w2").1);
    assert!(!h.project().join(LEARNED).exists());
    h.shutdown().await;
}

#[tokio::test]
async fn configuration_does_not_widen_the_learn_agent() {
    let allow = json!({"edit": "allow", "bash": "allow"});
    let config = json!({"permission": allow, "agent": {"learn": {"permission": allow}}});
    let (h, events, asks) = learn_session(config, PermissionReply::Once).await;
    assert!(denied(&events, "w1"));
    assert!(denied(&events, "b1"));
    assert_eq!(asks.len(), 1, "learned.md still asks: {asks:?}");
    assert!(!h.project().join("src/x.rs").exists());
    h.shutdown().await;
}

#[tokio::test]
async fn a_custom_learn_command_runs_instead() {
    let config = json!({"command": {"learn": {"template": "my own learn"}}});
    let mut h = Harness::start(vec![text("ok")], fake_tools(), config).await;
    h.send(learn()).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(last_user(&h), "my own learn");
    h.shutdown().await;
}

#[tokio::test]
async fn learn_is_hidden_from_tab_and_task() {
    let config = json!({"agent": {"review": {"mode": "subagent", "description": "Reviews."}}});
    let mut h = Harness::start(vec![text("ok")], fake_tools(), config).await;
    h.send(Op::SetAgent {
        name: "learn".into(),
    })
    .await;
    assert!(matches!(
        recv(&mut h.handle).await,
        AgentEvent::Error { message } if message == "unknown agent learn"
    ));
    h.turn("hi").await;
    let requests = h.provider.requests();
    let task = requests[0].tools.iter().find(|t| t.name == "task").unwrap();
    assert_eq!(
        task.parameters["properties"]["subagent_type"]["enum"],
        json!(["review"])
    );
    h.shutdown().await;
}

/// `n` lines of 100 bytes: `line 0000 …`.
fn lines(n: usize) -> String {
    (0..n)
        .map(|i| format!("line {i:04} {}\n", "x".repeat(89)))
        .collect()
}

#[test]
fn load_instructions_places_learned_md_and_cuts_it_at_4_kib() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".hae")).unwrap();
    std::fs::write(root.join("AGENTS.md"), "agents rules").unwrap();
    std::fs::write(root.join("extra.md"), "extra rules").unwrap();
    std::fs::write(root.join(LEARNED), "learned rule\n").unwrap();
    let config: hae_config::Config =
        serde_json::from_value(json!({"instructions": ["extra.md", LEARNED]})).unwrap();
    let mut warnings = Vec::new();
    let instructions = load_instructions(root, root, &config, &mut warnings);
    let find = |content: &str| instructions.iter().position(|(_, c)| c == content);
    let learned = find("learned rule\n").unwrap();
    assert!(find("agents rules").unwrap() < learned);
    assert!(learned < find("extra rules").unwrap());
    assert_eq!(instructions.len(), find("extra rules").unwrap() + 1);
    assert!(warnings.is_empty(), "{warnings:?}");

    // 50 lines of 100 bytes: 40 fit in 4 096 bytes.
    std::fs::write(root.join(LEARNED), lines(50)).unwrap();
    let instructions = load_instructions(root, root, &config, &mut warnings);
    let (_, content) = instructions
        .iter()
        .find(|(p, _)| p.ends_with(LEARNED))
        .unwrap();
    assert_eq!(*content, lines(40));
    assert_eq!(
        warnings,
        ["learned.md is over 4 KiB; only the first 4000 bytes are used"]
    );
    assert_eq!(
        instructions
            .iter()
            .filter(|(p, _)| p.ends_with(LEARNED))
            .count(),
        1,
        "an `instructions` entry naming it does not load it uncut"
    );
}

#[tokio::test]
async fn the_engine_warns_and_sends_the_cut_file() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".hae")).unwrap();
    std::fs::write(project.join(LEARNED), lines(50)).unwrap();
    let provider = ScriptedProvider::new(vec![text("ok")]);
    let deps = deps(dir.path(), provider.clone(), fake_tools(), json!({}));
    let mut h = Harness::from_deps(deps, provider, dir).await;
    assert!(matches!(
        recv(&mut h.handle).await,
        AgentEvent::Error { message }
            if message == "config: learned.md is over 4 KiB; only the first 4000 bytes are used"
    ));
    h.turn("hi").await;
    let Message::System { content } = &h.provider.requests()[0].messages[0] else {
        panic!("no system prompt");
    };
    assert!(content.contains("line 0039"));
    assert!(!content.contains("line 0040"));
    h.shutdown().await;
}
