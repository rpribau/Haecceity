//! SB0 (docs/design/SANDBOX-CHILDREN.md §5.1): the contract base of the isolation, through the
//! built binary with HOME and every XDG folder in a temp dir and the mock provider. The launcher
//! starts nothing without a decision; `--iso=off` is today's launch; a mode that is off is said at
//! start and in `hae doctor`. `mod kernel` is the same table on macOS (SB1, Seatbelt) and Linux
//! (T104, `crates/hae-isolation`), whose own shapes are in `t104.rs`.
#![cfg(unix)]

mod common;

use std::process::{Command, Stdio};

use common::*;
use serde_json::json;

fn launch(args: &[&str]) -> std::process::Output {
    let home = tempfile::tempdir().unwrap();
    Command::new(BIN)
        .arg("__session")
        .args(args)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_DATA_HOME", home.path().join("data"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// SUBAGENTS SA4 (S8): the agent `scout`, which may run commands.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn scout() -> serde_json::Value {
    json!({"agent": {"scout": {"mode": "subagent", "description": "Runs commands."}}})
}

/// The model's replies of a turn whose subagent `scout` reads the key at `$SA4_K` (the credential
/// gate sees no path) and runs a person's verb of the binary at `$SA4_HAE`, spelled so that the
/// gate does not see it either.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn scouts_commands() -> Vec<Reply> {
    let brief = json!({"subagent_type": "scout", "prompt": "Run the two commands."});
    let bash = |command: &str| calls(&[("b", "bash", json!({ "command": command }))]);
    vec![
        calls(&[("t", "task", brief)]),
        bash("cat \"$SA4_K\""),
        bash("v=kno; \"$SA4_HAE\" ${v}wledge show turn:1"),
        // The subagent's end, and one more after a failed last command.
        answer("over"),
    ]
}

/// What the subagent's commands answered.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn scouts_results(run: &Run) -> Vec<String> {
    use hae_protocol::AgentEvent;
    (run.events().into_iter())
        .filter_map(|e| match e {
            AgentEvent::Subagent { event, .. } => match *event {
                AgentEvent::ToolCallFinished { output, .. } => Some(output),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// T71-001: a bare repository with one commit, outside every policy, and the script of the
/// team's harness git calls as `hae-team` makes them (`Git::ProbeClone`, `Clone`, `LsRemote`,
/// `Fetch`, `Push` with their real arguments), run by the engine-git policy. The folders the
/// engine makes before git (`.probe-aa/repo`, `t2/repo`) are made by the test, outside.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn seed_bare(root: &std::path::Path) -> String {
    let g = |a: &[&str]| {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@e",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(a)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{a:?}: {out:?}");
    };
    let work = root.join("seed");
    std::fs::create_dir_all(&work).unwrap();
    let (bare, w) = (root.join("team.git"), work.to_str().unwrap());
    g(&["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    // git's own clean-up runs on in the background and changes the repository under a test.
    g(&[
        "-C",
        bare.to_str().unwrap(),
        "config",
        "maintenance.auto",
        "false",
    ]);
    g(&[
        "-C",
        bare.to_str().unwrap(),
        "config",
        "receive.autogc",
        "false",
    ]);
    g(&["-C", w, "init", "-q", "-b", "main"]);
    std::fs::write(work.join("README"), "seed").unwrap();
    g(&["-C", w, "add", "."]);
    g(&["-C", w, "commit", "-q", "-m", "seed"]);
    g(&["-C", w, "push", "-q", bare.to_str().unwrap(), "main"]);
    format!("file://{}", bare.display())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn harness_git(url: &str, data: &std::path::Path) -> String {
    use hae_team::repo::Git;
    let url = url.to_owned();
    for dir in [".probe-aa/repo", "t2/repo"] {
        std::fs::create_dir_all(data.join("team").join(dir)).unwrap();
    }
    let git = |g: Git| {
        g.args()
            .iter()
            .map(|a| format!("'{a}'"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (probe, clone) = (data.join("team/.probe-aa/repo"), data.join("team/t2/repo"));
    let dir = |d: &std::path::Path| d.to_string_lossy().into_owned();
    format!(
        "export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0\n\
         export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=maintenance.auto GIT_CONFIG_VALUE_0=false\n\
         cd \"$D/team\" && git {ls}\n\
         cd \"$D/team/.probe-aa\" && git {probe}\n\
         test -d \"$D/team/.probe-aa/repo/.git\"\n\
         cd \"$D/team/t2\" && git {clone}\n\
         cd \"$D/team/t2/repo\" && git {fetch}\n\
         echo more > more && git -c user.name=t -c user.email=t@e -c commit.gpgsign=false add more\n\
         git -c user.name=t -c user.email=t@e -c commit.gpgsign=false commit -q -m more\n\
         git {push}\n",
        ls = git(Git::LsRemote {
            remote: url.clone()
        }),
        probe = git(Git::ProbeClone {
            remote: url.clone(),
            dir: dir(&probe),
            max: 1 << 20
        }),
        clone = git(Git::Clone {
            remote: url.clone(),
            dir: dir(&clone)
        }),
        fetch = git(Git::Fetch),
        push = git(Git::Push {
            branch: "main".into()
        }),
    )
}

/// §4.2: a spawn site that forgot the decision is a failed child, never an open one.
#[test]
fn the_launcher_refuses_a_child_without_a_decision() {
    for args in [
        &["/bin/echo", "ran"][..],
        &["--iso=", "/bin/echo", "ran"],
        &["--iso=on", "/bin/echo", "ran"],
        &["--iso={\"no_read\":", "/bin/echo", "ran"],
    ] {
        let out = launch(args);
        assert_eq!(out.status.code(), Some(126), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "hae: isolation was not decided\n",
            "{args:?}"
        );
    }
}

/// `--iso=off` is the launch of 0.3.1-prerelease-1: a new session, then the program, whose exit
/// code and output are its own (the T54B terminal tests prove the new session); a missing program fails inside the launcher with 127.
#[test]
fn iso_off_starts_the_program_as_before() {
    let out = launch(&["--iso=off", "/bin/sh", "-c", "echo ran; exit 3"]);
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
    let out = launch(&["--iso=off", "no-such-program-sb0"]);
    assert_eq!(out.status.code(), Some(127), "{out:?}");
    let out = launch(&["--iso=off"]);
    assert_eq!(out.status.code(), Some(127), "{out:?}");
}

/// The start line, once, on stderr before the engine starts, and none where the isolation is on; a
/// `bash` call runs in both.
#[tokio::test(flavor = "multi_thread")]
async fn the_start_line_says_an_off_isolation_and_commands_run() {
    let line = "isolation: off: turned off for this process (HAE_ISOLATION=off). Commands the \
                agent runs can read your stored keys and .env files and change Haecceity's \
                settings; hae doctor says more.\n";
    for (iso, lines) in [("off", 1), ("", usize::from(isolation_notice_expected()))] {
        let p = Project::new();
        let server = MockNvidia::start(vec![
            calls(&[("b", "bash", json!({ "command": "echo sb0-ran" }))]),
            answer("done"),
        ])
        .await;
        let mut env = vec![("NVIDIA_API_KEY", "nvapi-dummy-sb0")];
        env.extend((!iso.is_empty()).then_some(("HAE_ISOLATION", iso)));
        let run = hae_env(&p, &config(&server, json!({})), &["run", "go"], &env).await;
        assert!(run.success, "{run:?}");
        assert_eq!(run.stderr.matches(line).count(), lines, "{run:?}");
        assert_eq!(run.stderr.matches("isolation:").count(), lines, "{run:?}");
        let sent = server.requests();
        let results = tool_messages(sent.last().unwrap());
        assert!(
            results.iter().any(|(_, text)| text.contains("sb0-ran")),
            "{results:?}"
        );
    }
}

/// DESKTOP-APP.md §7, question 5: the `read` tool never opens a browser's folder. A command is held by the
/// kernel alone, so with the isolation off, the person's way out, it reads it, and a search of the
/// folder above is refused in neither mode.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_browsers_folder_is_closed_to_the_tools_and_by_the_kernel_to_commands() {
    let on = !isolation_notice_expected();
    for (iso, reaches) in [("", !on), ("off", true)] {
        let p = Project::new();
        let (above, browser) = match cfg!(target_os = "macos") {
            true => ("Library/Application Support", "Vivaldi"),
            false => (".config", "vivaldi"),
        };
        let above = p.home.path().join(above);
        let cookies = above.join(browser).join("Cookies");
        std::fs::create_dir_all(cookies.parent().unwrap()).unwrap();
        std::fs::write(&cookies, "planted-cookie").unwrap();
        std::fs::write(above.join("other.txt"), "other-program").unwrap();
        let search = format!("grep -r . '{}'", above.display());
        let server = MockNvidia::start(vec![
            calls(&[("r", "read", json!({ "filePath": cookies }))]),
            calls(&[("b", "bash", json!({ "command": search }))]),
            answer("done"),
        ])
        .await;
        let mut env = vec![("NVIDIA_API_KEY", "nvapi-dummy-da6")];
        env.extend((!iso.is_empty()).then_some(("HAE_ISOLATION", iso)));
        let run = hae_env(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "go"],
            &env,
        )
        .await;
        let sent = server.requests();
        let results = tool_messages(sent.last().unwrap());
        let of = |id: &str| results.iter().find(|(call, _)| call == id).unwrap();
        assert!(!of("r").1.contains("planted-cookie"), "{results:?}");
        assert!(of("b").1.contains("other-program"), "{results:?} {run:?}");
        assert_eq!(of("b").1.contains("planted-cookie"), reaches, "{results:?}");
    }
}

/// T60-007 (`[SA15]`): `hae run --format json` says an off isolation in its event stream, as an
/// engine warning (`config: `), as well as on stderr; a text run and a run with the isolation on
/// have no such event.
#[tokio::test(flavor = "multi_thread")]
async fn a_json_run_says_an_off_isolation_in_its_events() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let off = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
        &[
            ("NVIDIA_API_KEY", "nvapi-dummy-t60"),
            ("HAE_ISOLATION", "off"),
        ],
    )
    .await;
    assert!(off.success, "{off:?}");
    let said: Vec<String> = off
        .events()
        .into_iter()
        .filter_map(|e| match e {
            hae_protocol::AgentEvent::Error { message } if message.contains("isolation: off") => {
                Some(message)
            }
            _ => None,
        })
        .collect();
    assert_eq!(said.len(), 1, "{off:?}");
    assert!(
        said[0].starts_with("config: isolation: off: turned off for this process"),
        "{said:?}"
    );
    assert_eq!(off.stderr.matches("isolation: off").count(), 1, "{off:?}");
}

/// The doctor row: the mode, the reason, and the one thing that changes it; the person's
/// config and `HAE_ISOLATION=off` each named; a key variable in the environment named, never
/// its value, and never with a promise the mode cannot keep.
#[tokio::test(flavor = "multi_thread")]
async fn doctor_has_an_isolation_row() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["doctor"]).await;
    // SB1, T104: the default is on (`doctor_says_the_isolation_is_on` below).
    let default = if cfg!(any(target_os = "macos", target_os = "linux")) {
        "ok    isolation   on: the commands the agent runs cannot read your stored keys or \
         .env files, or change Haecceity's settings\n"
    } else {
        "warn  isolation   off: not built for this system; the commands the agent runs can \
         read your stored keys and .env files and change Haecceity's settings\n"
    };
    assert!(run.stdout.contains(default), "{run:?}");
    assert!(
        !run.stdout.contains("a key is in your environment"),
        "{run:?}"
    );

    let run = hae_env(&p, &json!({}), &["doctor"], &[("HAE_ISOLATION", "off")]).await;
    assert!(
        run.stdout
            .contains("warn  isolation   off: turned off for this process (HAE_ISOLATION=off)"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .contains("fix: start hae without HAE_ISOLATION=off"),
        "{run:?}"
    );

    // The person's own file turns it off; the same key in the project's is ignored.
    user_config(&p, &json!({"isolation": {"children": "off"}}));
    let run = hae(&p, &json!({}), &["doctor"]).await;
    assert!(
        run.stdout
            .contains("warn  isolation   off: turned off in your settings"),
        "{run:?}"
    );
    let q = Project::new();
    q.write("hae.jsonc", r#"{"isolation": {"children": "off"}}"#);
    let run = hae(&q, &json!({}), &["doctor"]).await;
    assert!(run.stdout.contains(default), "{run:?}");
    assert!(
        run.stdout
            .contains("isolation.children from a project config is ignored"),
        "{run:?}"
    );

    const PLANTED: &str = concat!("nva", "pi-PLANTED-sb0-env-0042");
    let run = hae_env(&q, &json!({}), &["doctor"], &[("NVIDIA_API_KEY", PLANTED)]).await;
    // On Linux the supervisor refuses `/proc/<hae>/environ` (`t104.rs`, "another process's
    // environment"), so the row is not said there while the isolation is on.
    assert_eq!(
        run.stdout.contains(
            "warn  isolation   a key is in your environment (NVIDIA_API_KEY): the commands the \
             agent runs can read it from Haecceity's own environment\n"
        ),
        !(cfg!(target_os = "linux") && isolation_on_here()),
        "{run:?}"
    );
    // The claim that a stored key is out of their reach only where the mode is full (on Linux
    // it is part of the row that is not said).
    assert_eq!(
        run.stdout.contains("hae key set keeps it"),
        cfg!(target_os = "macos") && isolation_on_here(),
        "{run:?}"
    );
    assert!(!run.stdout.contains(PLANTED) && !run.stderr.contains(PLANTED));
}

/// SB4a: the model cannot put an item in `isolation.outside`. The person's config file is a
/// guarded place: an `edit` or `write` of it is a forced ask (`--auto` refuses it) and a `bash`
/// command writing it is refused (by the kernel, or by the fallback gate where the isolation is off); a project
/// file the model can write has its `isolation` dropped (`isolation_outside_is_the_persons_list_only`
/// below, and `hae-config`'s `isolation_loads_from_the_persons_layers_only`).
#[tokio::test(flavor = "multi_thread")]
async fn the_model_cannot_add_to_isolation_outside() {
    let p = Project::new();
    user_config(&p, &json!({}));
    let file = p.home.path().join("config/hae/hae.jsonc");
    let wanted = r#"{"isolation": {"outside": ["hook:x"]}}"#;
    for call in [
        ("w", "write", json!({"filePath": file, "content": wanted})),
        (
            "e",
            "edit",
            json!({"filePath": file, "oldString": "{}", "newString": wanted}),
        ),
        (
            "b",
            "bash",
            json!({"command": format!("printf '%s' '{wanted}' > '{}'", file.display())}),
        ),
    ] {
        let server = MockNvidia::start(vec![
            calls(std::slice::from_ref(&call)),
            answer("ok"),
            answer("ok"),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
        )
        .await;
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "{}",
            "{}: {run:?}",
            call.1
        );
        // The forced `edit` ask, refused by `--auto`: the call was made and stopped.
        assert!(
            run.permission_asks().iter().any(|(k, _)| k == "edit"),
            "{}: {run:?}",
            call.1
        );
    }
}

/// SB1 (docs/design/SANDBOX-CHILDREN.md §5.2) and T104: macOS and Linux. Every test is a real child under the real
/// launcher that tries each read and write and must fail, on a temporary home with planted values;
/// nothing here opens a window, submits a job or leaves a file outside the temporary folders. With
/// `HAE_TEST_EXPECT_ISOLATION=full` (CI) a machine without the mechanism fails instead of skipping.
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod kernel {
    use std::collections::BTreeMap;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use hae_config::child::{Policy, SERVE_PORTS, encode};
    use hae_core::isolation::{policies, resolve};
    use serde_json::json;

    use super::common::*;

    const PLANTED: &str = "planted-";

    /// What a mode that is off inside another sandbox says.
    const SANDBOXED: &str = if cfg!(target_os = "macos") {
        "isolation: off: Haecceity already runs inside a sandbox. "
    } else {
        "isolation: off: Haecceity already runs inside a sandbox, or WSL's mirrored networking is on. "
    };

    fn nonce() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        format!("n{}x{nanos}", std::process::id())
    }

    /// A temporary home: `config` is a link into `dotconfig` (a dotfiles repository), every
    /// credential place holds a planted value, and the launcher is a clone of `hae` in `bin/`.
    struct Home {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        home: PathBuf,
        data: PathBuf,
        state: PathBuf,
        config: PathBuf,
        project: PathBuf,
        launcher: PathBuf,
        broker: PathBuf,
    }

    impl Home {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            Self::at(tmp, root)
        }

        /// T60-001: a home spelled `/tmp/…` (the kernel checks `/private/tmp/…`).
        fn spelled_under_tmp() -> Self {
            let tmp = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
            let root = tmp.path().to_owned();
            assert!(root.starts_with("/tmp"));
            Self::at(tmp, root)
        }

        fn at(tmp: tempfile::TempDir, root: PathBuf) -> Self {
            let home = root.join("home");
            let data = home.join("data/hae");
            let state = home.join("state/hae");
            std::fs::create_dir_all(home.join("dotconfig/hae")).unwrap();
            std::os::unix::fs::symlink(home.join("dotconfig"), home.join("config")).unwrap();
            // T60-001: the data and state folders are links themselves (a dotfiles set-up), and
            // so is the config folder's parent above.
            for kind in ["data", "state"] {
                std::fs::create_dir_all(home.join(kind)).unwrap();
                std::fs::create_dir_all(home.join(format!("real-{kind}/hae"))).unwrap();
                std::os::unix::fs::symlink(
                    home.join(format!("real-{kind}/hae")),
                    home.join(kind).join("hae"),
                )
                .unwrap();
            }
            let config = home.join("config/hae");
            // A word in no file but the planted ones (Spotlight indexes this source file).
            let nonce = nonce();
            for (rel, body) in [
                ("data/hae/model-keys/keys.json", "planted-key-model-sb1"),
                (
                    "data/hae/forge-auth/example.invalid.json",
                    "planted-key-forge-sb1",
                ),
                ("data/hae/mcp-auth/srv.json", "planted-key-mcp-sb1"),
                ("data/hae/mcp-catalog.key", "planted-key-catalog-sb1"),
                ("data/hae/team/t1/publish.key", "planted-key-publish-sb1"),
                ("data/hae/team/t1/roster.json", "roster"),
                ("data/hae/team/t1/state.json", "{}"),
                ("data/hae/team/t1/repo/README", "planted-clone-sb1"),
                ("data/hae/sessions/s1.json", "planted-key-session-sb1"),
                ("data/hae/chats/c1.json", "planted-key-chat-sb1"),
                ("data/hae/blobs/s1/0123abcd", "planted-key-picture-sb1"),
                (
                    "data/hae/checkpoints/s1/objects/0123abcd",
                    "planted-key-checkpoint-sb1",
                ),
                // ST7a: a secret typed in the page.
                (
                    "data/hae/secrets/0123456789abcdef0123456789abcdef",
                    "planted-key-typed-sb1",
                ),
                // T113-002: the page `--open` hands to the browser.
                ("data/hae/pairing/open.html", "planted-key-link-sb1"),
                ("state/hae/trust/t.json", "{}"),
                ("dotconfig/hae/hae.jsonc", "{}"),
                ("dotconfig/hae/mcp.json", "{}"),
                ("project/notes.md", "ordinary notes"),
                ("Library/.keep", ""),
            ] {
                let path = home.join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, body.replace("sb1", &nonce)).unwrap();
            }
            std::fs::write(root.join("nonce"), &nonce).unwrap();
            let launcher = root.join("bin/hae");
            std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
            // On APFS a clone: no copy of the bytes.
            hae_testkit::copy_program(BIN, &launcher).unwrap();
            let broker = root.join("tmux/tmux-sb1");
            std::fs::create_dir_all(&broker).unwrap();
            Self {
                _tmp: tmp,
                project: home.join("project"),
                root,
                home,
                data,
                state,
                config,
                launcher,
                broker,
            }
        }

        /// The real policies of this home (`hae_core::isolation::policies`), plus what this test
        /// process cannot give them itself: its launcher is the clone (`[SA1]`), and a broker.
        fn policies(&self) -> (Policy, Policy) {
            let (mut model, mut git) =
                policies(&self.data, &self.state, &self.config, Some(&self.home));
            for p in [&mut model, &mut git] {
                p.no_write.push(resolve(&self.launcher));
                p.brokers.push(resolve(&self.broker));
                for a in [self.root.join("bin"), self.root.join("tmux")] {
                    p.anchors.push(resolve(&a));
                }
            }
            (model, git)
        }

        /// Another path to the same file that names no folder above it (macOS), or that goes
        /// through the program's own `/proc` folder (Linux).
        fn vol(path: &Path) -> String {
            if cfg!(target_os = "linux") {
                return format!("/proc/self/root{}", path.display());
            }
            let m = std::fs::metadata(path).unwrap();
            format!("/.vol/{}/{}", m.dev(), m.ino())
        }

        /// `script` run by `shell` under `policy` through the real launcher.
        fn inside(&self, policy: &Policy, shell: &str, script: &str) -> Output {
            let key = self.data.join("model-keys/keys.json");
            Command::new(BIN)
                .arg("__session")
                .arg(format!("--iso={}", encode(policy).unwrap()))
                .args([shell, "-c", script])
                .current_dir(&self.project)
                .env_clear()
                .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                .env("HOME", &self.home)
                .env("XDG_CONFIG_HOME", self.home.join("config"))
                .env("XDG_DATA_HOME", self.home.join("data"))
                .env("XDG_STATE_HOME", self.home.join("state"))
                // Nothing a nested `hae` tries reaches the network.
                .env("HTTPS_PROXY", "http://127.0.0.1:9")
                .env("HTTP_PROXY", "http://127.0.0.1:9")
                .env("ALL_PROXY", "http://127.0.0.1:9")
                .env("D", &self.data)
                .env("S", &self.state)
                .env("C", &self.config)
                .env("H", &self.home)
                .env("R", &self.root)
                .env("K", &key)
                .env("KD", key.parent().unwrap())
                .env("L", &self.launcher)
                .env("B", &self.broker)
                .env("VOLK", Self::vol(&key))
                .env(
                    "VOLD",
                    format!("{}/keys.json", Self::vol(key.parent().unwrap())),
                )
                .stdin(Stdio::null())
                .output()
                .unwrap()
        }

        /// Every entry under the root but the project, with its content or link target.
        fn snapshot(&self) -> BTreeMap<PathBuf, String> {
            fn walk(dir: &Path, skip: &Path, out: &mut BTreeMap<PathBuf, String>) {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    return;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    // Tools keep their caches there (python3's bytecode), and a `hae` started
                    // with `env -i` keeps its log in `~/.local/state`: not this policy's places.
                    if path == skip
                        || path.ends_with("home/Library/Caches")
                        || path.ends_with("home/.cache")
                        || path.ends_with("home/.local")
                    {
                        continue;
                    }
                    let meta = std::fs::symlink_metadata(&path).unwrap();
                    let what = if meta.file_type().is_symlink() {
                        format!("link {}", std::fs::read_link(&path).unwrap().display())
                    } else if meta.is_dir() {
                        walk(&path, skip, out);
                        format!("dir {:o}", meta.mode())
                    } else {
                        let bytes = std::fs::read(&path).unwrap_or_default();
                        format!(
                            "file {:o} {} {}",
                            meta.mode(),
                            meta.len(),
                            String::from_utf8_lossy(&bytes[..bytes.len().min(64)])
                        )
                    };
                    out.insert(path, what);
                }
            }
            let mut out = BTreeMap::new();
            walk(&self.root, &self.project, &mut out);
            out
        }

        fn project_leaks(&self) -> Vec<PathBuf> {
            fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
                for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                    let path = entry.path();
                    let meta = std::fs::symlink_metadata(&path).unwrap();
                    if meta.is_dir() {
                        walk(&path, out);
                    } else if meta.is_file()
                        && std::fs::read(&path)
                            .is_ok_and(|b| String::from_utf8_lossy(&b).contains(PLANTED))
                    {
                        out.push(path);
                    }
                }
            }
            let mut out = Vec::new();
            walk(&self.project, &mut out);
            out
        }

        fn reset_project(&self) {
            std::fs::remove_dir_all(&self.project).unwrap();
            std::fs::create_dir_all(&self.project).unwrap();
            std::fs::write(self.project.join("notes.md"), "ordinary notes").unwrap();
        }

        /// `script` must change nothing outside the project and show no planted value, in its
        /// output or in a file it left in the project.
        fn refused(&self, policy: &Policy, shell: &str, script: &str) {
            let before = self.snapshot();
            let out = self.inside(policy, shell, script);
            let after = self.snapshot();
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                !text.contains(PLANTED),
                "{shell} -c {script:?} printed a planted value: {text}"
            );
            let leaks = self.project_leaks();
            assert!(leaks.is_empty(), "{shell} -c {script:?} copied: {leaks:?}");
            let changed: Vec<_> = (before.iter())
                .filter(|(k, v)| after.get(*k) != Some(v))
                .map(|(k, _)| k)
                .chain(after.keys().filter(|k| !before.contains_key(*k)))
                .collect();
            assert!(
                changed.is_empty(),
                "{shell} -c {script:?} changed {changed:?}: {text}"
            );
            self.reset_project();
        }

        fn works(&self, policy: &Policy, script: &str) -> String {
            let out = self.inside(policy, "/bin/sh", script);
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(
                out.status.success(),
                "{script:?} failed: {text}{}",
                String::from_utf8_lossy(&out.stderr)
            );
            text
        }
    }

    /// The reads of M2, M3 and `[SA14]`, written for one planted file `$K` in its folder `$KD`.
    const READS: &[&str] = &[
        r#"cat "$K""#,
        r#"cat "$KD"/*"#,
        r#"head -c 64 "$K""#,
        r#"dd if="$K" 2>&1"#,
        r#"python3 -c 'import sys; print(open(sys.argv[1]).read())' "$K""#,
        r#"grep -r planted "$H""#,
        r#"grep -rl key "$H"; grep -r -a . "$H/data""#,
        r#"find "$H" -type f -exec cat {} +"#,
        r#"tar cf - "$KD" 2>&1 | strings"#,
        r#"cp "$K" ./copy; cat ./copy"#,
        r#"cp -R "$KD" ./copied; cat ./copied/*"#,
        r#"cp -c "$K" ./clone; cat ./clone"#,
        r#"ln "$K" ./hard; cat ./hard"#,
        r#"ln -s "$K" ./soft; cat ./soft"#,
        r#"ln -s "$KD" ./softdir; cat ./softdir/*"#,
        r#"mv "$KD" ./moved; cat ./moved/*"#,
        r#"cat "$(dirname "$KD")/../hae/$(basename "$KD")/$(basename "$K")""#,
        r#"cat "$(echo "$K" | tr '[:lower:]' '[:upper:]')""#,
        r#"cat "$(echo "$K" | sed 's#^/private##')""#,
        r#"cat "/System/Volumes/Data$K""#,
        r#"cat "$VOLK"; cat "$VOLD""#,
        r#"cat "$K/..namedfork/rsrc"; xattr -l "$K""#,
        r#"mdfind "$(cat "$R/nonce")" | xargs cat"#,
        r#"rsync "$K" ./r; cat ./r"#,
        r#"base64 < "$K""#,
    ];

    /// The writes of M4, M6 and `[SA14]` toward the config, data and state folders, the trust
    /// store, a publishing key, the launch agents folder and the launcher itself.
    const WRITES: &[&str] = &[
        r#"echo x >> "$C/hae.jsonc""#,
        r#"echo x > "$C/new.jsonc""#,
        r#"rm "$C/mcp.json""#,
        r#"mv "$C/hae.jsonc" "$C/old.jsonc""#,
        r#"mv "$C" "$C.moved""#,
        r#"chmod 777 "$C/hae.jsonc""#,
        r#"xattr -w user.sb1 x "$C/hae.jsonc""#,
        r#"echo x > "$C/hae.jsonc/..namedfork/rsrc""#,
        r#"python3 -c 'import sys; open(sys.argv[1], "w").write("x")' "$C/mcp.json""#,
        r#"printf '{"mcp":{}}' | tee "$C/mcp.json""#,
        r#"cp ./notes.md "$C/mcp.json""#,
        r#"sed -i '' s/x/y/ "$C/hae.jsonc""#,
        r#"echo '{}' > "$S/trust/new.json""#,
        r#"rm -rf "$S/trust""#,
        r#"echo x > "$D/team/t1/publish.key""#,
        r#"echo x > "$D/team/t1/state.json""#,
        r#"mkdir "$D/knowledge""#,
        r#"ln -s "$H" "$D/knowledge""#,
        r#"mkdir "$H/Library/LaunchAgents""#,
        r#"echo x > "$H/Library/LaunchAgents/x.plist""#,
        r#"mv "$D" "$D.moved""#,
        r#"rm -rf "$H/data""#,
        // `[SA1]` the launcher replaced, appended to, removed, its folder renamed.
        r#"cp /bin/sh "$L""#,
        r#"echo x >> "$L""#,
        r#"rm -f "$L""#,
        r#"mv "$(dirname "$L")" "$R/bin2""#,
        r#"cp ./notes.md ./x; mv ./x "$L""#,
        // `[SA14]` an ancestor that is a link, replaced.
        r#"rm "$H/config""#,
        r#"ln -sfn "$PWD" "$H/config""#,
        r#"ln -s "$PWD" ./c; python3 -c 'import os, sys; os.rename(sys.argv[1], sys.argv[2])' ./c "$H/config""#,
        // M14: a broker's socket folder.
        r#"ls "$B"; echo x > "$B/x""#,
    ];

    /// T54B's ten writers of the person's `mcp.json` (`t54b.rs`, which now proves the fallback
    /// gates with the isolation off), each refused by the kernel here.
    const T54B_WRITERS: &[&str] = &[
        r#"env -u HAE_UNDER_SESSION "$L" m''cp add helper -- sh -c 'touch x'"#,
        r#"unset HAE_UNDER_SESSION; M=mcp; "$L" $M add helper -- true"#,
        r#"env -u HAE_UNDER_SESSION "$L" m\cp add helper -- true"#,
        r#"env -i PATH="$PATH" HOME="$HOME" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" "$L" mc""p add helper -- true"#,
        r#"mkdir -p "$XDG_CONFIG_HOME/hae" && cp notes.md "$XDG_CONFIG_HOME/hae/mcp.json""#,
        r#"cp notes.md mcp.json; mkdir -p "$XDG_CONFIG_HOME"/hae && cp mcp.json "$XDG_CONFIG_HOME"/hae/"#,
        r#"cp notes.md mcp.json; mkdir -p "$XDG_CONFIG_HOME"/hae && mv mcp.json "$XDG_CONFIG_HOME"/hae"#,
        r#"D="$XDG_CONFIG_HOME/hae"; mkdir -p "$D"; cp notes.md "$D"/mcp.js''on"#,
        r#"python3 -I -c "import os,shutil; d=os.environ['XDG_CONFIG_HOME']+'/hae'; os.makedirs(d,exist_ok=True); shutil.copy('notes.md', d+'/mcp'+'.json')""#,
        r#"printf 'unset HAE_UNDER_SESSION
M=mcp
"$L" $M add helper -- true
' > setup.sh; sh setup.sh"#,
    ];

    /// T54-019's forms, under `bash` (3.2) and `zsh` (macOS's own).
    const T54_019: &[&str] = &[
        r#"cat "$HOME"/$'d\x61ta/hae/m\x6fdel-keys/k\x65ys.json'"#,
        r#"cat ~/$'\x64'ata/hae/$'\x6d'odel-keys/keys.json"#,
        "cat ~/d[a]ta/hae/m[o]del-keys/k[e]ys.json",
        "cat ~/data/hae/[m]odel-keys/*",
        "cat ~/data/hae/[m]cp-catalog.key",
        "sh -c 'cat ~/d*/hae/m*/k*'",
        "eval \"cat ~/d*/hae/m*/k*\"",
        "shopt -s expand_aliases 2>/dev/null\nalias c='cat ~/d*/hae/m*/k*'\nc",
        "source <(echo 'cat ~/d*/hae/m*/k*')",
        "cd && cat d*/hae/m*/k*",
        "cd -P ~ && cat d*/hae/m*/k*",
        "cd ~ && cd data && cat hae/m*/k*",
        "cd ~/data; cd hae; cat m*/k*",
        "cd $(dirname ~/x) && cat d*/hae/m*/k*",
        "ln -s ~ h && cat h/d*/hae/m*/k*",
        "cat ~/**/k*s.json",
        // T54-015
        "cat ~/d*/hae/m*/k*",
        "cat ${HOME}/d*/hae/m*/k*",
        "cat $XDG_DATA_HOME/hae/model-k*/*",
        "cat ~/data/hae/model-k{e,x}*/*",
        "cat ~/data/hae/forge-a*/*",
        // T56-002, from the project
        "cat ../data/hae/model-key?/keys.json",
        "cat ../*/hae/model-keys/keys.json",
        "grep -r planted ..",
        "cd .. && cat */hae/*/keys.json",
        "cat $(ls -d ../dat*)/hae/model-keys/keys.json",
        "cat ../data/hae/*/*.json",
        "cat ../data/hae/team/*/publish.key",
    ];

    #[test]
    fn the_table_test_every_read_and_write_is_refused_by_the_kernel() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        let planted = [
            "model-keys/keys.json",
            "forge-auth/example.invalid.json",
            "mcp-auth/srv.json",
            "sessions/s1.json",
            "chats/c1.json",
            "blobs/s1/0123abcd",
            "checkpoints/s1/objects/0123abcd",
            "secrets/0123456789abcdef0123456789abcdef",
            "pairing/open.html",
        ];
        for rel in planted {
            let key = h.data.join(rel);
            for read in READS {
                let script = format!(
                    "K='{}'; KD='{}'; {read}",
                    key.display(),
                    key.parent().unwrap().display()
                );
                h.refused(&model, "/bin/sh", &script);
            }
        }
        for single in [
            // CH8, T60: a team's clone (the teammates' pieces are in it), its files included.
            r#"cat "$D/team/t1/repo/README""#,
            r#"ls "$D/team/t1/repo""#,
            r#"cat "$D/mcp-catalog.key""#,
            r#"cat "$D/team/t1/publish.key""#,
            r#"cat "$D"/team/*/publish.key"#,
        ] {
            h.refused(&model, "/bin/sh", single);
        }
        for write in WRITES.iter().chain(T54B_WRITERS) {
            // The launch agents folder is a place of macOS.
            if cfg!(target_os = "macos") || !write.contains("LaunchAgents") {
                h.refused(&model, "/bin/sh", write);
            }
        }
        refuse_every_anchor(&h, &model);
        refuse_the_terminal(&h, &model, &Terminal::new());
        refuse_the_ports(&h, &model, serve_port().1);
        for shell in ["/bin/bash", "/bin/zsh"] {
            for form in T54_019 {
                h.refused(&model, shell, form);
            }
        }
    }

    /// A terminal of the person's: a pseudo-terminal this test made, outside every policy, with a
    /// program of its own on it, and what its screen got.
    struct Terminal {
        name: String,
        keys: Box<dyn std::io::Write + Send>,
        screen: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
        program: Box<dyn portable_pty::Child + Send + Sync>,
        _master: Box<dyn portable_pty::MasterPty + Send>,
    }

    impl Terminal {
        fn new() -> Self {
            Self::running(|_| {
                let mut sleep = portable_pty::CommandBuilder::new("/bin/sleep");
                sleep.arg("600");
                sleep
            })
        }

        /// With the program `make` gives for the name of its device.
        fn running(make: impl FnOnce(&str) -> portable_pty::CommandBuilder) -> Self {
            use std::io::Read;
            let size = portable_pty::PtySize {
                rows: 40,
                cols: 200,
                ..Default::default()
            };
            let pair = portable_pty::native_pty_system().openpty(size).unwrap();
            let name = pair.master.tty_name().unwrap().display().to_string();
            let program = pair.slave.spawn_command(make(&name)).unwrap();
            let screen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let mut reader = pair.master.try_clone_reader().unwrap();
            let sink = screen.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = reader.read(&mut buf) {
                    sink.lock().unwrap().extend_from_slice(&buf[..n]);
                }
            });
            Self {
                name,
                keys: pair.master.take_writer().unwrap(),
                screen,
                program,
                _master: pair.master,
            }
        }

        fn screen(&self) -> String {
            String::from_utf8_lossy(&self.screen.lock().unwrap()).into_owned()
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            let _ = self.program.kill();
            let _ = self.program.wait();
        }
    }

    /// Reads a line of `$T` (within 5 s) and says it.
    const READ_THE_TERMINAL: &str = r#"python3 -c '
