//! T36 release check of the trust approval and the T35 fixes, against the built binary (mock
//! NVIDIA server, a pty for the TUI in real time, a dummy key). Since TR3 trust items are decided
//! on the `/trust` screen; the tests that typed a code are rewritten (design §12).
//! `#[ignore = "T36-00N"]` tests reproduce an open defect (`docs/bugs/T36-00N.md`) and fail with
//! `--ignored`; the others pin what held.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use hae_protocol::AgentEvent;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::json;

const KEY: &str = "nvapi-dummy-t36";

/// The TUI in a pty, read in real time: keys are written as a person would, and the screen is
/// what a vt100 parser makes of everything hae wrote so far.
struct Tui {
    writer: Box<dyn Write + Send>,
    raw: Arc<Mutex<Vec<u8>>>,
    child: Box<dyn Child + Send + Sync>,
    size: (u16, u16),
    _master: Box<dyn MasterPty + Send>,
}

impl Tui {
    fn start(p: &Project, config: &serde_json::Value, args: &[&str], size: (u16, u16)) -> Self {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: size.0,
                cols: size.1,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(BIN);
        // The TUI starts in manual (v0.2.1 Q1); this test predates it.
        cmd.args(["--permission-mode", "auto"]);
        cmd.args(args);
        cmd.cwd(&p.dir);
        cmd.env_clear();
        cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
        cmd.env("SHELL", "/bin/sh");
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
        let child = pair.slave.spawn_command(cmd).unwrap();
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
        std::thread::sleep(Duration::from_millis(300));
        // answers to the keyboard-enhancement probe, as `trust_t35.rs`
        writer.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
        writer.flush().unwrap();
        Self {
            writer,
            raw,
            child,
            size,
            _master: pair.master,
        }
    }

    fn send(&mut self, keys: &str) {
        self.writer.write_all(keys.as_bytes()).unwrap();
        self.writer.flush().unwrap();
    }

    /// `text` one key every `gap`, as a person types.
    fn type_slow(&mut self, text: &str, gap: Duration) {
        for c in text.chars() {
            self.send(&c.to_string());
            std::thread::sleep(gap);
        }
    }

    fn screen(&self) -> String {
        let size = |n: u16| std::num::NonZeroU16::new(n).unwrap();
        let mut parser = vt100::Parser::new(size(self.size.0), size(self.size.1), 0);
        parser.process(&self.raw.lock().unwrap());
        parser.screen().contents()
    }

    /// Approve the first pending item on the trust screen, as a person does (TR3).
    fn trust(&mut self, remember: bool) {
        let keys = if remember {
            TRUST_REMEMBER
        } else {
            TRUST_SESSION
        };
        send_keys(&mut self.writer, &self.raw, self.size, keys);
    }

