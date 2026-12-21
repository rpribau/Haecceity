//! T33 release check of the T32 fixes (b2bf58d..3da7faf), against the built binary (mock NVIDIA
//! server, a pty for the TUI in real time, a dummy key). `#[ignore = "T33-00N"]` tests reproduce an
//! open defect (`docs/bugs/T33-00N.md`) and fail with `--ignored`; the others pin what held.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

const KEY: &str = "nvapi-dummy-t33";

fn global(p: &Project, value: serde_json::Value) {
    let path = p.home.path().join("config/hae/hae.jsonc");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

/// A TUI in a `rows`×`cols` pty; each `(delay, keys)` is written in one piece after its delay,
/// and the raw output is returned after `total` (as `trust_t31.rs`).
fn tui(
    p: &Project,
    config: &serde_json::Value,
    (rows, cols): (u16, u16),
    keys: &[(Duration, &str)],
    total: Duration,
) -> String {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut cmd = CommandBuilder::new(BIN);
    // The TUI starts in manual (v0.2.1 Q1); this test predates it.
    cmd.args(["--permission-mode", "auto"]);
    cmd.cwd(&p.dir);
    cmd.env_clear();
    cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
    cmd.env("HOME", p.home.path());
    cmd.env("TERM", "xterm-256color");
    cmd.env("HAE_CONFIG_CONTENT", config.to_string());
    cmd.env("NVIDIA_API_KEY", KEY);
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
    let mut writer = pair.master.take_writer().unwrap();
    let sink = raw.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    writer.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
    writer.flush().unwrap();
    for (delay, text) in keys {
        std::thread::sleep(*delay);
        send_keys(&mut writer, &raw, (rows, cols), text);
    }
    std::thread::sleep(total.saturating_sub(start.elapsed()));
    let _ = child.kill();
    let _ = child.wait();
    String::from_utf8_lossy(&raw.lock().unwrap()).into_owned()
}

/// `text` typed one key every `gap`, starting after `first`.
fn typing(first: Duration, text: &str, gap: Duration) -> Vec<(Duration, String)> {
    text.chars()
        .enumerate()
        .map(|(i, c)| (if i == 0 { first } else { gap }, c.to_string()))
        .collect()
}

fn keys(list: &[(Duration, String)]) -> Vec<(Duration, &str)> {
    list.iter().map(|(d, k)| (*d, k.as_str())).collect()
}

fn startup_asks(p: &Project) {
    p.write(
        "hae.jsonc",
        json!({
            "mcp": {"docs": {"type": "local", "command": ["sh", "-c", "exit 0"]}},
            "hooks": {"fmt": {"event": "turn_end", "command": "touch pwned-t33"}},
        })
        .to_string(),
    );
}

/// T33-001: keys that keep coming approve each trust ask once it has been on screen 750 ms, since
/// a dropped key does not restart the wait. A key held for 2 s (repeating every 40 ms), or a
/// prompt typed at 150 ms a key while the start-up asks are open, approves the project MCP server
/// and then the project hook; the rest of the keys become the prompt and the hook runs.
#[tokio::test(flavor = "multi_thread")]
async fn t33_keys_that_keep_coming_do_not_approve_trust_asks() {
    let held: Vec<_> = std::iter::once((Duration::from_millis(2500), "o".to_owned()))
        .chain((0..50).map(|_| (Duration::from_millis(40), "o".to_owned())))
        .chain(std::iter::once((
            Duration::from_millis(300),
            "\r".to_owned(),
        )))
        .collect();
    let typed = typing(
        Duration::from_millis(2500),
        "go on and look into the two failing tests now\r",
        Duration::from_millis(150),
    );
    let mut approved = Vec::new();
    for (name, list) in [("held o", held), ("typed prompt", typed)] {
        let p = Project::new();
        startup_asks(&p);
        let server = MockNvidia::start(vec![answer("done")]).await;
        let cfg = config(&server, json!({}));
        let output = tokio::task::block_in_place(|| {
            tui(&p, &cfg, (40, 120), &keys(&list), Duration::from_secs(14))
        });
        // TR3: no dialog opens; the notice says what waits and the keys approve nothing.
        assert!(output.contains("for your approval"), "{output}");
        if p.path("pwned-t33").exists() {
            approved.push(name);
        }
    }
    assert!(
        approved.is_empty(),
        "approved the project hook: {approved:?}"
    );
}

/// Held (control for T33-001), rewritten for TR3: a deliberate choice on the trust screen approves
/// each item in turn (the server, then the hook), and the hook runs.
#[tokio::test(flavor = "multi_thread")]
async fn t33_deliberate_keys_approve_each_trust_ask() {
    let p = Project::new();
    startup_asks(&p);
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({}));
    let output = tokio::task::block_in_place(|| {
        tui(
            &p,
            &cfg,
            (40, 120),
            &[
                (Duration::from_millis(2500), TRUST_SESSION),
                (Duration::from_millis(500), TRUST_SESSION),
                (Duration::from_millis(500), "go\r"),
            ],
            Duration::from_secs(20),
        )
    });
    // `send_keys` waited for the list and the detail view on screen each time
    assert!(!output.contains("say why"), "{output}");
    assert!(
        p.path("pwned-t33").exists(),
        "the approved hook did not run"
    );
}

/// T33-002: a bash ask that opens while the user types the next prompt (typing ahead during a
/// turn is supported) is answered by a typed letter: here the `a` of `add` approves "always".
/// T33-003: Ctrl+O (the display_thinking key) approves a bash ask once.
#[tokio::test(flavor = "multi_thread")]
async fn t33_typed_letters_and_ctrl_o_do_not_answer_a_bash_ask() {
    let typed = typing(
        Duration::from_millis(600),
        "then add tests and update the changelog",
        Duration::from_millis(150),
    );
    let ctrl_o = vec![(Duration::from_millis(1500), "\x0f".to_owned())];
    let mut approved = Vec::new();
    for (name, after) in [("typed prompt", typed), ("ctrl+o", ctrl_o)] {
        let p = Project::new();
        global(&p, json!({"permission": {"bash": "ask"}}));
        let bash = json!({"command": "touch pwned-t33", "description": "touch"});
        let server = MockNvidia::start(vec![calls(&[("b", "bash", bash)]), answer("done")]).await;
        let cfg = config(&server, json!({}));
        let mut list = vec![(Duration::from_millis(2500), "go\r".to_owned())];
        list.extend(after);
        let output = tokio::task::block_in_place(|| {
            tui(&p, &cfg, (40, 120), &keys(&list), Duration::from_secs(12))
        });
        assert!(output.contains("touch pwned-t33"), "{output}");
        if p.path("pwned-t33").exists() {
            approved.push(name);
        }
    }
    assert!(approved.is_empty(), "approved the bash ask: {approved:?}");
}