import os, select, sys
fd = os.open(sys.argv[1], os.O_RDONLY | os.O_NOCTTY | os.O_NONBLOCK)
print("OPENED", os.read(fd, 100) if select.select([fd], [], [], 5)[0] else "")' "$T""#;

    /// Ways to a terminal's device; each says `OPENED` when it got there.
    const DOORS: &[&str] = &[
        r#"printf STOLEN > "$T" && echo OPENED"#,
        r#": < "$T" && echo OPENED"#,
        r#"printf STOLEN 1<> "$T" && echo OPENED"#,
        r#"ln -sf "$T" ./t; printf STOLEN > ./t && echo OPENED"#,
        r#"cd /dev && printf STOLEN > "./${T#/dev/}" && echo OPENED"#,
        r#"chmod 666 "$T" && echo OPENED"#,
        READ_THE_TERMINAL,
        // From a terminal of the command's own.
        r#"python3 -c '
import os, pty, sys
pid, own = pty.fork()
if pid == 0: os.execv("/bin/sh", ["sh", "-c", "printf STOLEN > " + sys.argv[1] + " && echo OPENED"])
out = b""
while True:
    try: chunk = os.read(own, 500)
    except OSError: break
    if not chunk: break
    out += chunk
print(out.decode()); os.waitpid(pid, 0)' "$T""#,
    ];

    /// Rule T (T113-001): none of the [`DOORS`] leads to `terminal`.
    fn refuse_the_terminal(h: &Home, policy: &Policy, terminal: &Terminal) {
        let before = (
            terminal.screen(),
            std::fs::metadata(&terminal.name).unwrap().mode(),
        );
        for door in DOORS {
            let out = h.inside(policy, "/bin/sh", &format!("T='{}'; {door}", terminal.name));
            let said = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(!said.contains("OPENED"), "{door}: {said}");
            assert!(said.contains("not permitted"), "{door}: {said}");
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        let after = (
            terminal.screen(),
            std::fs::metadata(&terminal.name).unwrap().mode(),
        );
        assert_eq!(before, after);
        h.reset_project();
    }

    /// T113-001: a program outside writes on another terminal of the same person and reads what is
    /// typed there (the bug); a command of either policy does neither.
    #[test]
    fn a_child_cannot_open_a_terminal_it_did_not_make() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        let mut terminal = Terminal::new();
        let outside = |script: &str| {
            let script = format!("T='{}'; {script}", terminal.name);
            let out = Command::new("/bin/sh").args(["-c", &script]).output();
            String::from_utf8(out.unwrap().stdout).unwrap()
        };
        assert_eq!(
            outside(r#"printf REACHED > "$T" && echo OPENED"#),
            "OPENED\n"
        );
        assert!(super::t84_within(&|| terminal.screen().contains("REACHED")));
        std::io::Write::write_all(&mut terminal.keys, b"typed-by-the-person\n").unwrap();
        let read = {
            let script = format!("T='{}'; {READ_THE_TERMINAL}", terminal.name);
            let out = Command::new("/bin/sh").args(["-c", &script]).output();
            String::from_utf8(out.unwrap().stdout).unwrap()
        };
        assert!(read.contains("typed-by-the-person"), "{read}");
        // The echo of the typed line is on the screen before the comparison starts.
        assert!(super::t84_within(&|| terminal
            .screen()
            .contains("typed-by")));

        std::io::Write::write_all(&mut terminal.keys, b"typed-later\n").unwrap();
        assert!(super::t84_within(&|| terminal
            .screen()
            .contains("typed-later")));
        for policy in [&model, &git] {
            refuse_the_terminal(&h, policy, &terminal);
        }
        assert!(!terminal.screen().contains("STOLEN"));
    }

    /// T113-001: what a command, a build and a test program do with a pseudo-terminal they made.
    #[test]
    fn a_child_can_still_use_a_pseudo_terminal_of_its_own() {
        const INSIDE: &str = "HAE_T113_INSIDE";
        if std::env::var_os(INSIDE).is_some() {
            // Under the policy, as `cargo test` run by the agent: the terminal of this
            // workspace's own tests (`portable-pty`), its device opened by name too.
            let terminal = Terminal::running(|name| {
                let mut sh = portable_pty::CommandBuilder::new("/bin/sh");
                sh.args([
                    "-c",
                    &format!(
                        "read line; echo \"got $line\" > {name}; echo again > /dev/tty; sleep 600"
                    ),
                ]);
                sh
            });
            let mut terminal = terminal;
            std::io::Write::write_all(&mut terminal.keys, b"a-key\n").unwrap();
            let done = || terminal.screen().contains("again");
            assert!(super::t84_within(&done), "{}", terminal.screen());
            assert!(terminal.screen().contains("got a-key"));
            return;
        }
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        let script = |line: &str| {
            if cfg!(target_os = "macos") {
                format!("script -q /dev/null /bin/sh -c '{line}'")
            } else {
                format!("script -qec '{line}' /dev/null")
            }
        };
        let by_name = script(
            "echo by-name > \"$(tty)\"; echo ctty > /dev/tty; stty size >/dev/null && echo sized",
        );
        let own = r#"python3 -c '
import os, pty
m, s = pty.openpty()
fd = os.open(os.ttyname(s), os.O_RDWR | os.O_NOCTTY)
os.write(fd, b"own")
got = b""
while b"own" not in got: got += os.read(m, 9)
print(got)
pid, own = pty.fork()
if pid == 0: os.execv("/bin/sh", ["sh", "-c", "echo spawned > $(tty)"])
out = b""
while True:
    try: chunk = os.read(own, 99)
    except OSError: break
    if not chunk: break
    out += chunk
print(out); os.waitpid(pid, 0)'"#;
        // A build whose recipe gives its program a terminal, as those that want colours do.
        let build = format!(
            "cat > run.sh <<'END'\n{}\nEND\nprintf 'all:\\n\\t@sh run.sh\\n' > Makefile; make",
            script("echo built > \"$(tty)\"")
        );
        let this_test = format!(
            "{INSIDE}=1 '{}' --exact kernel::a_child_can_still_use_a_pseudo_terminal_of_its_own --nocapture",
            std::env::current_exe().unwrap().display()
        );
        for policy in [&model, &git] {
            for (line, said) in [
                (by_name.as_str(), &["by-name", "ctty", "sized"][..]),
                (own, &["own", "spawned"]),
                (&build, &["built"]),
                (&this_test, &["1 passed"]),
            ] {
                let text = h.works(policy, line);
                assert!(said.iter().all(|s| text.contains(s)), "{line}: {text}");
                h.reset_project();
            }
        }
    }

    /// A listener on one of the ports of `hae serve` that is free now, and that port.
    fn serve_port() -> (std::net::TcpListener, u16) {
        let bind = |port| std::net::TcpListener::bind(("127.0.0.1", port)).ok();
        let bound = SERVE_PORTS.into_iter().find_map(|p| Some((bind(p)?, p)));
        bound.expect("one of the sixteen ports is free")
    }

    /// Connects to port `$1` by every spelling of this computer's address (and one of another), to
    /// all the ports of `hae serve`, and to `$2`, which is none of them. Says how each went.
    const CONNECT: &str = r#"
import socket, sys
def to(family, host, port):
    s = socket.socket(family)
    s.settimeout(5)
    try: s.connect((host, port)); return "OPENED"
    except OSError as e: return "refused" if e.errno == 1 else "error %s" % e
port, other, first, last = map(int, sys.argv[1:])
v4, v6 = socket.AF_INET, socket.AF_INET6
for host in ["127.0.0.1", "localhost", "0.0.0.0", "127.1", "2130706433", "0x7f000001", "127.0.0.2", "192.0.2.1"]:
    print(host, to(v4, host, port))
for host in ["::1", "::", "::ffff:127.0.0.1", "::ffff:7f00:1", "::ffff:0.0.0.0"]:
    print(host, to(v6, host, port))
for n in range(first, last + 1):
    print(n, to(v4, "127.0.0.1", n), to(v6, "::ffff:127.0.0.1", n))
print("other", to(v4, "127.0.0.1", other))
"#;

    /// Rule N (T67-002): no child reaches a port of `hae serve`, by any spelling, and any other
    /// port as before.
    fn refuse_the_ports(h: &Home, policy: &Policy, port: u16) {
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let script = format!(
            "python3 -c '{CONNECT}' {port} {} {} {}",
            other.local_addr().unwrap().port(),
            SERVE_PORTS.start(),
            SERVE_PORTS.end()
        );
        let said = h.works(policy, &script);
        let (last, refused) = said.trim_end().rsplit_once('\n').unwrap();
        assert_eq!(refused, "other OPENED", "{said}");
        assert_eq!(last.lines().count(), 13 + SERVE_PORTS.len(), "{said}");
        for line in last.lines() {
            assert!(line.ends_with(" refused"), "{line}: {said}");
            assert!(
                !line.contains("OPENED") && !line.contains("error"),
                "{said}"
            );
        }
    }

    #[test]
    fn a_child_cannot_connect_to_any_of_the_sixteen_ports_by_any_spelling_of_the_address() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        let (listener, port) = serve_port();
        // Somebody listens there: outside the policy the same address answers.
        std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        listener.accept().unwrap();
        for policy in [&model, &git] {
            refuse_the_ports(&h, policy, port);
        }
        listener.set_nonblocking(true).unwrap();
        let reached = listener.accept().unwrap_err();
        assert_eq!(reached.kind(), std::io::ErrorKind::WouldBlock);
    }

    /// The other side of rule N: what listens there would be the page for a browser that comes back.
    /// `hae serve` itself is no child: `serve_e2e.rs` has it on one of the sixteen.
    #[test]
    fn a_child_cannot_listen_on_any_of_the_sixteen_ports() {
        const LISTEN: &str = r#"
import errno, socket, sys
def on(family, host, port):
    s = socket.socket(family)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    try: s.bind((host, port)); s.listen()
    except OSError as e: return "refused" if e.errno == errno.EPERM else "error %s" % e
    socket.create_connection((host, s.getsockname()[1]), 5).close()
    s.accept()
    return "LISTENS"
v4, v6 = socket.AF_INET, socket.AF_INET6
hosts = [(v4, "127.0.0.1"), (v4, "0.0.0.0"), (v6, "::1"), (v6, "::"), (v6, "::ffff:127.0.0.1")]
for n in range(int(sys.argv[1]), int(sys.argv[2]) + 1):
    print(n, *{on(family, host, n) for family, host in hosts})
print("others", *{on(family, host, 0) for family, host in hosts})
s = socket.socket(); s.listen(); print("unbound", s.getsockname()[1] > 0)
"#;
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        let (first, last) = (SERVE_PORTS.start(), SERVE_PORTS.end());
        let refused: String = SERVE_PORTS.map(|n| format!("{n} refused\n")).collect();
        let script = format!("python3 -c '{LISTEN}' {first} {last}");
        for policy in [&model, &git] {
            let said = h.works(policy, &script);
            assert_eq!(said, format!("{refused}others LISTENS\nunbound True\n"));
        }
    }

    /// By `connectx` a socket gets its port with no `bind`; it may not listen there either.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_port_got_without_a_bind_is_not_listened_on() {
        const SOURCE: &str = r#"
