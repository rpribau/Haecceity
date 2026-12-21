//! Second re-test of the T3 fixes through `hae run` and the TUI (docs/bugs/T5-summary.md).
//! Tests that fail because of a new defect are ignored with their T5 id.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::{Value, json};

/// Outside the project, in HOME: `outside/` (with `notes.txt` and `secret.env`), `alias` → it and
/// `chain` → `alias`. Returns `(real, alias, chain)`, canonical except for the last component.
fn outside_links(p: &Project) -> (PathBuf, PathBuf, PathBuf) {
    let home = p.home.path().canonicalize().unwrap();
    let real = home.join("outside");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("notes.txt"), "outside notes").unwrap();
    std::fs::write(real.join("secret.env"), "outside secret").unwrap();
    let (alias, chain) = (home.join("alias"), home.join("chain"));
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    std::os::unix::fs::symlink(&alias, &chain).unwrap();
    (real, alias, chain)
}

/// One headless turn (asks rejected) that makes `steps` tool calls, one step each.
async fn turn(p: &Project, permission: Value, steps: Vec<(&str, Value)>) -> Run {
    let mut replies: Vec<_> = steps
        .into_iter()
        .enumerate()
        .map(|(i, (tool, args))| calls(&[(&format!("c{i}"), tool, args)]))
        .collect();
    replies.push(answer("ok"));
    let server = MockNvidia::start(replies).await;
    hae(
        p,
        &config(&server, json!({"permission": permission})),
        &["run", "--format", "json", "go"],
    )
    .await
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

/// No ask, and the one tool call failed (a rule denied it).
fn assert_denied(run: &Run) {
    assert!(run.permission_asks().is_empty(), "{run:?}");
    let results = run.tool_results();
    assert!(results.last().is_some_and(|r| r.1), "{run:?}");
}

/// T3-002 / T3-009: rules written with `~` (HOME is a symlinked temp dir on macOS, so `~` expands
/// to the unresolved spelling) match reads made through either spelling.
#[tokio::test(flavor = "multi_thread")]
async fn tilde_rules_match_either_spelling() {
    let p = Project::new();
    let (real, alias, _) = outside_links(&p);
    for requested in [&real, &alias] {
        let permission = json!({
            "external_directory": {"~/outside/*": "allow"},
            "read": {"~/alias/*.env": "deny"},
        });
        let run = turn(
            &p,
            permission,
            vec![(
                "read",
                json!({"filePath": path(&requested.join("secret.env"))}),
            )],
        )
        .await;
        assert_denied(&run);
        let run = turn(
            &p,
            json!({"external_directory": {"~/alias/*": "allow"}}),
            vec![(
                "read",
                json!({"filePath": path(&requested.join("notes.txt"))}),
            )],
        )
        .await;
        assert!(run.permission_asks().is_empty(), "{run:?}");
        assert!(run.tool_results()[0].0.contains("outside notes"), "{run:?}");
    }
}

/// T3-009: a chain of two links: a rule on the outer link's spelling matches the real path and
/// the reverse.
#[tokio::test(flavor = "multi_thread")]
async fn rules_through_a_symlink_chain_match_either_end() {
    let p = Project::new();
    let (real, _, chain) = outside_links(&p);
    for (written, requested) in [(&chain, &real), (&real, &chain)] {
        let permission = json!({
            "external_directory": {format!("{}/*", written.display()): "allow"},
            "read": {format!("{}/*.env", written.display()): "deny"},
        });
        let run = turn(
            &p,
            permission.clone(),
            vec![(
                "read",
                json!({"filePath": path(&requested.join("notes.txt"))}),
            )],
        )
        .await;
        assert!(run.permission_asks().is_empty(), "{run:?}");
        let run = turn(
            &p,
            permission,
            vec![(
                "read",
                json!({"filePath": path(&requested.join("secret.env"))}),
            )],
        )
        .await;
        assert_denied(&run);
    }
}

/// T3-002: `edit` deny rules (which also cover `write`) on either spelling refuse an edit and a
/// write made on either spelling.
#[tokio::test(flavor = "multi_thread")]
async fn edit_and_write_deny_on_either_spelling() {
    let p = Project::new();
    let (real, alias, _) = outside_links(&p);
    for (written, requested) in [(&alias, &real), (&real, &alias)] {
        let permission = json!({
            "external_directory": {format!("{}/*", real.display()): "allow"},
            "edit": {format!("{}/*", written.display()): "deny"},
        });
        let new = requested.join("new.txt");
        let run = turn(
            &p,
            permission.clone(),
            vec![("write", json!({"filePath": path(&new), "content": "x"}))],
        )
        .await;
        assert_denied(&run);
        assert!(!new.exists());
        let notes = requested.join("notes.txt");
        let args = json!({"filePath": path(&notes), "oldString": "outside", "newString": "inside"});
        let run = turn(&p, permission, vec![("edit", args)]).await;
        assert_denied(&run);
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "outside notes");
    }
}

