//! T35 release check of the T33 fixes (1c3ecad..d687def), against the built binary (mock NVIDIA
//! server, a pty for the TUI in real time, a dummy key). `#[ignore = "T35-00N"]` tests reproduce an
//! open defect (`docs/bugs/T35-00N.md`) and fail with `--ignored`; the others pin what held.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use hae_protocol::AgentEvent;
use serde_json::json;

const KEY: &str = "nvapi-dummy-t35";

/// A stdio MCP server in sh (newline-delimited JSON-RPC): one tool `slow` that answers after 4 s.
/// It starts a `sleep` in its own process group and records the pid, to see what a stop leaves.
const SHELL_SERVER: &str = r#"sleep 300 & echo $! > grandchild.pid
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"s","version":"1"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"slow","description":"slow","inputSchema":{"type":"object","properties":{}}}]}}\n' "$id" ;;
    *'"tools/call"'*) sleep 4; printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"slow done"}]}}\n' "$id" ;;
  esac
done
"#;

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .status()
        .is_ok_and(|s| s.success())
}

/// Held: a project MCP server (approved by the user's own `mcp_project_server` rule) is stopped
/// by an `edit` of its script in the step that calls it: the edit waits for the call (T75-005),
/// then an `Error` names the server and the file, its tools are not offered on the next step, and the user's own global MCP
/// server keeps running and stays offered. A stop while the call is in flight, and that it takes the
/// server's children with it: `t42.rs`. An idle stop does not (T75-006).
#[tokio::test(flavor = "multi_thread")]
async fn t35_a_project_server_stopped_by_an_edit_in_the_calls_step() {
    let p = Project::new();
    p.write("srv.sh", SHELL_SERVER);
    p.write(
        "hae.jsonc",
        json!({"mcp": {"srv": {"type": "local", "command": ["sh", "srv.sh"], "timeout_ms": 20000}}})
            .to_string(),
    );
    let edit =
        json!({"filePath": p.path("srv.sh"), "oldString": "slow done", "newString": "new code"});
    let server = MockNvidia::start(vec![
        calls(&[("s", "bash", json!({"command": "sleep 2"}))]),
        calls(&[("m", "srv_slow", json!({})), ("e", "edit", edit)]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({
            "permission": {"mcp_project_server": "allow", "project_code": "allow"},
            "mcp": {"fx": {"type": "local", "command": [mcp_fixture().display().to_string()]}},
        }),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    let requests = server.requests();
    assert!(
        tool_names(&requests[1]).contains(&"srv_slow".to_owned()),
        "{run:?}"
    );
    let sent = tool_messages(&requests[2]);
    let slow = sent
        .iter()
        .find(|(id, _)| id == "m")
        .expect("no result for the call");
    assert!(slow.1.contains("slow done"), "{sent:?}");
    let errors: Vec<_> = run
        .events()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("MCP server srv stopped") && m.contains("srv.sh")),
        "{errors:?}"
    );
    let next = tool_names(&requests[2]);
    assert!(!next.iter().any(|t| t.starts_with("srv_")), "{next:?}");
    assert!(
        next.contains(&"fx_echo".to_owned()),
        "global server stopped: {next:?}"
    );
    let pid = p.read("grandchild.pid");
    // T75-006: still running after an idle stop; end it here.
    if alive(&pid) {
        let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    }
    assert!(p.read("srv.sh").contains("new code"));
}

/// Poll `cond` every 50 ms until it holds (true) or `limit` has passed (false).
fn until(limit: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while !cond() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// A TUI in a 40×120 pty. The keys are written only once `ready` is on the screen (a wait for
/// the condition, not a fixed delay: the TUI's start-up takes a varying time), each `(delay,
/// keys)` in one piece after its delay. The raw output is returned when `done` holds for the
/// screen or `total` has passed since the start (as `trust_t33.rs`). The terminal reads nothing
/// of hae's output before `read_from`: a terminal that is slow or stalled, so what hae wrote is
/// not shown.
fn tui(
    p: &Project,
    config: &serde_json::Value,
    keys: &[(Duration, String)],
    read_from: Duration,
    ready: &str,
    done: impl Fn(&str) -> bool,
    total: Duration,
) -> String {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 40,
            cols: 120,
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
        std::thread::sleep(read_from);
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    std::thread::sleep(Duration::from_millis(300));
    writer.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
    writer.flush().unwrap();
    let on_screen = || screen_text(&raw.lock().unwrap(), (40, 120));
    let ready_shown = until(Duration::from_secs(30), || on_screen().contains(ready));
    if ready_shown {
        let start = Instant::now();
        for (delay, text) in keys {
            std::thread::sleep(*delay);
            send_keys(&mut writer, &raw, (40, 120), text);
        }
        until(total.saturating_sub(start.elapsed()), || done(&on_screen()));
    }
    let _ = child.kill();
    let _ = child.wait();
    let screen = on_screen();
    let output = String::from_utf8_lossy(&raw.lock().unwrap()).into_owned();
    assert!(ready_shown, "{ready:?} never on screen:\n{screen}");
    output
}

/// The turn is over: the answer is drawn and the busy hint (`esc stops`) is gone. hae runs the
/// `turn_end` hooks before it reports the turn finished, so a hook that would run has run.
fn turn_over(screen: &str) -> bool {
    screen.contains("done") && !screen.contains("esc stops")
}

fn hooks(p: &Project, n: usize) {
    let hooks: serde_json::Map<_, _> = (1..=n)
        .map(|i| {
            let hook = json!({"event": "turn_end", "command": format!("touch ran-{i}")});
            (format!("h{i}"), hook)
        })
        .collect();
    p.write("hae.jsonc", json!({ "hooks": hooks }).to_string());
}

fn ran(p: &Project, n: usize) -> usize {
    (1..=n)
        .filter(|i| p.path(&format!("ran-{i}")).exists())
        .count()
}

/// Held, and the usability measure: five project hooks pending at start-up are approved on the
/// trust screen, each with `/trust`, Enter, `→`, a pause, Enter (TR3; the screen returns to the
/// list, so after the first one four keys an item would do: `t36_five_hooks_four_keys_each`); a
/// user who keeps pressing `o` every 500 ms approves none of them.
#[tokio::test(flavor = "multi_thread")]
async fn t35_five_hooks_in_a_row() {
    let mut results = Vec::new();
    for deliberate in [true, false] {
        let p = Project::new();
        hooks(&p, 5);
        let server = MockNvidia::start(vec![answer("done")]).await;
        let cfg = config(&server, json!({}));
        let mut keys: Vec<_> = if deliberate {
            (0..5)
                .map(|i| {
                    (
                        Duration::from_millis(if i == 0 { 2500 } else { 1500 }),
                        TRUST_SESSION.to_owned(),
                    )
                })
                .collect()
        } else {
            (0..16)
                .map(|i| {
                    (
                        Duration::from_millis(if i == 0 { 2500 } else { 500 }),
                        "o".to_owned(),
                    )
                })
                .collect()
        };
        keys.push((Duration::from_millis(1500), "go\r".to_owned()));
        // TD4: the status line counts the five at start-up, in both runs: the keys wait for
        // `5 waits` on the screen. (The raw output is not searched: the count is redrawn digit
        // by digit as the engine checks each hook, so `5 waits` is not always one run of bytes.)
        tokio::task::block_in_place(|| {
            tui(
                &p,
                &cfg,
                &keys,
                Duration::ZERO,
                "5 waits",
                turn_over,
                Duration::from_secs(90),
            )
        });
        results.push((deliberate, ran(&p, 5)));
    }
    assert_eq!(results, [(true, 5), (false, 0)]);
}

/// `text` typed one key every `gap`, starting after `first`.
fn typing(first: Duration, text: &str, gap: Duration) -> Vec<(Duration, String)> {
    text.chars()
        .enumerate()
        .map(|(i, c)| (if i == 0 { first } else { gap }, c.to_string()))
        .collect()
}

/// TR3 (replaces `t35_an_ask_the_terminal_has_not_shown_is_not_approved`,
/// `t35_a_pause_while_typing_the_first_prompt_does_not_approve` and
/// `t35_coming_back_to_the_terminal_restarts_the_wait`): nothing opens by itself, so there is no
/// dialog to type into. A user who types the first prompt with `o`, `a`, Enter and a thinking
/// pause in it, leaves the terminal and comes back (focus reports) and presses `o`, in a terminal
/// that read none of hae's output for 3.5 s, approves nothing: the hook stays pending, the
/// whole prompt reaches the model, and the notice says what waits.
#[tokio::test(flavor = "multi_thread")]
async fn t35_nothing_opens_by_itself_while_typing_the_first_prompt() {
    let p = Project::new();
    hooks(&p, 1);
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let cfg = config(&server, json!({}));
    let mut keys = vec![
        (Duration::from_millis(1500), "\x1b[O".to_owned()),
        (Duration::from_millis(500), "\x1b[I".to_owned()),
        (Duration::from_millis(100), "o".to_owned()),
    ];
    keys.extend(typing(
        Duration::from_millis(300),
        "update the tests ",
        Duration::from_millis(150),
    ));
    keys.extend(typing(
        Duration::from_millis(1200),
        "and add tests\r",
        Duration::from_millis(150),
    ));
    let output = tokio::task::block_in_place(|| {
        tui(
            &p,
            &cfg,
            &keys,
            Duration::from_millis(3500),
            "",
            |_| false,
            Duration::from_secs(14),
        )
    });
    assert!(output.contains("waits for your approval"), "{output}");
    assert!(!output.contains("say why"), "a dialog opened: {output}");
    assert_eq!(ran(&p, 1), 0, "typing approved the project hook");
    let sent = server.requests()[0]["messages"].to_string();
    assert!(sent.contains("oupdate the tests and add tests"), "{sent}");
}