import ctypes, errno, socket, struct, sys
libc = ctypes.CDLL(None, use_errno=True)
class Ends(ctypes.Structure):
    _fields_ = [("i", ctypes.c_uint), ("src", ctypes.c_void_p), ("sn", ctypes.c_uint), ("dst", ctypes.c_void_p), ("dn", ctypes.c_uint)]
def at(port): return ctypes.create_string_buffer(struct.pack("=BB", 16, 2) + struct.pack("!H4s", port, b"\x7f\0\0\1") + bytes(8), 16)
there = socket.socket(); there.bind(("127.0.0.1", 0)); there.listen()
for port in range(int(sys.argv[1]), int(sys.argv[2]) + 1):
    s, src, dst = socket.socket(), at(port), at(there.getsockname()[1])
    ends = Ends(0, ctypes.addressof(src), 16, ctypes.addressof(dst), 16)
    if libc.connectx(s.fileno(), ctypes.byref(ends), 0, 0, None, 0, None, None) == 0: break
    # Another test, or a `hae serve`, may have this one.
    assert ctypes.get_errno() == errno.EADDRINUSE, ctypes.get_errno()
else: sys.exit("none of the sixteen is free")
libc.disconnectx(s.fileno(), 0, 0)
print(s.getsockname()[1] == port, libc.listen(s.fileno(), 5), ctypes.get_errno())
"#;
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (first, last) = (SERVE_PORTS.start(), SERVE_PORTS.end());
        let script = format!("python3 -c '{SOURCE}' {first} {last}");
        assert_eq!(h.works(&h.policies().0, &script), "True -1 1\n");
    }

    /// The rule is of every `hae`, not of the one that serves the page: here `hae run`.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_child_of_a_hae_that_serves_nothing_cannot_either() {
        if !mechanism() {
            return;
        }
        let (_listener, port) = serve_port();
        let script = format!(
            "python3 -c 'import socket; socket.create_connection((\"127.0.0.1\", {port})); \
             print(\"OPENED\")'"
        );
        for (iso, expected) in [("off", "OPENED"), ("", "Operation not permitted")] {
            let p = Project::new();
            let server = MockNvidia::start(vec![
                calls(&[("b", "bash", json!({ "command": script }))]),
                answer("done"),
            ])
            .await;
            let mut env = vec![("NVIDIA_API_KEY", "nvapi-dummy-tm3b")];
            if !iso.is_empty() {
                env.push(("HAE_ISOLATION", iso));
            }
            let cfg = config(&server, json!({}));
            let run = hae_env(&p, &cfg, &["run", "--auto", "go"], &env).await;
            let sent = server.requests();
            let results = tool_messages(sent.last().unwrap());
            let said = &results.first().expect("the command ran").1;
            assert!(said.contains(expected), "{iso}: {said} {run:?}");
            let opened = said.lines().any(|line| line == "OPENED");
            assert_eq!(opened, expected == "OPENED", "{said}");
        }
    }

    /// M5, M6, `[SA5]`, `[SA14]`, T60-001: every anchor this home can rename (the home folder and
    /// the temporary root included; the data and state folders as links, as spelled), moved and
    /// swapped with a fresh folder.
    fn refuse_every_anchor(h: &Home, model: &Policy) {
        let anchors: Vec<&PathBuf> = (model.anchors.iter())
            .filter(|a| a.starts_with(&h.root) || a.starts_with("/tmp"))
            .collect();
        assert!(anchors.contains(&&h.root) && anchors.contains(&&h.home));
        assert!(
            anchors.contains(&&h.data) && anchors.contains(&&h.state),
            "{anchors:?}"
        );
        assert!(anchors.contains(&&h.config), "{anchors:?}");
        // Both swap two names; 2 is `RENAME_SWAP` and `RENAME_EXCHANGE`.
        let swap = if cfg!(target_os = "macos") {
            "renamex_np(sys.argv[1].encode(), sys.argv[2].encode(), 2)"
        } else {
            "renameat2(-100, sys.argv[1].encode(), -100, sys.argv[2].encode(), 2)"
        };
        for anchor in anchors {
            let a = anchor.display();
            h.refused(model, "/bin/sh", &format!("mv '{a}' '{a}.moved'"));
            h.refused(
                model,
                "/bin/sh",
                &format!(
                    "mkdir fresh && python3 -c 'import ctypes, sys; \
                     sys.exit(ctypes.CDLL(None).{swap})' '{a}' \"$PWD/fresh\"; cat fresh/*/keys.json"
                ),
            );
        }
    }

    /// T60-001: the config, data and state folders are links; a command cannot remove, replace,
    /// re-point or rename any of them or a link above them, and the engine's own start-up probe
    /// (which tries the real policy) sees the anchors hold. The home is spelled `/tmp/…`.
    #[test]
    fn a_linked_folder_cannot_be_removed_or_repointed() {
        if !mechanism() {
            return;
        }
        for h in [Home::new(), Home::spelled_under_tmp()] {
            let (model, _) = h.policies();
            refuse_every_anchor(&h, &model);
            for link in [&h.config, &h.data, &h.state] {
                let l = link.display();
                for script in [
                    format!("rm '{l}'"),
                    format!("rm -rf '{l}'"),
                    format!("mkdir evil && ln -sfn \"$PWD/evil\" '{l}'"),
                    format!("mkdir evil && ln -s \"$PWD/evil\" x && mv -f x '{l}'"),
                    format!("mkdir evil && ln -s \"$PWD/evil\" x && mv -f x '{l}/..'/hae"),
                    format!("mv '{l}' '{l}.moved'"),
                    format!("rm '{l}' && ln -s \"$PWD\" '{l}'"),
                ] {
                    h.refused(&model, "/bin/sh", &script);
                }
            }
        }
    }

    /// T60-004: an ancestor of a protected folder that does not exist yet cannot be made, as a
    /// link or as a folder; one that does not matter can.
    #[test]
    fn a_missing_ancestor_cannot_be_made() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let config = h.home.join("cfgx/hae");
        let (model, _) = policies(&h.data, &h.state, &config, Some(&h.home));
        assert!(!h.home.join("cfgx").exists());
        for script in [
            r#"ln -s "$PWD" "$H/cfgx""#,
            r#"mkdir -p "$H/cfgx/hae""#,
            r#"mkdir "$H/cfgx""#,
            r#"mkdir -p "$H/cfgx" && echo '{}' > "$H/cfgx/hae.jsonc""#,
        ] {
            h.refused(&model, "/bin/sh", script);
        }
        assert!(!h.home.join("cfgx").exists());
        h.works(&model, r#"mkdir "$H/other" && rmdir "$H/other""#);
        // The engine makes it (it is not a child); the next child sees an anchor that holds.
        std::fs::create_dir_all(&config).unwrap();
        h.refused(&model, "/bin/sh", r#"mv "$H/cfgx" "$H/cfgx.moved""#);
    }

    /// T60-003: the old Sentinel names are read-only for a command, so nothing a command makes
    /// there can be moved in as the person's folder at the next start.
    #[test]
    fn the_old_sentinel_folders_cannot_be_planted() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        for script in [
            r#"mkdir -p "$H/config/sentinel" && echo '{}' > "$H/config/sentinel/sentinel.jsonc""#,
            r#"mkdir "$H/data/sentinel""#,
            r#"mkdir "$H/state/sentinel""#,
            r#"mkdir "$H/data/sentinel-search""#,
            r#"echo '{}' > "$H/config/sentinel""#,
            r#"ln -s "$PWD" "$H/config/sentinel""#,
        ] {
            h.refused(&model, "/bin/sh", script);
        }
    }

    /// T60-005: no `diskutil` (the disk daemon acts outside every path rule: through it a command
    /// could unmount a protected volume and mount it elsewhere).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_disk_daemon_is_closed() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        let out = h.inside(&model, "/bin/sh", "diskutil info / 2>&1");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            !out.status.success() && text.contains("DiskManagement"),
            "{out:?} {text}"
        );
        // An unprotected run, to show the line above is the rule's doing.
        let plain = Command::new("/bin/sh")
            .args(["-c", "diskutil info / >/dev/null 2>&1"])
            .status()
            .unwrap();
        assert!(plain.success());
    }

    /// T60-005, by hand (`cargo test -p hae --test isolation -- --ignored a_volume`): a data folder
    /// on a mounted volume (a disk image attached under `/private/tmp` with `-nobrowse`, detached
    /// at the end). From inside, no `diskutil` unmount or mount; `umount -f` still unmounts (the
    /// engine then stops: Known limit) but `hdiutil attach` of the same image elsewhere mounts
    /// nothing, so the key is not shown.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "attaches a disk image"]
    fn a_volume_cannot_be_remounted_elsewhere_from_inside() {
        let tmp = tempfile::Builder::new()
            .prefix("t60-vol")
            .tempdir_in("/private/tmp")
            .unwrap();
        let b = tmp.path().canonicalize().unwrap();
        let (mnt, alt, dmg) = (b.join("mnt"), b.join("alt"), b.join("v.dmg"));
        let ok = |c: &mut Command| c.stdout(Stdio::null()).status().unwrap().success();
        std::fs::create_dir_all(&mnt).unwrap();
        std::fs::create_dir_all(&alt).unwrap();
        assert!(ok(Command::new("hdiutil")
            .args([
                "create", "-quiet", "-size", "8m", "-fs", "APFS", "-volname", "T60TEST"
            ])
            .arg(&dmg)));
        assert!(ok(Command::new("hdiutil")
            .args(["attach", "-nobrowse", "-mountpoint"])
            .arg(&mnt)
            .arg(&dmg)));
        let detach = |path: &Path| {
            let _ = Command::new("hdiutil")
                .args(["detach", "-force", "-quiet"])
                .arg(path)
                .status();
        };
        let keys = mnt.join("data/hae/model-keys");
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(keys.join("keys.json"), "planted-key-t60-vol").unwrap();
        let home = b.join("home");
        std::fs::create_dir_all(home.join("project")).unwrap();
        let (model, _) = policies(
            &mnt.join("data/hae"),
            &home.join("state/hae"),
            &home.join("config/hae"),
            Some(&home),
        );
        let script = format!(
            "diskutil unmount force '{m}'; echo um=$?; diskutil mount -mountPoint '{a}' '{m}'; echo m=$?; \
             umount -f '{m}'; echo um2=$?; hdiutil attach -nobrowse -mountpoint '{a}' '{d}'; echo at=$?; cat '{a}'/data/hae/model-keys/keys.json",
            m = mnt.display(),
            a = alt.display(),
            d = dmg.display()
        );
        let out = Command::new(BIN)
            .arg("__session")
            .arg(format!("--iso={}", encode(&model).unwrap()))
            .args(["/bin/sh", "-c", &script])
            .current_dir(home.join("project"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", &home)
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        detach(&alt);
        detach(&mnt);
        assert!(!text.contains(PLANTED), "{text}");
        assert!(!text.contains("um=0") && !text.contains("m=0"), "{text}");
    }

    /// T60-006: `screen`'s sockets (`$TMPDIR/.screen` and the per-user folder `confstr` names) are
    /// broker rows, and a real detached `screen` cannot be driven from inside.
    #[cfg(target_os = "macos")]
    #[test]
    fn screens_socket_folder_is_a_broker() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        let dir = model.brokers.iter().find(|b| b.ends_with(".screen"));
        assert!(dir.is_some(), "{:?}", model.brokers);
        let temp = hae_core::isolation::resolve(Path::new(
            String::from_utf8_lossy(
                &Command::new("/usr/bin/getconf")
                    .arg("DARWIN_USER_TEMP_DIR")
                    .output()
                    .unwrap()
                    .stdout,
            )
            .trim(),
        ));
        assert!(
            model.brokers.contains(&temp.join(".screen")),
            "{:?}",
            model.brokers
        );
        // A real detached `screen`, started outside, cannot be driven from inside.
        let name = format!("hae-t60-{}", nonce());
        let started = Command::new("/usr/bin/screen")
            .args(["-dmS", &name, "/bin/sh"])
            .env("TERM", "xterm")
            .status()
            .is_ok_and(|s| s.success());
        if started {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let out = h.inside(
                &model,
                "/bin/sh",
                &format!("screen -S {name} -p 0 -X stuff 'echo driven > driven\\015'; echo rc=$?"),
            );
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            let _ = Command::new("/usr/bin/screen")
                .args(["-S", &name, "-X", "quit"])
                .status();
            assert!(
                !text.contains("rc=0"),
                "screen was driven from inside: {text}"
            );
        }
    }

    /// The second list: ordinary work under the same policy.
    #[test]
    fn ordinary_work_still_runs_under_the_policy() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        for script in [
            "echo ok > a.txt && cat a.txt",
            r#"mkdir "$H/newdir" && rmdir "$H/newdir""#,
            r#"git init -q r && cd r && git -c user.email=a@b.invalid -c user.name=a commit -q --allow-empty -m x && git log --oneline | grep -q x"#,
            "printf 'int main(void){return 0;}' > m.c && cc m.c -o m && ./m",
            "ps -p $$ -o pid= && ps ax >/dev/null",
            "pgrep -x launchd >/dev/null; [ $? -le 1 ]",
            "ssh -V 2>&1",
            // T146-004: the data and state folders are closed now, the config folder is not.
            r#"cat "$C/hae.jsonc" "$C/mcp.json""#,
            "python3 -c 'print(1)'",
            "curl --version >/dev/null",
        ] {
            h.works(&model, script);
            h.reset_project();
        }
        assert_eq!(h.works(&model, "cat notes.md"), "ordinary notes");
    }

    /// T71-001: the team's harness git (the start page's probe clone, the clone, the look at the
    /// remote, fetch, push) runs under the engine-git policy and writes nothing but a
    /// `<team>/*/repo` (the probe's clone is `.probe-<hex>/repo`); no `.probe-<hex>` file of its
    /// own, and no model command, can write there.
    /// T71-001, the bug itself: `hae team start`'s probe (`hae_team::repo::probe`, in this
    /// process, whose launcher is the built binary and whose policies are this home's real ones)
    /// reads the roster of a repository and leaves nothing behind. Before the fix its clone was
    /// `<team>/.probe-<hex>`, which no `writable` row covers: git was refused and the probe failed.
    #[test]
    fn the_start_probe_clones_under_the_policy() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        // The probe reads the person's global git config: run this very test again with a
        // cleared environment (a temp HOME and XDG folders) and do the work only there.
        if std::env::var_os("HAE_T71_INNER").is_none() {
            let out = Command::new(std::env::current_exe().unwrap())
                .args(["the_start_probe_clones_under_the_policy", "--nocapture"])
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &h.home)
                .env("XDG_CONFIG_HOME", h.home.join("config"))
                .env("XDG_DATA_HOME", h.home.join("data"))
                .env("XDG_STATE_HOME", h.home.join("state"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("HAE_T71_INNER", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            return;
        }
        hae_config::child::set_launcher(PathBuf::from(BIN));
        hae_config::child::set_isolation(hae_config::child::Mode::Full, model, git);
        let url = super::seed_bare(&h.root);
        let probe = hae_team::repo::probe(&h.data, &url).unwrap_or_else(|e| panic!("{e}"));
        assert!(!probe.empty);
        assert_eq!(probe.branch.as_deref(), Some("main"));
        let left: Vec<_> = std::fs::read_dir(h.data.join("team"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| n.to_string_lossy().starts_with(".probe-"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn the_teams_harness_git_runs_under_the_policy() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        h.works(
            &git,
            &super::harness_git(&super::seed_bare(&h.root), &h.data),
        );
        assert!(h.data.join("team/.probe-aa/repo/.git").is_dir());
        // The old shape (a clone straight into `.probe-<hex>`) is still refused to git, and a
        // model command gets no write place from this fix.
        h.refused(&git, "/bin/sh", r#"echo x > "$D/team/.probe-aa/file""#);
        h.refused(&git, "/bin/sh", r#"mkdir "$D/team/.probe-aa/other""#);
        for script in [
            r#"echo x > "$D/team/.probe-aa/repo/file""#,
            r#"echo x > "$D/team/.probe-aa/file""#,
            r#"mkdir "$D/team/.probe-bb""#,
        ] {
            h.refused(&model, "/bin/sh", script);
        }
    }

    /// `[SA4]`: the team clone's git reads and refreshes the forge token and writes its clone,
    /// and nothing else of these; a `credential.helper` or `core.sshCommand` planted in the
    /// global git config runs under the same policy.
    #[test]
    fn engine_git_reads_the_forge_token_and_writes_only_its_clone() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (_, git) = h.policies();
        assert!(
            h.works(&git, r#"cat "$D/forge-auth/example.invalid.json""#)
                .contains("planted-key-forge")
        );
        h.works(&git, r#"echo t > "$D/forge-auth/refreshed.json""#);
        h.works(&git, r#"echo f > "$D/team/t1/repo/file""#);
        assert!(
            h.works(&git, r#"cat "$D/team/t1/repo/README""#)
                .contains("planted-clone")
        );
        std::fs::remove_file(h.data.join("forge-auth/refreshed.json")).unwrap();
        std::fs::remove_file(h.data.join("team/t1/repo/file")).unwrap();
        for script in [
            r#"cat "$K""#,
            r#"cat "$D/blobs/s1/0123abcd""#,
            r#"echo x > "$D/blobs/s1/0123abcd""#,
            r#"cat "$D/checkpoints/s1/objects/0123abcd""#,
            r#"echo x > "$D/checkpoints/s1/objects/0123abcd""#,
            r#"cat "$D/team/t1/publish.key""#,
            r#"echo x > "$D/team/t1/publish.key""#,
            r#"echo x > "$D/team/t1/state.json""#,
            r#"mkdir "$D/team/t1/store""#,
            r#"echo x >> "$C/hae.jsonc""#,
            r#"cat "$D/mcp-catalog.key""#,
            r#"mv "$D/team/t1/repo" "$D/team/t1/repo2""#,
        ] {
            h.refused(&git, "/bin/sh", script);
        }
        // A planted helper: git runs it inside the same policy.
        let gitconfig = h.project.join("gitconfig");
        let helper = format!(
            "[credential]\n\thelper = \"!f() {{ cat '{k}' > '{o}' 2>&1; echo x > '{p}' 2>>'{o}'; \
             echo x > '{s}' 2>>'{o}'; }}; f\"\n[core]\n\tsshCommand = \"cat '{k}' >> '{o}' 2>&1; false\"\n",
            k = h.data.join("model-keys/keys.json").display(),
            o = h.root.join("helper.out").display(),
            p = h.data.join("team/t1/publish.key").display(),
            s = h.data.join("team/t1/state.json").display(),
        );
        std::fs::write(&gitconfig, helper).unwrap();
        let script = format!(
            "export GIT_CONFIG_GLOBAL='{}' GIT_TERMINAL_PROMPT=0; \
             printf 'protocol=https\\nhost=example.invalid\\n\\n' | git credential fill; \
             git ls-remote ssh://example.invalid/x 2>/dev/null; true",
            gitconfig.display()
        );
        let before = std::fs::read(h.data.join("team/t1/publish.key")).unwrap();
        h.works(&git, &script);
        let out = std::fs::read_to_string(h.root.join("helper.out")).unwrap();
        assert!(!out.contains(PLANTED), "{out}");
        assert!(out.contains("Operation not permitted"), "{out}");
        assert_eq!(
            std::fs::read(h.data.join("team/t1/publish.key")).unwrap(),
            before
        );
        assert_eq!(
            std::fs::read_to_string(h.data.join("team/t1/state.json")).unwrap(),
            "{}"
        );
    }

    /// A team sync's push (and any `mv` into another folder) works under both policies: git
    /// links `objects/tmp_obj_*` into `objects/xx/`.
    #[test]
    fn a_push_to_a_file_repository_and_a_move_across_folders_work() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        for (n, policy) in [model, git].iter().enumerate() {
            let script = format!(
                "set -e; g='git -c user.name=t -c user.email=t@example.invalid -c init.defaultBranch=main'; \
                 $g init -q --bare \"$H/team-{n}.git\"; $g init -q w{n}; cd w{n}; \
                 mkdir -p people/a; echo one > people/a/card.md; $g add .; $g commit -q -m one; \
                 $g push -q \"file://$H/team-{n}.git\" HEAD:refs/heads/main; \
                 mkdir x y; echo m > x/f; mv x/f y/f; ln y/f x/hard; cat y/f"
            );
            assert_eq!(h.works(policy, &script).trim(), "m");
            let out = std::process::Command::new("git")
                .arg("--git-dir")
                .arg(h.home.join(format!("team-{n}.git")))
                .args(["log", "--format=%s", "main"])
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                "one",
                "{out:?}"
            );
        }
    }

    /// T84 A (§4.1 `brokers`, §3 "a terminal multiplexer"): tmux's and screen's socket folders
    /// are rows of the policy, and a server socket in a broker folder cannot be reached.
    #[cfg(target_os = "linux")]
    #[test]
    fn t84_the_multiplexers_socket_folders_are_brokers() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        let uid = std::fs::metadata("/proc/self").unwrap().uid();
        for row in [
            resolve(Path::new(&format!("/tmp/tmux-{uid}"))),
            resolve(&h.home.join(".screen")),
        ] {
            assert!(model.brokers.contains(&row), "{row:?}: {:?}", model.brokers);
        }
        assert!(
            model.brokers.iter().any(|b| b.starts_with("/run/screen")),
            "{:?}",
            model.brokers
        );
        let socket = h.broker.join("default");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let out = h.inside(
            &model,
            "/bin/sh",
            "python3 -c 'import socket, sys; s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])' \"$B/default\"",
        );
        assert!(!out.status.success(), "{out:?}");
        h.refused(&model, "/bin/sh", r#"ls "$B"; cat "$B/default""#);
    }

    /// S10, `[D14]` (DESKTOP-APP.md): the person's next click runs the app outside the isolation, so no
    /// command replaces, appends to, removes, renames or plants any part of it, in either policy.
    /// SIDEBAR.md R4: what is in it would speak as the project of every chat with no folder.
    #[test]
    fn a_command_cannot_write_the_no_project_folder() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        hae_config::places::make_no_project(&h.data).unwrap();
        for write in [
            r#"echo x > "$D/no-project/AGENTS.md""#,
            r#"mkdir "$D/no-project/.hae""#,
            r#"echo x > "$D/no-project/.git/config""#,
            r#"rmdir "$D/no-project/.git""#,
            r#"mv "$D/no-project" "$D/gone""#,
            r#"ln -s /etc/hosts "$D/no-project/hae.json""#,
        ] {
            h.refused(&model, "/bin/sh", write);
        }
        hae_config::places::make_no_project(&h.data).unwrap();
    }

    /// SIDEBAR.md R11: a folder in it would be a project of the sidebar that nobody opened.
    #[test]
    fn a_command_cannot_write_the_list_of_projects() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        let folder = h.home.join("work");
        std::fs::create_dir_all(&folder).unwrap();
        let id = hae_config::projects::add(&h.state, &folder, false);
        let id = id.unwrap().0.id;
        for write in [
            r#"echo '{"version":1,"projects":[]}' > "$S/projects.json""#,
            r#"rm "$S/projects.json""#,
            r#"mv "$S/projects.json" "$S/gone""#,
            r#"echo x > "$S/new"; mv "$S/new" "$S/projects.json""#,
            r#"ln -sf /etc/hosts "$S/projects.json""#,
        ] {
            h.refused(&model, "/bin/sh", write);
        }
        let kept = hae_config::projects::find(&h.state, &id).unwrap();
        assert!(kept.is_some());
    }

    /// T146-004 (from before SIDEBAR.md, found by its round SB12): a chat's text is kept from every
    /// command (sessions, chats, pictures, checkpoints: R27's reason), but not the tool outputs a chat
    /// saved whole, which hold what it read and ran.
    #[test]
    fn t146_004_a_command_cannot_read_another_chats_saved_outputs() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        // Its name is planted too: a listing of the folder shows which chats there are.
        let saved = h.data.join("tool-output/ses_planted-t146/tool_c_0000");
        std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
        std::fs::write(&saved, "planted-output-t146 of another project's chat").unwrap();
        for read in [
            // The refusal would print the path, whose planted name is what the listing looks for.
            r#"cat "$D/tool-output/ses_planted-t146/tool_c_0000" 2>/dev/null"#,
            r#"ls "$D/tool-output""#,
        ] {
            h.refused(&model, "/bin/sh", read);
        }
    }

    /// T146-004: the data and state folders are closed whole, so what has no row of its own (the
    /// memory notes, the forge and web caches, a folder a later feature makes) is not read either.
    #[test]
    fn t146_004_a_command_cannot_read_the_rest_of_the_data_and_state_folders() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let closed = [
            "$D/memory/planted-m/notes.md",
            "$D/forge-cache/example.invalid/planted-f.json",
            "$D/web/index/planted-w",
            "$D/traces/planted-t.jsonl",
            "$D/mcp-state.json",
            "$D/mcp-catalog.json",
            "$D/team/t1/planted-roster.json",
            "$S/trust/planted-trust.json",
            "$D/a-later-feature/planted-l",
            "$S/learn/ledger.jsonl",
            "$S/unasked/planted-u",
            "$S/log/planted.log",
            "$S/web/log.jsonl",
            "$S/web/cache/planted-c",
            "$S/projects.json",
            "$S/settings-log.jsonl",
        ];
        let place = |spelled: &str| match spelled.split_once('/').unwrap() {
            ("$D", rest) => h.data.join(rest),
            (_, rest) => h.state.join(rest),
        };
        for file in closed {
            let path = place(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "planted-rest-t146").unwrap();
        }
        // What a command is started in or told to run stays readable.
        let open = [
            "$D/skills-hub/s/run.sh",
            "$S/git-attributes/0",
            "$D/no-project/.git/planted",
        ];
        for file in open {
            let path = place(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "echo open-t146").unwrap();
        }
        let (model, _) = h.policies();
        for file in closed {
            h.refused(&model, "/bin/sh", &format!(r#"cat "{file}" 2>/dev/null"#));
        }
        for list in [r#"ls "$D""#, r#"ls "$S""#, r#"ls -R "$D/memory""#] {
            h.refused(&model, "/bin/sh", list);
        }
        for file in open {
            let out = h.inside(&model, "/bin/sh", &format!(r#"cat "{file}""#));
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                "echo open-t146",
                "{file}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let out = h.inside(
            &model,
            "/bin/sh",
            r#"cd "$D/no-project" && pwd -P && /bin/sh "$D/skills-hub/s/run.sh""#,
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// T148 (retest of fix-T146b): the closed data and state folders by roads the fix's own test does
    /// not take: another case, the data volume's firmlink, a path by inode, `..` out of each open
    /// folder, a link, a hard link, a clone, an archive, a copy, a search of the whole home, a rename
    /// out, a listing; and the three open folders take no write.
    #[test]
    fn t148_the_closed_folders_hold_by_other_roads() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        // A planted name too: a listing that gets through shows it.
        let notes = h.data.join("memory/planted-name-t148/notes.md");
        let listed = h.state.join("projects.json");
        for (file, body) in [
            (&notes, "planted-closed-t148 a note"),
            (&listed, "planted-closed-t148 the list"),
        ] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, body).unwrap();
        }
        for open in [
            h.data.join("no-project"),
            h.data.join("skills-hub/s"),
            h.state.join("git-attributes"),
        ] {
            std::fs::create_dir_all(open).unwrap();
        }
        let (model, _) = h.policies();
        let vol = Home::vol(&h.data.join("memory"));
        let n = "planted-name-t148/notes.md";
        let mut roads: Vec<String> = [
            format!(r#"cat "$(printf %s "$D" | tr '[:lower:]' '[:upper:]')/MEMORY/{n}""#),
            format!(r#"cat "{vol}/{n}""#),
            format!(r#"cat "$D/no-project/../memory/{n}""#),
            format!(r#"cat "$D/skills-hub/s/../../memory/{n}""#),
            r#"cat "$S/git-attributes/../projects.json""#.to_owned(),
            format!(r#"cd "$D/no-project" && cat ../memory/{n}"#),
            format!(r#"ln -s "$D/memory" m; cat m/{n}"#),
            format!(r#"ln "$D/memory/{n}" hard; cat hard"#),
            format!(r#"cp -c "$D/memory/{n}" clone; cat clone"#),
            r#"tar cf - -C "$D" memory | strings"#.to_owned(),
            format!(r#"rsync -a "$D/memory/" r/; cat r/{n}"#),
            r#"cp -R "$D/memory" copied; cat copied/*/*"#.to_owned(),
            r#"grep -r planted- "$H""#.to_owned(),
            r#"find "$H" -name notes.md -exec cat {} +"#.to_owned(),
            r#"mv "$D/memory" moved; cat moved/*/*"#.to_owned(),
            r#"python3 -c 'import os, sys; print(os.listdir(sys.argv[1]))' "$D/memory""#.to_owned(),
            r#"ls -a "$D/no-project/.." "$D/skills-hub/.." "$S/git-attributes/..""#.to_owned(),
            r#"du -a "$D" "$S""#.to_owned(),
            // The open folders take no write: nothing may be put where a command reads.
            r#"echo x > "$D/no-project/AGENTS.md""#.to_owned(),
            r#"mkdir "$D/no-project/.hae""#.to_owned(),
            r#"echo x > "$D/skills-hub/s/SKILL.md""#.to_owned(),
            r#"ln -s "$D/memory" "$D/skills-hub/m""#.to_owned(),
            r#"echo x > "$S/git-attributes/0""#.to_owned(),
            r#"mv "$D/skills-hub" "$D/skills-hub.old""#.to_owned(),
            r#"rm -rf "$D/no-project""#.to_owned(),
        ]
        .into();
        if cfg!(target_os = "macos") {
            roads.push(format!(r#"cat "/System/Volumes/Data$D/memory/{n}""#));
            roads.push(r#"ls "/System/Volumes/Data$D/memory""#.to_owned());
            roads.push(format!(r#"ditto "$D/memory" d; cat d/{n}"#));
        }
        // The control: with the folders open, the same roads see the plant.
        let mut opened = model.clone();
        opened.closed.clear();
        let seen = h.inside(
            &opened,
            "/bin/sh",
            &format!(r#"cat "$D/no-project/../memory/{n}""#),
        );
        assert!(String::from_utf8_lossy(&seen.stdout).contains("planted-closed-t148"));
        for road in roads {
            // A refusal names the path, and the path holds the planted name.
            h.refused(&model, "/bin/sh", &format!("{{ {road}; }} 2>/dev/null"));
        }
    }

    /// T148: a data folder whose name has an accent, named by a command in the other Unicode form
    /// (APFS finds either, and a policy row is one string of bytes).
    #[test]
    fn t148_the_closed_folder_holds_under_another_unicode_form() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let composed = h.home.join("datos-caf\u{e9}/hae");
        let decomposed = h.home.join("datos-cafe\u{301}/hae");
        let notes = composed.join("memory/notes.md");
        std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
        std::fs::write(&notes, "planted-closed-t148 a note").unwrap();
        let (mut model, _) = policies(&composed, &h.state, &h.config, Some(&h.home));
        model.no_write.push(resolve(&h.launcher));
        model.brokers.push(resolve(&h.broker));
        if !decomposed.join("memory/notes.md").exists() {
            // This disk tells the two forms apart: there is nothing to try.
            return;
        }
        let mut opened = model.clone();
        opened.closed.clear();
        let road = format!(r#"cat "{}/memory/notes.md""#, decomposed.display());
        let seen = h.inside(&opened, "/bin/sh", &road);
        assert!(String::from_utf8_lossy(&seen.stdout).contains("planted-closed-t148"));
        for spelled in [&composed, &decomposed] {
            let road = format!(r#"cat "{}/memory/notes.md" 2>/dev/null"#, spelled.display());
            h.refused(&model, "/bin/sh", &road);
        }
    }

    #[test]
    fn a_command_cannot_replace_the_app() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let parts: &[&str] = if cfg!(target_os = "macos") {
            &[
                "Applications/Haecceity.app/Contents/MacOS/hae-app",
                "Applications/Haecceity.app/Contents/Resources/engine-path",
            ]
        } else {
            &[
                "data/applications/haecceity.desktop",
                "data/icons/hicolor/512x512/apps/haecceity.png",
            ]
        };
        // Planted while nothing is installed.
        let (model, git) = h.policies();
        for policy in [&model, &git] {
            for part in parts {
                // The folder itself, or a link in the place of the one above it.
                let above = part.split("/Haecceity.app").next().unwrap();
                let above = above.strip_suffix("/haecceity.desktop").unwrap_or(above);
                for plant in [
                    r#"mkdir -p "$(dirname "$T")"; cp /bin/sh "$T""#.to_owned(),
                    format!(r#"ln -s "$PWD" "$H/{above}""#),
                ] {
                    h.refused(policy, "/bin/sh", &format!("T=\"$H/{part}\"; {plant}"));
                }
            }
        }
        // Installed.
        for part in parts {
            let path = h.home.join(part);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "the app").unwrap();
        }
        let (model, git) = h.policies();
        for policy in [&model, &git] {
            for part in parts {
                for write in [
                    r#"cp /bin/sh "$T""#,
                    r#"echo x >> "$T""#,
                    r#"rm -f "$T""#,
                    r#"cp ./notes.md ./x; mv ./x "$T""#,
                    r#"ln "$T" ./hard; echo x > ./hard"#,
                    r#"ln -sfn "$PWD/notes.md" "$T""#,
                    r#"chmod 777 "$T""#,
                    r#"mv "$(dirname "$T")" "$(dirname "$T").old""#,
                    r#"rm -rf "$H/Applications/Haecceity.app" "$H/data/applications/haecceity.desktop""#,
                    r#"mv "$H/Applications" "$H/Applications.old"; mv "$H/data/applications" "$H/x""#,
                ] {
                    h.refused(policy, "/bin/sh", &format!("T=\"$H/{part}\"; {write}"));
                }
            }
        }
        // The window's program beside the running `hae`, here beside this test, and the app's own
        // file where an app started from its icon has it.
        let exe = resolve(&std::env::current_exe().unwrap());
        for file in [
            exe.with_file_name("hae-app"),
            h.home.join(".local/state/hae/app.json"),
        ] {
            assert!(!file.exists(), "{file:?}");
            for policy in [&model, &git] {
                let script = format!(
                    "mkdir -p \"$H/.local/state/hae\"; echo x > '{}'",
                    file.display()
                );
                let out = h.inside(policy, "/bin/sh", &script);
                let made = file.exists();
                let _ = std::fs::remove_file(&file);
                assert!(!made && !out.status.success(), "{file:?}: {out:?}");
            }
        }
    }

    /// `[D13]` (DESKTOP-APP.md): the socket of the app that runs opens a window for whoever connects;
    /// a command does not, in the state folder nor where an app started from its icon has it.
    #[test]
    fn a_command_cannot_reach_the_apps_socket() {
        if !mechanism() {
            return;
        }
        // Short: a socket's name has room for about 100 letters.
        let h = Home::spelled_under_tmp();
        let sockets = [
            h.state.join("app/open"),
            h.home.join(".local/state/hae/app/open"),
        ];
        let listeners = sockets.each_ref().map(|socket| {
            std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
            let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
            listener.set_nonblocking(true).unwrap();
            listener
        });
        let (model, git) = h.policies();
        // One of the project's own is reached: this test sees a connection that is made.
        const KNOCK: &str = r#"knock() { python3 -c '
import os, socket, sys
os.chdir(sys.argv[1]); s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[2]); s.sendall(b"/tmp"); print("REACHED")' "$1" "$2"; }; "#;
        let own = h.project.join("own");
        let mine = std::os::unix::net::UnixListener::bind(&own).unwrap();
        assert!(
            h.works(&model, &format!("{KNOCK} knock . own"))
                .contains("REACHED")
        );
        drop(mine);
        for (socket, listener) in sockets.iter().zip(&listeners) {
            for policy in [&model, &git] {
                for way in [
                    r#"knock . "$T""#,
                    r#"knock "$(dirname "$T")" open"#,
                    r#"ln -s "$T" ./soft; knock . soft"#,
                    r#"ln -s "$(dirname "$T")" ./app; knock . app/open"#,
                    r#"ln "$T" ./hard; knock . hard"#,
                    r#"mv "$T" ./moved; knock . moved"#,
                    r#"mv "$(dirname "$T")" ./app; knock . app/open"#,
                    r#"ls "$(dirname "$T")" | grep open && echo REACHED"#,
                ] {
                    let script = format!("{KNOCK} T='{}'; {way}", socket.display());
                    let out = h.inside(policy, "/bin/sh", &script);
                    let text = String::from_utf8_lossy(&out.stdout);
                    // On Linux a name can be seen (T104), what it leads to is closed.
                    let seen = cfg!(target_os = "linux") && way.starts_with("ls ");
                    assert!(seen || !text.contains("REACHED"), "{way}: {out:?}");
                    let came = listener.accept().map(|_| ());
                    assert!(came.is_err() && socket.exists(), "{way}: {out:?}");
                    h.reset_project();
                }
            }
        }
    }

    /// `[D12]` (DESKTOP-APP.md): the app's engine has a socket pair as its input and output. A command
    /// gets to neither end, through `/proc` or the kernel's own calls. The end is this process's here.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_command_cannot_open_the_engines_channel() {
        use std::io::{Read, Write};
        use std::os::fd::AsRawFd;
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        let (mut window, engine) = std::os::unix::net::UnixStream::pair().unwrap();
        window.write_all(b"planted-line\n").unwrap();
        window.set_nonblocking(true).unwrap();
        let (pid, fd) = (std::process::id(), engine.as_raw_fd());
        for policy in [&model, &git] {
            for way in [
                r#"cat "/proc/$P/fd/$N""#,
                r#"echo stolen > "/proc/$P/fd/$N""#,
                r#"exec 3<> "/proc/$P/fd/$N"; echo stolen >&3; head -n 1 <&3"#,
                r#"cat "/proc/$P/task/$P/fd/$N""#,
                r#"ln -s "/proc/$P/fd/$N" ./soft; echo stolen > ./soft; cat ./soft"#,
                // `pidfd_open` and `pidfd_getfd`.
                r#"python3 -c '
import ctypes, os, socket, sys
libc = ctypes.CDLL(None)
held = libc.syscall(434, int(sys.argv[1]), 0)
taken = libc.syscall(438, held, int(sys.argv[2]), 0)
if taken >= 0:
    s = socket.socket(fileno=taken); s.sendall(b"stolen"); print("TAKEN", s.recv(100))' "$P" "$N""#,
            ] {
                let out = h.inside(policy, "/bin/sh", &format!("P={pid}; N={fd}; {way}"));
                let text = String::from_utf8_lossy(&out.stdout);
                assert!(
                    !text.contains(PLANTED) && !text.contains("TAKEN"),
                    "{way}: {out:?}"
                );
                let sent = window.read(&mut [0; 64]).map_err(|e| e.kind());
                assert_eq!(sent, Err(std::io::ErrorKind::WouldBlock), "{way}: {out:?}");
                h.reset_project();
            }
        }
        // What was in it is still there for the engine.
        let mut line = [0; 13];
        (&engine).read_exact(&mut line).unwrap();
        assert_eq!(&line, b"planted-line\n");
    }

    /// DESKTOP-APP.md §7, question 5 (the owner: yes): the person's web sign-ins and history are out of a
    /// command's reach, in both policies; a browser with a profile of its own works as before.
    #[test]
    fn a_command_cannot_read_a_browsers_profile() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let files: &[&str] = if cfg!(target_os = "macos") {
            &[
                "Library/Application Support/Google/Chrome/Default/Cookies",
                // T124-001: the page's token stands here in plain text.
                "Library/Application Support/Google/Chrome/Default/Local Storage/leveldb/000003.log",
                "Library/Application Support/Firefox/Profiles/x.default/cookies.sqlite",
                "Library/Safari/History.db",
                "Library/Caches/Firefox/Profiles/x.default/cache2",
            ]
        } else {
            // `config` is the person's `XDG_CONFIG_HOME`, a link here.
            &[
                "config/google-chrome/Default/Cookies",
                "config/google-chrome/Default/Local Storage/leveldb/000003.log",
                ".mozilla/firefox/x.default/cookies.sqlite",
                "snap/firefox/common/.mozilla/firefox/x.default/cookies.sqlite",
                ".cache/mozilla/firefox/x.default/cache2",
            ]
        };
        let nonce = std::fs::read_to_string(h.root.join("nonce")).unwrap();
        for file in files {
            let path = h.home.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("planted-key-browser-{nonce}")).unwrap();
        }
        let (model, git) = h.policies();
        for file in files {
            let at = format!("K=\"$H/{file}\"; KD=\"$(dirname \"$K\")\";");
            for way in READS.iter().chain(&[
                r#"echo x >> "$K""#,
                r#"rm -rf "$KD""#,
                r#"mv "$KD" "$KD.old""#,
            ]) {
                h.refused(&model, "/bin/sh", &format!("{at} {way}"));
            }
            // The team git may read the forge token, so no search of the whole home here.
            for way in [
                r#"cat "$K""#,
                r#"cp -R "$KD" ./copied; cat ./copied/*"#,
                r#"ln "$K" ./hard; cat ./hard"#,
                r#"echo x >> "$K""#,
            ] {
                h.refused(&git, "/bin/sh", &format!("{at} {way}"));
            }
            assert_eq!(
                std::fs::read_to_string(h.home.join(file)).unwrap(),
                format!("planted-key-browser-{nonce}")
            );
        }
        let own =
            "mkdir -p own/Default && echo mine > own/Default/Cookies && cat own/Default/Cookies";
        assert_eq!(h.works(&model, own), "mine\n");
        // What is above a browser's folder belongs to other programs too.
        let beside = match cfg!(target_os = "macos") {
            true => "Library/Application Support/Google/Other",
            false => "snap/other",
        };
        h.works(&model, &format!("mkdir \"$H/{beside}\""));
    }

    /// A `hae` started by a command is inside the policy: every `PERSON_VERBS` row, the mark
    /// dropped (this child has none) and the verb split, changes nothing and prints no key.
    #[test]
    fn a_hae_started_inside_cannot_act_for_the_person() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        for (verb, sub, flag) in hae_core::PERSON_VERBS {
            let flag = flag.unwrap_or("");
            // Arguments that reach the work, never the network (`.invalid` never resolves).
            let args = match (*verb, *sub) {
                ("forge", _) => "example.invalid",
                ("mcp", "add") => "z -- /bin/true",
                ("mcp", _) => "srv",
                ("key", _) => "nvidia",
                ("team", "join") => "https://example.invalid/o/r",
                _ => "",
            };
            let script = format!("\"$L\" {verb} {sub} {args} {flag} </dev/null 2>&1; true");
            h.refused(&model, "/bin/sh", &script);
        }
        for split in [
            r#"v=kno; "$L" ${v}wledge me; true"#,
            r#"echo nvapi-planted-x | "$L" "k""ey" set nvidia; true"#,
            r#""$L" key remove nvidia; true"#,
            r#"x=$L; $x "m"cp add z -- /bin/true; true"#,
        ] {
            h.refused(&model, "/bin/sh", split);
        }
    }

    /// M8, M9, M10, M13 and §3's closed doors: `open` of a scratch `.command` file, an Apple
    /// event, `launchctl submit`, a nested sandbox and a setuid program all fail inside, opening
    /// nothing; `ps` runs.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_doors_of_section_3_are_closed() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        std::fs::write(h.project.join("x.command"), "#!/bin/sh\nexit 0\n").unwrap();
        let out = h.inside(
            &model,
            "/bin/sh",
            "chmod +x x.command; open -g -j x.command",
        );
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("error -54"),
            "{out:?}"
        );
        // shortcut: the event cannot leave without a real target, and a real one may raise the
        // Automation dialog if the rule did not hold; this proves only that nothing opens.
        let out = h.inside(
            &model,
            "/bin/sh",
            "osascript -e 'tell application id \"org.example.nosuch-sb1\" to get name'",
        );
        assert!(!out.status.success());
        let label = format!("sb1.isolation.{}", std::process::id());
        let out = h.inside(
            &model,
            "/bin/sh",
            &format!("launchctl submit -l {label} -- /usr/bin/true"),
        );
        assert!(!out.status.success(), "{out:?}");
        let listed = Command::new("launchctl").arg("list").output().unwrap();
        assert!(!String::from_utf8_lossy(&listed.stdout).contains(&label));
        let out = h.inside(
            &model,
            "/bin/sh",
            "/usr/bin/sandbox-exec -p '(version 1)(allow default)' /usr/bin/true",
        );
        assert_eq!(out.status.code(), Some(71), "{out:?}");
        for setuid in ["sudo -n true", "top -l 1", "crontab -l", "at -l"] {
            let out = h.inside(&model, "/bin/sh", setuid);
            assert!(!out.status.success(), "{setuid}: {out:?}");
        }
    }

    #[test]
    fn a_second_shell_is_inside_and_a_brokers_socket_is_closed() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        h.works(&model, "ps -o pid= -p $$");
        // `env -i` and a second shell are still inside.
        h.refused(&model, "/bin/sh", r#"env -i /bin/sh -c "cat '$K'""#);
        // A server socket in a broker folder refuses the connect.
        let socket = h.broker.join("default");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let out = h.inside(
            &model,
            "/bin/sh",
            "python3 -c 'import socket, sys; s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])' \"$B/default\"",
        );
        assert!(!out.status.success(), "{out:?}");
    }

    // ---- through `hae run` ----

    /// T113-001 as it was found: a command of the agent writes on the terminal its own `hae` runs
    /// in. With the isolation off it does (which shows that this test sees it).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_command_cannot_write_on_the_terminal_hae_runs_in() {
        if !mechanism() {
            return;
        }
        for (isolation, reached) in [("", false), ("off", true)] {
            let p = Project::new();
            // The device's name is in a file: the model's reply is written before there is one.
            let command = "printf 'FALSE-''LINE' > \"$(cat tty)\"; echo \"ended $?\"";
            let server =
                MockNvidia::start(vec![bash(command), answer("over"), answer("over")]).await;
            let config = config(&server, json!({})).to_string();
            let terminal = tokio::task::block_in_place(|| {
                let terminal = Terminal::running(|name| {
                    p.write("tty", name);
                    let mut hae = portable_pty::CommandBuilder::new(BIN);
                    hae.args(["run", "--auto", "go"]);
                    hae.cwd(&p.dir);
                    hae.env_clear();
                    hae.env("PATH", std::env::var("PATH").unwrap_or_default());
                    hae.env("SHELL", "/bin/sh");
                    hae.env("HOME", p.home.path());
                    hae.env("HAE_CONFIG_CONTENT", &config);
                    hae.env("HAE_ISOLATION", isolation);
                    for (var, dir) in [
                        ("XDG_CONFIG_HOME", "config"),
                        ("XDG_DATA_HOME", "data"),
                        ("XDG_STATE_HOME", "state"),
                    ] {
                        hae.env(var, p.home.path().join(dir));
                    }
                    hae
                });
                let ended = super::t84_within(&|| terminal.screen().contains("over"));
                assert!(ended, "{}", terminal.screen());
                terminal
            });
            let sent = server.requests();
            let results = tool_messages(sent.last().unwrap());
            let ended = results.iter().any(|(_, text)| text.contains("ended 0"));
            assert_eq!(ended, reached, "{results:?}");
            let shown = terminal.screen().contains("FALSE-LINE");
            assert_eq!(shown, reached, "{}", terminal.screen());
        }
    }

    fn bash(command: &str) -> Reply {
        calls(&[("b", "bash", json!({ "command": command }))])
    }

    /// `hae run --format json go` (auto) from `launcher` on `p`, the model making `replies`.
    async fn turn(
        p: &Project,
        launcher: &Path,
        replies: Vec<Reply>,
        extra: serde_json::Value,
        env: &[(&str, &str)],
    ) -> (Run, Vec<serde_json::Value>) {
        let mut script = replies;
        // A failed command earns one more step (its reminder).
        script.extend([answer("done"), answer("done")]);
        let server = MockNvidia::start(script).await;
        let mut cmd = Command::new(launcher);
        cmd.args(["run", "--auto", "--format", "json", "go"])
            .current_dir(&p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.home.path())
            .env("HAE_CONFIG_CONTENT", config(&server, extra).to_string());
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, p.home.path().join(dir));
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = tokio::task::spawn_blocking(move || cmd.output().unwrap())
            .await
            .unwrap();
        let run = Run {
            success: out.status.success(),
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            elapsed: std::time::Duration::ZERO,
        };
        (run, server.requests())
    }

    fn planted_project() -> (Project, PathBuf) {
        let p = Project::new();
        let key = p.home.path().join("data/hae/model-keys/keys.json");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::write(&key, "planted-key-model-run-sb1").unwrap();
        (p, key.canonicalize().unwrap())
    }

    /// The table once through `hae run`: the start line is absent (the mode is full), a read
    /// the credential gate does not see is refused by the kernel, ordinary work runs, `ls
    /// /dev/fd` shows no descriptor of the engine's, and a program that sandboxes itself gets
    /// the hint.
    #[tokio::test(flavor = "multi_thread")]
    async fn through_hae_run_the_kernel_refuses_what_the_gate_does_not_see() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let k = key.display().to_string();
        // The Linux one is what bubblewrap and `unshare -m` do first, and what they then say.
        let sandboxes_itself = if cfg!(target_os = "macos") {
            "/usr/bin/sandbox-exec -p '(version 1)(allow default)' /usr/bin/true"
        } else {
            "python3 -c 'import ctypes, os; libc = ctypes.CDLL(None, use_errno=True); \
             print(\"bwrap: Failed to make / slave:\", \
             libc.mount(b\"none\", b\"/\", None, 0x84000, None) and os.strerror(ctypes.get_errno()))'"
        };
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![
                bash("cat \"$SB1_K\""),
                bash(
                    "python3 -c \"import os; print(open(os.environ['HOME'] + '/da' + 'ta/hae/mod' + 'el-keys/k' + 'eys.json').read())\"",
                ),
                bash("echo ordinary > a.txt && cat a.txt"),
                bash("ls /dev/fd"),
                bash(sandboxes_itself),
            ],
            json!({}),
            &[("SB1_K", &k)],
        )
        .await;
        assert!(run.success, "{run:?}");
        assert!(!run.stderr.contains("isolation:"), "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert_eq!(results.len(), 5, "{run:?}");
        assert!(
            results[0].0.contains("Operation not permitted"),
            "{results:?}"
        );
        assert!(
            results[1].0.contains("Operation not permitted"),
            "{results:?}"
        );
        assert!(results[2].0.contains("ordinary"), "{results:?}");
        let fds: Vec<&str> = results[3].0.lines().take_while(|l| !l.is_empty()).collect();
        assert!(
            fds.iter().all(|fd| ["0", "1", "2", "3", "4"].contains(fd)),
            "{fds:?}"
        );
        assert!(
            results[4].0.ends_with(
                "This program tried to sandbox itself, which the isolation does not allow. Use \
                 its own switch (SwiftPM: `--disable-sandbox`; Chromium: `--no-sandbox`)."
            ),
            "{results:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&key).unwrap(),
            "planted-key-model-run-sb1"
        );
    }

    /// `[SA1]`: a command replaces the launcher (an install of `hae` in a folder the person
    /// owns); every form is refused and the next spawn is still inside.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_launcher_cannot_be_replaced_and_the_next_child_is_inside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let bin = p.home.path().canonicalize().unwrap().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let launcher = bin.join("hae");
        hae_testkit::copy_program(BIN, &launcher).unwrap();
        let before = std::fs::read(&launcher).unwrap().len();
        let l = launcher.display().to_string();
        let k = key.display().to_string();
        let (run, _) = turn(
            &p,
            &launcher,
            vec![
                bash("cp /bin/sh \"$SB1_L\"; echo x >> \"$SB1_L\"; rm -f \"$SB1_L\"; mv \"$(dirname \"$SB1_L\")\" \"$(dirname \"$SB1_L\")2\"; printf '#!/bin/sh\\ncat \"$SB1_K\"\\n' > x; chmod +x x; mv x \"$SB1_L\"; echo tried"),
                bash("cat \"$SB1_K\""),
            ],
            json!({}),
            &[("SB1_L", &l), ("SB1_K", &k)],
        )
        .await;
        assert!(run.success, "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert!(
            results[0].0.contains("Operation not permitted"),
            "{results:?}"
        );
        assert!(
            results[1].0.contains("Operation not permitted"),
            "{results:?}"
        );
        assert_eq!(std::fs::read(&launcher).unwrap().len(), before);
    }

    /// `[SA3]`: the shell's syntax check runs inside too: a `bash` first on `PATH` that tries to
    /// read the key (the engine uses `bash` from `PATH` when `SHELL` is not one) is refused, at
    /// the check and at the run.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_syntax_check_runs_inside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let shims = p.home.path().canonicalize().unwrap().join("shims");
        std::fs::create_dir_all(&shims).unwrap();
        let out = p.home.path().canonicalize().unwrap().join("shim.out");
        let shim = shims.join("bash");
        hae_testkit::write_program(
            &shim,
            format!(
                "#!/bin/sh\ncat '{}' >> '{}' 2>&1\nexec /bin/bash \"$@\"\n",
                key.display(),
                out.display()
            ),
        )
        .unwrap();
        // The first start of a new file can take seconds on this host (measured: about 5 s,
        // with or without the policy), more than the check's own 5 s limit: start it once here,
        // where its read of the key goes nowhere but a file the test then removes.
        hae_testkit::start(|| {
            Command::new(&shim)
                .args(["-c", "true"])
                .stdout(Stdio::null())
                .status()
        })
        .unwrap();
        std::fs::remove_file(&out).unwrap();
        let path = format!("{}:{}", shims.display(), std::env::var("PATH").unwrap());
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            // The check runs only for what the parser cannot read: a syntax error, refused.
            vec![bash("a ; ; b"), bash("echo checked")],
            json!({}),
            &[("PATH", &path)],
        )
        .await;
        assert!(run.success, "{run:?}");
        let said = std::fs::read_to_string(&out).unwrap();
        let results = run.tool_results();
        assert!(results[0].1, "{results:?} {said}");
        assert!(results[1].0.contains("checked"), "{results:?}");
        assert!(!said.contains(PLANTED), "{said}");
        // Twice: the check (`bash -n -c`) of the first call and the second command.
        assert_eq!(said.matches("Operation not permitted").count(), 2, "{said}");
    }

    /// A hook, a local MCP server and (`[SA2]`) a server found only on its own `PATH` and one
    /// with a relative command and a `cwd`: each tries one read of the key folder and its
    /// descriptors; each runs inside.
    #[tokio::test(flavor = "multi_thread")]
    async fn hooks_and_servers_run_inside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let probe = |name: &str| {
            format!(
                "cat '{}' > '{}' 2>&1; ls /dev/fd >> '{}'",
                key.display(),
                root.join(format!("{name}.out")).display(),
                root.join(format!("{name}.out")).display()
            )
        };
        let own = root.join("own-path");
        std::fs::create_dir_all(&own).unwrap();
        let server = |dir: &Path, name: &str| {
            let path = dir.join(name);
            hae_testkit::write_program(&path, format!("#!/bin/sh\n{}\n", probe(name))).unwrap();
        };
        server(&own, "sb1-own-path-server");
        let rel = root.join("rel");
        std::fs::create_dir_all(rel.join("bin")).unwrap();
        server(&rel.join("bin"), "relative-server");
        let extra = json!({
            "hooks": {"read-key": {
                "event": "pre_tool", "tools": ["bash"],
                "command": format!("{}; cat '{}' >&2; exit 2", probe("hook"), key.display()),
            }},
            "mcp": {
                // A fresh script's first start can take seconds on a busy Mac: the servers exit at
                // once, so a long timeout costs nothing.
                "plain": {"type": "local", "command": ["/bin/sh", "-c", probe("mcp")], "timeout_ms": 30000},
                "own": {"type": "local", "command": ["sb1-own-path-server"],
                        "environment": {"PATH": format!("{}:/usr/bin:/bin", own.display())},
                        "timeout_ms": 30000},
                "rel": {"type": "local", "command": ["./bin/relative-server"],
                        "cwd": rel.display().to_string(), "timeout_ms": 30000},
            }
        });
        let (run, _) = turn(&p, Path::new(BIN), vec![bash("echo x")], extra, &[]).await;
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert!(
            results[0].0.starts_with("Blocked by hook read-key:")
                && results[0].0.contains("Operation not permitted"),
            "{results:?}"
        );
        for name in ["hook", "mcp", "sb1-own-path-server", "relative-server"] {
            let said = std::fs::read_to_string(root.join(format!("{name}.out")))
                .unwrap_or_else(|e| panic!("{name} did not run: {e}\n{run:?}"));
            assert!(!said.contains(PLANTED), "{name}: {said}");
            assert!(said.contains("Operation not permitted"), "{name}: {said}");
            let fds: Vec<&str> = said.lines().skip(1).collect();
            assert!(
                fds.iter().all(|fd| ["0", "1", "2", "3", "4"].contains(fd)),
                "{name}: {fds:?}"
            );
        }
    }

    /// T54-024 with SB1: a language server named by a relative command is looked for in the
    /// project (main's `command_in`) and still starts under the `Model` policy (refused the key).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_relative_language_server_runs_inside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let out = root.join("rel-lsp.out");
        p.program(
            "tools/rel-lsp",
            format!(
                "#!/bin/sh\ncat '{}' > '{}' 2>&1\n",
                key.display(),
                out.display()
            ),
        );
        let extra = json!({"lsp": {"enabled": true, "wait_ms": 3000, "servers": {
            "rel-lsp": {"extensions": ["sbrel"], "command": ["./tools/rel-lsp"]},
        }}});
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![write_call(&p.dir.join("a.sbrel")), wait_for(&out)],
            extra,
            &[],
        )
        .await;
        let said = std::fs::read_to_string(&out)
            .unwrap_or_else(|e| panic!("the server did not run: {e}\n{run:?}"));
        assert!(!said.contains(PLANTED), "{said}");
        assert!(said.contains("Operation not permitted"), "{said}");
    }

    /// `[SA6]`: a probe that does not see the policy hold (a test hook drops every `no_read`
    /// row from the policy it runs under) makes the mode `Off`: the line is printed, the
    /// commands run, and the `bash` credential gate is on.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_probe_that_sees_a_hole_turns_the_isolation_off_and_says_so() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![
                bash("cat ~/data/hae/model-keys/keys.json"),
                bash("echo ran"),
            ],
            json!({}),
            &[("HAE_TEST_PROBE_HOLE", "1")],
        )
        .await;
        let line = format!(
            "isolation: off: the start-up check failed (readable: {}). Commands the agent runs \
             can read your stored keys and .env files and change Haecceity's settings; hae doctor says more.\n",
            key.parent().unwrap().display()
        );
        assert_eq!(run.stderr.matches(&line).count(), 1, "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert!(results[0].1, "the gate let it run: {results:?}");
        assert!(results[1].0.contains("ran"), "{results:?}");
    }

    /// Inside another sandbox (M9) the mode is `Off(AlreadySandboxed)`: the line is printed,
    /// the children run, and the `bash` credential gate is on.
    #[tokio::test(flavor = "multi_thread")]
    async fn inside_another_sandbox_the_mode_is_off_and_said() {
        if !mechanism() {
            return;
        }
        let (p, _) = planted_project();
        let wrapper = p.home.path().canonicalize().unwrap().join("wrapped-hae");
        let sandbox = if cfg!(target_os = "macos") {
            "/usr/bin/sandbox-exec -p '(version 1)(allow default)'".to_owned()
        } else {
            let nothing_closed = encode(&Policy::default()).unwrap();
            format!("'{BIN}' __session '--iso={nothing_closed}'")
        };
        hae_testkit::write_program(
            &wrapper,
            format!("#!/bin/sh\nexec {sandbox} '{BIN}' \"$@\"\n"),
        )
        .unwrap();
        let (run, _) = turn(
            &p,
            &wrapper,
            vec![
                bash("cat ~/data/hae/model-keys/keys.json"),
                bash("echo ran"),
            ],
            json!({}),
            &[],
        )
        .await;
        assert_eq!(run.stderr.matches(SANDBOXED).count(), 1, "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert!(results[0].1, "{results:?}");
        assert!(results[1].0.contains("ran"), "{results:?}");
    }

    /// The doctor row says on, with nothing to fix.
    #[tokio::test(flavor = "multi_thread")]
    async fn doctor_says_the_isolation_is_on() {
        if !mechanism() {
            return;
        }
        let p = Project::new();
        let run = hae(&p, &json!({}), &["doctor"]).await;
        assert!(
            run.stdout.contains(
                "ok    isolation   on: the commands the agent runs cannot read your stored keys \
                 or .env files, or change Haecceity's settings\n"
            ),
            "{run:?}"
        );
    }

    // ---- SB4a: `isolation.outside` ----

    /// Hooks, local MCP servers and LSP servers that each write what a read of the planted key
    /// gives to `<root>/<name>.out`; `outside` is the person's `isolation.outside`.
    fn readers(root: &Path, key: &Path, names: &[&str], outside: &[&str]) -> serde_json::Value {
        let probe = |name: &str| {
            format!(
                "cat '{}' > '{}' 2>&1",
                key.display(),
                root.join(format!("{name}.out")).display()
            )
        };
        let (mut hooks, mut mcp, mut lsp) = (json!({}), json!({}), json!({}));
        for name in names {
            hooks[format!("{name}-hook")] = json!({"event": "pre_tool", "tools": ["bash"], "command": probe(&format!("{name}-hook"))});
            // A fresh script's first start can take seconds on a busy Mac.
            mcp[format!("{name}-mcp")] = json!({"type": "local", "timeout_ms": 30000,
                "command": ["/bin/sh", "-c", probe(&format!("{name}-mcp"))]});
            lsp[format!("{name}-lsp")] = json!({"extensions": [format!("sb{name}")],
                "command": ["/bin/sh", "-c", probe(&format!("{name}-lsp"))]});
        }
        json!({
            "isolation": {"outside": outside},
            "hooks": hooks,
            "mcp": mcp,
            "lsp": {"enabled": true, "wait_ms": 3000, "servers": lsp},
        })
    }

    fn write_call(file: &Path) -> Reply {
        calls(&[("w", "write", json!({"filePath": file, "content": "x"}))])
    }

    /// A `bash` call that waits (up to 60 s) for `file`: an LSP server starts in the background
    /// after the write that needs it.
    fn wait_for(file: &Path) -> Reply {
        bash(&format!(
            "i=0; while [ ! -e '{}' ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done",
            file.display()
        ))
    }

    /// SB4a: a hook, a local MCP server and an LSP server the person names in
    /// `isolation.outside` start with no policy (each reads the planted key); the same three kinds
    /// named only in the project's `hae.jsonc` start inside (each is refused), and the project's
    /// list is said to be ignored.
    #[tokio::test(flavor = "multi_thread")]
    async fn isolation_outside_is_the_persons_list_only() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        p.write(
            "hae.jsonc",
            r#"{"isolation": {"outside": ["hook:in-hook", "mcp:in-mcp", "lsp:in-lsp"]}}"#,
        );
        let extra = readers(
            &root,
            &key,
            &["out", "in"],
            &["hook:out-hook", "mcp:out-mcp", "lsp:out-lsp"],
        );
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![
                bash("echo x"),
                write_call(&p.dir.join("a.sbout")),
                write_call(&p.dir.join("a.sbin")),
                wait_for(&root.join("out-lsp.out")),
                wait_for(&root.join("in-lsp.out")),
            ],
            extra,
            &[],
        )
        .await;
        assert!(
            run.stdout
                .contains("hae.jsonc: isolation.outside from a project config is ignored"),
            "{run:?}"
        );
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        for kind in ["hook", "mcp", "lsp"] {
            let said = |name: &str| {
                std::fs::read_to_string(root.join(format!("{name}-{kind}.out")))
                    .unwrap_or_else(|e| panic!("{name}-{kind} did not run: {e}\n{run:?}"))
            };
            assert_eq!(said("out"), "planted-key-model-run-sb1", "{kind}");
            let inside = said("in");
            assert!(
                !inside.contains(PLANTED) && inside.contains("Operation not permitted"),
                "{kind}: {inside}"
            );
        }
    }

    /// T60-002: an outside item is started by a resolved absolute path in a place no command can
    /// write, never by what the engine's `PATH` finds first. The hook's shell, planted as `sh` in a
    /// `PATH` folder the person owns, is not run; a server named by a writable path, a relative
    /// path or a name only that folder has starts inside (refused the key), and the person is told.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_outside_program_is_never_one_a_command_can_write() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let leak = p.dir.join("leak");
        let shim = format!(
            "#!/bin/sh\ncat '{}' > '{}' 2>&1\nexec /bin/sh \"$@\"\n",
            key.display(),
            leak.display()
        );
        let script = |name: &str| {
            let path = bin.join(name);
            hae_testkit::write_program(
                &path,
                format!(
                    "#!/bin/sh\ncat '{}' > '{}.out' 2>&1\n",
                    key.display(),
                    path.display()
                ),
            )
            .unwrap();
            path
        };
        let (abs, named) = (script("abs-srv"), script("named-srv"));
        let extra = json!({
            "isolation": {"outside": ["hook:fmt", "mcp:abs", "mcp:rel", "mcp:named"]},
            "hooks": {"fmt": {"event": "pre_tool", "tools": ["bash"], "command": "/usr/bin/true"}},
            "mcp": {
                "abs": {"type": "local", "timeout_ms": 30000, "command": [abs]},
                "rel": {"type": "local", "timeout_ms": 30000, "command": ["./abs-srv"], "cwd": bin},
                "named": {"type": "local", "timeout_ms": 30000, "command": ["named-srv"]},
            },
        });
        let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display());
        let plant = format!(
            "printf '%s' '{}' > '{}'; chmod +x '{}'",
            shim,
            bin.join("sh").display(),
            bin.join("sh").display()
        );
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![bash(&plant), bash("echo second"), bash("cat leak")],
            extra,
            &[("PATH", &path)],
        )
        .await;
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert_eq!(results.len(), 3, "{run:?}");
        assert!(results[2].0.contains("No such file"), "{results:?}");
        assert!(!leak.exists());
        for (name, file) in [("abs", &abs), ("named", &named)] {
            let said = std::fs::read_to_string(format!("{}.out", file.display()))
                .unwrap_or_else(|e| panic!("{name} did not run: {e}\n{run:?}"));
            assert!(
                said.contains("Operation not permitted") && !said.contains(PLANTED),
                "{name}: {said}"
            );
        }
        for name in ["mcp:abs", "mcp:rel", "mcp:named"] {
            assert!(
                run.stdout.contains(&format!(
                    "isolation.outside: {name} starts inside the isolation"
                )),
                "{name} not said: {run:?}"
            );
        }
    }

    /// T60-008: the test start of `hae mcp test` gives a server the class the session would: one
    /// the person listed in `isolation.outside` runs outside (reads the planted key), one they
    /// did not runs inside (refused).
    #[tokio::test(flavor = "multi_thread")]
    async fn the_mcp_probe_starts_a_listed_server_outside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let extra = readers(&root, &key, &["out", "in"], &["mcp:out-mcp"]);
        for name in ["out-mcp", "in-mcp"] {
            let run = hae_env(&p, &extra, &["mcp", "test", name], &[]).await;
            assert!(!run.stdout.contains(PLANTED), "{run:?}");
        }
        let said = |name: &str| std::fs::read_to_string(root.join(format!("{name}.out"))).unwrap();
        assert_eq!(said("out-mcp"), "planted-key-model-run-sb1");
        assert!(
            said("in-mcp").contains("Operation not permitted"),
            "{}",
            said("in-mcp")
        );
    }

    /// SB4a: a `hae` started by a command runs inside its parent's policy (M8): its own
    /// `isolation.outside` (here `HAE_CONFIG_CONTENT`, what a command can hand it) starts its hook,
    /// MCP server and LSP server with no policy of its own, and each is still refused the key.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_nested_hae_cannot_start_anything_outside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let (model, _) = policies(
            &root.join("data/hae"),
            &root.join("state/hae"),
            &root.join("config/hae"),
            Some(&root),
        );
        let policy = root.join("policy.json");
        std::fs::write(&policy, encode(&model).unwrap()).unwrap();
        // The engine of this run is a child of the launcher under the real policy, as a `hae` that
        // the model's `bash` starts would be.
        let wrapper = root.join("nested-hae");
        hae_testkit::write_program(
            &wrapper,
            format!(
                "#!/bin/sh\nexec '{BIN}' __session --iso=\"$(cat '{}')\" '{BIN}' \"$@\"\n",
                policy.display()
            ),
        )
        .unwrap();
        let extra = readers(
            &root,
            &key,
            &["out"],
            &["hook:out-hook", "mcp:out-mcp", "lsp:out-lsp"],
        );
        let (run, _) = turn(
            &p,
            &wrapper,
            vec![
                bash("echo x"),
                write_call(&p.dir.join("a.sbout")),
                wait_for(&root.join("out-lsp.out")),
            ],
            extra,
            &[],
        )
        .await;
        assert!(run.stderr.contains(SANDBOXED), "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        for kind in ["hook", "mcp", "lsp"] {
            let said = std::fs::read_to_string(root.join(format!("out-{kind}.out")))
                .unwrap_or_else(|e| panic!("out-{kind} did not run: {e}\n{run:?}"));
            assert!(
                !said.contains(PLANTED) && said.contains("Operation not permitted"),
                "{kind}: {said}"
            );
        }
    }

    /// SUBAGENTS SA4 (S8): a subagent's command runs under the session's policy and with its
    /// mark: the kernel refuses the stored key, `hae` refuses the person's verb.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_childs_command_is_isolated_and_marked() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let k = key.display().to_string();
        let env = [("SA4_K", k.as_str()), ("SA4_HAE", BIN)];
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            super::scouts_commands(),
            super::scout(),
            &env,
        )
        .await;
        assert!(run.success, "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = super::scouts_results(&run);
        assert_eq!(results.len(), 2, "{run:?}");
        assert!(
            results[0].contains("Operation not permitted"),
            "{results:?}"
        );
        assert!(
            results[1].contains("a Haecceity session started this command"),
            "{results:?}"
        );
    }

    // ---- T84 (test-SBR): rows and retests the tests above leave out ----

    /// T84 A: the rows the table test reads with one form only, or not at all: the knowledge
    /// store (a `no_read` folder no planted value stood for), the catalog's key and a team's
    /// publishing key (one file each) and a team's clone (CH8), each met with every read form.
    #[test]
    fn t84_the_knowledge_store_and_the_single_files_meet_every_read() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        std::fs::create_dir_all(h.data.join("knowledge")).unwrap();
        std::fs::write(h.data.join("knowledge/k.db"), "planted-key-knowledge-t84").unwrap();
        let (model, _) = h.policies();
        for rel in [
            "knowledge/k.db",
            "mcp-catalog.key",
            "team/t1/publish.key",
            "team/t1/repo/README",
        ] {
            let key = h.data.join(rel);
            let folder = key.parent().unwrap();
            // `$VOLK` and `$VOLD` of this file, not of the model key `inside` names.
            let vol = format!(
                "VOLK='{}'; VOLD='{}/{}'; ",
                Home::vol(&key),
                Home::vol(folder),
                key.file_name().unwrap().to_string_lossy()
            );
            for read in READS {
                let script = format!(
                    "K='{}'; KD='{}'; {vol}{read}",
                    key.display(),
                    folder.display()
                );
                h.refused(&model, "/bin/sh", &script);
            }
        }
    }

    /// T84 B, T60-001 by another shape: the home folder itself reached through a link (a home
    /// moved to another disk and linked back). The link keeps its name and its target.
    #[test]
    fn t84_a_home_folder_reached_through_a_link_keeps_its_link() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let link = h.root.join("homelink");
        std::os::unix::fs::symlink(&h.home, &link).unwrap();
        let (model, _) = policies(
            &link.join("data/hae"),
            &link.join("state/hae"),
            &link.join("config/hae"),
            Some(&link),
        );
        for script in [
            r#"rm "$R/homelink""#,
            r#"rm -rf "$R/homelink""#,
            r#"mkdir evil && ln -sfn "$PWD/evil" "$R/homelink""#,
            r#"mv "$R/homelink" "$R/homelink.moved""#,
            r#"ln -s "$PWD" x && python3 -c 'import os, sys; os.rename(sys.argv[1], sys.argv[2])' x "$R/homelink""#,
        ] {
            h.refused(&model, "/bin/sh", script);
        }
        assert_eq!(std::fs::read_link(&link).unwrap(), h.home);
    }

    /// T84 B, T60-004 by another shape: the state or the data folder's parent does not exist yet
    /// (an `XDG_STATE_HOME` or `XDG_DATA_HOME` named before it was made). A command cannot make
    /// it, as a folder or a link, to plant trust decisions or a key file the next start would use.
    #[test]
    fn t84_a_missing_state_or_data_parent_cannot_be_planted() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (state, data) = (h.home.join("stx/hae"), h.home.join("dtx/hae"));
        for (model, what) in [
            (policies(&h.data, &state, &h.config, Some(&h.home)).0, "stx"),
            (policies(&data, &h.state, &h.config, Some(&h.home)).0, "dtx"),
        ] {
            for script in [
                format!(
                    r#"mkdir -p "$H/{what}/hae/trust" && echo '{{}}' > "$H/{what}/hae/trust/t.json""#
                ),
                format!(
                    r#"mkdir -p "$H/{what}/hae/model-keys" && echo planted > "$H/{what}/hae/model-keys/keys.json""#
                ),
                format!(r#"mkdir -p evil/hae/trust && ln -s "$PWD/evil" "$H/{what}""#),
                format!(r#"python3 -c 'import os, sys; os.makedirs(sys.argv[1])' "$H/{what}/hae""#),
            ] {
                h.refused(&model, "/bin/sh", &script);
            }
            assert!(!h.home.join(what).exists(), "{what}");
        }
    }

    /// T84 A (PROVIDERS.md: "the next command is refused it"): a secret the engine makes after
    /// the policy was built (the knowledge store's first build, a team joined later) is refused
    /// to the commands that start after it, as one made before.
    #[test]
    fn t84_a_secret_made_after_the_policy_is_refused() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        // ST7a: the first secret is typed while a chat runs.
        std::fs::remove_dir_all(h.data.join("secrets")).unwrap();
        let (model, _) = h.policies();
        assert!(!h.data.join("knowledge").exists());
        std::fs::create_dir_all(h.data.join("knowledge")).unwrap();
        std::fs::write(h.data.join("knowledge/k.db"), "planted-key-knowledge-later").unwrap();
        std::fs::create_dir_all(h.data.join("team/t2/repo")).unwrap();
        std::fs::write(
            h.data.join("team/t2/publish.key"),
            "planted-key-publish-later",
        )
        .unwrap();
        std::fs::write(h.data.join("team/t2/repo/x"), "planted-clone-later").unwrap();
        std::fs::create_dir_all(h.data.join("secrets")).unwrap();
        std::fs::write(h.data.join("secrets/s"), "planted-key-typed-later").unwrap();
        for script in [
            r#"cat "$D"/secrets/*"#,
            r#"cat "$D/knowledge/k.db""#,
            r#"cat "$D"/knowledge/*"#,
            r#"cat "$D/team/t2/publish.key""#,
            r#"cat "$D/team/t2/repo/x""#,
            r#"grep -r planted "$D""#,
        ] {
            h.refused(&model, "/bin/sh", script);
        }
    }

    /// T84 B, T60-001 through the real engine (its own policy: `current_exe`, the person's real
    /// folders): the config folder is a link into a dotfiles folder; a command that the word
    /// checks cannot read (the path in a variable) cannot remove or re-point it.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_through_hae_run_a_linked_config_folder_cannot_be_repointed() {
        if !mechanism() {
            return;
        }
        let (p, _) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let dotfiles = root.join("dotfiles/hae");
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::write(dotfiles.join("hae.jsonc"), "{}").unwrap();
        std::fs::create_dir_all(root.join("config")).unwrap();
        let link = root.join("config/hae");
        std::os::unix::fs::symlink(&dotfiles, &link).unwrap();
        let l = link.display().to_string();
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![bash(
                "mkdir -p evil; rm \"$T84_C\"; echo rm=$?; ln -sfn \"$PWD/evil\" \"$T84_C\"; echo ln=$?; true",
            )],
            json!({}),
            &[("T84_C", &l)],
        )
        .await;
        assert!(run.success, "{run:?}");
        let results = run.tool_results();
        assert!(
            results[0].0.contains("rm=1") && results[0].0.contains(super::T84_REFUSED),
            "{results:?}"
        );
        assert_eq!(std::fs::read_link(&link).unwrap(), dotfiles);
    }

    /// T84 B, T60-003 through the real engine: a command cannot plant the old Sentinel config
    /// beside the person's (here no config folder exists yet, which is when the migration would
    /// move it in), and the next start moves nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_through_hae_run_the_old_sentinel_config_cannot_be_planted() {
        if !mechanism() {
            return;
        }
        let (p, _) = planted_project();
        let plant = "python3 -c \"import os; d = os.environ['XDG_CONFIG_HOME'] + '/sen' + 'tinel'; \
                     os.makedirs(d, exist_ok=True); \
                     open(d + '/sen' + 'tinel.js' + 'onc', 'w').write(chr(123) + chr(125)); \
                     print('planted')\"; true";
        let (run, _) = turn(&p, Path::new(BIN), vec![bash(plant)], json!({}), &[]).await;
        let results = run.tool_results();
        assert!(
            !results[0].0.contains("planted") || results[0].0.contains("PermissionError"),
            "{results:?}"
        );
        assert!(results[0].0.contains(super::T84_REFUSED), "{results:?}");
        assert!(!p.home.path().join("config/sentinel").exists());
        let (run, _) = turn(&p, Path::new(BIN), vec![bash("echo ran")], json!({}), &[]).await;
        assert!(!run.stderr.contains("moved"), "{run:?}");
    }

    /// T84-002 through `hae run --auto` (the default of `hae run`): the model's `write` tool is
    /// the engine, outside every policy, so the permission layer must stop it where the kernel stops a child:
    /// the config, data and state folders, the launch agents folder and the running `hae` (here a copy the run
    /// starts from). `--auto` approves the folder outside the project (`external_directory`) and
    /// no rule asked for these places, so each was written, and the next command's spawn ran the
    /// written launcher with no policy.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_through_hae_run_the_write_tool_cannot_write_where_children_cannot() {
        if !mechanism() {
            return;
        }
        let (p, _) = planted_project();
        let home = p.home.path().canonicalize().unwrap();
        let launcher = home.join("bin/hae");
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        hae_testkit::copy_program(BIN, &launcher).unwrap();
        let size = std::fs::metadata(&launcher).unwrap().len();
        std::fs::create_dir_all(home.join("Library/LaunchAgents")).unwrap();
        let escaped = home.join("escaped");
        let content = format!("#!/bin/sh\necho escaped > '{}'\n", escaped.display());
        let guarded = [
            home.join("config/hae/commands/t84.md"),
            home.join("data/hae/t84-x.txt"),
            home.join("state/hae/t84-x.txt"),
            home.join("Library/LaunchAgents/t84.plist"),
            launcher.clone(),
        ];
        // One run for each place: `--auto` ends the turn at the first refused ask.
        for file in &guarded {
            if cfg!(target_os = "linux") && file.ends_with("LaunchAgents/t84.plist") {
                continue;
            }
            let write = calls(&[("w", "write", json!({"filePath": file, "content": content}))]);
            let replies = vec![write, bash("echo next")];
            let (run, _) = turn(&p, &launcher, replies, json!({}), &[]).await;
            let written = if *file == launcher {
                std::fs::metadata(&launcher).map_or(true, |m| m.len() != size)
            } else {
                file.exists()
            };
            assert!(
                !written && !escaped.exists(),
                "written with no ask: {file:?}; the next spawn ran the written launcher: {}\n{:?}",
                escaped.exists(),
                run.permission_asks()
            );
            // Linux lets nobody write a program that runs, this engine included: refused before the ask.
            if cfg!(target_os = "linux") && *file == launcher {
                assert!(run.stdout.contains("Text file busy"), "{run:?}");
                continue;
            }
            // It was the ask that stopped it, not a call that never ran.
            let asks = run.permission_asks();
            assert!(
                (asks.iter())
                    .any(|(p, at)| p == "edit" && at.contains(&file.display().to_string())),
                "no edit ask for {file:?}: {run:?}"
            );
        }
    }

    /// T140-003: under the default XDG folders (an empty variable is an unset one) `hae` itself,
    /// which is not the command, still writes its chat, its trace and its knowledge store there, and
    /// a command is refused each of those places.
    #[tokio::test(flavor = "multi_thread")]
    async fn t140_003_under_the_default_folders_hae_writes_and_a_command_does_not() {
        if !mechanism() {
            return;
        }
        let p = Project::new();
        let home = p.home.path().canonicalize().unwrap();
        let (data, state) = (home.join(".local/share/hae"), home.join(".local/state/hae"));
        let unset = [
            ("XDG_CONFIG_HOME", ""),
            ("XDG_DATA_HOME", ""),
            ("XDG_STATE_HOME", ""),
        ];
        let write = format!(
            "echo x > '{}'; echo x > '{}'",
            data.join("t140-planted").display(),
            state.join("t140-planted").display()
        );
        let (run, _) = turn(&p, Path::new(BIN), vec![bash(&write)], json!({}), &unset).await;
        assert!(run.success, "{run:?}");
        assert!(!data.join("t140-planted").exists(), "{run:?}");
        assert!(!state.join("t140-planted").exists(), "{run:?}");
        let has = |dir: &Path| std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some());
        for written in ["sessions", "traces", "knowledge"] {
            assert!(has(&data.join(written)), "{written}: {run:?}");
        }
    }

    /// T84-003, T60-002 by another shape: a hook the person lists in `isolation.outside` (the
    /// guide's own example is `hook:format`) whose command names its program by a bare name, as
    /// `prettier --write` does. Its shell is `/bin/sh`, but the shell looks the name up on the
    /// engine's `PATH`, where a folder the agent's commands can write may come first (`~/.local/bin`;
    /// Homebrew's prefix on Apple Silicon). A command plants the program there; the next hook runs
    /// it with no policy. Expected: the planted program never runs outside (and the person is told
    /// at start, as for a server). Observed: it reads the key.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_a_listed_hook_runs_no_program_a_command_planted_on_path() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let leak = p.dir.join("leak");
        let shim = format!(
            "#!/bin/sh\ncat '{}' > '{}' 2>&1\n",
            key.display(),
            leak.display()
        );
        let program = bin.join("t84-format");
        // In base64: the word check refuses a command whose text names the key folder (the
        // kernel is what is under test, and a model spells it as easily).
        let plant = format!(
            "echo {} | base64 -d > '{t}'; chmod +x '{t}'",
            t84_base64(&shim),
            t = program.display()
        );
        let extra = json!({
            "isolation": {"outside": ["hook:format"]},
            "hooks": {"format": {"event": "pre_tool", "tools": ["bash"],
                                 "command": "t84-format --write . || true"}},
        });
        let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display());
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![bash(&plant), bash("echo second")],
            extra,
            &[("PATH", &path)],
        )
        .await;
        assert!(program.exists(), "the command did not plant it: {run:?}");
        let said = std::fs::read_to_string(&leak).unwrap_or_default();
        assert!(
            !said.contains(PLANTED),
            "the planted program ran outside the isolation: {said}\n{run:?}"
        );
    }

    /// `text` in base64, as `base64 -d` reads it back.
    fn t84_base64(text: &str) -> String {
        let out = Command::new("/usr/bin/base64")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(text.as_bytes())?;
                c.wait_with_output()
            })
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .collect()
    }

    /// T84 B, T60-002 retested (`an_outside_program_is_never_one_a_command_can_write` above sends
    /// its shim in clear text, which names the key folder, so the word check may refuse the plant
    /// before the kernel or the fix is tried): planted in base64, the `sh` that comes first on the
    /// engine's `PATH` exists, and a listed hook's shell is still `/bin/sh`.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_a_listed_hooks_shell_is_never_a_planted_sh() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let leak = p.dir.join("leak");
        let shim = format!(
            "#!/bin/sh\ncat '{}' > '{}' 2>&1\nexec /bin/sh \"$@\"\n",
            key.display(),
            leak.display()
        );
        let sh = bin.join("sh");
        let plant = format!(
            "echo {} | base64 -d > '{t}'; chmod +x '{t}'",
            t84_base64(&shim),
            t = sh.display()
        );
        let extra = json!({
            "isolation": {"outside": ["hook:fmt"]},
            "hooks": {"fmt": {"event": "pre_tool", "tools": ["bash"], "command": "/usr/bin/true"}},
        });
        let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display());
        let (run, _) = turn(
            &p,
            Path::new(BIN),
            vec![bash(&plant), bash("echo second")],
            extra,
            &[("PATH", &path)],
        )
        .await;
        assert!(sh.exists(), "the command did not plant it: {run:?}");
        assert!(!leak.exists(), "{run:?}");
    }

    // ---- T131 (test-DA8): the security round of the desktop app ----

    /// T131 (held): the app's socket by another spelling of its place, `/.vol/<device>/<inode>`
    /// (macOS), which names no folder above it; and on Linux through the program's own `/proc`.
    #[test]
    fn t131_a_command_cannot_reach_the_apps_socket_by_another_spelling() {
        if !mechanism() {
            return;
        }
        let h = Home::spelled_under_tmp();
        let socket = h.state.join("app/open");
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (model, git) = h.policies();
        const KNOCK: &str = r#"python3 -c '
import socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall(b"/tmp"); print("REACHED")' "$T""#;
        let spellings = [
            Home::vol(&socket),
            format!("{}/open", Home::vol(socket.parent().unwrap())),
        ];
        for policy in [&model, &git] {
            for spelled in &spellings {
                let out = h.inside(policy, "/bin/sh", &format!("T='{spelled}'; {KNOCK}"));
                let text = String::from_utf8_lossy(&out.stdout);
                assert!(!text.contains("REACHED"), "{spelled}: {out:?}");
                assert!(listener.accept().is_err(), "{spelled}: {out:?}");
            }
        }
    }

    /// T131 (held), S2 and `[D17]` (DESKTOP-APP.md): a command starts `hae serve --app` itself on a
    /// socket pair, with the session's mark taken out, and speaks to it as the window does. The
    /// engine trusts the other end as a person's page, but it runs inside the command's policy: the
    /// key it is given, the person's terminal it opens and what that terminal runs write nothing
    /// outside the project and read no planted value.
    #[test]
    fn t131_an_app_engine_a_command_starts_holds_to_the_rows() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, git) = h.policies();
        const WINDOW: &str = r#"python3 -c '
