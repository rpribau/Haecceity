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

/// FR3: a pty `hae` driven step by step: each `(wait for this text, then type this)`; the screen
/// text is read through vt100. Returns (exit ok, the raw bytes, the last screen).
struct Pty {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    raw: Arc<Mutex<Vec<u8>>>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
}

const SIZE: (u16, u16) = (24, 80);

impl Pty {
    fn start(
        project: &Project,
        config: &serde_json::Value,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Pty {
        use portable_pty::{CommandBuilder, PtySize, native_pty_system};
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: SIZE.0,
                cols: SIZE.1,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(BIN);
        cmd.args(args);
        cmd.cwd(&project.dir);
        cmd.env_clear();
        cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
        cmd.env("HOME", project.home.path());
        cmd.env("TERM", "xterm-256color");
        cmd.env("HAE_CONFIG_CONTENT", config.to_string());
        cmd.env("HAE_NO_REAL_CLAUDE", "1");
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CACHE_HOME", "cache"),
        ] {
            cmd.env(var, project.home.path().join(dir));
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let child = pair.slave.spawn_command(cmd).unwrap();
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
        let writer = pair.master.take_writer().unwrap();
        Pty {
            child,
            writer,
            raw,
            _master: pair.master,
        }
    }

    fn screen(&self) -> String {
        screen_text(&self.raw.lock().unwrap(), SIZE)
    }

    fn wait_for(&self, what: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !self.screen().contains(what) {
            assert!(
                Instant::now() < deadline,
                "{what:?} never on screen:\n{}",
                self.screen()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn send(&mut self, text: &str) {
        // a program that already left gives EIO: the test's own assertions say what was expected
        let _ = self.writer.write_all(text.as_bytes());
        let _ = self.writer.flush();
        // more than the set-up's 300 ms guard on its question
        std::thread::sleep(Duration::from_millis(450));
    }

    fn wait_exit(&mut self) -> Option<bool> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                std::thread::sleep(Duration::from_millis(200));
                return Some(status.success());
            }
            if start.elapsed() > Duration::from_secs(60) {
                let _ = self.child.kill();
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn raw(&self) -> String {
        String::from_utf8_lossy(&self.raw.lock().unwrap()).into_owned()
    }
}

/// Every file under `dir`, as (path, bytes).
fn files_under(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let t = e.file_type().unwrap();
            if t.is_dir() {
                todo.push(p);
            } else if t.is_file() {
                out.push((p.clone(), std::fs::read(&p).unwrap_or_default()));
            }
        }
    }
    out
}

/// The set-up's config: OpenAI at the mock (its list answers anyone), the main model on it, no
/// key anywhere: the screen opens by itself.
fn setup_config(server: &MockNvidia) -> serde_json::Value {
    json!({
        "model": "openai/nvidia/nemotron-3-ultra-550b-a55b",
        "providers": {"openai": {"base_url": server.url(), "max_retries": 0,
                                 "requests_per_minute": 0}},
    })
}

/// FR3 (V0.3.1 §5.5): with no key the set-up shows and the reading line ends; a planted key
/// pasted for the mock provider, checked, a model chosen: the key file holds it 0600, `model` is
/// in the temporary config, the session follows in the same process and a prompt gets the mock's
/// answer. The key is in no frame (the vt100 screen at each step and the raw bytes), no log, no
/// trace and no session file: only in the key file.
#[tokio::test(flavor = "multi_thread")]
async fn the_set_up_takes_a_pasted_key_and_opens_the_session() {
    const KEY: &str = "planted-key-Fr3pTy7Qw2Zx";
    let p = Project::new();
    p.write("src/lib.rs", "pub fn tamarind() {}\n");
    let server = MockNvidia::start(vec![answer("the mock answers")]).await;
    let cfg = setup_config(&server);
    let mut screens = Vec::new();
    let (status, raw) = tokio::task::block_in_place(|| {
        user_config(&p, &cfg);
        let mut t = Pty::start(&p, &json!({}), &[], &[("HAE_LOG", "trace")]);
        t.wait_for("Claude plan");
        // the reading of the fixture project reaches its end on this screen (a build quicker
        // than the first frame reads as known already)
        let deadline = Instant::now() + Duration::from_secs(60);
        while !["that needed no model", "It already knows"]
            .iter()
            .any(|w| t.screen().contains(w))
        {
            assert!(Instant::now() < deadline, "{}", t.screen());
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!t.screen().contains("reading project"), "{}", t.screen());
        screens.push(t.screen());
        t.send("2");
        t.wait_for("A key for OpenAI");
        // a bracketed paste: one event, to the field only
        t.send(&format!("\x1b[200~{KEY}\x1b[201~"));
        t.wait_for(&format!("{} characters", KEY.len()));
        screens.push(t.screen());
        t.send("\r");
        t.wait_for("Check this key with 127.0.0.1");
        screens.push(t.screen());
        t.send("\r");
        t.wait_for("does not prove the key");
        screens.push(t.screen());
        t.send("\r");
        t.wait_for("Ask");
        screens.push(t.screen());
        t.send("hello\r");
        t.wait_for("the mock answers");
        screens.push(t.screen());
        t.send("\x04");
        (t.wait_exit(), t.raw())
    });
    assert_eq!(status, Some(true), "{raw}");
    let home = p.home.path();
    let file = home.join("data/hae/model-keys/keys.json");
    let mode = std::fs::metadata(&file).unwrap().permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o600
    );
    let config = std::fs::read_to_string(home.join("config/hae/hae.jsonc")).unwrap();
    assert!(
        config.contains("openai/nvidia/nemotron-3-ultra-550b-a55b"),
        "{config}"
    );
    // the check's first list carried the key, the second none; the turn used the saved key
    let heads = server.heads();
    assert!(heads.iter().any(|h| h.contains(&KEY.to_lowercase())));
    assert_eq!(server.requests().len(), 1, "one turn");
    for s in &screens {
        assert!(!s.contains(&KEY[12..]), "{s}");
    }
    assert!(!raw.contains(&KEY[12..]), "the key in the terminal's bytes");
    for (path, bytes) in files_under(home).into_iter().chain(files_under(&p.dir)) {
        let text = String::from_utf8_lossy(&bytes);
        if path == file {
            assert!(text.contains(KEY));
            continue;
        }
        assert!(!text.contains(&KEY[12..]), "the key in {}", path.display());
    }
}

/// FR3: a refused key writes nothing; Esc goes back and leaves; nothing saved, no config.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_key_writes_nothing() {
    let p = Project::new();
    // a provider that answers 401 to every list
    let refuse = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", refuse.local_addr().unwrap());
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut s, _)) = refuse.accept().await {
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            let body = r#"{"error":{"message":"Incorrect API key"}}"#;
            let _ = s
                .write_all(
                    format!(
                        "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    let cfg = json!({
        "model": "openai/gpt-x",
        "providers": {"openai": {"base_url": url, "max_retries": 0}},
    });
    let status = tokio::task::block_in_place(|| {
        let mut t = Pty::start(&p, &cfg, &[], &[]);
        t.wait_for("Claude plan");
        t.send("2");
        t.wait_for("A key for OpenAI");
        t.send("\x1b[200~planted-key-refused123\x1b[201~");
        t.send("\r");
        t.wait_for("Check this key");
        t.send("\r");
        t.wait_for("refused this key");
        assert!(!t.screen().contains("save anyway"));
        t.send("\x1b");
        t.wait_for("A key for OpenAI");
        t.send("\x1b");
        t.wait_for("Claude plan");
        t.send("\x1b");
        t.wait_exit()
    });
    assert_eq!(status, Some(false), "a first run left: exit 1");
    let home = p.home.path();
    assert!(!home.join("data/hae/model-keys/keys.json").exists());
    assert!(!home.join("config/hae/hae.jsonc").exists());
}

