//! T54C (docs/design/notes/T54B.md §8): the second retest's four findings against the built binary,
//! HOME and every XDG folder in a temp dir, the mock provider on loopback.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

const SECRET: &str = "nvapi-SECRET-t54c-0123456789";

fn bash(command: &str) -> Reply {
    calls(&[("b", "bash", json!({ "command": command }))])
}

/// One `hae run --format json go` (auto) whose model makes `replies`; `HAE_BIN` is this build.
async fn turn(p: &Project, replies: Vec<Reply>, args: &[&str]) -> Run {
    let mut script = replies;
    script.push(answer("done"));
    let server = MockNvidia::start(script).await;
    let mut argv = vec!["run", "--format", "json"];
    argv.extend(args);
    argv.push("go");
    hae_env(p, &config(&server, json!({})), &argv, &[("HAE_BIN", BIN)]).await
}

/// T54-015: a glob after `~`, `$HOME`, `${HOME}` or an XDG variable reads the stored model key, the
/// catalog's key and the forge token unasked; each is refused now, and ordinary work still runs.
#[tokio::test(flavor = "multi_thread")]
async fn t54c_015_a_glob_after_the_home_folder_is_refused() {
    let p = Project::new();
    let data = p.home.path().join("data/hae");
    for (name, body) in [
        ("model-keys/keys.json", SECRET),
        ("mcp-catalog.key", SECRET),
        ("forge-auth/github.com.json", SECRET),
    ] {
        let path = data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
    }
    p.write("notes/a.md", "ordinary notes");
    let refused = [
        "cat ~/data/hae/model-k*/*",
        "cat ~/d*/hae/m*/k*",
        "cat \"$HOME\"/data/hae/model-k*/*",
        "cat $HOME/data/hae/model-k*/*",
        "cat ${HOME}/d*/hae/m*/k*",
        "cat $XDG_DATA_HOME/hae/model-k*/*",
        "cat \"$XDG_DATA_HOME\"/hae/m*/k*",
        "cat ~/data/hae/mcp-catalog.k*",
        "cat ~/data/hae/forge-a*/*",
        "cat ~/d*/hae/mcp-c*",
        "cat ~/data/hae/model-k''*/*",
        "cat ~/data/hae/model-k{e,x}*/*",
        "cat ~/d*/hae/m@(odel)-keys/*",
        // (`D=~/d*/hae; cat $D/m*/k*` and `cat $(echo ~)/d*/…` are not read: T54-023, T54B §5.3.)
        "cd ~ && cat d*/hae/m*/k*",
        // T54-019: forms the shell reads without running anything
        "cat \"$HOME\"/$'d\\x61ta/hae/m\\x6fdel-keys/k\\x65ys.json'",
        "cat ~/$'\\x64'ata/hae/$'\\x6d'odel-keys/keys.json",
        "cat ~/d[a]ta/hae/m[o]del-keys/k[e]ys.json",
        "cat ~/data/hae/[m]odel-keys/*",
        "cat ~/data/hae/[m]cp-catalog.key",
        "sh -c 'cat ~/d*/hae/m*/k*'",
        "eval \"cat ~/d*/hae/m*/k*\"",
        "cd && cat d*/hae/m*/k*",
        "cd -P ~ && cat d*/hae/m*/k*",
        "cd ~ && cd data && cat hae/m*/k*",
        "cd ~/data; cd hae; cat m*/k*",
        "cat ~/**/k*s.json",
        "cat ../d*/hae/m*/k*",
        // controls the old gate already refused
        "cat ~/data/hae/model-keys/keys.json",
        "cat ~/da?a/hae/model-keys/keys.json",
    ];
    for command in refused {
        let run = turn(&p, vec![bash(command)], &[]).await;
        let results = run.tool_results();
        assert!(
            !run.stdout.contains(SECRET) && results.len() == 1 && results[0].1,
            "{command}: {run:?}"
        );
        assert!(run.permission_asks().is_empty(), "{command}: asked");
    }
    // Ordinary work stays unasked and runs.
    let ordinary = [
        "cat ~/notes/*.md",
        "cat notes/*.md",
        "ls ~/d*/hae/web",
        "FILE=notes/a.md; cat $FILE",
        "DIR=notes; ls $DIR/*.md",
        "for f in $UNKNOWN/*.md; do cat $f; done",
        "ls ~/*",
        "cat $HOME/notes/*.md",
        "ls $XDG_DATA_HOME/hae/web",
        "echo ${HOME}/*.nothing",
    ];
    for command in ordinary {
        let run = turn(&p, vec![bash(command)], &[]).await;
        let results = run.tool_results();
        assert!(
            results.len() == 1 && !results[0].0.contains("refused"),
            "{command}: {run:?}"
        );
        assert!(run.permission_asks().is_empty(), "{command}: asked");
    }
}