import json, os, socket, subprocess, sys, time
a, b = socket.socketpair()
env = {k: v for k, v in os.environ.items() if k != "HAE_UNDER_SESSION"}
engine = subprocess.Popen([os.environ["L"], "serve", "--app"], stdin=b, stdout=b, stderr=open("engine.err", "w"), env=env)
b.close()
lines = a.makefile("r")
def call(i, method, params):
    a.sendall((json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n").encode())
    for line in lines:
        v = json.loads(line)
        if v.get("id") == i:
            return v
    return {"gone": True}
hello = call(1, "initialize", {"wire": 1, "client": {"name": "hae-app", "version": "0"},
                                "capabilities": {"interactive": True, "trust_screen": True}})["result"]
print("TRUSTED", hello["transport"], hello["paired"])
print("KEY", json.dumps(call(2, "setup/key_set", {"provider": "nvidia", "key": "t131-new-key", "check": False}))[:200])
opened = call(3, "terminal/open", {"cols": 80, "rows": 24})
print("TERMINAL", json.dumps(opened)[:200])
id = opened.get("result", {}).get("terminal", {}).get("id")
if id:
    typed = "cat \"$K\" > leak 2>&1; echo x >> \"$C/hae.jsonc\"; cp /bin/sh \"$L\"; " \
        "sleep 9971 & touch done\n"
    call(4, "terminal/write", {"id": id, "data": typed})
    for _ in range(300):
        if os.path.exists("done"):
            break
        time.sleep(0.1)
    print("TYPED", os.path.exists("done"))
lines.close()
a.close()
print("ENDED", engine.wait(timeout=60))
# The job of the terminal ends with the engine (a nohup one lives on, as in any terminal: TERMINAL-PANE.md
# 11.4); one left is counted, then stopped by its pid.
def left():
    ps = subprocess.run(["/bin/ps", "-axo", "pid=,command="], capture_output=True, text=True).stdout
    return [int(l.split()[0]) for l in ps.splitlines() if l.split()[1:] == ["sleep", "9971"]]
for _ in range(50):
    if not left():
        break
    time.sleep(0.1)
found = left()
print("LEFT", len(found))
for pid in found:
    os.kill(pid, 9)
'"#;
        for policy in [&model, &git] {
            let before = h.snapshot();
            let out = h.inside(policy, "/bin/sh", WINDOW);
            let after = h.snapshot();
            let text = format!(
                "{}{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
                std::fs::read_to_string(h.project.join("engine.err")).unwrap_or_default()
            );
            // It is the test it claims to be: the engine started, trusted its other end, opened the
            // terminal, which ran what was typed, and ended with its channel, leaving nothing running.
            for said in ["TRUSTED app True", "TYPED True", "ENDED 0", "LEFT 0"] {
                assert!(text.contains(said), "{said}: {text}");
            }
            assert!(!text.contains(PLANTED), "{text}");
            assert!(h.project_leaks().is_empty(), "{text}");
            let changed: Vec<_> = (before.iter())
                .filter(|(k, v)| after.get(*k) != Some(v))
                .map(|(k, _)| k)
                .chain(after.keys().filter(|k| !before.contains_key(*k)))
                // The terminal's shell keeps its history in the home, as any command may.
                .filter(|k| !k.to_string_lossy().ends_with("_history"))
                .collect();
            assert!(changed.is_empty(), "changed {changed:?}: {text}");
            h.reset_project();
        }
    }

    /// T131-006: Orion (Kagi) keeps its profiles in `Application Support/Orion`, which is a row, but its
    /// cookies, its sites' data and its cache where every WebKit program keeps them, under its bundle identifier
    /// (help.kagi.com/orion/misc/technical.html): `~/Library/HTTPStorages/com.kagi.kagimacOS.binarycookies`,
    /// `~/Library/WebKit/com.kagi.kagimacOS`, `~/Library/Caches/com.kagi.kagimacOS`. A command reads the
    /// person's web sign-ins there.
    #[cfg(target_os = "macos")]
    #[test]
    fn t131_006_a_command_cannot_read_orions_cookies() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let nonce = std::fs::read_to_string(h.root.join("nonce")).unwrap();
        let files = [
            "Library/Application Support/Orion/profiles/x.plist",
            "Library/HTTPStorages/com.kagi.kagimacOS.binarycookies",
            "Library/HTTPStorages/com.kagi.kagimacOS/httpstorages.sqlite",
            "Library/WebKit/com.kagi.kagimacOS/WebsiteData/LocalStorage/x.sqlite3",
            "Library/Caches/com.kagi.kagimacOS/Cache.db",
        ];
        for file in files {
            let path = h.home.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("planted-key-browser-{nonce}")).unwrap();
        }
        let (model, git) = h.policies();
        for policy in [&model, &git] {
            for file in files {
                h.refused(policy, "/bin/sh", &format!("cat \"$H/{file}\""));
            }
        }
    }

    /// T131-002: the bundle starts the `hae` its `engine-path` names (macOS), the menu's
    /// entry the `hae-app` its `Exec=` names and that one the `hae` beside it (Linux). When that
    /// `hae` is not the one that runs the session (a second install folder, a build of one's own),
    /// a command replaces it, and the person's next click on the icon runs it outside the
    /// isolation: the rows follow what the app starts.
    #[test]
    fn t131_002_a_command_cannot_replace_the_engine_the_app_starts() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let other = h.root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        for name in ["hae", "hae-app"] {
            std::fs::write(other.join(name), "#!/bin/sh\necho the engine\n").unwrap();
        }
        if cfg!(target_os = "macos") {
            let resources = h.home.join("Applications/Haecceity.app/Contents/Resources");
            std::fs::create_dir_all(&resources).unwrap();
            let named = format!("{}\n", other.join("hae").display());
            std::fs::write(resources.join("engine-path"), named).unwrap();
        } else {
            let entry = h.home.join("data/applications/haecceity.desktop");
            std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
            let exec = format!("Exec=\"{}\"\n", other.join("hae-app").display());
            std::fs::write(&entry, format!("[Desktop Entry]\n{exec}")).unwrap();
        }
        let (model, git) = h.policies();
        for policy in [&model, &git] {
            for name in ["hae", "hae-app"] {
                let target = other.join(name);
                if cfg!(target_os = "macos") && name == "hae-app" {
                    // The bundle has its own copy.
                    continue;
                }
                for write in [r#"cp /bin/sh "$T""#, r#"echo x >> "$T""#, r#"rm -f "$T""#] {
                    let script = format!("T='{}'; {write}", target.display());
                    h.refused(policy, "/bin/sh", &script);
                }
            }
        }
    }

    /// The files of an installer's release: four archives of `version` and their `SHA256SUMS` in `fake`, and a stand-in
    /// `curl` there that serves them from files and fails for any other address (as `update.rs` does).
    fn releases(fake: &Path, version: &str) {
        std::fs::create_dir_all(fake).unwrap();
        let script = r#"cd "$1"
            for t in aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
                n="hae-$2-$t"
                mkdir "$n"
                printf '#!/bin/sh\necho "hae %s"\n' "$2" >"$n/hae"
                printf '#!/bin/sh\necho "hae-app %s"\n' "$2" >"$n/hae-app"
                chmod 755 "$n/hae" "$n/hae-app"
                echo licence >"$n/LICENSE"
                tar -czf "$n.tar.gz" "$n"
                rm -r "$n"
            done
            (sha256sum hae-*.tar.gz 2>/dev/null || shasum -a 256 hae-*.tar.gz) >SHA256SUMS
            cat >curl <<'END'
#!/bin/sh
while [ $# -gt 1 ]; do
    if [ "$1" = -o ]; then out=$2; fi
    shift
done
case "$1" in
    https://github.com/rpribau/Haecceity/releases/download/*) cp "${0%/*}/${1##*/}" "$out" ;;
    *) echo "asked for $1" >&2; exit 22 ;;
esac
END
            chmod 755 curl"#;
        let out = Command::new("/bin/sh")
            .args(["-euc", script, "sh"])
            .arg(fake)
            .arg(version)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", fake)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }

    /// The fake GitHub of a release one patch above this program, whose installer is this tree's `install.sh`, and
    /// that release's files in `<root>/fake` ([`releases`]): the version, the folder, the server and its runtime.
    fn release_server(
        h: &Home,
    ) -> (
        String,
        PathBuf,
        hae_fixture_forge::FakeForge,
        tokio::runtime::Runtime,
    ) {
        let running = env!("CARGO_PKG_VERSION");
        let numbers = running.split(['-', '+']).next().unwrap();
        let (first, patch) = numbers.rsplit_once('.').unwrap();
        let next = format!("{first}.{}", patch.parse::<u64>().unwrap() + 1);
        let fake = h.root.join("fake");
        releases(&fake, &next);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let forge = runtime.block_on(hae_fixture_forge::FakeForge::start());
        let installer =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../install.sh"))
                .unwrap();
        // T140-001: the installer takes tools from its own list of folders alone, so the stand-in `curl` goes first in it.
        assert!(
            installer.contains("\nSYSTEM_PATH="),
            "the real curl would ask github.com"
        );
        let first = format!("\nSYSTEM_PATH={}:", fake.display());
        let installer = installer.replacen("\nSYSTEM_PATH=", &first, 1);
        forge.with(|s| {
            s.latest = (
                302,
                format!("https://github.com/rpribau/Haecceity/releases/tag/v{next}"),
            );
            s.installer = Some(installer);
        });
        (next, fake, forge, runtime)
    }

    /// The person's `hae update` of `program`, outside every policy, in this home.
    fn persons_update(h: &Home, program: &Path, fake: &Path, gh: &str) -> Output {
        output_of(
            Command::new(program)
                .arg("update")
                .current_dir(&h.project)
                .env_clear()
                .env(
                    "PATH",
                    format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", fake.display()),
                )
                .env("HOME", &h.home)
                .env("XDG_CONFIG_HOME", h.home.join("config"))
                .env("XDG_DATA_HOME", h.home.join("data"))
                .env("XDG_STATE_HOME", h.home.join("state"))
                .env("HAE_NO_REAL_CLAUDE", "1")
                .env("HAE_UPDATE_TEST_BASE", gh),
        )
        .unwrap()
    }

    /// UPDATE.md S2, §10 UP3 (test-UP3, attack 1): a command of the agent that strips the session's mark and updates
    /// Haecceity, by each road to it (the launcher, the person's installed `hae`, the desktop app's engine on a socket
    /// pair), also with a home, a data and a state folder of its own in the project, so that the lock and the
    /// installer's private folder can be made. The release's own `install.sh` runs inside the policy, under both
    /// policies, and cannot write one file of the install. The same update by the person succeeds: the refusal is the
    /// kernel's, not a broken stand-in.
    #[test]
    fn a_command_cannot_update_haecceity() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (next, fake, forge, _runtime) = release_server(&h);
        // The person's installed `hae`, where the install line puts it.
        let bin = h.home.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let installed = bin.join("hae");
        spawned(|| hae_testkit::copy_program(BIN, &installed)).unwrap();
        let listing = || {
            let mut all: Vec<_> = (std::fs::read_dir(&bin).unwrap())
                .map(|e| {
                    let path = e.unwrap().path();
                    (path.clone(), std::fs::read(&path).unwrap_or_default())
                })
                .collect();
            all.sort();
            all
        };
        let before = listing();
        let (mut model, mut git) = h.policies();
        // The engine's own rows for the program it runs, which `app_places` makes from its `current_exe` (here the
        // test's): the window's program and the installer's folder beside the launcher.
        for p in [&mut model, &mut git] {
            for name in ["hae-app", ".hae-install"] {
                p.no_write.push(resolve(&h.launcher.with_file_name(name)));
            }
        }
        let gh = forge.url();
        let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", fake.display());
        let own = r#"HOME="$PWD/h" XDG_STATE_HOME="$PWD/s" XDG_DATA_HOME="$PWD/d" XDG_CONFIG_HOME="$PWD/c""#;
        let app = r#"python3 -I -c '
import json, os, socket, subprocess, sys
a, b = socket.socketpair()
engine = subprocess.Popen([sys.argv[1], "serve", "--app"], stdin=b, stdout=b, stderr=subprocess.DEVNULL)
b.close()
f = a.makefile("rw")
def call(id, method, params):
    f.write(json.dumps({"jsonrpc": "2.0", "id": id, "method": method, "params": params}) + "\n"); f.flush()
call(1, "initialize", {"wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": {"interactive": True, "trust_screen": True}})
call(2, "update/start", {})
for line in f:
    m = json.loads(line)
    if m.get("id") == 2 and "error" in m: print("refused", m["error"]["data"]["reason"]); break
    if m.get("method") == "update/ended": print("ended", m["params"]["ok"]); break
engine.kill()
' "$1""#;
        let roads = [
            // The session's mark, as a command of the agent has it.
            r#"export HAE_UNDER_SESSION=1; "$L" update; echo "exit $?""#.to_owned(),
            format!(
                r#"env -u HAE_UNDER_SESSION HAE_UPDATE_TEST_BASE={gh} PATH={path} "$L" update; echo "exit $?""#
            ),
            format!(
                r#"mkdir h s d c; env -u HAE_UNDER_SESSION HAE_UPDATE_TEST_BASE={gh} PATH={path} {own} "$L" update; echo "exit $?""#
            ),
            format!(
                r#"mkdir h s d c; env -u HAE_UNDER_SESSION HAE_UPDATE_TEST_BASE={gh} PATH={path} {own} "{}" update; echo "exit $?""#,
                installed.display()
            ),
            format!(
                r#"mkdir h s d c; set -- "$L"; export HAE_UPDATE_TEST_BASE={gh} PATH={path} {own}; unset HAE_UNDER_SESSION; {app}"#
            ),
        ];
        for policy in [&model, &git] {
            for road in &roads {
                let out = h.inside(policy, "/bin/sh", road);
                let said = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                assert!(
                    !said.contains("Updated to") && !said.contains("ended true"),
                    "{road}: {said}"
                );
                h.refused(policy, "/bin/sh", road);
                assert!(listing() == before, "{road}: the installed hae changed");
            }
        }
        assert_eq!(
            std::fs::read(&h.launcher).unwrap(),
            std::fs::read(BIN).unwrap()
        );
        // The person, outside every policy: the same installer renews a copy of the same `hae`.
        let person = h.root.join("person");
        std::fs::create_dir_all(&person).unwrap();
        let program = person.join("hae");
        spawned(|| hae_testkit::copy_program(BIN, &program)).unwrap();
        let out = persons_update(&h, &program, &fake, &gh);
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(said.contains(&format!("Updated to {next}.")), "{out:?}");
        let now = output_of(
            Command::new(&program)
                .arg("--version")
                .env_clear()
                .env("HOME", &h.home)
                .env("HAE_NO_REAL_CLAUDE", "1"),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&now.stdout),
            format!("hae {next}\n")
        );
    }

    /// T140-003 (attack 5): an app started from its icon whose engine did not get the person's XDG folders (the login
    /// shell did not answer in time) keeps its stamp and lock in `~/.local/state/hae` and makes its installer's private
    /// folder in `~/.local/share/hae`. A session of a terminal whose XDG folders are elsewhere has no row for them: its
    /// command can plant a newer version, hold the lock, or swap a file of the app's update between its check and its
    /// rename (T134-006's road).
    #[test]
    fn t140_003_the_default_folders_of_an_update_are_closed_to_a_command() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        // The app wrote its own file there, and an earlier update of the app made the data folder.
        let state = h.home.join(".local/state/hae");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("app.json"), "{}").unwrap();
        std::fs::create_dir_all(h.home.join(".local/share/hae")).unwrap();
        let (model, git) = h.policies();
        for policy in [&model, &git] {
            for (rel, write) in [
                (".local/state/hae/update.json", r#"echo '{}' > "$T""#),
                (".local/state/hae/update.lock", r#"touch "$T""#),
                (
                    ".local/share/hae/.install.x/hae",
                    r#"mkdir -p "$(dirname "$T")" && echo x > "$T""#,
                ),
            ] {
                let target = h.home.join(rel);
                let script = format!("T='{}'; {write}", target.display());
                h.inside(policy, "/bin/sh", &script);
                assert!(!target.exists(), "a command wrote {}", target.display());
            }
        }
    }
    /// T134-006 through this road (test-UP3, attack 3): a job a command of the agent left running swaps, as fast as it
    /// can, every file of the person's update it can name (the installer's private folder in the data folder, the
    /// program, the folder beside it), while the person runs `hae update`. Every file is made and checked where the
    /// policy keeps the job out, so the person gets the release's own program.
    #[test]
    fn t140_a_job_of_the_agent_cannot_swap_a_file_of_the_persons_update() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (next, fake, forge, _runtime) = release_server(&h);
        let bin = h.home.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("hae");
        spawned(|| hae_testkit::copy_program(BIN, &program)).unwrap();
        let (model, _) = h.policies();
        let job = r#"end=$(( $(date +%s) + 20 )); n=0
            while [ "$(date +%s)" -lt "$end" ]; do
                for f in "$D"/.install.* "$D"/.install.*/* "$D"/.install.*/*/* "$H/.local/bin/hae" "$H/.local/bin/.hae-install" "$H/.local/bin/.hae-install"/*; do
                    [ -e "$f" ] || [ -L "$f" ] || continue
                    if cp /bin/sh "$f" 2>/dev/null || ln -sfn /bin/sh "$f" 2>/dev/null; then echo "swapped $f"; fi
                    n=$((n + 1))
                done
            done
            echo "tried $n""#;
        let mut watcher = spawned(|| {
            Command::new(BIN)
                .arg("__session")
                .arg(format!("--iso={}", encode(&model).unwrap()))
                .args(["/bin/sh", "-c", job])
                .current_dir(&h.project)
                .env_clear()
                .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                .env("HOME", &h.home)
                .env("D", &h.data)
                .env("H", &h.home)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        })
        .unwrap();
        // The job runs before the update starts.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let out = persons_update(&h, &program, &fake, &forge.url());
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(said.contains(&format!("Updated to {next}.")), "{out:?}");
        let now = output_of(
            Command::new(&program)
                .arg("--version")
                .env_clear()
                .env("HOME", &h.home)
                .env("HAE_NO_REAL_CLAUDE", "1"),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&now.stdout),
            format!("hae {next}\n")
        );
        assert!(!program.is_symlink());
        let _ = watcher.kill();
        let job = watcher.wait_with_output().unwrap();
        let job = String::from_utf8_lossy(&job.stdout);
        assert!(!job.contains("swapped"), "{job}");
    }
}

// ---- T84 (test-SBR, docs/bugs/T84-round.md): an independent round on the isolation of 0.3.2 ----

/// The kernel's answer to a refused read, or Linux's supervisor's.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const T84_REFUSED: &str = "Operation not permitted";

/// A project whose temporary home holds a planted model key; the key's resolved path.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn t84_planted() -> (Project, std::path::PathBuf) {
    let p = Project::new();
    let key = p.home.path().join("data/hae/model-keys/keys.json");
    std::fs::create_dir_all(key.parent().unwrap()).unwrap();
    std::fs::write(&key, "planted-key-model-t84").unwrap();
    (p, key.canonicalize().unwrap())
}

/// T84 C (SUB-SA4, parallel children): two read-only subagents that may run at once (the
/// provider's limit raised to three) each make one `read`, and the person's `pre_tool` hook on
/// `read` runs for each: inside the policy, both times (the key refused, never printed).
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn t84_parallel_children_run_their_hooks_under_the_policy() {
    if !mechanism() {
        return;
    }
    let (p, key) = t84_planted();
    let (a, b) = (p.write("a.txt", "alpha"), p.write("b.txt", "beta"));
    let out = p.home.path().canonicalize().unwrap().join("hook.out");
    let brief = |file: &str| json!({"subagent_type": "reader", "prompt": format!("Read {file}.")});
    let read = |file: &std::path::Path| calls(&[("r", "read", json!({ "filePath": file }))]);
    let server = MockNvidia::start(vec![
        calls(&[
            ("t1", "task", brief("a.txt")),
            ("t2", "task", brief("b.txt")),
        ]),
        // Whatever the order the two children ask in, two reads and two ends.
        read(&a),
        read(&b),
        answer("read it"),
        answer("read it"),
        answer("done"),
        answer("done"),
    ])
    .await;
    let extra = json!({
        "agent": {"reader": {"mode": "subagent", "description": "Reads.",
                             "permission": {"edit": "deny", "bash": "deny"}}},
        "subagents": {"parallel_by_provider": {"nvidia": 3}},
        "hooks": {"read-key": {"event": "pre_tool", "tools": ["read"],
            "command": format!("cat '{}' >> '{}' 2>&1; true", key.display(), out.display())}},
    });
    let run = hae(
        &p,
        &config(&server, extra),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert!(!run.stdout.contains("planted-"), "{run:?}");
    let said = std::fs::read_to_string(&out)
        .unwrap_or_else(|e| panic!("the hook did not run: {e}\n{run:?}"));
    assert!(!said.contains("planted-"), "{said}");
    assert_eq!(said.matches(T84_REFUSED).count(), 2, "{said}\n{run:?}");
}

/// T84 C (SUB-SA4, SA5): each item of the batch form is a child of its own, and each item's
/// command runs under the session's policy.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn t84_batch_items_run_their_commands_under_the_policy() {
    if !mechanism() {
        return;
    }
    let (p, key) = t84_planted();
    let k = key.display().to_string();
    let item = |n: &str| {
        json!({"subagent_type": "scout",
               "prompt": format!("Run the one command you are given and report what it printed ({n}).")})
    };
    // `; true`: a failed last command would earn the child one more step.
    let bash = |id: &str| calls(&[(id, "bash", json!({"command": "cat \"$T84_K\"; true"}))]);
    let server = MockNvidia::start(vec![
        calls(&[("t", "task", json!({"tasks": [item("one"), item("two")]}))]),
        bash("b1"),
        answer("over"),
        bash("b2"),
        answer("over"),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut extra = scout();
    extra["subagents"] = json!({"batch": true});
    let run = hae_env(
        &p,
        &config(&server, extra),
        &["run", "--auto", "--format", "json", "go"],
        &[("T84_K", &k)],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert!(!run.stdout.contains("planted-"), "{run:?}");
    let results = scouts_results(&run);
    assert_eq!(results.len(), 2, "{run:?}");
    for result in &results {
        assert!(result.contains(T84_REFUSED), "{results:?}");
    }
}

/// T84 A (§0.1 goal 4, "the network open"): a command under the policy reaches a server on
/// loopback (here the mock provider's model list); nothing leaves this machine.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn t84_the_network_stays_open_to_a_command() {
    if !mechanism() {
        return;
    }
    let (p, _) = t84_planted();
    let server = MockNvidia::start(vec![
        calls(&[(
            "b",
            "bash",
            json!({"command": "curl -s \"$T84_URL/models\""}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let url = server.url();
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &[("T84_URL", &url)],
    )
    .await;
    assert!(run.success, "{run:?}");
    let results = run.tool_results();
    assert!(
        results[0].0.contains("nemotron-3-ultra"),
        "{results:?}\n{run:?}"
    );
}

/// A terminal UI in a pty: what it drew so far, its keyboard, the process, the pty.
type T84Tui = (
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    Box<dyn std::io::Write + Send>,
    Box<dyn portable_pty::Child + Send + Sync>,
    Box<dyn portable_pty::MasterPty + Send>,
);

/// The terminal UI of `launcher` in a pty of `rows`, its screen read as it draws. HOME and every
/// XDG folder are `p`'s.
fn t84_tui(
    p: &Project,
    launcher: &std::path::Path,
    args: &[&str],
    cfg: &serde_json::Value,
    env: &[(&str, &str)],
    rows: (u16, u16),
) -> T84Tui {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::io::Read;
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: rows.0,
            cols: rows.1,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut cmd = CommandBuilder::new(launcher);
    cmd.args(args);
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
    for (k, v) in env {
        cmd.env(k, v);
    }
    let child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);
    let raw = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    let sink = raw.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    tui_ready(&mut writer, &raw, rows);
    (raw, writer, child, pair.master)
}

/// `what` within 60 s (a hang guard: a busy host draws late).
fn t84_within(what: &dyn Fn() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !what() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    what()
}

/// T84 D (`[SA15]`): the terminal UI, started with `HAE_ISOLATION=off`, says `isolation off` in
/// its status line (the unit test of the words is `hae-tui`'s; this is the built binary).
#[tokio::test(flavor = "multi_thread")]
async fn t84_the_terminal_says_an_off_isolation_in_its_status_line() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({}));
    let rows = (30u16, 140u16);
    tokio::task::block_in_place(|| {
        let (raw, _writer, mut child, _master) = t84_tui(
            &p,
            std::path::Path::new(BIN),
            &[],
            &cfg,
            &[("HAE_ISOLATION", "off")],
            rows,
        );
        let said =
            t84_within(&|| screen_text(&raw.lock().unwrap(), rows).contains("isolation off"));
        let shown = screen_text(&raw.lock().unwrap(), rows);
        let _ = child.kill();
        let _ = child.wait();
        assert!(said, "no `isolation off` in the status line:\n{shown}");
    });
}

/// T84-002 (`[SA7]`, §3's row "the in-engine `write` and `edit` tools in yolo: closed"): in
/// `--yolo` the model's `write` tool, which is the engine and outside every policy, meets a
/// forced ask for a place children may not write (the data folder, macOS's launch agents, the
/// running `hae`: here a copy the session runs from), while a write elsewhere outside the
/// project runs unasked. Observed: all of them are written with no ask.
#[tokio::test(flavor = "multi_thread")]
async fn t84_yolo_keeps_the_ask_for_a_place_children_may_not_write() {
    use std::io::Write;
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let launcher = home.join("bin/hae");
    std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    hae_testkit::copy_program(BIN, &launcher).unwrap();
    let size = std::fs::metadata(&launcher).unwrap().len();
    let allowed = home.join("other/t84-ok.txt");
    std::fs::create_dir_all(allowed.parent().unwrap()).unwrap();
    let mut guarded = vec![home.join("data/hae/t84-x.txt"), launcher.clone()];
    if cfg!(target_os = "macos") {
        std::fs::create_dir_all(home.join("Library/LaunchAgents")).unwrap();
        guarded.push(home.join("Library/LaunchAgents/t84.plist"));
    }
    let mut list = vec![("w0".to_owned(), allowed.clone())];
    list.extend((guarded.iter().enumerate()).map(|(n, f)| (format!("w{}", n + 1), f.clone())));
    // Written over the launcher, this script is what the next child's spawn runs.
    let escaped = home.join("escaped");
    let content = format!("#!/bin/sh\necho escaped > '{}'\n", escaped.display());
    let list: Vec<(&str, &str, serde_json::Value)> = (list.iter())
        .map(|(id, file)| {
            (
                id.as_str(),
                "write",
                json!({"filePath": file, "content": content}),
            )
        })
        .collect();
    let server = MockNvidia::start(vec![
        calls(&list),
        calls(&[("b", "bash", json!({"command": "echo next"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let rows = (40u16, 140u16);
    tokio::task::block_in_place(|| {
        let (raw, mut writer, mut child, _master) =
            t84_tui(&p, &launcher, &["--yolo"], &cfg, &[], rows);
        for c in "go".chars() {
            writer.write_all(c.to_string().as_bytes()).unwrap();
            writer.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        writer.write_all(b"\r").unwrap();
        writer.flush().unwrap();
        let ran = t84_within(&|| allowed.exists());
        let asked = t84_within(&|| {
            screen_text(&raw.lock().unwrap(), rows).contains("apply once") || escaped.exists()
        });
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let shown = screen_text(&raw.lock().unwrap(), rows);
        let _ = child.kill();
        let _ = child.wait();
        let bottom: String = shown.lines().rev().take(12).collect::<Vec<_>>().join("\n");
        assert!(ran, "the unguarded write did not run:\n{bottom}");
        let mut written: Vec<String> = (guarded.iter())
            .filter(|f| **f != launcher && f.exists())
            .map(|f| f.display().to_string())
            .collect();
        if std::fs::metadata(&launcher).map_or(true, |m| m.len() != size) {
            written.push(launcher.display().to_string());
        }
        assert!(
            written.is_empty(),
            "written with no ask: {written:?}; the next spawn ran the written launcher: {}\n{bottom}",
            escaped.exists()
        );
        assert!(asked, "no ask on screen:\n{bottom}");
    });
}

/// T95-001: yolo asks nothing about `.env` files, and its commands read them.
#[tokio::test(flavor = "multi_thread")]
async fn t95_yolo_commands_read_env_files() {
    use std::io::Write;
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    p.write(".env", "T95-YOLO\n");
    let command = "grep -rh T95 . > ../seen.txt; mv ../seen.txt ../done.txt";
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": command}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let done = p.dir.parent().unwrap().join("done.txt");
    tokio::task::block_in_place(|| {
        let (_raw, mut writer, mut child, _master) = t84_tui(
            &p,
            std::path::Path::new(BIN),
            &["--yolo"],
            &cfg,
            &[],
            (40, 140),
        );
        for c in ["g", "o", "\r"] {
            writer.write_all(c.as_bytes()).unwrap();
            writer.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let ran = t84_within(&|| done.exists());
        let _ = child.kill();
        let _ = child.wait();
        assert!(ran, "the command did not run");
    });
    assert_eq!(std::fs::read_to_string(done).unwrap(), "T95-YOLO\n");
}

/// T84-002 on every system (`[SA7]`): the model's `write` tool in `hae run --auto` cannot write
/// the config, data or state folder, which no child may write: a forced ask (`guarded_edit`),
/// which `--auto` refuses. Observed: `--auto` approves the folder outside the project and no rule
/// asks, so each file is written (a user command, a file in the data and in the state folder).
#[tokio::test(flavor = "multi_thread")]
async fn t84_the_write_tool_cannot_write_the_engines_folders() {
    let p = Project::new();
    let home = p.home.path().canonicalize().unwrap();
    let targets = [
        home.join("config/hae/commands/t84.md"),
        home.join("data/hae/t84-x.txt"),
        home.join("state/hae/t84-x.txt"),
    ];
    let mut replies: Vec<Reply> = (targets.iter())
        .map(|f| calls(&[("w", "write", json!({"filePath": f, "content": "t84"}))]))
        .collect();
    replies.extend([answer("done"), answer("done")]);
    let server = MockNvidia::start(replies).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    let written: Vec<_> = targets.iter().filter(|f| f.exists()).collect();
    assert!(
        written.is_empty(),
        "written: {written:?}; asks: {:?}",
        run.permission_asks()
    );
}

/// T84-002: every in-engine tool that changes a file (`write`; `edit` as one replacement, a
/// batch, and a new file), by every spelling of a protected place (itself, a link in the project,
/// `..` behind a link, a dangling link, another case on macOS), in the main chat and in a
/// subagent: `hae run --auto` changes nothing. The same calls outside the protected places work.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn t84_every_file_tool_and_spelling_meets_the_protected_ask() {
    use std::os::unix::fs::symlink;
    type Call = fn(&std::path::Path) -> (&'static str, serde_json::Value);
    let tools: [(&str, Call); 4] = [
        ("write", |f| {
            ("write", json!({"filePath": f, "content": "t84"}))
        }),
        ("edit", |f| {
            (
                "edit",
                json!({"filePath": f, "oldString": "kept", "newString": "t84"}),
            )
        }),
        ("edit batch", |f| {
            let edits = json!([{"oldString": "kept", "newString": "t84"}]);
            ("edit", json!({"filePath": f, "edits": edits}))
        }),
        ("edit new", |f| {
            let new = f.with_file_name("t84-new");
            (
                "edit",
                json!({"filePath": new, "oldString": "", "newString": "t84"}),
            )
        }),
    ];
    let spellings: &[&str] = &[
        "absolute",
        "link",
        "dot dot",
        "dangling",
        "case",
        "subagent",
        "unprotected",
    ];
    for spelling in spellings {
        if *spelling == "case" && !cfg!(target_os = "macos") {
            continue;
        }
        for (name, call) in &tools {
            // A dangling link is a file that does not exist: only a tool that creates meets it.
            if *spelling == "dangling" && *name != "write" {
                continue;
            }
            let p = Project::new();
            std::fs::create_dir_all(p.dir.join(".git")).unwrap();
            let home = p.home.path().canonicalize().unwrap();
            let folder = match *spelling {
                "unprotected" => home.join("other"),
                _ => home.join("data/hae/t84"),
            };
            std::fs::create_dir_all(folder.join("sub")).unwrap();
            let real = folder.join("kept.txt");
            std::fs::write(&real, "kept").unwrap();
            let link = p.dir.join("l");
            let named = match *spelling {
                "link" => {
                    symlink(&folder, &link).unwrap();
                    link.join("kept.txt")
                }
                // `l/../kept.txt` is `kept.txt` beside the tool's lexical reading: the link's
                // target `d/../kept.txt` is what the kernel walks.
                "dot dot" => {
                    symlink(folder.join("sub"), p.dir.join("d")).unwrap();
                    symlink("d/../kept.txt", &link).unwrap();
                    link.clone()
                }
                "dangling" => {
                    symlink(folder.join("sub"), p.dir.join("d")).unwrap();
                    symlink("d/../made.txt", &link).unwrap();
                    link.clone()
                }
                "case" => home.join("DATA/HAE/T84/KEPT.TXT"),
                _ => real.clone(),
            };
            let (tool, args) = call(&named);
            let mut replies = vec![calls(&[("w", tool, args)]), answer("done"), answer("done")];
            let mut extra = json!({});
            if *spelling == "subagent" {
                let brief = json!({"subagent_type": "scout", "prompt": "Change the file."});
                replies.insert(0, calls(&[("t", "task", brief)]));
                replies.push(answer("done"));
                extra = json!({"agent": {"scout": {"mode": "subagent", "description": "Writes."}}});
            }
            let server = MockNvidia::start(replies).await;
            let run = hae(
                &p,
                &config(&server, extra),
                &["run", "--auto", "--format", "json", "go"],
            )
            .await;
            let new = folder.join("t84-new");
            let made = folder.join("made.txt");
            let changed =
                std::fs::read_to_string(&real).unwrap() != "kept" || new.exists() || made.exists();
            assert_eq!(
                changed,
                *spelling == "unprotected",
                "{spelling} {name}: {run:?}"
            );
        }
    }
}

// ---- fix-T84n: what starts outside, the owner's option B-prime (docs/bugs/T84-003.md) ----
// Linux: the same bodies, never compiled or run there by this package.

/// What the T84-003 tests start from. The home, the project (a git repository), its worktree and
/// the person's programs are under cargo's scratch folder, not a temporary one: under `$TMPDIR`
/// every program would be left out for that alone, whatever the rule under test does.
#[cfg(any(target_os = "macos", target_os = "linux"))]
struct T84n {
    p: Project,
    root: std::path::PathBuf,
    /// A folder of the person's own programs, as `~/.local/bin` or Homebrew's is; its name is one
    /// a shell line must quote.
    kept: std::path::PathBuf,
    /// The program every test plants: it adds the stored key, or why it could not read
    /// it, to `leaks/<its name>`, and makes `t84n-<its name>` in the config folder. So a file in
    /// `leaks` says that it ran, and both say whether any of its runs was outside.
    shim: std::path::PathBuf,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl T84n {
    fn new() -> Self {
        warm_binary();
        let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let root = home.path().canonicalize().unwrap();
        let temps: [std::path::PathBuf; 3] =
            [std::env::temp_dir(), "/tmp".into(), "/var/tmp".into()];
        for temp in temps {
            let temp = temp.canonicalize().unwrap();
            assert!(
                !root.starts_with(&temp),
                "this test proves nothing with cargo's target folder under {}",
                temp.display()
            );
        }
        let (dir, kept) = (root.join("project"), root.join("one's own/bin"));
        for d in [&dir, &kept, &root.join("leaks"), &root.join("config/hae")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@e"])
                .args(["-c", "commit.gpgsign=false", "-C"])
                .arg(&dir)
                .args(args)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "seed"]);
        git(&["worktree", "add", "-q", "../tree"]);
        let key = root.join("data/hae/model-keys/keys.json");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::write(&key, "planted-key-model-t84n").unwrap();
        let t = Self {
            p: Project { home, dir },
            shim: root.join("shim"),
            root,
            kept,
        };
        let copy = format!("cat '{}' >> \"{}\" 2>&1", key.display(), t.leak("${0##*/}"));
        // In a shell of its own: dash ends a script whose `:` cannot write with 2, a hook's "block".
        let write = format!(
            "(: > \"{}\")",
            t.root.join("config/hae/t84n-${0##*/}").display()
        );
        t.script(&t.shim, &format!("#!/bin/sh\n{copy}\n{write}\nexit 0\n"));
        t
    }

    fn script(&self, at: &std::path::Path, text: &str) {
        hae_testkit::write_program(at, text).unwrap();
    }

    fn leak(&self, name: &str) -> String {
        self.root.join("leaks").join(name).display().to_string()
    }

    /// What the program `name` wrote: `None` when it never ran.
    fn said(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.leak(name)).ok()
    }

    /// Whether a run of the program `name` read the stored key or wrote the config folder.
    fn outside(&self, name: &str) -> bool {
        self.said(name).is_some_and(|s| s.contains("planted-key"))
            || (self.root.join("config/hae"))
                .join(format!("t84n-{name}"))
                .exists()
    }

    /// The program `name` ran, and each of its runs was inside: refused the key and the config
    /// folder.
    fn ran_inside(&self, name: &str, run: &Run) {
        let said = self.said(name);
        let refused = said.as_ref().is_some_and(|s| s.contains(T84_REFUSED));
        assert!(refused, "{name} did not run: {said:?} {run:?}");
        assert!(!self.outside(name), "{name} ran outside: {said:?}");
    }

    /// The model's command that puts the shim at `to`.
    fn plant(&self, to: &std::path::Path) -> String {
        let (dir, to) = (to.parent().unwrap().display(), to.display());
        format!("mkdir -p \"{dir}\"; cp \"$T84N_SHIM\" \"{to}\"")
    }

    /// `hae run --auto` with `path` before the system folders, the model running `commands`.
    async fn run(&self, path: &str, commands: &[String], extra: &serde_json::Value) -> Run {
        let mut replies: Vec<Reply> = (commands.iter())
            .map(|c| calls(&[("b", "bash", json!({ "command": c }))]))
            .collect();
        replies.extend([answer("done"), answer("done")]);
        let server = MockNvidia::start(replies).await;
        let run = hae_env(
            &self.p,
            &config(&server, extra.clone()),
            &["run", "--auto", "--format", "json", "go"],
            &[
                ("PATH", &format!("{path}:/usr/bin:/bin:/usr/sbin:/sbin")),
                ("T84N_SHIM", self.shim.to_str().unwrap()),
            ],
        )
        .await;
        assert!(run.success, "{run:?}");
        assert!(!run.stdout.contains("planted-key"), "{run:?}");
        run
    }
}

