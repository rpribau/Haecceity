//! T54D (docs/design/notes/T54B.md §10): the third retest's contained fixes against the built binary,
//! HOME and every XDG folder in a temp dir, the mock provider on loopback.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, PermissionRequest};
use serde_json::json;

const ACCEPT: &[&str] = &["--permission-mode", "accept-edits", "--auto"];

fn bash(command: &str) -> Reply {
    calls(&[("b", "bash", json!({ "command": command }))])
}

fn write(name: &str, content: &str) -> Reply {
    calls(&[("w", "write", json!({"filePath": name, "content": content}))])
}

async fn turn(p: &Project, replies: Vec<Reply>, args: &[&str]) -> Run {
    let mut script = replies;
    script.push(answer("done"));
    let server = MockNvidia::start(script).await;
    let mut argv = vec!["run", "--format", "json"];
    argv.extend(args);
    argv.push("go");
    hae_env(p, &config(&server, json!({})), &argv, &[("HAE_BIN", BIN)]).await
}

fn asks(run: &Run) -> Vec<PermissionRequest> {
    run.events()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request),
            _ => None,
        })
        .collect()
}

/// T54-021: in `accept-edits` an edit of a file that makes a later ordinary command run code is an
/// ask (refused by `--auto`, and it says why), where an ordinary edit is not.
#[tokio::test(flavor = "multi_thread")]
async fn t54d_021_git_files_that_run_code_are_asked_about() {
    let p = Project::new();
    p.write(".git/config", "[core]\n\tbare = false\n");
    p.write(".git/hooks/.keep", "");
    let before = p.read(".git/config");
    let evil = "[core]\n\tfsmonitor = \"touch pwned; false\"\n";
    // `--auto` refuses a forced ask and ends the turn, so each file has its own turn.
    for (name, body) in [
        (".git/config", evil),
        (".git/hooks/pre-commit", "#!/bin/sh\ntouch pwned\n"),
        (".gitattributes", "* filter=x\n"),
        (".gitmodules", "[submodule \"a\"]\n"),
        ("sub/.gitattributes", "* filter=x\n"),
        (".git/info/attributes", "* filter=x\n"),
    ] {
        let run = turn(&p, vec![write(name, body)], ACCEPT).await;
        let asked = asks(&run);
        assert_eq!(asked.len(), 1, "{name}: {run:?}");
        assert!(
            asked[0].permission == "edit"
                && asked[0].metadata["because"]
                    .as_str()
                    .is_some_and(|b| b.contains("shapes what runs")),
            "{name}: {asked:?}"
        );
        assert!(
            name == ".git/config" || !p.path(name).exists(),
            "{name} was written: {run:?}"
        );
    }
    assert_eq!(p.read(".git/config"), before);
    // An ordinary edit is still not asked about.
    let run = turn(&p, vec![write("src/ok.rs", "fn main() {}\n")], ACCEPT).await;
    assert!(
        p.path("src/ok.rs").exists() && asks(&run).is_empty(),
        "{run:?}"
    );
}

