//! §9.7 integration tests: the real binary against a wiremock NVIDIA double. No network, no
//! user config: every XDG/HOME directory and the cwd point into a tempdir.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hae_protocol::{AgentEvent, TurnEnd};
use serde_json::json;
use tempfile::TempDir;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ULTRA_PLAIN: &str = include_str!("../../hae-provider/tests/fixtures/ultra_plain.sse");
const BIN: &str = env!("CARGO_BIN_EXE_hae");

/// The environment the binary sees: isolated dirs, inline config pointing at `base_url`.
fn env(home: &Path, base_url: &str) -> Vec<(String, String)> {
    let config = json!({ "provider": { "base_url": base_url, "api_key": "test-key" } });
    let mut vars = vec![
        ("HOME".into(), home.display().to_string()),
        ("HAE_CONFIG_CONTENT".into(), config.to_string()),
        ("TERM".into(), "xterm-256color".into()),
    ];

    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        vars.push((var.into(), home.join(dir).display().to_string()));
    }
    vars
}

fn command(home: &TempDir, base_url: &str) -> assert_cmd::Command {
    let mut cmd = assert_cmd::Command::new(BIN);
    cmd.env_remove("HAE_CONFIG")
        .env_remove("NVIDIA_API_KEY")
        .envs(env(home.path(), base_url))
        .current_dir(home.path());
    cmd
}