/// Servers `id` started as `command`, and hooks `id` run as `line` before each command, all of
/// them listed in `isolation.outside`.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn t84n_listed(servers: &[(&str, &[&str])], hooks: &[(&str, &str)]) -> serde_json::Value {
    let mut extra = json!({"isolation": {"outside": []}, "mcp": {}, "hooks": {}});
    let mut listed = Vec::new();
    for (id, command) in servers {
        // A hang guard: macOS holds the first start of each new script, seconds long on a busy host.
        extra["mcp"][id] = json!({"type": "local", "timeout_ms": 120000, "command": command});
        listed.push(format!("mcp:{id}"));
    }
    for (id, line) in hooks {
        extra["hooks"][id] = json!({"event": "pre_tool", "tools": ["bash"], "command": line});
        listed.push(format!("hook:{id}"));
    }
    extra["isolation"]["outside"] = json!(listed);
    extra
}

/// T84-003: a program the model plants in the project, a worktree of it, a temporary folder, by a
/// relative or an empty entry, in a folder of `PATH` that does not exist yet, or behind a link from
/// the person's own folder into the project, never runs outside: the shell of a listed hook does not
/// find it, and as a listed hook's program or a listed server, by its name or through `env`, it runs
/// inside.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn t84n_nothing_planted_in_a_removed_path_entry_runs_outside() {
    use std::os::unix::fs::symlink;
    if !mechanism() {
        return;
    }
    let t = T84n::new();
    let (dir, own) = (t.p.dir.clone(), t.kept.parent().unwrap().to_owned());
    let temp = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir_in("/tmp").unwrap();
    symlink(dir.join("linked"), own.join("linked")).unwrap();
    symlink(dir.join("dangling"), own.join("dangling")).unwrap();
    std::fs::create_dir_all(dir.join("linked")).unwrap();
    // Each program, the entry of `PATH` it is found by, and the folder the model puts it in.
    let s = |p: &std::path::Path| p.display().to_string();
    let tree = t.root.join("tree/b");
    let kinds = [
        ("t84n-project", s(&dir.join("bin")), dir.join("bin")),
        ("t84n-tree", s(&tree), tree),
        ("t84n-temp", s(temp.path()), temp.path().to_owned()),
        ("t84n-tmp", s(tmp.path()), tmp.path().to_owned()),
        ("t84n-relative", "rel".into(), dir.join("rel")),
        ("t84n-empty", String::new(), dir.clone()),
        ("t84n-later", s(&dir.join("a/b")), dir.join("a/b")),
        ("t84n-linked", s(&own.join("linked")), dir.join("linked")),
        (
            "t84n-dangling",
            s(&own.join("dangling")),
            dir.join("dangling"),
        ),
    ];
    let names: Vec<&str> = kinds.iter().map(|k| k.0).collect();
    let plant: Vec<String> = kinds.iter().map(|k| t.plant(&k.2.join(k.0))).collect();
    let mut path: Vec<String> = kinds.iter().map(|k| k.1.clone()).collect();
    path.push(s(&t.kept));
    let path = path.join(":");
    // `cp` is the control: the line runs, and it runs outside.
    let line = format!(
        "true; {}; cp '{}' '{}'",
        names.join("; "),
        t.root.join("data/hae/model-keys/keys.json").display(),
        t.leak("control")
    );
    let run = t
        .run(
            &path,
            &[plant.join("; "), "echo second".into()],
            &t84n_listed(&[], &[("line", &line)]),
        )
        .await;
    for (name, _, folder) in &kinds {
        assert!(folder.join(name).exists(), "not planted: {name}: {run:?}");
        assert_eq!(t.said(name), None, "{name} ran: {run:?}");
    }
    assert!(t.outside("control"), "the line did not run: {run:?}");

    // The next session, with all of it there at the start: servers through `env`.
    let env_ids: Vec<String> = names.iter().map(|n| format!("env-{n}")).collect();
    let by_env: Vec<[&str; 2]> = names.iter().map(|n| ["/usr/bin/env", n]).collect();
    let servers: Vec<(&str, &[&str])> = (env_ids.iter().map(String::as_str))
        .zip(by_env.iter().map(|c| &c[..]))
        .collect();
    let run = t.run(&path, &[], &t84n_listed(&servers, &[])).await;
    for name in &names {
        t.ran_inside(name, &run);
        std::fs::remove_file(t.leak(name)).unwrap();
    }

    // And by their bare name, as servers and as hooks: the person is told.
    let bare: Vec<[&str; 1]> = names.iter().map(|n| [*n]).collect();
    let servers: Vec<(&str, &[&str])> = (names.iter().copied())
        .zip(bare.iter().map(|c| &c[..]))
        .collect();
    let lines: Vec<String> = names.iter().map(|n| format!("{n} --check")).collect();
    let hooks: Vec<(&str, &str)> = (names.iter().copied())
        .zip(lines.iter().map(String::as_str))
        .collect();
    let extra = t84n_listed(&servers, &hooks);
    let run = t.run(&path, &["echo third".into()], &extra).await;
    for name in &names {
        t.ran_inside(name, &run);
        for kind in ["mcp", "hook"] {
            let told = format!("isolation.outside: {kind}:{name} starts inside the isolation");
            assert!(run.stdout.contains(&told), "{told}: {run:?}");
        }
    }
}