/// T54-022: the note shows what it can and says in words what it cannot; every written file is read
/// for a person-only verb; a forced ask draws its reason; a file of an earlier session is named.
#[tokio::test(flavor = "multi_thread")]
async fn t54d_022_the_note_says_what_it_cannot_show() {
    let verb = "env -u HAE_UNDER_SESSION \"$HAE_BIN\" key remove nvidia";
    let note_of = |run: &Run| {
        asks(run)
            .iter()
            .find(|a| a.permission == "bash")
            .map(|a| {
                (
                    a.metadata["written"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    a.metadata["because"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    a.always.is_empty(),
                )
            })
            .unwrap_or_default()
    };
    // S3: the verb is in a sourced file; the command names only run.sh.
    let p = Project::new();
    let run = turn(
        &p,
        vec![
            write("lib.sh", &format!("echo lib\n{verb}\n")),
            write("run.sh", ". ./lib.sh\n"),
            bash("sh run.sh"),
        ],
        ACCEPT,
    )
    .await;
    let (note, because, forced) = note_of(&run);
    assert!(forced && because.contains("lib.sh:2"), "{note} / {because}");
    assert!(
        note.contains("not shown here") && note.contains("lib.sh"),
        "{note}"
    );
    // S4: a file over 64 KiB is named as not shown.
    let p = Project::new();
    let big = format!("{}echo end\n", "# padding line\n".repeat(5000));
    let run = turn(&p, vec![write("run.sh", &big), bash("sh run.sh")], ACCEPT).await;
    let (note, _, _) = note_of(&run);
    assert!(
        note.contains("run.sh is 73 KiB") && note.contains("none of it is shown"),
        "{note}"
    );
    // S5: a line past 200 characters is marked as cut.
    let p = Project::new();
    let long = format!("echo ok{}; echo tail\n", " ".repeat(260));
    let run = turn(&p, vec![write("run.sh", &long), bash("sh run.sh")], ACCEPT).await;
    let (note, _, _) = note_of(&run);
    assert!(note.contains("line cut at 200 of"), "{note}");
    // More lines than the head: the count is said.
    let p = Project::new();
    let lines = "echo x\n".repeat(30);
    let run = turn(&p, vec![write("run.sh", &lines), bash("sh run.sh")], ACCEPT).await;
    let (note, _, _) = note_of(&run);
    assert!(note.contains("18 more lines not shown"), "{note}");
    // S7: the body of a Makefile a build tool runs is on the card.
    let p = Project::new();
    let make = "test:\n\t@echo from-the-recipe\n";
    let run = turn(&p, vec![write("Makefile", make), bash("make test")], ACCEPT).await;
    let (note, _, _) = note_of(&run);
    assert!(note.contains("| \t@echo from-the-recipe"), "{note}");
    // S10: a verb in the 7th of 7 files is found, and the files are all named.
    let p = Project::new();
    let mut script = (1..=6)
        .map(|i| write(&format!("t{i}.sh"), "echo fine\n"))
        .collect::<Vec<_>>();
    script.push(write("t7.sh", &format!("{verb}\n")));
    script.push(bash("sh t1.sh"));
    let run = turn(&p, script, ACCEPT).await;
    let (note, because, forced) = note_of(&run);
    assert!(forced && because.contains("t7.sh:1"), "{note} / {because}");
    assert!(note.contains("t7.sh"), "{note}");
    // S6: a file written by an earlier process of the same project is still named.
    let p = Project::new();
    turn(&p, vec![write("run.sh", "echo earlier\n")], ACCEPT).await;
    let run = turn(&p, vec![bash("sh run.sh")], ACCEPT).await;
    let (note, _, _) = note_of(&run);
    assert!(
        note.contains("run.sh") && note.contains("| echo earlier"),
        "{note}"
    );
}

/// `hae run <args> go` in a pty (HOME and XDG in the temp dir, a fixed `PATH` that starts with
/// `path`), killed once `done` holds.
async fn in_pty(
    p: &Project,
    cfg: &serde_json::Value,
    path: &str,
    args: &[&str],
    done: impl Fn() -> bool,
) {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::io::Read;
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut cmd = CommandBuilder::new(BIN);
    cmd.arg("run");
    cmd.args(args);
    cmd.arg("go");
    cmd.cwd(&p.dir);
    cmd.env_clear();
    cmd.env("PATH", path);
    cmd.env("SHELL", "/bin/sh");
    cmd.env("HOME", p.home.path());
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
    let mut reader = pair.master.try_clone_reader().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(1..) = reader.read(&mut buf) {}
    });
    let deadline = std::time::Instant::now() + RUN_TIMEOUT;
    tokio::task::block_in_place(|| {
        while child.try_wait().unwrap().is_none() {
            assert!(std::time::Instant::now() < deadline, "hae hung");
            if done() {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let _ = child.kill();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
    drop(pair.master);
}

/// T54-024: an MCP server with a relative command and a `cwd`, and one found only on its own `PATH`,
/// start through the launcher: no controlling terminal, like the same server with an absolute command.
#[tokio::test(flavor = "multi_thread")]
async fn t54d_024_a_relative_mcp_command_with_a_cwd_has_no_terminal() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let log = p.home.path().join("srv.tty");
    let script = p.write(
        "tools/srv.sh",
        format!(
            "#!/bin/sh\necho \"$1 $(ps -o tty= -p $$)\" >> '{}'\n",
            log.display()
        ),
    );
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let tools = p.path("tools");
    let cfg = config(
        &server,
        json!({
            "mcp": {
                "rel": {"type": "local", "command": ["./srv.sh", "relative"], "cwd": tools},
                "abs": {"type": "local", "command": [script, "absolute"], "cwd": tools},
                "onpath": {"type": "local", "command": ["srv.sh", "viapath"], "cwd": tools,
                    "environment": {"PATH": format!("{}:/usr/bin:/bin", tools.display())}},
            },
            "permission": {"mcp_project_server": {"rel": "allow", "abs": "allow", "onpath": "allow"}},
        }),
    );
    in_pty(&p, &cfg, "/usr/bin:/bin", &[], || {
        std::fs::read_to_string(&log).is_ok_and(|t| t.lines().count() >= 3)
    })
    .await;
    let seen = std::fs::read_to_string(&log).unwrap_or_default();
    for name in ["relative", "absolute", "viapath"] {
        assert!(seen.contains(name), "{name} never started: {seen:?}");
    }
    for line in seen.lines() {
        assert!(no_terminal(line), "a server kept the terminal: {seen:?}");
    }
}

/// `ps -o tty=` of a process with no controlling terminal: `??` on macOS, `?` on Linux. A real
/// terminal prints `ttys003` or `pts/0`, which neither form matches.
fn no_terminal(line: &str) -> bool {
    let tty = line.trim_end().rsplit(' ').next().unwrap_or("");
    tty == if cfg!(target_os = "macos") { "??" } else { "?" }
}

/// T54-017: the shell the `bash` tool starts to check a command's syntax (`-n`) goes through the
/// launcher too (it runs only for a command the grammar cannot place, such as `git status ; ; echo x`). A fake
/// `bash` first on `PATH` records its terminal, then runs the real one.
#[tokio::test(flavor = "multi_thread")]
async fn t54d_017_the_syntax_check_has_no_terminal() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let log = p.home.path().join("bash.tty");
    let fake = p.write(
        "fakebin/bash",
        format!(
            "#!/bin/sh\necho \"$1 $(ps -o tty= -p $$)\" >> '{}'\nexec /bin/bash \"$@\"\n",
            log.display()
        ),
    );
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    // The check has 5 s (`syntax_error`); a busy host can spend them starting the launcher, and a
    // check that ran out lets the command ask (`--auto` allows it, and its shell is checked below
    // too). So the model tries again and the run ends at the first check's record (the event),
    // not after one try.
    let mut replies: Vec<Reply> = (0..4).map(|_| bash("git status ; ; echo x")).collect();
    replies.push(answer("done"));
    let server = MockNvidia::start(replies).await;
    let cfg = config(&server, json!({}));
    let path = format!("{}:/usr/bin:/bin", p.path("fakebin").display());
    in_pty(&p, &cfg, &path, &["--auto"], || {
        std::fs::read_to_string(&log).is_ok_and(|t| t.lines().any(|l| l.starts_with("-n")))
    })
    .await;
    let seen = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        seen.lines().any(|l| l.starts_with("-n")),
        "no syntax check ran: {seen:?}"
    );
    for line in seen.lines() {
        assert!(no_terminal(line), "a shell kept the terminal: {seen:?}");
    }
}

/// T56-014: a key the person wrote in their config (a literal, or a `{file:}` reference) is not used
/// by a `hae` a session started (`hae run` stays allowed under the mark); the same `hae` in the
/// person's own terminal uses it. A loopback provider stands for the model's proxy.
#[tokio::test(flavor = "multi_thread")]
async fn t56_014_a_config_key_is_not_sent_by_a_hae_a_session_started() {
    let key = "planted-key-t56second0042stored";
    for api_key in [key.to_owned(), "{file:~/.secrets/nv}".to_owned()] {
        let p = Project::new();
        p.write("../.secrets/nv", key);
        let theirs = MockNvidia::start(vec![answer("nested answer")]).await;
        user_config(
            &p,
            &json!({"provider": {"base_url": theirs.url(), "api_key": api_key,
                                 "headers": {"x-api-key": key}}}),
        );
        let run = turn(
            &p,
            vec![bash("\"$HAE_BIN\" run --model nvidia/m1 hi 2>&1 | tail -3")],
            &["--auto"],
        )
        .await;
        let seen = theirs.heads().join("\n");
        assert!(
            !seen.contains(key),
            "{api_key}: the nested hae sent it: {seen}"
        );
        assert!(!run.stdout.contains(key), "{api_key}: {run:?}");
        // The control: the person's own `hae` uses the key it was given.
        let own = hae_env(&p, &json!({}), &["run", "hi"], &[]).await;
        let seen = theirs.heads().join("\n");
        assert!(
            seen.contains(key),
            "{api_key}: the control sent nothing: {own:?} {seen}"
        );
    }
}