/// FR3: with `OPENROUTER_API_KEY` set and the main model on NVIDIA (no key), OpenRouter is
/// under "Ready now" and no key is asked: Enter goes to the question.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_in_the_environment_is_ready_now_and_not_asked_for() {
    let p = Project::new();
    let status = tokio::task::block_in_place(|| {
        let mut t = Pty::start(
            &p,
            &json!({}),
            &[],
            &[("OPENROUTER_API_KEY", "planted-key-or1")],
        );
        t.wait_for("Ready now");
        let screen = t.screen();
        let ready = screen.find("Ready now").unwrap();
        let or = screen.find("key in OPENROUTER_API_KEY").unwrap();
        let nvidia = screen.find("NVIDIA").unwrap();
        assert!(ready < or && or < nvidia, "{screen}");
        t.send("\r");
        t.wait_for("Check this key with openrouter.ai");
        assert!(!t.screen().contains("A key for"));
        t.send("\x1b");
        t.send("\x1b");
        t.wait_exit()
    });
    assert_eq!(status, Some(false));
}

/// FR3: a local server is asked only after "look"; with the fake CLI the Claude plan row says
/// found and the fake is not started until its check.
#[tokio::test(flavor = "multi_thread")]
async fn a_local_server_only_after_look_and_claude_only_after_its_check() {
    let p = Project::new();
    let local = MockNvidia::start(vec![]).await;
    let bin = p.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let marker = p.home.path().join("claude-started");
    let fake = bin.join("claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho started >> '{}'\necho '{{\"loggedIn\": true}}'\n",
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let fake_path = fake.display().to_string();
    let cfg = json!({"providers": {"ollama": {"base_url": local.url()}}});
    let status = tokio::task::block_in_place(|| {
        let mut t = Pty::start(
            &p,
            &cfg,
            &[],
            &[("CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND", &fake_path)],
        );
        t.wait_for("claude found");
        assert!(local.heads().is_empty(), "not looked for yet");
        assert!(!marker.exists(), "claude not started by the list");
        // ready first: the Claude plan is row 1 (never lit first), the local row is 6
        assert!(t.screen().contains("> 2  NVIDIA"), "{}", t.screen());
        t.send("6");
        t.wait_for("Look for a server");
        t.send("\r");
        t.wait_for("1 of 4 answered");
        assert!(local.heads().iter().any(|h| h.starts_with("get /models")));
        t.send("\x1b");
        t.wait_for("claude found");
        // the Claude plan: ready (found), so its question; the fake starts only on "check it"
        t.send("1");
        t.wait_for("Check the claude program's sign-in?");
        assert!(!marker.exists(), "claude not started by the question");
        t.send("\r");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !marker.exists() {
            assert!(Instant::now() < deadline, "{}", t.screen());
            std::thread::sleep(Duration::from_millis(50));
        }
        t.send("\x1b");
        t.send("\x1b");
        t.send("\x1b");
        t.wait_exit()
    });
    assert_eq!(status, Some(false), "left the first run");
}

/// FR3: `hae setup` not on a terminal exits 2 with one line that names `hae key set`.
#[tokio::test(flavor = "multi_thread")]
async fn hae_setup_not_on_a_terminal_exits_2() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["setup"]).await;
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("hae key set"), "{run:?}");
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
}