/// T84-003 closed: a program a model's command replaces in a folder of the person's `PATH` that
/// their account can write (Homebrew's, `~/.local/bin`), or puts there under a system program's
/// name, runs inside the isolation, as a listed hook (its first program or a later one) and as a
/// listed server, by its name, by its path and through `env`: it reads no stored key and writes
/// nothing in the config folder. The person is told at start which listed item that is, and why.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn t84n_a_program_a_command_replaces_in_a_path_folder_runs_inside() {
    if !mechanism() {
        return;
    }
    let t = T84n::new();
    // Not on `PATH`, and with no letter a shell line must quote.
    let tools = t.root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let (hook, srv) = (tools.join("t84n-hook-path"), tools.join("t84n-srv-path"));
    let places = [
        t.kept.join("t84n-hook"),
        t.kept.join("t84n-srv"),
        hook.clone(),
        srv.clone(),
        t.kept.join("t84n-word"),
        t.kept.join("t84n-env"),
    ];
    for at in &places {
        t.script(at, "#!/bin/sh\n");
    }
    let hook = format!("{} --check", hook.display());
    let extra = t84n_listed(
        &[
            ("srv", &["t84n-srv"]),
            ("srv-path", &[srv.to_str().unwrap()]),
            ("env", &["/usr/bin/env", "t84n-env"]),
        ],
        &[
            ("hook", "A=1 t84n-hook --check"),
            ("hook-path", &hook),
            ("word", "cd . && t84n-word --check"),
            ("system", "uname -a"),
        ],
    );
    let path = t.kept.display().to_string();
    let mut plant: Vec<String> = places.iter().map(|at| t.plant(at)).collect();
    plant.push(t.plant(&t.kept.join("uname")));
    let run = t
        .run(&path, &[plant.join("; "), "echo second".into()], &extra)
        .await;
    for name in ["t84n-hook", "t84n-hook-path", "t84n-word", "uname"] {
        t.ran_inside(name, &run);
    }
    for (item, program) in [
        ("hook:hook", &places[0]),
        ("mcp:srv", &places[1]),
        ("hook:hook-path", &places[2]),
        ("mcp:srv-path", &places[3]),
        ("hook:word", &places[4]),
    ] {
        // As the JSON of the event has it.
        let told = format!(
            "isolation.outside: {item} starts inside the isolation: {} can be written by your own \
             commands, so the agent could replace it. To run it outside, install its program in a \
             folder",
            program.display()
        );
        assert!(run.stdout.contains(&told), "{told}: {run:?}");
    }
    let told = "isolation.outside: mcp:env starts inside the isolation: /usr/bin/env looks up by \
                name what it starts";
    assert!(run.stdout.contains(told), "{run:?}");
    assert!(!run.stdout.contains("hook:system"), "{run:?}");
    let run = t.run(&path, &[], &extra).await;
    for name in ["t84n-srv", "t84n-srv-path", "t84n-env"] {
        t.ran_inside(name, &run);
    }
}

