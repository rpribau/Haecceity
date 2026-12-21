//! Front-end level declared limitations: the TUI when the engine dies, and logging.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

/// Run the TUI in an 80x24 pty until it exits (or `timeout`); returns (exit ok, raw output).
fn run_tui(
    project: &Project,
    config: &serde_json::Value,
    timeout: Duration,
) -> (Option<bool>, String) {
    run_tui_keys(project, config, timeout, &[])
}

/// [`run_tui`], typing each `(delay, text)` after its delay.
fn run_tui_keys(
    project: &Project,
    config: &serde_json::Value,
    timeout: Duration,
    keys: &[(Duration, &str)],
) -> (Option<bool>, String) {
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
    // Dropping the writer sends EOF to the program, so take it only when there is input.
    if !keys.is_empty() {
        let mut writer = pair.master.take_writer().unwrap();
        let keys: Vec<(Duration, String)> = keys.iter().map(|(d, k)| (*d, k.to_string())).collect();
        std::thread::spawn(move || {
            for (delay, text) in keys {
                std::thread::sleep(delay);
                let _ = writer.write_all(text.as_bytes());
                let _ = writer.flush();
            }
        });
    }
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status.success());
        }
        if start.elapsed() > timeout {
            child.kill().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    std::thread::sleep(Duration::from_millis(200));
    let text = String::from_utf8_lossy(&raw.lock().unwrap()).into_owned();
    (status, text)
}

/// T1-012: when the engine stops right after the TUI starts (here: every primary agent is
/// disabled, which only the engine rejects), the TUI closes with exit code 0 and the error is
/// never shown or printed.
#[tokio::test(flavor = "multi_thread")]
async fn engine_failure_after_tui_start_is_reported() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(
        &server,
        json!({"agent": {"build": {"disable": true}, "plan": {"disable": true}}}),
    );
    let (status, output) =
        tokio::task::block_in_place(|| run_tui(&p, &cfg, Duration::from_secs(10)));
    assert_eq!(status, Some(false), "the TUI must exit non-zero:\n{output}");
    assert!(
        output.contains("unknown agent"),
        "error never shown:\n{output}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn engine_failure_in_headless_mode_is_reported() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(
        &server,
        json!({"agent": {"build": {"disable": true}, "plan": {"disable": true}}}),
    );
    let run = hae(&p, &cfg, &["run", "go"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("unknown agent"), "{run:?}");
}

/// T1-013: library crates emit no `tracing` events, so `HAE_LOG=debug` logs nothing about
/// retries, tool calls, permission decisions or MCP failures.
#[tokio::test(flavor = "multi_thread")]
async fn debug_log_records_retries_and_tool_calls() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Status(429, r#"{"status":429,"title":"Too Many Requests"}"#.into()),
        calls(&[("b", "bash", json!({"command": "echo hi"}))]),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({"provider": {"max_retries": 1}}));
    let run = hae_env(&p, &cfg, &["run", "go"], &[("HAE_LOG", "debug")]).await;
    assert!(run.success, "{run:?}");
    let log =
        std::fs::read_to_string(p.home.path().join("state/hae/log/hae.log")).unwrap_or_default();
    let lower = log.to_lowercase();
    assert!(
        lower.contains("rate limited") || lower.contains("retry"),
        "{log}"
    );
    assert!(lower.contains("bash"), "no tool call logged:\n{log}");
}

/// F3: a markdown primary agent joins Tab cycling, and a markdown file that fails to load is
/// shown as a toast at startup.
#[tokio::test(flavor = "multi_thread")]
async fn markdown_agent_cycles_and_bad_file_shows_a_toast() {
    let p = Project::new();
    p.write(".hae/agents/focus.md", "---\nmode: primary\n---\nFocus.\n");
    p.write(
        ".hae/agents/bad.md",
        "---\npermission:\n\tedit: deny\n---\n",
    );
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({}));
    let second = Duration::from_secs(1);
    let (status, output) = tokio::task::block_in_place(|| {
        run_tui_keys(
            &p,
            &cfg,
            Duration::from_secs(15),
            // The first answers the terminal's device-attributes query (no keyboard enhancement).
            &[
                (second / 2, "\x1b[?62c"),
                (2 * second, "\t"),
                (second, "/exit\r"),
            ],
        )
    });
    assert_eq!(status, Some(true), "{output}");
    assert!(output.contains("focus"), "agent never cycled to:\n{output}");
    assert!(
        output.contains("config: .hae/agents/bad.md"),
        "no toast:\n{output}"
    );
}

/// F5: a `skill` call renders a tool row titled with the skill name.
#[tokio::test(flavor = "multi_thread")]
async fn skill_call_row_is_titled_with_the_skill_name() {
    let p = Project::new();
    p.write(
        ".hae/skills/db-migrations/SKILL.md",
        "---\ndescription: Use when changing the schema.\n---\nRun make db-check.\n",
    );
    let server = MockNvidia::start(vec![
        calls(&[("call_1", "skill", json!({"name": "db-migrations"}))]),
        answer("loaded"),
    ])
    .await;
    let cfg = config(&server, json!({"knowledge": {"model": {"mode": "off"}}}));
    let second = Duration::from_secs(1);
    let (status, output) = tokio::task::block_in_place(|| {
        run_tui_keys(
            &p,
            &cfg,
            Duration::from_secs(15),
            &[
                (second / 2, "\x1b[?62c"),
                (second, "go\r"),
                (3 * second, "/exit\r"),
            ],
        )
    });
    assert_eq!(status, Some(true), "{output}");
    assert_eq!(server.requests().len(), 2, "{output}");
    let row = output
        .lines()
        .any(|l| l.contains("skill") && l.contains("db-migrations"));
    assert!(row, "no skill row:\n{output}");
}

/// V5: after a turn the status line shows the verdict segment, and ctrl+g opens the evidence panel.
#[tokio::test(flavor = "multi_thread")]
async fn verdict_segment_and_evidence_panel() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[(
            "w",
            "write",
            json!({"filePath": "out.txt", "content": "hi\n"}),
        )]),
        answer("wrote it"),
    ])
    .await;
    let cfg = config(&server, json!({"permission": {"edit": "allow"}}));
    let second = Duration::from_secs(1);
    let (status, output) = tokio::task::block_in_place(|| {
        run_tui_keys(
            &p,
            &cfg,
            Duration::from_secs(15),
            &[
                (second / 2, "\x1b[?62c"),
                (second, "go\r"),
                (3 * second, "\x07"),
                (second, "/exit\r"),
            ],
        )
    });
    assert_eq!(status, Some(true), "{output}");
    // TD1: the mark and the word; `o` is the ASCII glyph when the locale is not UTF-8
    let segment = (output.find("○ unchecked"))
        .or_else(|| output.find("o unchecked"))
        .expect(&output);
    // TD2: ctrl+g draws the evidence in place under the outcome line, as fields
    let panel = output.find("changed  ").expect(&output);
    assert!(panel > segment, "{output}");
    assert!(output[segment..].contains("check    "), "{output}");
}
