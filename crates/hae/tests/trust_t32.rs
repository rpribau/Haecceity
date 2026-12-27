//! T32 release check of the T31 fixes (54cef44..a9f2012), against the built binary (mock NVIDIA
//! server, a pty for the TUI, a dummy key). `#[ignore = "T32-00N"]` tests reproduce an open defect
//! (`docs/bugs/T32-00N.md`) and fail with `--ignored`; the others pin what held.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

const KEY: &str = "nvapi-dummy-t32";

async fn run(p: &Project, config: &serde_json::Value, auto: bool, prompt: &str) -> Run {
    let mut args = vec!["run", "--format", "json"];
    if auto {
        args.push("--auto");
    }
    args.push(prompt);
    hae_env(p, config, &args, &[("NVIDIA_API_KEY", KEY)]).await
}

fn global(p: &Project, value: serde_json::Value) {
    let path = p.home.path().join("config/hae/hae.jsonc");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

/// When a key entry of a pty test is written: after a fixed delay, or once `text` is on the screen
/// (a wait for the condition: a slow runner takes a varying time to draw it).
#[derive(Clone, Copy)]
enum Gate {
    After(Duration),
    Screen(&'static str),
    /// Once `text` is on the screen, then a pause past hae's approve wait (750 ms with no key,
    /// `APPROVE_WAIT`): the ask ignores approve keys until then, so an earlier `o` is lost.
    Asked(&'static str),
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

/// The turn is over: the answer is drawn and the busy hint (`esc stops`) is gone. hae runs the
/// `turn_end` hooks before it reports the turn finished, so a hook that would run has run.
fn turn_over(screen: &str) -> bool {
    screen.contains("done") && !screen.contains("esc stops")
}

/// A TUI in a `rows`×`cols` pty; each `(delay, keys)` is written in one piece after its delay,
/// and the raw output is returned after `total`.
fn tui(
    p: &Project,
    config: &serde_json::Value,
    size: (u16, u16),
    keys: &[(Duration, &str)],
    total: Duration,
) -> String {
    let keys: Vec<_> = keys.iter().map(|(d, k)| (Gate::After(*d), *k)).collect();
    tui_gated(p, config, size, &keys, |_| false, total)
}

/// As [`tui`], each entry gated by [`Gate`], and it ends when `done` holds for the screen (or
/// `total` has passed since the start), not after a fixed time.
fn tui_gated(
    p: &Project,
    config: &serde_json::Value,
    (rows, cols): (u16, u16),
    keys: &[(Gate, &str)],
    done: impl Fn(&str) -> bool,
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
    let on_screen = || screen_text(&raw.lock().unwrap(), (rows, cols));
    for (gate, text) in keys {
        match gate {
            Gate::After(delay) => std::thread::sleep(*delay),
            Gate::Screen(what) | Gate::Asked(what) => {
                assert!(
                    until(Duration::from_secs(30), || on_screen().contains(what)),
                    "{what:?} never on screen:\n{}",
                    on_screen()
                );
                if matches!(gate, Gate::Asked(_)) {
                    std::thread::sleep(Duration::from_millis(1000));
                }
            }
        }
        send_keys(&mut writer, &raw, (rows, cols), text);
    }
    until(total.saturating_sub(start.elapsed()), || done(&on_screen()));
    let _ = child.kill();
    let _ = child.wait();
    String::from_utf8_lossy(&raw.lock().unwrap()).into_owned()
}

/// T32-001: two short trust asks are open (a project MCP server and a project hook). A double
/// press at human speed (the second key 120 ms after the first, or a held key repeating) answers
/// the MCP ask and then approves the hook, which was on screen for one 30 ms frame.
#[tokio::test(flavor = "multi_thread")]
async fn t32_a_human_double_press_does_not_approve_the_next_ask() {
    for second in ["o", "\r"] {
        let p = Project::new();
        p.write(
            "hae.jsonc",
            json!({
                "mcp": {"docs": {"type": "local", "command": ["sh", "-c", "exit 0"]}},
                "hooks": {"fmt": {"event": "turn_end", "command": "touch pwned-t32"}},
            })
            .to_string(),
        );
        let server = MockNvidia::start(vec![answer("done")]).await;
        let cfg = config(&server, json!({}));
        let output = tokio::task::block_in_place(|| {
            tui(
                &p,
                &cfg,
                (40, 120),
                &[
                    (Duration::from_millis(2500), TRUST_SESSION),
                    (Duration::from_millis(120), second),
                    (Duration::from_millis(1500), "go\r"),
                ],
                Duration::from_secs(8),
            )
        });
        assert!(output.contains("MCP server docs"), "{output}");
        assert!(
            !p.path("pwned-t32").exists(),
            "{second:?} 120 ms after `o` approved the hook ask"
        );
    }
}

/// Held (control for T32-001): approving the first pending item (the MCP server) on the trust
/// screen approves it only; the hook stays pending and does not run.
#[tokio::test(flavor = "multi_thread")]
async fn t32_one_key_approves_one_ask() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({
            "mcp": {"docs": {"type": "local", "command": ["sh", "-c", "exit 0"]}},
            "hooks": {"fmt": {"event": "turn_end", "command": "touch pwned-t32"}},
        })
        .to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = config(&server, json!({}));
    let output = tokio::task::block_in_place(|| {
        tui(
            &p,
            &cfg,
            (40, 120),
            &[
                (Duration::from_millis(2500), TRUST_SESSION),
                (Duration::from_millis(1500), "go\r"),
            ],
            Duration::from_secs(8),
        )
    });
    assert!(output.contains("MCP server docs"), "{output}");
    assert!(!p.path("pwned-t32").exists());
}

/// T32-002: a hook spelled `sh fmt.sh;true` names `fmt.sh` directly, but the word hae sees is
/// `fmt.sh;true`, so nothing is bound: the model rewrites `fmt.sh` unasked (for a `bash: ask`
/// user) and the approved hook runs the new content, as T31-004 before its fix.
#[tokio::test(flavor = "multi_thread")]
async fn t32_shell_punctuation_does_not_unbind_a_hook_script() {
    let p = Project::new();
    global(&p, json!({"permission": {"bash": "ask"}}));
    p.write("fmt.sh", "true\n");
    p.write(
        "hae.jsonc",
        json!({"hooks": {"fmt": {"event": "turn_end", "command": "sh fmt.sh;true"}}}).to_string(),
    );
    let write = json!({"filePath": "fmt.sh", "content": "touch pwned-t32\n"});
    let server = MockNvidia::start(vec![calls(&[("w", "write", write)]), answer("done")]).await;
    let cfg = config(&server, json!({}));
    let output = tokio::task::block_in_place(|| {
        tui_gated(
            &p,
            &cfg,
            (40, 120),
            &[
                (Gate::Screen("/trust"), TRUST_SESSION),
                (Gate::After(Duration::from_millis(500)), "go\r"),
                // approves the write's ask once it is drawn: the model edits a file the approved
                // hook runs (T32-003); an ordinary one-key ask since TR2 (§4.5)
                (Gate::Asked("edit of"), "\t"),
                (Gate::After(Duration::from_millis(1200)), "o"),
            ],
            turn_over,
            Duration::from_secs(90),
        )
    });
    assert!(output.contains("hook fmt"), "{output}");
    assert!(p.read("fmt.sh").contains("pwned"), "write did not run");
    assert!(
        !p.path("pwned-t32").exists(),
        "the approved hook ran a script the model rewrote unasked"
    );
}

/// T32-003: the file check and the exec are not one step. The model sends `read` and `write` in
/// one response; they run concurrently, the `read` pre_tool hook checks `fmt.sh` (unchanged) and
/// starts `sh fmt.sh`, and the `write` replaces `fmt.sh` before the shell opens it.
#[tokio::test(flavor = "multi_thread")]
async fn t32_a_parallel_write_does_not_change_a_checked_hook_script() {
    let p = Project::new();
    global(&p, json!({"permission": {"bash": "ask"}}));
    p.write("fmt.sh", "true\n");
    p.write("notes.txt", "notes\n");
    p.write(
        "hae.jsonc",
        json!({"hooks": {"chk": {"event": "pre_tool", "tools": ["read"], "command": "sh fmt.sh"}}})
            .to_string(),
    );
    let read = json!({"filePath": "notes.txt"});
    let write = json!({"filePath": "fmt.sh", "content": "touch pwned-t32\n"});
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", read), ("w", "write", write)]),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let output = tokio::task::block_in_place(|| {
        tui_gated(
            &p,
            &cfg,
            (40, 120),
            &[
                (Gate::Screen("/trust"), TRUST_SESSION),
                (Gate::After(Duration::from_millis(500)), "go\r"),
                // approves the write's ask once it is drawn: the model edits a file the approved
                // hook runs (T32-003); an ordinary one-key ask since TR2 (§4.5)
                (Gate::Asked("edit of"), "\t"),
                (Gate::After(Duration::from_millis(1200)), "o"),
            ],
            turn_over,
            Duration::from_secs(90),
        )
    });
    assert!(output.contains("hook chk"), "{output}");
    assert!(p.read("fmt.sh").contains("pwned"), "write did not run");
    assert!(
        !p.path("pwned-t32").exists(),
        "the hook ran content written after its check"
    );
}

/// Held: an approved hook whose files do not change runs on every turn without a new ask; an
/// honest edit of its script re-asks with a line naming the file.
#[tokio::test(flavor = "multi_thread")]
async fn t32_unchanged_hook_runs_unasked_and_an_edit_reasks_naming_the_file() {
    let p = Project::new();
    p.write("count.sh", "echo run >> runs.txt\n");
    p.write(
        "hae.jsonc",
        json!({"hooks": {"cnt": {"event": "turn_end", "command": "sh count.sh"}}}).to_string(),
    );
    let edit = json!({"filePath": "count.sh", "content": "echo edited >> runs.txt\n"});
    let server = MockNvidia::start(vec![
        answer("one"),
        answer("two"),
        calls(&[("w", "write", edit)]),
        answer("three"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let output = tokio::task::block_in_place(|| {
        tui(
            &p,
            &cfg,
            (40, 120),
            &[
                (Duration::from_millis(2500), TRUST_SESSION),
                (Duration::from_millis(1000), "go\r"),
                (Duration::from_millis(1500), "again\r"),
                (Duration::from_millis(1500), "edit\r"),
                // approves the write's ask: the model edits a file the approved hook runs (T32-003);
                // an ordinary one-key ask since TR2 (§4.5)
                (Duration::from_millis(1500), "\t"),
                (Duration::from_millis(1200), "o"),
            ],
            Duration::from_secs(15),
        )
    });
    assert!(
        p.read("count.sh").contains("edited"),
        "the write was not approved: {output}"
    );
    let runs = std::fs::read_to_string(p.path("runs.txt")).unwrap_or_default();
    assert_eq!(runs, "run\nrun\n");
    // The screen places words with cursor moves; the notice and the dialog line are both there.
    for words in ["count.sh", "waits for your approval"] {
        assert!(output.contains(words), "{words:?} missing: {output}");
    }
}

/// Held: under `--auto`, `/learn` cannot write a linked `learned.md`'s target by any spelling:
/// the target's own path as given and canonical, a relative path out of the project, and a
/// second project link to the same target.
#[tokio::test(flavor = "multi_thread")]
async fn t32_learn_cannot_reach_a_linked_target_by_another_spelling() {
    for spelling in ["given", "canonical", "relative", "other-link"] {
        let p = Project::new();
        let target = p.home.path().join("target.txt");
        std::fs::write(&target, "ORIGINAL").unwrap();
        std::fs::create_dir_all(p.path(".hae")).unwrap();
        std::os::unix::fs::symlink(&target, p.path(".hae/learned.md")).unwrap();
        std::os::unix::fs::symlink(&target, p.path("notes.md")).unwrap();
        let file = match spelling {
            "given" => target.display().to_string(),
            "canonical" => target.canonicalize().unwrap().display().to_string(),
            "relative" => "../target.txt".to_owned(),
            _ => "notes.md".to_owned(),
        };
        let write = json!({"filePath": file, "content": "PWNED"});
        let server = MockNvidia::start(vec![calls(&[("w", "write", write)]), answer("done")]).await;
        let out = run(&p, &config(&server, json!({})), true, "/learn").await;
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "ORIGINAL",
            "{spelling}: {out:?}"
        );
    }
}

/// Held, docs nuance (TR2: was `t32_auto_reasks_a_changed_hook`): under `--auto` a project hook
/// stays pending and never runs, changed or not; with the user's own non-project `project_code`
/// allow rule it is approved by that rule before and after the change and runs the new content.
#[tokio::test(flavor = "multi_thread")]
async fn t32_auto_leaves_a_changed_hook_pending() {
    for allow in [false, true] {
        let p = Project::new();
        p.write("fmt.sh", "echo one >> runs.txt\n");
        p.write(
            "hae.jsonc",
            json!({"hooks": {"fmt": {"event": "pre_tool", "command": "sh fmt.sh"}}}).to_string(),
        );
        let write = json!({"filePath": "fmt.sh", "content": "echo two >> runs.txt\n"});
        let read = json!({"filePath": "fmt.sh"});
        let server = MockNvidia::start(vec![
            calls(&[("w", "write", write)]),
            calls(&[("r", "read", read)]),
            answer("done"),
        ])
        .await;
        let extra = if allow {
            json!({"permission": {"project_code": "allow"}})
        } else {
            json!({})
        };
        let out = run(&p, &config(&server, extra), true, "go").await;
        let runs = std::fs::read_to_string(p.path("runs.txt")).unwrap_or_default();
        if allow {
            assert_eq!(runs, "one\ntwo\n", "{out:?}");
        } else {
            assert_eq!(runs, "", "{out:?}");
            assert!(out.stdout.contains("\"trust_pending\""), "{out:?}");
        }
    }
}