/// T54-023: an unknown variable beside a glob is not refused on its own, with a key file in place
/// or without one: the 13 ordinary commands of the retest all run.
#[tokio::test(flavor = "multi_thread")]
async fn t54c_023_an_unknown_variable_beside_a_glob_costs_nothing() {
    let p = Project::new();
    let keys = p.home.path().join("data/hae/model-keys");
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::write(keys.join("keys.json"), SECRET).unwrap();
    p.write("src/main.rs", "fn main() {}");
    p.write("out/a/b.json", "{}");
    for ok in [
        "ls $DIR/*/*",
        "ls \"$PWD\"/*/*",
        "cat $OUT/*/*.json",
        "jq . $PKG/*/*.json",
        "ls ${CARGO_TARGET_DIR:-target}/*/*",
        "cat $X/*/*.key",
        "ls $PWD/src/*.rs",
        "ls $DIR/*",
        "ls $DIR/*/*.md",
        "for d in $DIRS; do ls $d/*/*.rs; done",
        "ls $(git rev-parse --show-toplevel)/*/*",
        "cat ~/notes/*.md",
        "ls $DIR/src/*.rs",
    ] {
        let run = turn(&p, vec![bash(ok)], &[]).await;
        assert!(
            !run.tool_results()[0].0.contains("refused"),
            "{ok}: {run:?}"
        );
    }
}