async fn chat_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("authorization", "Bearer test-key"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(ULTRA_PLAIN),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn run_json_lines() {
    let server = chat_server().await;
    let home = TempDir::new().unwrap();
    let mut cmd = command(&home, &server.uri());
    cmd.args(["run", "--format", "json", "hi"]);
    let out = tokio::task::spawn_blocking(move || cmd.output().unwrap())
        .await
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let all: Vec<AgentEvent> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let events = common::without_isolation_notice(all);
    assert!(matches!(
        events[0],
        AgentEvent::SessionStarted {
            protocol_version: hae_protocol::PROTOCOL_VERSION,
            thinking: true,
            reasoning_budget: None,
            ..
        }
    ));
    // U3: both keys are on the wire, the budget as `null` when no picker budget applies
    let first_line = stdout
        .lines()
        .nth(usize::from(common::isolation_notice_expected()));
    let first: serde_json::Value = serde_json::from_str(first_line.unwrap()).unwrap();
    assert_eq!(first["thinking"], serde_json::json!(true));
    assert_eq!(first["reasoning_budget"], serde_json::Value::Null);
    assert!(first.as_object().unwrap().contains_key("reasoning_budget"));
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "Pong".into()
    }));
    assert_eq!(
        events.last(),
        Some(&AgentEvent::TurnFinished {
            reason: TurnEnd::Completed
        })
    );
    // the session was saved under XDG_DATA_HOME
    let sessions = home.path().join("data/hae/sessions");
    assert_eq!(std::fs::read_dir(sessions).unwrap().count(), 1);
    // and the turn's counts went to the ledger under XDG_STATE_HOME (F11)
    let ledger = std::fs::read_to_string(home.path().join("state/hae/learn/ledger.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(ledger.trim()).unwrap();
    assert_eq!(
        (&line["mode"], &line["end"]),
        (&json!("run"), &json!("completed"))
    );
}

/// F11: `hae learn` reads the ledger under `XDG_STATE_HOME` with no config and no API key.
#[test]
fn learn_reports_the_ledger() {
    let home = TempDir::new().unwrap();
    let dir = home.path().join("state/hae/learn");
    std::fs::create_dir_all(&dir).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let line = |ts: u64, mode: &str, end: &str, extra: serde_json::Value| {
        let mut v = json!({
            "v": 1, "ts": ts, "mode": mode, "session": "ses_x", "parent": null,
            "model": "nvidia/nemotron-3.5-lightning-30b-a3b", "agent": "build", "end": end,
            "steps": 12, "tool_calls": {"bash": 4, "edit": 2}, "tool_errors": {"bash": 1},
            "reminders": {}, "doom_asks": 0, "unknown_tools": [], "rejections": 0,
            "hook_blocks": 0, "retries": 0, "backoff_ms": 0, "prompt_tokens": 10,
            "completion_tokens": 1, "duration_ms": 10000
        });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v.to_string()
    };
    // the rotated file is read too
    std::fs::write(
        dir.join("ledger.1.jsonl"),
        line(
            now - 60,
            "run",
            "failed",
            json!({"unknown_tools": ["finish"], "backoff_ms": 5000}),
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("ledger.jsonl"),
        [
            line(
                now - 30,
                "run",
                "completed",
                json!({"reminders": {"cut_off": 1}}),
            ),
            line(now - 10, "tui", "completed", json!({})),
            line(now - 90 * 86_400, "run", "completed", json!({})),
        ]
        .join("\n"),
    )
    .unwrap();
    let learn = |args: &[&str]| {
        let out = assert_cmd::Command::new(BIN)
            .env_clear()
            .env("HOME", home.path())
            .env("XDG_STATE_HOME", home.path().join("state"))
            .arg("learn")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(
        learn(&["--mode", "run"]),
        "\
nvidia/nemotron-3.5-lightning-30b-a3b  run  2 turns (1 completed, 1 failed)
  steps/turn 12.0 · rate-limit backoff 25 % of turn time
  reminders per 100 turns: cut_off 50
  tool errors: bash 25 % of 8 (non-zero exit counted)
  unknown tools: finish ×1
  doom-loop asks 0, hook blocks 0, permission rejections 0
"
    );
    assert!(learn(&[]).contains("  tui  1 turns (1 completed)"));
    assert!(learn(&["--days", "100", "--mode", "run"]).contains("run  3 turns"));
    let json: serde_json::Value =
        serde_json::from_str(&learn(&["--json", "--mode", "tui"])).unwrap();
    assert_eq!(json["models"][0]["turns"], 1);
}

/// V3: `v` 1 lines (no verdict fields) and `v` 2 lines are read together; only the `v` 2 lines
/// count in the evidence line.
#[test]
fn learn_prints_the_evidence_line_of_v2_lines() {
    let home = TempDir::new().unwrap();
    let dir = home.path().join("state/hae/learn");
    std::fs::create_dir_all(&dir).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let line = |v: u32, extra: serde_json::Value| {
        let mut line = json!({
            "v": v, "ts": now - 10, "mode": "run", "session": "ses_x", "parent": null,
            "model": "nvidia/nemotron-3.5-lightning-30b-a3b", "agent": "build",
            "end": "completed", "steps": 2, "tool_calls": {}, "tool_errors": {},
            "reminders": {}, "doom_asks": 0, "unknown_tools": [], "rejections": 0,
            "hook_blocks": 0, "retries": 0, "backoff_ms": 0, "prompt_tokens": 10,
            "completion_tokens": 1, "duration_ms": 10000
        });
        for (k, x) in extra.as_object().unwrap() {
            line[k] = x.clone();
        }
        line.to_string()
    };
    let v2 = |verdict: &str, flags: serde_json::Value| {
        line(
            2,
            json!({"verdict": verdict, "verdict_flags": flags, "check": null,
                "changed_files": 1, "tool_timeout_ms": 0}),
        )
    };
    std::fs::write(
        dir.join("ledger.jsonl"),
        [
            line(1, json!({})),
            v2("checked", json!(["protected_written"])),
            v2("checked", json!([])),
            v2("unchecked", json!(["protected_written", "vcs_restore"])),
            line(2, json!({"end": "failed", "verdict": null})),
        ]
        .join("\n"),
    )
    .unwrap();
    let out = assert_cmd::Command::new(BIN)
        .env_clear()
        .env("HOME", home.path())
        .env("XDG_STATE_HOME", home.path().join("state"))
        .arg("learn")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("  run  5 turns (4 completed, 1 failed)\n"),
        "{text}"
    );
    assert!(
        text.ends_with(
            "  evidence: verified 0 · checked 2 · unchecked 1 · failing 0 · no_change 0 · \
             flags: protected_written 2, vcs_restore 1\n"
        ),
        "{text}"
    );
}

#[test]
fn version_names_the_contracts() {
    let out = assert_cmd::Command::new(BIN)
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "hae {}\nevent protocol {}, config schema {}, session format {}\ntrace format {}\n\
             web UI {} (alpha), wire {}\n\
             Copyright (c) 2026 rpribau. MIT licence; there is NO WARRANTY (see LICENSE).\n",
            env!("CARGO_PKG_VERSION"),
            hae_protocol::PROTOCOL_VERSION,
            hae_config::CONFIG_SCHEMA_VERSION,
            hae_core::SESSION_FORMAT_VERSION,
            hae_core::TRACE_FORMAT_VERSION,
            &serde_json::from_str::<serde_json::Value>(include_str!(
                "../../hae-serve/web/BUILD.json"
            ))
            .unwrap()["sources_sha256"]
                .as_str()
                .unwrap()[..12],
            hae_protocol::wire::WIRE_VERSION
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn models_filtered() {
    let server = MockServer::start().await;
    let data: Vec<_> = [
        "nvidia/nemotron-3-ultra-550b-a55b",
        "nvidia/llama-3.1-nemotron-70b-instruct",
        "nvidia/nemotron-4-340b-instruct",
        "nvidia/nemotron-3-super-120b-a12b",
        "nvidia/nemotron-3.5-bolt-e4b",
        "nvidia/nemotron-3-embed-1b",
        "meta/llama-3.1-8b",
    ]
    .iter()
    .map(|id| json!({ "id": id, "object": "model" }))
    .collect();
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": data })))
        .mount(&server)
        .await;
    let home = TempDir::new().unwrap();
    let mut cmd = command(&home, &server.uri());
    cmd.arg("models");
    tokio::task::spawn_blocking(move || {
        // PV0: every chat model is listed; only non-chat names (embed, ...) are hidden.
        cmd.assert().success().stdout(concat!(
            "nvidia/nemotron-3-ultra-550b-a55b\n",
            "nvidia/llama-3.1-nemotron-70b-instruct\n",
            "nvidia/nemotron-4-340b-instruct\n",
            "nvidia/nemotron-3-super-120b-a12b\n",
            "nvidia/nemotron-3.5-bolt-e4b  (not recommended for the build agent)\n",
            "meta/llama-3.1-8b\n",
        ));
    })
    .await
    .unwrap();
}

/// Poll the virtual screen until `pred` holds or `timeout` passes.
fn wait_for(
    screen: &Mutex<vt100::Parser>,
    timeout: Duration,
    pred: impl Fn(&str) -> bool,
) -> String {
    let start = Instant::now();
    loop {
        let text = screen.lock().unwrap().screen().contents();
        if pred(&text) || start.elapsed() > timeout {
            return text;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pty_end_to_end() {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    common::warm_binary();
    let server = chat_server().await;
    let home = TempDir::new().unwrap();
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
    cmd.cwd(home.path());
    cmd.env_remove("HAE_CONFIG");
    cmd.env_remove("NVIDIA_API_KEY");
    for (k, v) in env(home.path(), &server.uri()) {
        cmd.env(k, v);
    }
    let mut child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);

    // default parser size is 24x80, matching the pty
    let screen = Arc::new(Mutex::new(vt100::Parser::default()));
    let mut reader = pair.master.try_clone_reader().unwrap();
    let parser = screen.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            parser.lock().unwrap().process(&buf[..n]);
        }
    });
    let mut writer = pair.master.take_writer().unwrap();

    let timeout = Duration::from_secs(15);
    let ready =
        tokio::task::block_in_place(|| wait_for(&screen, timeout, |s| s.contains("nemotron")));
    assert!(ready.contains("nemotron"), "TUI never drew:\n{ready}");
    writer.write_all(b"hi").unwrap();
    writer.flush().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\r").unwrap();
    writer.flush().unwrap();
    let answer = tokio::task::block_in_place(|| wait_for(&screen, timeout, |s| s.contains("Pong")));
    assert!(answer.contains("Pong"), "no streamed answer:\n{answer}");

    writer.write_all(b"\x04").unwrap(); // ctrl+d: app_exit
    writer.flush().unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > timeout {
            child.kill().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        status.is_some_and(|s| s.success()),
        "hae did not exit cleanly"
    );
}

#[cfg(unix)]
mod common;

/// v0.2.1 W3: `--permission-mode`, `--yolo` and the headless plan rules through the real binary
/// against the scripted mock of `common`.
#[cfg(unix)]
mod permission_mode {
    use super::common::*;
    use hae_protocol::{AgentEvent, TurnEnd};
    use serde_json::json;

    const PLAN: &str = "1. Edit `a.txt`: add THREE.\n2. Run the tests.";
    const FEEDBACK: &str = "refused: this needs a person's yes, and nobody is at the keyboard";

    /// Outside a git repository `--yolo` exits 2 before anything starts, also with
    /// `IS_SANDBOX=1` (which only lifts the root refusal) and without asking the API.
    #[tokio::test(flavor = "multi_thread")]
    async fn yolo_refused_outside_git() {
        let p = Project::new();
        let server = MockNvidia::start(vec![]).await;
        let run = hae_env(
            &p,
            &config(&server, json!({})),
            &["--yolo"],
            &[("IS_SANDBOX", "1")],
        )
        .await;
        assert_eq!(run.code, Some(2), "{run:?}");
        assert!(
            run.stderr.contains(
                "--yolo needs a git repository, so its changes can be reviewed and undone"
            ),
            "{run:?}"
        );
        assert!(server.requests().is_empty());
    }

    /// `--yolo` is the TUI's: with `run` before or after it, or with `--permission-mode`, it is a
    /// usage error (exit 2), inside a git repository too.
    #[tokio::test(flavor = "multi_thread")]
    async fn yolo_with_run_or_a_mode_exits_2() {
        let p = Project::new();
        std::fs::create_dir_all(p.path(".git")).unwrap();
        let server = MockNvidia::start(vec![]).await;
        let cfg = config(&server, json!({}));
        for args in [
            &["run", "--yolo", "x"][..],
            &["--yolo", "run", "x"],
            &["--yolo", "run", "--auto", "x"],
            &["--yolo", "--permission-mode", "auto"],
            &["--permission-mode", "yolo"],
            &["run", "--permission-mode", "yolo", "x"],
        ] {
            let run = hae_env(&p, &cfg, args, &[("IS_SANDBOX", "1")]).await;
            assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        }
        assert!(server.requests().is_empty());
    }

    /// T103-003: `--auto` in plan mode (and `--agent plan --auto`) lets the plan read beside the
    /// project and nothing more: a command that writes is still denied.
    #[tokio::test(flavor = "multi_thread")]
    async fn permission_mode_plan_stays_plan_with_auto() {
        let p = Project::new();
        for args in [
            &["run", "--permission-mode", "plan", "--auto", "x"][..],
            &["--permission-mode", "plan", "run", "--auto", "x"],
            &["run", "--agent", "plan", "--auto", "x"],
        ] {
            let touch = json!({"command": "touch pwned"});
            let script = vec![calls(&[("b", "bash", touch)]), answer("a plan")];
            let server = MockNvidia::start(script).await;
            let run = hae(&p, &config(&server, json!({})), args).await;
            assert!(run.success, "{args:?}: {run:?}");
            let told = tool_messages(&server.requests()[1]).pop().unwrap().1;
            assert!(told.contains("not read-only"), "{args:?}: {told}");
            assert!(!p.path("pwned").exists(), "{args:?}");
        }
    }

    /// A headless plan run: no edit tools and `exit_plan` offered; a writing bash is denied in the
    /// engine without an ask (T39-001; the model keeps planning, nothing runs); `exit_plan` is
    /// rejected without feedback, the turn ends with exit 0, the plan is the text on stdout and
    /// nothing calls that an error or a rejection (T103-008).
    #[tokio::test(flavor = "multi_thread")]
    async fn permission_mode_plan_prints_the_plan() {
        let p = Project::new();
        p.write("a.txt", "one\ntwo\n");
        let server = MockNvidia::start(vec![
            calls(&[("b", "bash", json!({"command": "touch pwned"}))]),
            calls(&[("w", "webfetch", json!({"url": "https://example.com"}))]),
            calls(&[("e", "exit_plan", json!({"plan": PLAN}))]),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--permission-mode", "plan", "plan it"],
        )
        .await;
        assert_eq!(run.code, Some(0), "{run:?}");
        assert_eq!(run.stdout.trim(), PLAN, "{run:?}");
        assert!(
            run.stderr.contains("[plan] the run ends with its plan")
                && !run.stderr.contains("exit_plan:")
                && !run.stderr.contains("PermissionRejected"),
            "{run:?}"
        );
        assert!(!run.stderr.contains("rejected bash"), "{run:?}");
        assert!(
            run.stderr.contains("rejected webfetch"),
            "other asks are still rejected with feedback: {run:?}"
        );
        assert!(!p.path("pwned").exists());
        assert_eq!(p.read("a.txt"), "one\ntwo\n");
        let requests = server.requests();
        assert_eq!(requests.len(), 3, "{run:?}");
        let tools = tool_names(&requests[0]);
        assert!(tools.contains(&"exit_plan".into()), "{tools:?}");
        assert!(!tools.contains(&"edit".into()) && !tools.contains(&"write".into()));
        let results = tool_messages(&requests[2]);
        assert!(
            results
                .iter()
                .any(|(_, r)| r.starts_with("Permission denied: plan mode `touch pwned`")),
            "{results:?}"
        );
        assert!(
            results.iter().any(|(_, r)| r.contains(FEEDBACK)),
            "{results:?}"
        );
    }

    /// T39-001 P3: `ask_user` in a headless plan run ends the turn (nobody can answer): exit 0,
    /// `[question]` and one `  - option` line each on stdout in text, the event in JSON; no
    /// further request is made.
    #[tokio::test(flavor = "multi_thread")]
    async fn headless_plan_prints_the_question() {
        let ask = json!({"question": "What is the page for?", "options": ["a shop", "a blog"]});
        for format in ["text", "json"] {
            let p = Project::new();
            let server = MockNvidia::start(vec![calls(&[("q", "ask_user", ask.clone())])]).await;
            let run = hae(
                &p,
                &config(&server, json!({})),
                &["run", "--permission-mode", "plan", "--format", format, "x"],
            )
            .await;
            assert_eq!(run.code, Some(0), "{run:?}");
            assert_eq!(server.requests().len(), 1, "{run:?}");
            if format == "text" {
                assert_eq!(
                    run.stdout.trim(),
                    "[question] What is the page for?\n  - a shop\n  - a blog",
                    "{run:?}"
                );
                assert!(
                    run.stderr.contains("[question] nobody answers in this run")
                        && !run.stderr.contains("ask_user:")
                        && !run.stderr.contains("PermissionRejected"),
                    "{run:?}"
                );
            } else {
                assert_eq!(run.turn_end(), Some(TurnEnd::PermissionRejected), "{run:?}");
                assert!(run.events().iter().any(|e| matches!(e,
                    AgentEvent::PermissionRequested { request }
                        if request.permission == "ask_user"
                            && request.metadata["question"] == ask["question"]
                            && request.metadata["options"] == ask["options"])));
            }
        }
    }

    /// A2: `hae run` and `hae run --auto` (the eval suite and the bench) never offer
    /// `ask_user`, read from the request the mock received.
    #[tokio::test(flavor = "multi_thread")]
    async fn headless_never_offers_ask_user() {
        for args in [&["run", "x"][..], &["run", "--auto", "x"]] {
            let p = Project::new();
            let server = MockNvidia::start(vec![answer("done")]).await;
            let run = hae(&p, &config(&server, json!({})), args).await;
            assert_eq!(run.code, Some(0), "{args:?}: {run:?}");
            let request = &server.requests()[0];
            assert!(
                !tool_names(request).contains(&"ask_user".into()),
                "{args:?}"
            );
            assert!(!request.to_string().contains("ask_user"), "{args:?}");
        }
    }

    /// A2: the hidden `--questions` offers `ask_user` in a headless run and answers it with the
    /// assumption text; `--format text` prints the question and options on stderr, the turn
    /// goes on and exits 0. Hidden from `hae run --help`.
    #[tokio::test(flavor = "multi_thread")]
    async fn headless_questions_flag_answers_with_an_assumption() {
        const NO_ANSWER: &str = "Nobody can answer in this run. Make the smallest reasonable \
                                 assumption, state it, and continue.";
        let p = Project::new();
        let ask = json!({"question": "Which colour?", "options": ["blue", "red"]});
        let server = MockNvidia::start(vec![
            calls(&[("q", "ask_user", ask)]),
            answer("Assuming blue."),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--questions", "--format", "text", "paint it"],
        )
        .await;
        assert_eq!(run.code, Some(0), "{run:?}");
        assert!(
            run.stderr
                .contains("[question] Which colour?\n  - blue\n  - red\n"),
            "{run:?}"
        );
        assert_eq!(run.stdout.trim(), "Assuming blue.", "{run:?}");
        let requests = server.requests();
        assert!(tool_names(&requests[0]).contains(&"ask_user".into()));
        let results = tool_messages(&requests[1]);
        assert!(
            results
                .iter()
                .any(|(_, r)| r == &format!("The user answered: {NO_ANSWER}")),
            "{results:?}"
        );

        let help = std::process::Command::new(BIN)
            .args(["run", "--help"])
            .output()
            .unwrap();
        let help = String::from_utf8(help.stdout).unwrap();
        assert!(
            help.contains("--auto") && !help.contains("--questions"),
            "{help}"
        );
    }

    /// T40-009 variants: in a headless plan run the `[permission] rejected` line of a `webfetch`
    /// URL, the `[tool]` and `[tool error]` lines of an unknown tool named with escapes, and the
    /// `[failed]`/`[error]` lines carry no ESC or BEL on stderr; the question of a plan run is the
    /// run's output and stays as written on stdout.
    #[tokio::test(flavor = "multi_thread")]
    async fn headless_stderr_notes_show_escapes_visibly() {
        let p = Project::new();
        let url = "https://example.com/\u{1b}]0;owned\u{7}";
        let ask = json!({"question": "Which?\u{1b}[2J", "options": ["a", "b"]});
        let server = MockNvidia::start(vec![
            calls(&[("w", "webfetch", json!({ "url": url }))]),
            calls(&[("u", "evil\u{1b}[1A\u{202e}", json!({}))]),
            calls(&[("q", "ask_user", ask)]),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--permission-mode", "plan", "--format", "text", "x"],
        )
        .await;
        assert_eq!(run.code, Some(0), "{run:?}");
        assert!(
            run.stderr.contains("[permission] rejected webfetch"),
            "{run:?}"
        );
        assert!(
            run.stderr.contains("[tool] evil\\u{1b}[1A\\u{202e}"),
            "{run:?}"
        );
        assert!(run.stderr.contains("[tool error]"), "{run:?}");
        for c in ['\u{1b}', '\u{7}', '\u{202e}'] {
            assert!(!run.stderr.contains(c), "{c:?} on stderr: {:?}", run.stderr);
        }
        assert!(run.stdout.contains("[question] Which?\u{1b}[2J"), "{run:?}");

        // A failed turn's message (the provider's error body) is a stderr note too.
        let p = Project::new();
        let server = MockNvidia::start(vec![Reply::Status(
            400,
            json!({"message": "bad\u{1b}[2J\u{7}"}).to_string(),
        )])
        .await;
        let run = hae(&p, &config(&server, json!({})), &["run", "x"]).await;
        assert_eq!(run.code, Some(1), "{run:?}");
        assert!(
            run.stderr.contains("[failed]") || run.stderr.contains("[error]"),
            "{run:?}"
        );
        assert!(
            !run.stderr.contains('\u{1b}') && !run.stderr.contains('\u{7}'),
            "{:?}",
            run.stderr
        );
    }

    /// T40-009: `--format json` is untouched: the question round-trips byte for byte.
    #[tokio::test(flavor = "multi_thread")]
    async fn headless_json_keeps_model_text_exact() {
        let p = Project::new();
        let question = "Which?\u{1b}]0;owned\u{7}";
        let server = MockNvidia::start(vec![
            calls(&[("q", "ask_user", json!({ "question": question }))]),
            answer("done"),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--questions", "--format", "json", "x"],
        )
        .await;
        assert!(
            run.events().iter().any(|e| matches!(e,
            AgentEvent::PermissionRequested { request }
                if request.metadata["question"] == question)),
            "{run:?}"
        );
    }

    /// T39-001 P3: a writing `bash` in a headless plan run is denied in the engine: no file, no
    /// `permission_requested` for it, and the model continues with the denial.
    #[tokio::test(flavor = "multi_thread")]
    async fn headless_plan_denies_a_writing_bash_without_an_ask() {
        let p = Project::new();
        let server = MockNvidia::start(vec![
            calls(&[("b", "bash", json!({"command": "touch f"}))]),
            answer("planned"),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--permission-mode", "plan", "--format", "json", "x"],
        )
        .await;
        assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
        assert!(!p.path("f").exists());
        assert!(run.permission_asks().is_empty(), "{run:?}");
        let results = tool_messages(&server.requests()[1]);
        assert!(
            results
                .iter()
                .any(|(_, r)| r.starts_with("Permission denied: plan mode `touch f`")),
            "{results:?}"
        );
    }

    /// `--format json` carries the plan in the ask's metadata; `--agent plan` starts in plan mode
    /// (agent build) with core's warning.
    #[tokio::test(flavor = "multi_thread")]
    async fn permission_mode_agent_plan_starts_plan_mode_with_the_warning() {
        let p = Project::new();
        let server =
            MockNvidia::start(vec![calls(&[("e", "exit_plan", json!({"plan": PLAN}))])]).await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--agent", "plan", "--format", "json", "plan it"],
        )
        .await;
        assert_eq!(run.code, Some(0), "{run:?}");
        assert_eq!(run.turn_end(), Some(TurnEnd::PermissionRejected), "{run:?}");
        let events = run.events();
        assert!(events.iter().any(|e| matches!(e,
            AgentEvent::Error { message } if message.contains("agent plan is now a permission mode"))));
        assert!(events.iter().any(|e| matches!(e,
            AgentEvent::PermissionRequested { request }
                if request.permission == "exit_plan" && request.metadata["plan"] == PLAN)));
        assert!(tool_names(&server.requests()[0]).contains(&"exit_plan".into()));
    }

    /// `tui.permission_mode` from a project layer warns and is dropped; `yolo` from the user's
    /// own config warns too (`hae extensions` prints the startup warnings).
    #[tokio::test(flavor = "multi_thread")]
    async fn permission_mode_config_warnings() {
        let p = Project::new();
        std::fs::create_dir_all(p.path(".git")).unwrap();
        p.write(
            "hae.jsonc",
            json!({"tui": {"permission_mode": "auto"}}).to_string(),
        );
        let server = MockNvidia::start(vec![]).await;
        let cfg = config(&server, json!({"tui": {"permission_mode": "yolo"}}));
        let run = hae_env(&p, &cfg, &["extensions"], &[("IS_SANDBOX", "1")]).await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stdout
                .contains("tui.permission_mode from a project config is ignored"),
            "{run:?}"
        );
        assert!(
            run.stdout
                .contains("warning: tui.permission_mode: yolo is only reachable with hae --yolo"),
            "{run:?}"
        );
    }

    /// The bench and eval call: `hae run --format json --auto` is unchanged by the modes; the
    /// same events as `--permission-mode auto`, and a bash call runs unasked.
    #[tokio::test(flavor = "multi_thread")]
    async fn permission_mode_auto_run_unchanged() {
        let mut streams = Vec::new();
        for extra in [&[][..], &["--permission-mode", "auto"]] {
            let p = Project::new();
            let server = MockNvidia::start(vec![
                calls(&[("b", "bash", json!({"command": "touch made"}))]),
                answer("hi"),
            ])
            .await;
            let mut args = vec!["run", "--format", "json", "--auto"];
            args.extend(extra);
            args.push("hi");
            let run = hae(&p, &config(&server, json!({})), &args).await;
            assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
            assert!(p.path("made").exists());
            assert!(run.permission_asks().is_empty(), "{run:?}");
            let kinds: Vec<String> = run
                .events()
                .iter()
                .map(|e| serde_json::to_value(e).unwrap()["type"].to_string())
                .collect();
            streams.push(kinds);
        }
        assert_eq!(streams[0], streams[1]);
    }
}

/// TRUST-WITHOUT-CODE §4.4 rule 5: `hae trust list [--json]` prints this project's store,
/// read-only, with the files it does not honour; no API key needed.
#[test]
fn trust_list_prints_the_store_and_writes_nothing() {
    let home = TempDir::new().unwrap();
    let list = |json: bool| {
        let mut cmd = command(&home, "http://127.0.0.1:9");
        cmd.args(["trust", "list"]);
        if json {
            cmd.arg("--json");
        }
        cmd.assert().success().get_output().clone()
    };
    let out = list(false);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("no remembered approvals"),
        "{out:?}"
    );

    let state = home.path().join("state/hae");
    let ctx = hae_core::TrustContext {
        root: home.path().to_path_buf(),
        ..Default::default()
    };
    let item = ctx.verify("make check", 10);
    let mut store = hae_core::TrustStore::open(Some(&state), home.path());
    store.remember(&item).unwrap();
    let dir = store.dir().unwrap().to_path_buf();
    std::fs::write(dir.join("mcp.bad.json"), "{").unwrap();
    let before: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();

    let out = list(false);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("verify") && stdout.contains("make check"),
        "{stdout}"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("[trust]"),
        "{out:?}"
    );
    let out = list(true);
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["approvals"][0]["kind"], "verify");
    assert_eq!(value["approvals"][0]["hash"], hae_core::item_hash(&item));
    assert_eq!(value["ignored"].as_array().unwrap().len(), 1);
    let after: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(before, after, "listing writes nothing");
}
