//! F3 end to end: markdown agents and commands through the real binary (design
//! `V0.1-EXTENSIONS.md` B1), `hae extensions`, and config warnings as `error` events.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::AgentEvent;
use serde_json::json;

const REVIEW: &str = r#"---
description: Reviews the current diff for bugs. Read-only.
mode: subagent
temperature: 0.2
steps: 30
permission:
  edit: deny
  bash:
    "*": ask
    "git diff*": allow
    "git log*": allow
---
You review code changes.
"#;
const TEST: &str = "---\ndescription: Run the test suite and fix failures\nagent: build\n---\nRun `cargo test --offline`. $ARGUMENTS\n";

fn errors(run: &Run) -> Vec<String> {
    run.events_sans_notice()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn markdown_command_runs_headless() {
    let p = Project::new();
    p.write(".hae/commands/test.md", TEST);
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "/test only the parser"],
    )
    .await;
    assert!(run.success, "{run:?}");
    let request = &server.requests()[0];
    let messages = request["messages"].as_array().unwrap();
    assert_eq!(
        messages.last().unwrap()["content"],
        "Run `cargo test --offline`. only the parser"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn markdown_agent_body_is_the_system_prompt() {
    let p = Project::new();
    p.write(
        ".claude/agents/focus.md",
        "---\nname: focus\ntools: Read, Grep\n---\nYou only read and search.\n",
    );
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--agent", "focus", "--format", "json", "go"],
    )
    .await;
    assert!(run.success, "{run:?}");
    let request = &server.requests()[0];
    let system = request["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("You only read and search."), "{system}");
    // `tools: Read, Grep` is an allowlist: the edit tools are denied, so not offered.
    let tools: Vec<&str> = request["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(
        tools.contains(&"read") && !tools.contains(&"edit"),
        "{tools:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn extensions_lists_sources_and_warnings() {
    let p = Project::new();
    p.write(".hae/agents/review.md", REVIEW);
    p.write(".hae/commands/test.md", TEST);
    p.write(".claude/commands/lint.md", "Lint.\n");
    p.write(".hae/commands/lint.md", "Lint better.\n");
    p.write(
        ".claude/agents/reviewer.md",
        "---\ncolor: blue\n---\nReview.\n",
    );
    p.write(".claude/agents/plan.md", "Plan differently.\n");
    p.write("../config/hae/commands/global.md", "A global command.\n");
    // No API key or server is needed.
    let run = hae(&p, &json!({}), &["extensions"]).await;
    assert!(run.success, "{run:?}");
    let has = |pattern: &str| {
        let re = columns(pattern);
        run.stdout.lines().any(re)
    };
    assert!(has("agent build built-in ok"), "{run:?}");
    assert!(has("agent review .hae/agents/review.md ok"), "{run:?}");
    assert!(
        // v0.2.1: plan is a permission mode, so a `plan` agent is ignored, not a built-in override.
        has("agent plan .claude/agents/plan.md ignored (plan is a permission mode)"),
        "{run:?}"
    );
    assert!(has("command test .hae/commands/test.md ok"), "{run:?}");
    assert!(
        has("command lint .claude/commands/lint.md shadowed by .hae/commands/lint.md"),
        "{run:?}"
    );
    assert!(
        has("command global ~/config/hae/commands/global.md ok"),
        "{run:?}"
    );
    for warning in [
        "warning: .claude/agents/reviewer.md: field `color` is not supported; ignored",
        "warning: .claude/commands/lint.md: command 'lint' is shadowed by .hae/commands/lint.md",
    ] {
        assert!(run.stdout.contains(warning), "{warning}\n{run:?}");
    }
}

/// `a b c` matches a line whose whitespace-separated columns are exactly `a`, `b`, `c` (the
/// status column may hold spaces).
fn columns(pattern: &str) -> impl Fn(&str) -> bool {
    let words: Vec<String> = pattern.split(' ').map(str::to_owned).collect();
    move |line| line.split_whitespace().eq(words.iter().map(String::as_str))
}

#[tokio::test(flavor = "multi_thread")]
async fn extensions_fails_on_a_broken_config() {
    let p = Project::new();
    p.write("hae.jsonc", "{ not json");
    let run = hae(&p, &json!({}), &["extensions"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("hae.jsonc"), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn load_warning_is_an_error_event() {
    let p = Project::new();
    p.write(".hae/agents/bad.md", "---\nsteps: lots\n---\n");
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert!(run.success, "{run:?}");
    let events = run.events_sans_notice();
    assert!(
        matches!(events[0], AgentEvent::SessionStarted { .. }),
        "{run:?}"
    );
    assert!(
        matches!(&events[1], AgentEvent::Error { message }
            if message.starts_with("config: .hae/agents/bad.md: invalid value at agent.bad.steps")),
        "{run:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resumed_session_whose_agent_vanished_reports_it() {
    let p = Project::new();
    let focus = p.write(".hae/agents/focus.md", "Focus.\n");
    let server = MockNvidia::start(vec![answer("one"), answer("two")]).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--agent", "focus", "go"]).await;
    assert!(run.success, "{run:?}");
    std::fs::remove_file(focus).unwrap();
    let run = hae(
        &p,
        &cfg,
        &["run", "--continue", "--format", "json", "again"],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert_eq!(
        errors(&run),
        ["config: session agent 'focus' no longer exists; using 'build'"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn extensions_lists_hooks_and_lsp_servers() {
    let p = Project::new();
    p.write(
        "../config/hae/hae.jsonc",
        r#"{"hooks": {"fmt": {"event": "post_tool", "command": "fmt"}}}"#,
    );
    p.write(
        "hae.jsonc",
        r#"{
            "hooks": {"check": {"event": "turn_end", "command": "make check"}},
            "lsp": {"servers": {"acme-ls": {"command": ["acme-ls"], "extensions": ["acme"]}}}
        }"#,
    );
    let run = hae(&p, &json!({}), &["extensions"]).await;
    assert!(run.success, "{run:?}");
    let has = |pattern: &str| run.stdout.lines().any(columns(pattern));
    assert!(has("hook fmt ~/config/hae/hae.jsonc trusted"), "{run:?}");
    assert!(has("hook check hae.jsonc needs approval"), "{run:?}");
    assert!(
        has(
            "lsp acme-ls hae.jsonc needs approval, off (the web page turns it on: Settings › Code helpers)"
        ),
        "{run:?}"
    );
    assert!(
        has("lsp rust-analyzer built-in off (the web page turns it on: Settings › Code helpers)"),
        "{run:?}"
    );

    // With `extensions.project` false the project's hook and server are gone.
    let run = hae(
        &p,
        &json!({"extensions": {"project": false}}),
        &["extensions"],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert!(
        !run.stdout.contains("check") && !run.stdout.contains("acme-ls"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .lines()
            .any(columns("hook fmt ~/config/hae/hae.jsonc trusted")),
        "{run:?}"
    );
}

/// T37-001: a rustup proxy on `PATH` with no component is not listed as usable. rustup can link its
/// proxies as hard links (`RUSTUP_HARDLINK_PROXIES`), so `rust-analyzer` is one here. The fake
/// `rustup` is never run, and `HOME` has no toolchain.
#[tokio::test(flavor = "multi_thread")]
async fn rustup_proxy_without_its_component_is_not_listed_as_on_path() {
    let p = Project::new();
    let bin = p.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let rustup = bin.join("rustup");
    std::fs::write(
        &rustup,
        "#!/bin/sh\necho \"error: Unknown binary\" >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::hard_link(&rustup, bin.join("rust-analyzer")).unwrap();
    let path = bin.to_str().unwrap();
    let run = hae_env(
        &p,
        &json!({"lsp": {"enabled": true}}),
        &["extensions"],
        &[("PATH", path)],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.lines().any(columns(
            "lsp rust-analyzer built-in disabled (not installed)"
        )),
        "{run:?}"
    );
}

/// F3 with F7a: a markdown `mode: subagent` agent is offered by the `task` tool, a
/// `mode: primary` one is not.
#[tokio::test(flavor = "multi_thread")]
async fn task_tool_offers_markdown_subagents_only() {
    let p = Project::new();
    p.write(
        ".hae/agents/helper.md",
        "---\ndescription: Finds things.\nmode: subagent\n---\nYou search.\n",
    );
    p.write(
        ".claude/agents/focus.md",
        "---\ndescription: Focused work.\nmode: primary\n---\nFocus.\n",
    );
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert!(run.success, "{run:?}");
    let request = &server.requests()[0];
    let task = request["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["function"]["name"] == "task")
        .unwrap_or_else(|| panic!("no task tool: {request}"));
    let description = task["function"]["description"].as_str().unwrap();
    assert!(
        description.contains("- helper: Finds things."),
        "{description}"
    );
    assert!(!description.contains("focus"), "{description}");
}
