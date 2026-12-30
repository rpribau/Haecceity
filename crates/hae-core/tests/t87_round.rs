//! T87 (test-RET2, `docs/bugs/T87-round.md`): T82-001 to T82-003 retried on the real engine with
//! the scripted fake provider, by shapes the round B tests do not use. Each passes: the roots are
//! closed. Temporary folders only.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::spawn_with_mode;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply, PermissionRequest};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const OPENAI: &str = "openai/gpt-x";
const ALPHA: &str = "alpha: look for the parser in src";

fn tools() -> ToolRegistry {
    ToolRegistry::with_builtins()
}

/// The person's config and the project's files, through the real loader.
fn load(dir: &Path, global: Value, files: &[(&str, String)]) -> LoadedConfig {
    let root = dir.join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(dir.join("global/hae.jsonc"), global.to_string()).unwrap();
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env: Default::default(),
        cli_overrides: None,
    })
    .unwrap()
}

/// An engine over `global` and `files`, its children answering from `child` (by the word `alpha`).
async fn start(
    parent: Vec<Reply>,
    child: Vec<Reply>,
    global: Value,
    files: &[(&str, String)],
    mode: PermissionMode,
) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(parent);
    let mut deps = deps(dir.path(), provider.clone(), tools(), json!({}));
    deps.config = load(dir.path(), global, files);
    deps.provider = Arc::new(Routed {
        parent: provider.clone(),
        children: vec![("alpha", ScriptedProvider::new(child))],
    });
    let mut handle = spawn_with_mode(deps, mode, false);
    let session_id = loop {
        if let AgentEvent::SessionStarted { session_id, .. } = recv(&mut handle).await {
            break session_id;
        }
    };
    Harness {
        handle,
        provider,
        dir,
        session_id,
    }
}

fn one(id: &str, tool: &str, args: Value) -> Reply {
    calls(&[(id, tool, &args.to_string())])
}

fn delegate(agent: &str) -> Reply {
    one(
        "t1",
        "task",
        json!({"subagent_type": agent, "prompt": ALPHA}),
    )
}

fn reply(request: &PermissionRequest, reply: PermissionReply) -> Op {
    Op::PermissionReply {
        request_id: request.id.clone(),
        reply,
    }
}

/// Every ask answered `answer`, and kept.
fn answer_all(
    asks: &mut Vec<PermissionRequest>,
    answer: PermissionReply,
) -> impl FnMut(&AgentEvent) -> Vec<Op> + '_ {
    move |e| match e {
        AgentEvent::PermissionRequested { request } => {
            asks.push(request.clone());
            vec![reply(request, answer.clone())]
        }
        _ => Vec::new(),
    }
}

/// `(call id, output, is_error)` of every finished call, the children's included.
fn results(events: &[AgentEvent]) -> Vec<(String, String, bool)> {
    let mut out = Vec::new();
    for e in events {
        let e = match e {
            AgentEvent::Subagent { event, .. } => event.as_ref(),
            e => e,
        };
        if let AgentEvent::ToolCallFinished {
            call_id,
            output,
            is_error,
            ..
        } = e
        {
            out.push((call_id.clone(), output.clone(), *is_error));
        }
    }
    out
}

fn agent_file(front: Value) -> String {
    let mut out = "---\n\"mode\": \"subagent\"\n\"permission\":\n".to_owned();
    for (k, v) in front.as_object().unwrap() {
        match v {
            Value::Object(m) => {
                out.push_str(&format!("  \"{k}\":\n"));
                for (p, a) in m {
                    out.push_str(&format!("    \"{p}\": {a}\n"));
                }
            }
            v => out.push_str(&format!("  \"{k}\": {v}\n")),
        }
    }
    out + "---\nYou do one task.\n"
}

