//! Subagents through the front ends (docs/design/V0.1-EXTENSIONS.md §B3, F7b): wrapped events
//! in `--format json`, `--auto` answering a child's ask, child errors in `--format text`, and
//! the TUI's line under the `task` row while it runs and its summary after.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use hae_protocol::{AgentEvent, TurnEnd};
use serde_json::{Value, json};

fn review(extra: Value) -> Value {
    let mut agent = json!({"mode": "subagent", "description": "Reviews the diff."});
    merge(&mut agent, &extra);
    json!({"agent": {"review": agent}})
}

/// The parent's `task` call, the child's `bash` call and answer, then the parent's answer.
fn delegation(command: &str) -> Vec<Reply> {
    vec![
        calls(&[(
            "t1",
            "task",
            json!({"description": "Review the diff", "subagent_type": "review", "prompt": "Review it in this project."}),
        )]),
        calls(&[("c1", "bash", json!({"command": command}))]),
        answer("no bugs"),
        answer("Finished."),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn json_stream_wraps_child_events_and_ends_once() {
    let p = Project::new();
    let server = MockNvidia::start(delegation("echo child")).await;
    let run = hae(
        &p,
        &config(&server, review(json!({}))),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert!(run.success, "{run:?}");
    let events = run.events();
    let top_finished = events
        .iter()
        .filter(|e| matches!(e, AgentEvent::TurnFinished { .. }))
        .count();
    assert_eq!(top_finished, 1, "{run:?}");
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed));
    let child: Vec<&AgentEvent> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Subagent {
                parent_call_id,
                agent,
                event,
                ..
            } if parent_call_id == "t1" && agent == "review" => Some(event.as_ref()),
            _ => None,
        })
        .collect();
    assert!(
        matches!(child.first(), Some(AgentEvent::TurnStarted)),
        "{run:?}"
    );
    assert!(child.iter().any(
        |e| matches!(e, AgentEvent::ToolCallFinished { call_id, output, .. } if call_id == "c1" && output.contains("child"))
    ));
    assert!(matches!(
        child.last(),
        Some(AgentEvent::TurnFinished { .. })
    ));
    // the child's tool call is not a top-level one
    assert_eq!(run.tool_results().len(), 1, "{run:?}");
    assert!(run.tool_results()[0].0.contains("no bugs"), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_answers_a_child_ask() {
    let p = Project::new();
    let server = MockNvidia::start(delegation("echo asked > out.txt")).await;
    let cfg = config(&server, review(json!({"permission": {"bash": "ask"}})));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(run.success, "{run:?}");
    let events = run.events();
    let parent = events.iter().find_map(|e| match e {
        AgentEvent::SessionStarted { session_id, .. } => Some(session_id.clone()),
        _ => None,
    });
    let asked: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 1, "{run:?}");
    assert_eq!(asked[0].permission, "bash");
    assert_ne!(Some(&asked[0].session_id), parent.as_ref(), "{run:?}");
    assert_eq!(p.read("out.txt").trim(), "asked");
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed));
}

#[tokio::test(flavor = "multi_thread")]
async fn text_format_prints_child_errors_with_the_agent() {
    let p = Project::new();
    let server = MockNvidia::start(delegation("echo child")).await;
    // a hook that fails on the child's `bash` call: the child emits a (wrapped) `Error`
    let mut cfg = config(&server, review(json!({})));
    merge(
        &mut cfg,
        &json!({"hooks": {"flaky": {"event": "pre_tool", "tools": ["bash"], "command": "echo broken >&2; exit 1"}}}),
    );
    let run = hae(&p, &cfg, &["run", "go"]).await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stderr
            .contains("[review] error: hook flaky failed: exit 1: broken"),
        "{run:?}"
    );
    // other child events are not printed: the only `[tool]` line is the parent's
    assert_eq!(run.stderr.matches("[tool]").count(), 1, "{run:?}");
    assert!(run.stdout.contains("Finished."), "{run:?}");
}

/// SUBAGENTS SA4 (§7.2): a refused ask of a subagent is said with its name, the session's own as
/// before.
#[tokio::test(flavor = "multi_thread")]
async fn text_format_names_the_subagent_of_a_refused_ask() {
    let own = vec![calls(&[("p1", "bash", json!({"command": "echo mine"}))])];
    for (script, line) in [
        (own, "[permission] rejected bash echo mine"),
        (
            delegation("echo theirs"),
            "[permission] review: rejected bash echo theirs",
        ),
    ] {
        let p = Project::new();
        let server = MockNvidia::start(script).await;
        let mut cfg = config(&server, review(json!({"permission": {"bash": "ask"}})));
        merge(&mut cfg, &json!({"permission": {"bash": "ask"}}));
        let run = hae(&p, &cfg, &["run", "go"]).await;
        assert!(run.stderr.contains(line), "{run:?}");
    }
}

