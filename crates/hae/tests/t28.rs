//! T28: functional test of the v0.1 extensions through the built binary (docs/bugs/T28-summary.md).
//! Each test reproduces one open defect and is ignored with its bug id, so the gate stays green;
//! `cargo test -p hae --test t28 -- --ignored` shows them failing.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use hae_protocol::AgentEvent;
use serde_json::json;

fn errors(run: &Run) -> Vec<String> {
    run.events()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect()
}

/// The TUI in an 80x24 pty for `timeout` once it is ready, answering the device-attributes query, then
/// writing each `(pause, keys)` in turn, one character every 60 ms; raw output.
fn tui_keys(
    project: &Project,
    config: &serde_json::Value,
    timeout: Duration,
    keys: &[(Duration, &str)],
) -> String {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut cmd = CommandBuilder::new(BIN);
    // The TUI starts in manual (v0.2.1 Q1); this test predates it.
    cmd.args(["--permission-mode", "auto"]);
    cmd.cwd(&project.dir);
    cmd.env_clear();
    cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
    cmd.env("HOME", project.home.path());
    cmd.env("TERM", "xterm-256color");
    cmd.env("HAE_CONFIG_CONTENT", config.to_string());
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, project.home.path().join(dir));
    }
    let mut child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);
    let raw = Arc::new(Mutex::new(Vec::new()));
    let mut reader = pair.master.try_clone_reader().unwrap();
    let sink = raw.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let mut writer = pair.master.take_writer().unwrap();
    let _ = writer.write_all(b"\x1b[?62c");
    // Ready: the composer's placeholder is drawn (the signal e2e_subagent and retest_t5 wait on;
    // `/ commands` holds in the ASCII glyph set too, which a test without a locale gets),
    // so the TUI has the terminal in raw mode and the keys are not echoed and lost.
    let ready = Instant::now();
    while !String::from_utf8_lossy(&raw.lock().unwrap()).contains("/ commands")
        && ready.elapsed() < Duration::from_secs(15)
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    let start = Instant::now();
    for (pause, text) in keys {
        std::thread::sleep(*pause);
        for c in text.chars() {
            let _ = writer.write_all(c.to_string().as_bytes());
            let _ = writer.flush();
            std::thread::sleep(Duration::from_millis(60));
        }
    }
    while start.elapsed() < timeout && child.try_wait().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    std::thread::sleep(Duration::from_millis(200));
    String::from_utf8_lossy(&raw.lock().unwrap()).into_owned()
}

/// T28-001: `/learn` must let the model write `learned.md`, but the `learn` agent's
/// `edit * deny` (before `edit .hae/learned.md ask`) hides `edit` and `write`.
#[tokio::test(flavor = "multi_thread")]
async fn learn_offers_a_tool_that_can_write_learned_md() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("Nothing should be learned.")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "/learn"],
    )
    .await;
    assert!(run.success, "{run:?}");
    let request = &server.requests()[0];
    assert!(
        request["messages"].to_string().contains("learned.md"),
        "not the /learn turn: {request}"
    );
    let tools = tool_names(request);
    assert!(
        tools.iter().any(|t| t == "edit" || t == "write"),
        "the /learn turn offers no tool that can write learned.md: {tools:?}"
    );
}

/// T28-002: a hook's background job outlives the hook (and hae); B4 and notes/F6.md item 11
/// say it is killed with the process group.
#[tokio::test(flavor = "multi_thread")]
async fn hook_background_job_is_killed_with_its_group() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("c1", "bash", json!({"command": "echo hi"}))]),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"hooks": {"bg": {"event": "post_tool", "command": "sleep 30 & echo $! > bg.pid; exit 0"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(run.success, "{run:?}");
    let pid = p.read("bg.pid").trim().to_owned();
    std::thread::sleep(Duration::from_millis(300));
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success();
    let _ = std::process::Command::new("kill").arg(&pid).status();
    assert!(
        !alive,
        "the hook's background `sleep 30` ({pid}) survived the hook and hae"
    );
}

/// T28-003, rewritten for TR3: the trust screen's detail for a project hook names the hook and
/// its file next to `project_code: <command>`; no dialog opens by itself.
#[tokio::test(flavor = "multi_thread")]
async fn project_hook_dialog_names_the_hook() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        r#"{ "hooks": { "git-ctx": { "event": "session_start", "command": "echo project context" } } }"#,
    );
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({}));
    let keys = [
        (Duration::from_millis(200), "/trust\r"),
        (Duration::from_millis(700), "\r"),
    ];
    let output = tokio::task::block_in_place(|| tui_keys(&p, &cfg, Duration::from_secs(6), &keys));
    assert!(!output.contains("say why"), "a dialog opened:\n{output}");
    // the key row is read from the final screen: a redraw writes only the cells that changed,
    // so a row's words are not always whole in the raw bytes
    let screen = screen_text(output.as_bytes(), (24, 80));
    assert!(
        screen.contains("enter decides") && output.contains("echo project context"),
        "no detail view:\n{screen}\n{output}"
    );
    assert!(
        output.contains("git-ctx"),
        "the dialog does not say which hook it approves:\n{output}"
    );
}