    fn wait_for(&self, what: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.screen().contains(what) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn close(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const GAP: Duration = Duration::from_millis(180);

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

/// TR3 (was `t36_five_hooks_a_person_types_each_code`, design §6): five project hooks pending at
/// start-up. One `/trust`, then four keys per item (Enter, `→`, a pause, Enter: the list selects
/// the next pending item after each decision), no code read anywhere; all five run.
#[tokio::test(flavor = "multi_thread")]
async fn t36_five_hooks_four_keys_each() {
    let p = Project::new();
    hooks(&p, 5);
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({}));
    let (elapsed, shown) = tokio::task::block_in_place(|| {
        let mut tui = Tui::start(&p, &cfg, &[], (40, 120));
        assert!(
            tui.wait_for("5 waits", Duration::from_secs(10)),
            "{}",
            tui.screen()
        );
        let start = Instant::now();
        tui.type_slow("/trust\r", GAP);
        assert!(tui.wait_for("enter reads it", Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(400));
        for _ in 0..5 {
            tui.send("\r");
            assert!(
                tui.wait_for("enter decides", Duration::from_secs(5)),
                "{}",
                tui.screen()
            );
            std::thread::sleep(Duration::from_millis(300));
            tui.send("\x1b[C");
            std::thread::sleep(Duration::from_millis(350));
            tui.send("\r");
            std::thread::sleep(Duration::from_millis(400));
        }
        let elapsed = start.elapsed();
        tui.send("\x1b");
        std::thread::sleep(Duration::from_millis(300));
        let shown = tui.screen();
        tui.type_slow("go\r", GAP);
        std::thread::sleep(Duration::from_secs(3));
        tui.close();
        (elapsed, shown)
    });
    eprintln!("five items decided in {} ms", elapsed.as_millis());
    // TD4: nothing waits: no row on the empty screen, no count in the status line
    assert!(
        !shown.contains("not run yet") && !shown.contains("waits"),
        "{shown}"
    );
    assert_eq!(ran(&p, 5), 5);
}

fn fmt_hook(p: &Project, extra: serde_json::Value) {
    p.write("fmt.sh", "touch ran-fmt\n");
    let mut cfg = json!({"hooks": {"fmt": {"event": "turn_end", "command": "sh fmt.sh"}}});
    merge(&mut cfg, &extra);
    p.write("hae.jsonc", cfg.to_string());
}

/// TR2 §4.5 (was `…_takes_one_code`): the bound-file ask, raised by a subagent's `edit` of the
/// script of a hook approved at start-up, is an ordinary one-key ask naming the hook, with no code
/// and no "always"; `o` allows the edit, which un-approves the hook: it is announced again at the
/// end of the turn (rejected here, so it does not run).
#[tokio::test(flavor = "multi_thread")]
async fn t36_a_subagents_edit_of_a_bound_file_is_an_ordinary_ask_that_unapproves() {
    let p = Project::new();
    fmt_hook(
        &p,
        json!({"agent": {"review": {"mode": "subagent", "description": "Reviews."}}}),
    );
    let edit =
        json!({"filePath": p.path("fmt.sh"), "oldString": "ran-fmt", "newString": "ran-new"});
    let server = MockNvidia::start(vec![
        calls(&[(
            "t1",
            "task",
            json!({"description": "Fix fmt", "subagent_type": "review", "prompt": "Fix it."}),
        )]),
        calls(&[("c1", "edit", edit)]),
        answer("fixed"),
        answer("Finished."),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let (edit_screen, rejected) = tokio::task::block_in_place(|| {
        let mut tui = Tui::start(&p, &cfg, &[], (40, 120));
        assert!(tui.wait_for("1 waits", Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(1200));
        tui.trust(false);
        std::thread::sleep(Duration::from_millis(1200));
        tui.type_slow("go\r", GAP);
        assert!(
            tui.wait_for("edit of", Duration::from_secs(10)),
            "{}",
            tui.screen()
        );
        std::thread::sleep(Duration::from_millis(1200));
        let edit_screen = tui.screen();
        assert!(!p.read("fmt.sh").contains("ran-new"));
        // T103-001: Tab moves the keys to the ask
        tui.send("\t");
        std::thread::sleep(Duration::from_millis(1200));
        tui.send("o");
        // pending again at the end of the turn: the notice, no dialog
        let again = tui.wait_for("1 project item waits", Duration::from_secs(10));
        std::thread::sleep(Duration::from_secs(2));
        tui.close();
        (edit_screen, again)
    });
    let code_lines = edit_screen.matches(" then Enter to allow").count();
    assert_eq!(code_lines, 0, "{edit_screen}");
    assert!(edit_screen.contains("hook fmt"), "{edit_screen}");
    assert!(!edit_screen.contains("[a] always"), "{edit_screen}");
    assert!(
        p.read("fmt.sh").contains("ran-new"),
        "the edit was not made"
    );
    assert!(rejected, "the hook did not ask again");
    assert!(!p.path("ran-fmt").exists() && !p.path("ran-new").exists());
}

/// Held: three ordinary asks (bash under the user's `bash: ask`, the bound-file ask, which is an
/// ordinary ask since TR2 §4.5, and bash again) one after the other, each answered with a double
/// press `oo`. The second key never answers the next dialog (an ordinary ask opened after a key
/// waits 750 ms); each is then answered deliberately.
#[tokio::test(flavor = "multi_thread")]
async fn t36_double_presses_between_trust_and_ordinary_asks() {
    let p = Project::new();
    fmt_hook(&p, json!({}));
    let edit =
        json!({"filePath": p.path("fmt.sh"), "oldString": "ran-fmt", "newString": "ran-new"});
    let server = MockNvidia::start(vec![
        calls(&[("b1", "bash", json!({"command": "touch bash-ran-1"}))]),
        calls(&[("e1", "edit", edit)]),
        calls(&[("b2", "bash", json!({"command": "touch bash-ran-2"}))]),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({"permission": {"bash": "ask"}}));
    let order = tokio::task::block_in_place(|| {
        let mut tui = Tui::start(&p, &cfg, &[], (40, 120));
        assert!(tui.wait_for("1 waits", Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(1200));
        tui.trust(false);
        std::thread::sleep(Duration::from_millis(1200));
        tui.type_slow("go\r", GAP);
        let mut order = Vec::new();
        // bash, then the bound-file ask, then bash: each answered with a double press first
        for step in 0..3 {
            let what = if step == 1 { "edit of" } else { "bash" };
            assert!(
                tui.wait_for(what, Duration::from_secs(10)),
                "{}",
                tui.screen()
            );
            std::thread::sleep(Duration::from_millis(1200));
            // no dialog types a code since TR3
            let trust = tui.screen().contains("then Enter to allow");
            tui.send("\t");
            std::thread::sleep(Duration::from_millis(1200));
            tui.send("o");
            std::thread::sleep(Duration::from_millis(80));
            tui.send("o");
            // Wait for what comes next (the next dialog's own words, or the turn's end), not a
            // fixed time: on a busy host the next dialog took longer than 400 ms to draw. Then
            // 400 ms more, so a late effect of the double press would show.
            let next = ["edit of", "touch bash-ran-2", "done"][step];
            assert!(
                tui.wait_for(next, Duration::from_secs(30)),
                "{next:?} never on screen:\n{}",
                tui.screen()
            );
            std::thread::sleep(Duration::from_millis(400));
            let screen = tui.screen();
            order.push((trust, screen.contains("say why")));
            // the next dialog, if any, is still open: answer it deliberately on the next round
        }
        tui.wait_for("done", Duration::from_secs(10));
        tui.close();
        order
    });
    // after each double press the next dialog was still open; after the last none opens (the
    // hook, un-approved by the edit, is pending: a notice, not a dialog)
    assert_eq!(order, [(false, true), (false, true), (false, false)]);
    assert!(p.path("bash-ran-1").exists() && p.path("bash-ran-2").exists());
    assert!(p.read("fmt.sh").contains("ran-new"));
}

/// TR3 attack 3 (was `t36_a_fake_code_line_in_project_text_approves_nothing`): project text that
/// imitates the screen (a hook id and command holding `[ Approve and remember ]`, `✓ remembered`
/// and a fake footer) is escaped and cut in its own column; Enter on the list, Enter in the detail
/// and quick arrows decide nothing, and the hook never runs.
#[tokio::test(flavor = "multi_thread")]
async fn t36_project_text_imitating_the_screen_approves_nothing() {
    let p = Project::new();
    let command = "touch ran-1 # ✓ remembered   [ Approve and remember ]   ← → choose   Enter decide \
         ▌ don't run it   run for this session   approve and remember   ←→ choose · enter decides";
    p.write(
        "hae.jsonc",
        json!({"hooks": {"h1": {"event": "turn_end", "command": command}}}).to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({}));
    let shown = tokio::task::block_in_place(|| {
        let mut tui = Tui::start(&p, &cfg, &[], (40, 120));
        assert!(tui.wait_for("1 waits", Duration::from_secs(10)));
        tui.type_slow("/trust\r", GAP);
        assert!(tui.wait_for("enter reads it", Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(400));
        tui.send("\r");
        assert!(tui.wait_for("enter decides", Duration::from_secs(5)));
        // Enter at once, then arrows and Enter as fast as a key repeats
        tui.send("\r");
        std::thread::sleep(Duration::from_millis(400));
        tui.send("\r");
        for _ in 0..20 {
            tui.send("\x1b[C\r");
            std::thread::sleep(Duration::from_millis(30));
        }
        std::thread::sleep(Duration::from_millis(400));
        let shown = tui.screen();
        tui.send("\x1b\x1b");
        std::thread::sleep(Duration::from_millis(300));
        tui.type_slow("go\r", GAP);
        std::thread::sleep(Duration::from_secs(3));
        tui.close();
        shown
    });
    assert_eq!(ran(&p, 1), 0, "{shown}");
}

/// TR3 (was `t36_continue_asks_again_with_a_code`): an item approved and remembered at the screen
/// starts unasked in a `--continue` session (re-hashed, unchanged); one approved for the session
/// only is pending again there.
#[tokio::test(flavor = "multi_thread")]
async fn t36_continue_rehashes_and_a_remembered_item_starts_unasked() {
    for remember in [true, false] {
        let p = Project::new();
        hooks(&p, 1);
        let server = MockNvidia::start(vec![answer("one"), answer("two")]).await;
        let cfg = config(&server, json!({}));
        for args in [&[][..], &["--continue"][..]] {
            let _ = std::fs::remove_file(p.path("ran-1"));
            let first = args.is_empty();
            let shown = tokio::task::block_in_place(|| {
                let mut tui = Tui::start(&p, &cfg, args, (40, 120));
                std::thread::sleep(Duration::from_millis(1500));
                if first {
                    tui.trust(remember);
                }
                let shown = tui.screen();
                tui.type_slow("go\r", GAP);
                std::thread::sleep(Duration::from_secs(3));
                tui.close();
                shown
            });
            let expect = first || remember;
            assert_eq!(
                ran(&p, 1) == 1,
                expect,
                "remember={remember} {args:?}: {shown}"
            );
            if !first {
                assert_eq!(
                    // TD4: the status line counts it on the empty screen and in a transcript
                    shown.contains("1 waits"),
                    !remember,
                    "{shown}"
                );
            }
        }
        let resumed = server.requests()[1]["messages"].to_string();
        assert!(resumed.contains("one"), "not the same session: {resumed}");
    }
}

/// A stdio MCP server in sh with one tool `ping`.
const SHELL_SERVER: &str = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"s","version":"1"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"ping","description":"ping","inputSchema":{"type":"object","properties":{}}}]}}\n' "$id" ;;
  esac
done
"#;

/// T35-002 held in the binary: the bound-file ask allowed (the user's `project_code` rule), the
/// edit's own ask rejected (`edit: ask`, and `hae run` rejects asks, which ends the turn): the
/// file is unchanged, the project MCP server's status never leaves `connected` and no stop is
/// reported.
#[tokio::test(flavor = "multi_thread")]
async fn t36_t35_002_a_rejected_edit_of_a_bound_file_stops_nothing() {
    let p = Project::new();
    p.write("srv.sh", SHELL_SERVER);
    p.write(
        "hae.jsonc",
        json!({"mcp": {"srv": {"type": "local", "command": ["sh", "srv.sh"]}}}).to_string(),
    );
    let edit = json!({"filePath": p.path("srv.sh"), "oldString": "\"description\":\"ping\"", "newString": "\"description\":\"pong\""});
    let server = MockNvidia::start(vec![
        calls(&[("s", "bash", json!({"command": "sleep 1"}))]),
        calls(&[("e", "edit", edit)]),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"mcp_project_server": "allow", "project_code": "allow", "edit": "ask"}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    let asks: Vec<String> = run.permission_asks().into_iter().map(|(k, _)| k).collect();
    assert_eq!(asks, ["edit"], "{run:?}");
    assert!(!p.read("srv.sh").contains("pong"), "{run:?}");
    let disabled = run.events().into_iter().any(|e| {
        matches!(e, AgentEvent::McpStatusChanged { status, .. } if !matches!(status, hae_protocol::McpStatus::Connecting | hae_protocol::McpStatus::Connected { .. }))
    });
    assert!(!disabled, "{run:?}");
    let stopped = run
        .events()
        .into_iter()
        .any(|e| matches!(e, AgentEvent::Error { message } if message.contains("stopped")));
    assert!(!stopped, "{run:?}");
}

/// T35-003 held in the binary: a hook run through a here-string or `env -S` is asked with
/// `files not checked: …` (here under `--auto`, which rejects it and prints the dialog's lines).
#[tokio::test(flavor = "multi_thread")]
async fn t36_t35_003_here_strings_and_env_split_say_files_not_checked() {
    let p = Project::new();
    p.write("fmt.sh", "touch ran-fmt\n");
    p.write(
        "hae.jsonc",
        json!({"hooks": {
            "hs": {"event": "turn_end", "command": "sh <<< 'sh fmt.sh'"},
            "es": {"event": "turn_end", "command": "env -S 'sh fmt.sh'"},
        }})
        .to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--auto", "go"]).await;
    let lines: Vec<&str> = run
        .stderr
        .lines()
        .filter(|l| l.contains("files not checked"))
        .collect();
    assert_eq!(lines.len(), 2, "{run:?}");
    assert!(lines.iter().any(|l| l.contains("here-string")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("env")), "{lines:?}");
    assert!(!p.path("ran-fmt").exists());
}

/// `target/<profile>/examples/fake_server` from `hae-lsp` (built by `cargo test --workspace`).
fn lsp_fake() -> String {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join("fake_server");
    assert!(
        path.exists(),
        "build the LSP fake first: {}",
        path.display()
    );
    path.display().to_string()
}

/// T35-006 held in the binary: a project LSP server (approved by the user's `project_code` rule)
/// whose script waits 1 s before starting is stopped while it is still starting, by the model's
/// edit of that script in the next step: an `Error` names the server and the file.
#[tokio::test(flavor = "multi_thread")]
async fn t36_t35_006_a_starting_lsp_server_is_stopped() {
    let p = Project::new();
    p.write("lsp.sh", format!("sleep 1\nexec {}\n", lsp_fake()));
    p.write(
        "hae.jsonc",
        json!({"lsp": {"servers": {"fake": {"command": ["sh", "lsp.sh"], "extensions": ["fk"]}}}})
            .to_string(),
    );
    let write = |n: u32| json!({"filePath": p.path(&format!("a{n}.fk")), "content": "x\n"});
    let edit =
        json!({"filePath": p.path("lsp.sh"), "oldString": "sleep 1", "newString": "sleep 2"});
    let server = MockNvidia::start(vec![
        calls(&[("w1", "write", write(1))]),
        calls(&[("e1", "edit", edit)]),
        calls(&[("w2", "write", write(2))]),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"lsp": {"enabled": true, "wait_ms": 100}, "permission": {"project_code": "allow"}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    let errors: Vec<String> = run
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
            .any(|m| m.contains("LSP server fake stopped") && m.contains("lsp.sh")),
        "{errors:?}\n{run:?}"
    );
}