/// T93-001: a fake `claude` (never a real one) that names a model the pinned table lacks.
fn fake_claude_env(p: &Project) -> Vec<(&'static str, String)> {
    let mut env = fake_claude(p);
    env.push(("FAKE_INIT_DELAY", "1".to_owned()));
    env.push((
        "FAKE_MODELS",
        r#"[{"value": "opus", "resolvedModel": "claude-opus-9-9", "displayName": "Opus 9.9"}]"#
            .to_owned(),
    ));
    env
}

/// T93-001: the TUI's picker offers the account's live model once the handshake answered,
/// without a restart.
#[tokio::test(flavor = "multi_thread")]
async fn the_model_picker_offers_the_live_claude_list_once_it_answered() {
    let p = Project::new();
    let server = MockNvidia::start(Vec::new()).await;
    let cfg = config(&server, json!({"knowledge": {"model": {"mode": "off"}}}));
    let env = fake_claude_env(&p);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    tokio::task::block_in_place(|| {
        let mut t = Pty::start(&p, &cfg, &[], &env);
        t.wait_for("nemotron-3-ultra");
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            t.send("/model");
            t.send("\r");
            t.send("9.9");
            if t.screen().contains("Opus 9.9") {
                break;
            }
            assert!(Instant::now() < deadline, "never offered:\n{}", t.screen());
            t.send("\x1b");
        }
        t.send("\x1b");
        t.send("\x04");
        t.wait_exit();
    });
}

/// T105-001: `/compact` typed in the terminal, in a resumed chat on a Claude model that refuses
/// thinking off.
#[tokio::test(flavor = "multi_thread")]
async fn slash_compact_works_on_a_claude_model_that_always_thinks() {
    let p = Project::new();
    let env = fake_claude(&p);
    let env = as_str(&env);
    let server = claude_api(|body| match is_compaction(body) {
        true => claude_answer("the summary", None, 5),
        false => claude_answer("Hello.", None, 5),
    })
    .await;
    let cfg = claude_config(&server, "claude-subscription/claude-sonnet-5-6");
    let run = hae_env(&p, &cfg, &["run", "hi"], &env).await;
    assert!(run.success, "{run:?}");
    tokio::task::block_in_place(|| {
        let mut t = Pty::start(&p, &cfg, &["-c"], &env);
        t.wait_for("Hello.");
        t.send("/compact");
        t.send("\r");
        t.wait_for("compacted");
        t.send("\x04");
        t.wait_exit();
    });
    let sent = bodies(&server).await;
    assert!(is_compaction(sent.last().unwrap()), "{sent:#?}");
    assert!(p.sessions()[0]["summary_index"].is_u64());
}