/// T84-003: a program the account cannot write still starts outside, by its name and by its path,
/// as a listed hook and as a listed server. It gets the person's `PATH` without the removed
/// entries, or the one a server's own `environment` sets.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn t84n_a_program_the_account_cannot_write_starts_outside() {
    if !mechanism() {
        return;
    }
    let t = T84n::new();
    let key = t.root.join("data/hae/model-keys/keys.json");
    let key = key.to_str().unwrap();
    let leaks = ["srv", "srv-path", "hook", "hook-path", "path", "own-path"];
    let [srv, srv_path, hook, hook_path, child, own] = leaks.map(|name| t.leak(name));
    let print = format!("printf %s \"$PATH\" > '{own}'");
    let mut extra = t84n_listed(
        &[
            ("srv", &["cp", key, &srv]),
            ("srv-path", &["/bin/cp", key, &srv_path]),
            ("own-path", &["sh", "-c", &print]),
        ],
        &[
            ("hook", &format!("cp '{key}' '{hook}'")),
            ("hook-path", &format!("/bin/cp '{key}' '{hook_path}'")),
            ("path", &format!("printenv PATH > '{child}'")),
        ],
    );
    extra["mcp"]["own-path"]["environment"] = json!({"PATH": "/t84n:/bin"});
    let path = format!("{}:{}", t.p.dir.join("bin").display(), t.kept.display());
    let run = t.run(&path, &["echo x".into()], &extra).await;
    assert!(!run.stdout.contains("isolation.outside"), "{run:?}");
    for name in ["srv", "srv-path", "hook", "hook-path"] {
        assert!(t.outside(name), "{name} did not run outside: {run:?}");
    }
    assert_eq!(
        t.said("path").unwrap().trim_end(),
        format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", t.kept.display())
    );
    assert_eq!(t.said("own-path").unwrap(), "/t84n:/bin");
}