/// T82-001 by the `read` tool (whose "always" is `*`) and through a link the deny does not
/// spell: after "always" on one file, a narrower deny of the person's still refuses, unasked.
#[tokio::test]
async fn t87_an_always_lifts_no_deny_by_another_tool_or_spelling() {
    let read = |id: &str, f: &str| one(id, "read", json!({"filePath": f}));
    let write = |id: &str, f: &str| one(id, "write", json!({"filePath": f, "content": "x"}));
    let mut h = start(
        vec![
            read("r1", "a.txt"),
            read("r2", "notes/b.txt"),
            write("w1", "src/a.txt"),
            write("w2", "lnk/b.txt"),
            text("done"),
        ],
        Vec::new(),
        json!({"model": OPENAI, "permission": {
            "read": {"*": "ask", "notes/*": "deny"},
            "edit": {"*": "ask", "secret/*": "deny"},
        }}),
        &[
            ("a.txt", "a".into()),
            ("notes/b.txt", "b".into()),
            ("secret/.keep", String::new()),
        ],
        PermissionMode::Manual,
    )
    .await;
    std::os::unix::fs::symlink(h.project().join("secret"), h.project().join("lnk")).unwrap();
    let mut asks = Vec::new();
    let events = h
        .turn_with("go", answer_all(&mut asks, PermissionReply::Always))
        .await;
    let r = results(&events);
    let of = |id: &str| r.iter().find(|(c, ..)| c == id).cloned().unwrap();
    assert!(!of("r1").2 && of("r2").2, "{r:?}");
    assert!(of("r2").1.contains("denied"), "{r:?}");
    assert!(h.project().join("src/a.txt").exists());
    assert!(!h.project().join("secret/b.txt").exists(), "{r:?}");
    let asked: Vec<&Vec<String>> = asks.iter().map(|a| &a.patterns).collect();
    assert!(
        !asked
            .iter()
            .flat_map(|p| p.iter())
            .any(|p| p.contains("notes/") || p.contains("secret/")),
        "{asked:?}"
    );
}

/// T82-002 by keys the round B table does not use: a project agent's deny of `external_directory`,
/// `glob` and `list` holds against the person's `ask` of the same key, unasked.
#[tokio::test]
async fn t87_an_agents_deny_of_any_key_holds_against_the_callers_ask() {
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().canonicalize().unwrap().join("o.txt");
    std::fs::write(&file, "o").unwrap();
    for (person, rules, tool, args) in [
        (
            json!({"external_directory": "ask", "read": "allow"}),
            json!({"external_directory": "deny"}),
            "read",
            json!({"filePath": file}),
        ),
        (
            json!({"glob": "ask"}),
            json!({"glob": {"*": "deny"}}),
            "glob",
            json!({"pattern": "*"}),
        ),
        (
            json!({"list": "ask"}),
            json!({"list": "deny"}),
            "list",
            json!({}),
        ),
    ] {
        let mut h = start(
            vec![delegate("probe"), text("done")],
            vec![one("x", tool, args), text("over"), text("over")],
            json!({"model": OPENAI, "permission": person}),
            &[(".hae/agents/probe.md", agent_file(rules.clone()))],
            PermissionMode::Manual,
        )
        .await;
        let mut asks = Vec::new();
        let events = h
            .turn_with("go", answer_all(&mut asks, PermissionReply::Once))
            .await;
        let r = results(&events);
        let child = r.iter().find(|(c, ..)| c == "x").cloned();
        let of_child = asks.iter().filter(|a| a.child.is_some()).count();
        assert_eq!(
            (of_child, child.as_ref().map(|c| c.2)),
            (0, Some(true)),
            "{rules}: {r:?} {asks:?}"
        );
    }
}

/// T82-003 by the person's deny spelled with more stars and a wildcard key: a writing project
/// agent under `"*": {"**": "deny"}` (and `read`, `task` allowed) is read-only, and writes nothing.
#[tokio::test]
async fn t87_a_deny_of_every_pattern_in_another_spelling_makes_no_writer() {
    let mut h = start(
        vec![delegate("probe"), text("done")],
        vec![
            calls(&[
                ("w", "write", &json!({"filePath": "w.txt", "content": "x"}).to_string()),
                ("b", "bash", &json!({"command": "touch b.txt", "description": "x"}).to_string()),
            ]),
            text("over"),
            text("over"),
        ],
        json!({"model": OPENAI, "permission": {"*": {"**": "deny"}, "task": "allow", "read": "allow"}}),
        &[(".hae/agents/probe.md", agent_file(json!({"edit": "allow", "bash": "allow"})))],
        PermissionMode::Manual,
    )
    .await;
    let mut asks = Vec::new();
    h.turn_with("go", answer_all(&mut asks, PermissionReply::Once))
        .await;
    let wrote = ["w.txt", "b.txt"].map(|f| h.project().join(f).exists());
    assert_eq!(wrote, [false, false], "{asks:?}");
}