/// T3-002: `grep` through a directory link hides a `.env` denied on the other spelling.
#[tokio::test(flavor = "multi_thread")]
async fn grep_deny_on_either_spelling_hides_the_match() {
    let p = Project::new();
    let (real, alias, _) = outside_links(&p);
    for (written, requested) in [(&alias, &real), (&real, &alias)] {
        let permission = json!({
            "external_directory": {format!("{}/*", real.display()): "allow"},
            "read": {format!("{}/*", written.display()): "deny"},
        });
        let args = json!({"pattern": "outside", "path": path(requested)});
        let run = turn(&p, permission, vec![("grep", args)]).await;
        let results = run.tool_results();
        assert!(
            !results.iter().any(|r| r.0.contains("outside secret")),
            "{run:?}"
        );
    }
}

/// T3-002: a relative rule on a project directory covers writes through an in-project link to
/// it, and a rule on the link's name covers writes to the directory itself.
#[tokio::test(flavor = "multi_thread")]
async fn relative_rule_through_an_in_project_link() {
    let p = Project::new();
    p.write("secret/keep.txt", "k");
    std::os::unix::fs::symlink(p.path("secret"), p.path("alias")).unwrap();
    for (rule, requested) in [("secret/*", "alias/new.txt"), ("alias/*", "secret/new.txt")] {
        let run = turn(
            &p,
            json!({"edit": {rule: "deny"}}),
            vec![("write", json!({"filePath": requested, "content": "x"}))],
        )
        .await;
        assert_denied(&run);
        assert!(!p.path("secret/new.txt").exists(), "{rule}: {run:?}");
    }
}

/// T3-009 limit, guard: a deny on a directory that does not exist yet holds while it is missing
/// (the request is checked as written, like the rule).
#[tokio::test(flavor = "multi_thread")]
async fn deny_on_a_missing_directory_holds_while_it_is_missing() {
    let p = Project::new();
    let (real, alias, _) = outside_links(&p);
    let target = alias.join("newdir/f.txt");
    let permission = json!({
        "external_directory": {format!("{}/*", real.display()): "allow"},
        "edit": {format!("{}/newdir/*", alias.display()): "deny"},
    });
    let run = turn(
        &p,
        permission,
        vec![("write", json!({"filePath": path(&target), "content": "x"}))],
    )
    .await;
    assert_denied(&run);
    assert!(!real.join("newdir/f.txt").exists());
}

/// T5-010: a deny written with a symlinked spelling on a directory that does not exist when the
/// turn starts gets no resolved copy. Once the directory is created during the turn, requests
/// resolve to the real path, which the rule as written never matches, so the write goes through.
#[tokio::test(flavor = "multi_thread")]
async fn deny_on_a_directory_created_during_the_turn_still_holds() {
    let p = Project::new();
    let (real, alias, _) = outside_links(&p);
    let target = alias.join("newdir/f.txt");
    let permission = json!({
        "external_directory": {format!("{}/*", real.display()): "allow"},
        "edit": {format!("{}/newdir/*", alias.display()): "deny"},
    });
    let mkdir = format!("mkdir {}", alias.join("newdir").display());
    let run = turn(
        &p,
        permission,
        vec![
            ("bash", json!({"command": mkdir})),
            ("write", json!({"filePath": path(&target), "content": "x"})),
        ],
    )
    .await;
    assert!(
        !real.join("newdir/f.txt").exists(),
        "the edit deny was bypassed: {run:?}"
    );
}

// ---- T3-008: background jobs end with the TUI session ----

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// T3-008 in the TUI: a job started by `bash` is stopped when the user quits with Ctrl+D.
#[tokio::test(flavor = "multi_thread")]
async fn tui_quit_stops_background_jobs() {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[(
            "b",
            "bash",
            json!({"command": "sleep 300 >/dev/null 2>&1 & echo $! > bg.pid"}),
        )]),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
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
        // Keys typed before raw mode are echoed and `\r` becomes `\n` (a newline in the input).
        assert!(wait(&|| screen().contains("/ commands")), "{}", screen());
        std::thread::sleep(Duration::from_millis(200));
        for key in [&b"go"[..], b"\r"] {
            writer.write_all(key).unwrap();
            writer.flush().unwrap();
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(wait(&|| screen().contains("done")), "{}", screen());
        let pid = std::fs::read_to_string(p.path("bg.pid")).unwrap();
        let pid = pid.trim().to_owned();
        assert!(alive(&pid), "the job did not survive the call");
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
        std::thread::sleep(Duration::from_millis(300));
        let orphan = alive(&pid);
        if orphan {
            let _ = std::process::Command::new("kill").arg(&pid).status();
        }
        assert!(!orphan, "background job {pid} survived the TUI");
    });
}