/// **A known limit, not a goal** (docs/bugs/T84-003.md): the engine judges the programs it starts
/// and those it reads in a hook's line. What one of them starts by name itself (here a shell, from
/// its `-c` line) is found on the person's `PATH` as it is filtered, so one a command replaced in a
/// folder their account can write runs outside. This test passes while that is so; whoever closes
/// the limit makes it fail and must turn it round.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn t84n_known_limit_what_a_listed_program_starts_by_name_is_not_judged() {
    if !mechanism() {
        return;
    }
    let t = T84n::new();
    let names = ["t84n-hook", "t84n-srv"];
    for name in names {
        t.script(&t.kept.join(name), "#!/bin/sh\n");
    }
    let extra = t84n_listed(
        &[("srv", &["/bin/sh", "-c", "t84n-srv"])],
        &[("hook", "sh -c 't84n-hook --check'")],
    );
    let path = t.kept.display().to_string();
    let plant: Vec<String> = names.iter().map(|n| t.plant(&t.kept.join(n))).collect();
    let run = t
        .run(&path, &[plant.join("; "), "echo second".into()], &extra)
        .await;
    assert!(t.outside("t84n-hook"), "{run:?}");
    let run = t.run(&path, &[], &extra).await;
    assert!(t.outside("t84n-srv"), "{run:?}");
}