/// SUBAGENTS SA2 (§8.6): `--format text` prints a started and a finished line per child.
#[tokio::test(flavor = "multi_thread")]
async fn text_format_prints_two_lines_per_child() {
    let p = Project::new();
    let server = MockNvidia::start(delegation("echo child")).await;
    let run = hae(
        &p,
        &config(&server, review(json!({}))),
        &["run", "--auto", "go"],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stderr.contains("[review] started: Review the diff\n"),
        "{run:?}"
    );
    let finished = run
        .stderr
        .lines()
        .find(|l| l.starts_with("[review] finished: "))
        .unwrap_or_else(|| panic!("{run:?}"));
    assert!(
        finished.starts_with("[review] finished: completed, 2 steps, ") && finished.ends_with(" s"),
        "{finished}"
    );
}

/// PTY: the dim status line appears under the `task` row while the child runs; once it finished
/// its summary line stays (SUBAGENTS §8.3, SA7b), checked on the full redraw that a resize forces.
#[tokio::test(flavor = "multi_thread")]
async fn the_summary_line_survives_the_turn() {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let p = Project::new();
    // The child's command ends when the test creates `go` (outside the project), once "step 1" is on the screen:
    // the child runs for as long as the drawing takes, however busy the host is.
    let go = p.home.path().join("go");
    let server = MockNvidia::start(delegation(&format!(
        "while [ ! -e '{}' ]; do sleep 0.1; done",
        go.display()
    )))
    .await;
    let cfg = config(&server, review(json!({})));
    let size = |rows, cols| PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    };
    let pair = native_pty_system().openpty(size(24, 80)).unwrap();
    let mut cmd = CommandBuilder::new(BIN);
    // The TUI starts in manual (v0.2.1 Q1); this test predates it and wants bash unasked.
    cmd.args(["--permission-mode", "auto"]);
    cmd.cwd(&p.dir);
    cmd.env_clear();
    cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
    cmd.env("SHELL", "/bin/sh");
    cmd.env("HOME", p.home.path());
    cmd.env("TERM", "xterm-256color");
    cmd.env("HAE_CONFIG_CONTENT", cfg.to_string());
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, p.home.path().join(dir));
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
    let screen = || String::from_utf8_lossy(&raw.lock().unwrap()).into_owned();
    let wait = |what: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !what() && start.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(50));
        }
        what()
    };
    tokio::task::block_in_place(|| {
        assert!(wait(&|| screen().contains("/ commands")), "{}", screen());
        std::thread::sleep(Duration::from_millis(200));
        for key in [&b"go"[..], b"\r"] {
            writer.write_all(key).unwrap();
            writer.flush().unwrap();
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(
            // TD2: the agent's name in the label column, its last step under the row
            wait(&|| screen().contains("review   ") && screen().contains("step 1")),
            "{}",
            screen()
        );
        std::fs::write(&go, "").unwrap();
        assert!(wait(&|| screen().contains("Finished.")), "{}", screen());
        let before = raw.lock().unwrap().len();
        pair.master.resize(size(30, 100)).unwrap();
        let redrawn = || String::from_utf8_lossy(&raw.lock().unwrap()[before..]).into_owned();
        // a full redraw skips blank cells, so only space-free text is matched
        assert!(wait(&|| redrawn().contains("Finished.")), "{}", redrawn());
        // the row: the agent and its label; under it the summary from `metadata.children`
        assert!(redrawn().contains("review"), "{}", redrawn());
        assert!(redrawn().contains("diff"), "{}", redrawn());
        assert!(redrawn().contains("tokens"), "{}", redrawn());
        assert!(redrawn().contains("call"), "{}", redrawn());
        assert!(redrawn().contains("report"), "{}", redrawn());
        assert!(!redrawn().contains("step"), "{}", redrawn());
        assert!(!redrawn().contains("while"), "{}", redrawn());
        writer.write_all(b"\x04").unwrap();
        writer.flush().unwrap();
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "TUI did not quit"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}