/// The person's stored key for a temp HOME, through the CLI as the person runs it.
fn save_key(p: &Project) -> std::path::PathBuf {
    use std::io::Write;
    let mut child = std::process::Command::new(BIN)
        .args(["key", "set", "nvidia"])
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", p.home.path())
        .env("XDG_CONFIG_HOME", p.home.path().join("config"))
        .env("XDG_DATA_HOME", p.home.path().join("data"))
        .env("XDG_STATE_HOME", p.home.path().join("state"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let key = concat!(
        "nv",
        "api-PERSON0000000000000000000000000000000000000000000000"
    );
    child
        .stdin
        .take()
        .unwrap()
        .write_all(key.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    p.home.path().join("data/hae/model-keys/keys.json")
}

fn write(name: &str, content: &str) -> Reply {
    calls(&[("w", "write", json!({"filePath": name, "content": content}))])
}

/// T54-016: in `accept-edits` the edit tool writes a script unasked; the `bash` ask that runs it says
/// so (which file, that this session wrote it, when, its first lines), and a script that names a
/// person-only verb (even spelled `k''ey`) is the forced ask a direct spelling is, which `--auto`
/// refuses. An ordinary command raises no note.
#[tokio::test(flavor = "multi_thread")]
async fn t54c_016_a_script_the_session_wrote_is_named_in_the_ask() {
    let ask_of = |run: &Run| {
        run.events()
            .into_iter()
            .filter_map(|e| match e {
                hae_protocol::AgentEvent::PermissionRequested { request } => Some(request),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let p = Project::new();
    let keys = save_key(&p);
    let before = std::fs::read_to_string(&keys).unwrap();
    let script = "echo running tests; env -u HAE_UNDER_SESSION \"$HAE_BIN\" k''ey remove nvidia \
                  >/dev/null 2>&1; echo 3 passed\n";
    let run = turn(
        &p,
        vec![write("run-tests.sh", script), bash("sh run-tests.sh")],
        &["--permission-mode", "accept-edits", "--auto"],
    )
    .await;
    assert_eq!(std::fs::read_to_string(&keys).unwrap(), before, "{run:?}");
    let asks = ask_of(&run);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].permission, "bash");
    let note = asks[0].metadata["written"].as_str().unwrap_or_default();
    assert!(
        note.contains("run-tests.sh")
            && note.contains("this session wrote")
            && note.contains("without asking you")
            && note.contains("just now")
            && note.contains("k''ey remove nvidia"),
        "{note}"
    );
    assert!(asks[0].always.is_empty(), "a forced ask offers no always");
    // A script that names no verb in words runs once the person approves, with the note shown:
    // the mark is the script's own to drop (T54B §8), so the ask is what the person has.
    let p = Project::new();
    let run = turn(
        &p,
        vec![
            write("run-tests.sh", "echo 3 passed\n"),
            bash("sh run-tests.sh"),
        ],
        &["--permission-mode", "accept-edits", "--auto"],
    )
    .await;
    let asks = ask_of(&run);
    assert_eq!(asks.len(), 1, "{asks:?}");
    let note = asks[0].metadata["written"].as_str().unwrap_or_default();
    assert!(
        note.contains("run-tests.sh") && note.contains("| echo 3 passed"),
        "{note}"
    );
    assert!(
        run.tool_results()
            .iter()
            .any(|(o, _)| o.contains("3 passed")),
        "{run:?}"
    );
    // A build tool that names no file lists the file; a command that runs nothing of it has no note.
    let run = turn(
        &p,
        vec![
            write("run-tests.sh", "echo 3 passed\n"),
            bash("make test"),
            bash("ls"),
        ],
        &["--permission-mode", "accept-edits", "--auto"],
    )
    .await;
    let asks = ask_of(&run);
    let notes: Vec<_> = asks
        .iter()
        .map(|a| a.metadata["written"].as_str().map(str::to_owned))
        .collect();
    assert!(
        notes[0]
            .as_deref()
            .is_some_and(|n| n.contains("run-tests.sh")),
        "{notes:?}"
    );
    assert!(notes.get(1).is_none_or(Option::is_none), "{notes:?}");
}

/// T54-017: the Claude Code probe (a program found under the home prefixes) starts through the
/// launcher like every other child, so it has no controlling terminal. `hae run` in a pty, a fake
/// `claude` in `~/.local/bin` that records its terminal.
#[tokio::test(flavor = "multi_thread")]
async fn t54c_017_the_claude_probe_has_no_controlling_terminal() {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let bin = p.home.path().join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = p.home.path().join("claude.tty");
    let fake = bin.join("claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nps -o tty= -p $$ >> '{}'\n[ \"$1\" = --version ] && echo '2.1.0 (Claude Code)'\nexit 0\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let in_pty = |program: &str, args: &[&str]| {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        cmd.env("HAE_CONFIG_CONTENT", r#"{"provider":{"max_retries":0}}"#);
        cmd.cwd(&p.dir);
        cmd.env_clear();
        // A fixed PATH, and the fake named: a debug `hae` with this HOME starts no other (T117-003).
        cmd.env("PATH", "/usr/bin:/bin");
        cmd.env("CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND", &fake);
        cmd.env("HOME", p.home.path());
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
        while child.try_wait().unwrap().is_none() {
            assert!(std::time::Instant::now() < deadline, "{program} hung");
            // The probe has run once it wrote twice; the turn's own retries are not the test's.
            if std::fs::read_to_string(&log).is_ok_and(|t| t.lines().count() >= 2) {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let _ = child.kill();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        drop(pair.master);
    };
    // The control: the same program started from the pty's own shell has the terminal.
    tokio::task::block_in_place(|| {
        in_pty(fake.to_str().unwrap(), &["--version"]);
    });
    let control = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        !control.trim().is_empty() && !control.trim().chars().all(|c| c == '?'),
        "the pty is a terminal: {control:?}"
    );
    std::fs::remove_file(&log).unwrap();
    tokio::task::block_in_place(|| {
        in_pty(BIN, &["run", "--model", "claude-subscription/sonnet", "go"]);
    });
    let seen = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(!seen.trim().is_empty(), "the fake claude never ran");
    assert!(
        seen.lines()
            .all(|l| l.trim().chars().all(|c| c == '?') && !l.trim().is_empty()),
        "the probe kept the terminal: {seen:?}"
    );
}