/// T28-004: a resumed session whose agent became `mode: subagent` keeps it as the primary
/// agent, silently (`--agent` with the same name is refused).
#[tokio::test(flavor = "multi_thread")]
async fn resumed_session_agent_that_became_a_subagent_is_not_kept() {
    let p = Project::new();
    let agent = |mode: &str| format!("---\ndescription: d\nmode: {mode}\n---\nYou are PRIM.\n");
    p.write(".hae/agents/prim.md", agent("primary"));
    let server = MockNvidia::start(vec![answer("one"), answer("two")]).await;
    let cfg = config(&server, json!({}));
    let first = hae(
        &p,
        &cfg,
        &["run", "--agent", "prim", "--format", "json", "hi"],
    )
    .await;
    assert!(first.success, "{first:?}");
    p.write(".hae/agents/prim.md", agent("subagent"));
    let run = hae(&p, &cfg, &["run", "-c", "--format", "json", "again"]).await;
    assert!(run.success, "{run:?}");
    let agent = run.events().into_iter().find_map(|e| match e {
        AgentEvent::SessionStarted { agent, .. } => Some(agent),
        _ => None,
    });
    let warned = errors(&run).iter().any(|e| e.contains("prim"));
    assert!(
        agent.as_deref() != Some("prim") || warned,
        "the subagent `prim` runs as the primary agent with no warning: {run:?}"
    );
}

/// T28-005: `--agent <subagent>` says the agent is unknown, though `hae extensions` lists it.
#[tokio::test(flavor = "multi_thread")]
async fn agent_flag_on_a_subagent_says_why() {
    let p = Project::new();
    p.write(
        ".hae/agents/review.md",
        "---\ndescription: Reviews.\nmode: subagent\n---\nYou review.\n",
    );
    let server = MockNvidia::start(vec![]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--agent", "review", "go"],
    )
    .await;
    assert!(!run.success, "{run:?}");
    assert!(
        run.stderr.contains("subagent"),
        "the error does not say `review` is a subagent: {}",
        run.stderr
    );
}

/// T28-006: a hook without `event` stops hae with a path to the wrong key and no file name.
#[tokio::test(flavor = "multi_thread")]
async fn hook_without_event_names_the_file_and_the_key() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        r#"{ "hooks": { "h": { "command": "true" } } }"#,
    );
    let run = hae(&p, &json!({}), &["extensions"]).await;
    // T51-003: ignored, not fatal; the warning names the file and the key.
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout
            .contains("hae.jsonc: hooks from a project config is ignored"),
        "{run:?}"
    );
}

/// T28-007: `hae extensions` prints Rust `Debug` for a server that cannot start.
#[tokio::test(flavor = "multi_thread")]
async fn extensions_prints_lsp_failure_as_text() {
    let p = Project::new();
    let cfg = json!({"lsp": {"enabled": true, "servers": {"x": {"extensions": ["zz"]}}}});
    let run = hae(&p, &cfg, &["extensions"]).await;
    assert!(run.success, "{run:?}");
    let row = run
        .stdout
        .lines()
        .find(|l| l.starts_with("lsp ") && l.contains(" x "));
    let row = row.unwrap_or_else(|| panic!("{run:?}"));
    assert!(
        !row.contains("Failed {") && !row.contains("error:"),
        "Debug text in the listing: {row}"
    );
}

/// T28-008: the help of `hae extensions` lists four of the seven kinds it prints.
#[tokio::test(flavor = "multi_thread")]
async fn extensions_help_names_every_kind() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["help", "extensions"]).await;
    assert!(run.success, "{run:?}");
    for kind in ["skills", "plugins", "learned.md"] {
        assert!(
            run.stdout.contains(kind),
            "help omits {kind}: {}",
            run.stdout
        );
    }
}

/// T28-009: warning paths: a broken plugin manifest names its file twice (relative, then
/// absolute); the `hooks.<id>.tools` warning names no file; project warnings under
/// `extensions.project: false` are absolute (notes/F3.md item 12: relative to the project).
#[tokio::test(flavor = "multi_thread")]
async fn warnings_name_their_file_once_and_relative() {
    let p = Project::new();
    p.write(".hae/plugins/bad/plugin.jsonc", "{ \"name\": \"bad\", ");
    p.write(
        "hae.jsonc",
        r#"{ "hooks": { "t": { "event": "turn_end", "tools": ["bash"], "command": "true" } },
             "skills": { "paths": ["sk"] } }"#,
    );
    let run = hae(&p, &json!({}), &["extensions"]).await;
    assert!(run.success, "{run:?}");
    let abs = p.dir.display().to_string();
    let line = |needle: &str| {
        run.stdout
            .lines()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no `{needle}` warning: {run:?}"))
            .to_owned()
    };
    let manifest = line("plugin.jsonc");
    assert!(!manifest.contains(&abs), "path printed twice: {manifest}");
    let tools = line("applies to pre_tool and post_tool");
    assert!(tools.contains("hae.jsonc"), "no file: {tools}");

    let off = hae(
        &p,
        &json!({"extensions": {"project": false}}),
        &["extensions"],
    )
    .await;
    assert!(off.success, "{off:?}");
    for l in off
        .stdout
        .lines()
        .filter(|l| l.contains("extensions.project is false"))
    {
        assert!(!l.contains(&abs), "absolute path: {l}");
    }
}
