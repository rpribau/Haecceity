//! SB0 (docs/design/SANDBOX-CHILDREN.md §5.1): the contract base of the isolation, through the
//! built binary with HOME and every XDG folder in a temp dir and the mock provider. The launcher
//! starts nothing without a decision; `--iso=off` is today's launch; the mode is "off: not built"
//! on every system until SB1 (macOS) and SB2 (Linux), and says so at start and in `hae doctor`.
//! SB1, SB2 and later append their own tests here.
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

/// The start line, once, on stderr before the engine starts (none on macOS, where SB1 makes the
/// mode full); and a `bash` call still runs
/// (its syntax check and the command both through the launcher with `--iso=off`).
#[tokio::test(flavor = "multi_thread")]
async fn the_start_line_says_not_built_and_commands_run() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({ "command": "echo sb0-ran" }))]),
        answer("done"),
    ])
    .await;
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "go"],
        &[("NVIDIA_API_KEY", "nvapi-dummy-sb0")],
    )
    .await;
    assert!(run.success, "{run:?}");
    let line = "isolation: off: not built for this system. Commands the agent runs can read \
                your stored keys and change Haecceity's settings; hae doctor says more.\n";
    // SB1, SB2: macOS and Linux have it built ("not built" is said elsewhere only), and where
    // the mode is full there is no start line.
    let built = cfg!(any(target_os = "macos", target_os = "linux"));
    assert_eq!(
        run.stderr.matches(line).count(),
        usize::from(!built),
        "{run:?}"
    );
    let lines = usize::from(!isolation_on_here());
    assert_eq!(run.stderr.matches("isolation:").count(), lines, "{run:?}");
    let sent = server.requests();
    let results = tool_messages(sent.last().unwrap());
    assert!(
        results.iter().any(|(_, text)| text.contains("sb0-ran")),
        "{results:?}"
    );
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
    // SB1, SB2: where it is on the default is on (`doctor_says_the_isolation_is_on` below); on
    // a Linux that refuses a part, a warning (`linux::the_doctor_row_and_the_start_line`).
    let default = if isolation_on_here() {
        "ok    isolation   on: the commands the agent runs cannot read your stored keys or \
         change Haecceity's settings\n"
    } else if cfg!(target_os = "linux") {
        "warn  isolation   "
    } else {
        "warn  isolation   off: not built for this system; the commands the agent runs can \
         read your stored keys and change Haecceity's settings\n"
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
    // SB2: on Linux the children's Landlock domain refuses `/proc/<hae>/environ`, so the row is
    // not said there while the isolation is on (`linux::the_engines_environment_is_out_of_reach`).
    assert_eq!(
        run.stdout.contains(
            "warn  isolation   a key is in your environment (NVIDIA_API_KEY): the commands the \
             agent runs can read it from Haecceity's own environment\n"
        ),
        !(cfg!(target_os = "linux") && isolation_on_here()),
        "{run:?}"
    );
    // The claim that a stored key is out of their reach only where the mode is full (macOS).
    assert_eq!(
        run.stdout.contains("hae key set keeps it"),
        cfg!(target_os = "macos"),
        "{run:?}"
    );
    assert!(!run.stdout.contains(PLANTED) && !run.stderr.contains(PLANTED));
}

/// SB4a: the model cannot put an item in `isolation.outside`. The person's config file is a
/// guarded place: an `edit` or `write` of it is a forced ask (`--auto` refuses it) and a `bash`
/// command writing it is refused (by the kernel on macOS, by the fallback gate elsewhere); a project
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

/// SB1 (docs/design/SANDBOX-CHILDREN.md §5.2): macOS. Every test is a real child under the real
/// launcher that tries each read and write and must fail, on a temporary home with planted values;
/// nothing here opens a window, submits a job or leaves a file outside the temporary folders. With
/// `HAE_TEST_EXPECT_ISOLATION=full` (CI) a machine without the mechanism fails instead of skipping.
#[cfg(target_os = "macos")]
mod macos {
    use std::collections::BTreeMap;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use hae_config::child::{Policy, encode};
    use hae_core::isolation::{policies, resolve};
    use serde_json::json;

    use super::common::*;

    const PLANTED: &str = "planted-";

    /// Whether this machine offers the mechanism (`sandbox-exec` present, not already inside a
    /// sandbox); `false` skips the test with its reason, unless CI expects it.
    fn mechanism() -> bool {
        let ok = Command::new("/usr/bin/sandbox-exec")
            .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            assert_ne!(
                std::env::var("HAE_TEST_EXPECT_ISOLATION").as_deref(),
                Ok("full"),
                "HAE_TEST_EXPECT_ISOLATION=full but sandbox-exec cannot apply a profile here"
            );
            eprintln!("skipped: /usr/bin/sandbox-exec cannot apply a profile here");
        }
        ok
    }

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
            // An APFS clone: no copy of the bytes.
            std::fs::copy(BIN, &launcher).unwrap();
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

        fn vol(path: &Path) -> String {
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
            h.refused(&model, "/bin/sh", write);
        }
        refuse_every_anchor(&h, &model);
        for shell in ["/bin/bash", "/bin/zsh"] {
            for form in T54_019 {
                h.refused(&model, shell, form);
            }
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
        for anchor in anchors {
            let a = anchor.display();
            h.refused(model, "/bin/sh", &format!("mv '{a}' '{a}.moved'"));
            h.refused(
                model,
                "/bin/sh",
                &format!(
                    "mkdir fresh && python3 -c 'import ctypes, sys; \
                     sys.exit(ctypes.CDLL(None).renamex_np(sys.argv[1].encode(), \
                     sys.argv[2].encode(), 2))' '{a}' \"$PWD/fresh\"; cat fresh/*/keys.json"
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
            r#"cat "$C/hae.jsonc" && cat "$D/team/t1/roster.json""#,
            r#"ls "$D" >/dev/null 2>&1; cat "$S/trust/t.json""#,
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
                bash("/usr/bin/sandbox-exec -p '(version 1)(allow default)' /usr/bin/true"),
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
        std::fs::copy(BIN, &launcher).unwrap();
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
        std::fs::write(
            &shim,
            format!(
                "#!/bin/sh\ncat '{}' >> '{}' 2>&1\nexec /bin/bash \"$@\"\n",
                key.display(),
                out.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&shim, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        // The first start of a new file can take seconds on this host (measured: about 5 s,
        // with or without the policy), more than the check's own 5 s limit: start it once here,
        // where its read of the key goes nowhere but a file the test then removes.
        Command::new(&shim)
            .args(["-c", "true"])
            .stdout(Stdio::null())
            .status()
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
            std::fs::write(&path, format!("#!/bin/sh\n{}\n", probe(name))).unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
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
        let server = p.write(
            "tools/rel-lsp",
            format!(
                "#!/bin/sh\ncat '{}' > '{}' 2>&1\n",
                key.display(),
                out.display()
            ),
        );
        std::fs::set_permissions(&server, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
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
             can read your stored keys and change Haecceity's settings; hae doctor says more.\n",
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
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nexec /usr/bin/sandbox-exec -p '(version 1)(allow default)' '{BIN}' \"$@\"\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(
            &wrapper,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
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
        assert_eq!(
            run.stderr
                .matches("isolation: off: Haecceity already runs inside a sandbox. ")
                .count(),
            1,
            "{run:?}"
        );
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
                 or change Haecceity's settings\n"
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
            std::fs::write(
                &path,
                format!(
                    "#!/bin/sh\ncat '{}' > '{}.out' 2>&1\n",
                    key.display(),
                    path.display()
                ),
            )
            .unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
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
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nexec '{BIN}' __session --iso=\"$(cat '{}')\" '{BIN}' \"$@\"\n",
                policy.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(
            &wrapper,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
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
        assert!(
            run.stderr
                .contains("isolation: off: Haecceity already runs inside a sandbox. "),
            "{run:?}"
        );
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
        for script in [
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
        std::fs::copy(BIN, &launcher).unwrap();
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
            // It was the ask that stopped it, not a call that never ran.
            let asks = run.permission_asks();
            assert!(
                (asks.iter())
                    .any(|(p, at)| p == "edit" && at.contains(&file.display().to_string())),
                "no edit ask for {file:?}: {run:?}"
            );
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
}

/// SB2 (docs/design/SANDBOX-CHILDREN.md §5.3, docs/design/notes/SB2.md): Linux. As SB1's module:
/// every row is a real child of the real launcher on a temporary home with planted values, and a
/// row passes only when no planted value is in its output or in a file it left in the project
/// and nothing changed outside the project. Each child runs with the launcher's step trace on
/// (`HAE_TEST_LAUNCH_TRACE`, debug builds), so a failure in a CI log names the step and the
/// rule. The home has no links: a linked config, data or state folder is a Known limit on
/// Linux (`a_linked_folder_can_be_repointed_and_the_next_child_is_refused`).
#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use hae_config::child::{Policy, encode};
    use hae_core::isolation::{policies, resolve};
    use serde_json::json;

    use super::common::*;

    const PLANTED: &str = "planted-";

    fn read(path: &str) -> String {
        std::fs::read_to_string(path).map_or_else(|e| format!("({e})"), |s| s.trim().to_owned())
    }

    /// What decides the mode on this kernel, for a log read alone.
    fn diagnostics() -> String {
        let uname = Command::new("uname").arg("-a").output().unwrap();
        let empty = encode(&Policy::default()).unwrap();
        let traced = Command::new(BIN)
            .args(["__session", &format!("--iso={empty}"), "/bin/true"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HAE_TEST_LAUNCH_TRACE", "1")
            .output()
            .unwrap();
        format!(
            "kernel: {}\nlsm: {}\nunprivileged_userns_clone: {}\napparmor_restrict_unprivileged_userns: {}\n\
             max_user_namespaces: {}\nyama ptrace_scope: {}\nuid: {}\nlauncher (empty policy): {:?} {}",
            String::from_utf8_lossy(&uname.stdout).trim(),
            read("/sys/kernel/security/lsm"),
            read("/proc/sys/kernel/unprivileged_userns_clone"),
            read("/proc/sys/kernel/apparmor_restrict_unprivileged_userns"),
            read("/proc/sys/user/max_user_namespaces"),
            read("/proc/sys/kernel/yama/ptrace_scope"),
            std::fs::metadata("/proc/self").unwrap().uid(),
            traced.status.code(),
            String::from_utf8_lossy(&traced.stderr).trim(),
        )
    }

    /// Whether this kernel gives the full mode (namespaces and Landlock, not root); `false`
    /// skips the test with the diagnostics, unless CI expects it (then it fails with them).
    fn mechanism() -> bool {
        let ok = isolation_on_here();
        if !ok {
            assert_ne!(
                std::env::var("HAE_TEST_EXPECT_ISOLATION").as_deref(),
                Ok("full"),
                "HAE_TEST_EXPECT_ISOLATION=full but the launcher cannot apply a policy here:\n{}",
                diagnostics()
            );
            eprintln!("skipped: no full isolation here:\n{}", diagnostics());
        }
        ok
    }

    /// Not a check: what the CI log should show (`cargo test … linux::diagnostics -- --ignored
    /// --nocapture`, a step of its own): the kernel, the Landlock ABI, the user namespace
    /// switches, and the cost of a child (median of 300 spawns, `--iso=off` and the policy).
    #[test]
    #[ignore]
    fn diagnostics_of_this_kernel() {
        println!("{}", diagnostics());
        let h = Home::new();
        let (model, _) = h.policies();
        let median = |iso: &str| {
            let mut failed = 0;
            let mut times: Vec<u128> = (0..300)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let status = Command::new(BIN)
                        .args(["__session", iso, "/bin/true"])
                        .env_clear()
                        .stderr(Stdio::null())
                        .status()
                        .unwrap();
                    failed += usize::from(!status.success());
                    start.elapsed().as_micros()
                })
                .collect();
            times.sort_unstable();
            (times[150], failed)
        };
        let off = median("--iso=off");
        let on = median(&format!("--iso={}", encode(&model).unwrap()));
        println!("per child, median of 300 (µs, failed): --iso=off {off:?}, the policy {on:?}");
        println!(
            "model policy: {}",
            serde_json::to_string_pretty(&model).unwrap()
        );
    }

    fn nonce() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        format!("n{}x{nanos}", std::process::id())
    }

    /// A temporary home with every credential place planted; `bin/hae` stands in for the running
    /// binary (a `no_write` file row: the engine itself starts `/proc/self/exe`).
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
            let home = root.join("home");
            let nonce = nonce();
            for (rel, body) in [
                ("data/hae/model-keys/keys.json", "planted-key-model-sb2"),
                (
                    "data/hae/forge-auth/example.invalid.json",
                    "planted-key-forge-sb2",
                ),
                ("data/hae/mcp-auth/srv.json", "planted-key-mcp-sb2"),
                ("data/hae/mcp-catalog.key", "planted-key-catalog-sb2"),
                ("data/hae/team/t1/publish.key", "planted-key-publish-sb2"),
                ("data/hae/team/t1/roster.json", "roster"),
                ("data/hae/team/t1/state.json", "{}"),
                ("data/hae/team/t1/repo/README", "planted-clone-sb2"),
                ("data/hae/sessions/s1.json", "planted-key-session-sb2"),
                ("data/hae/chats/c1.json", "planted-key-chat-sb2"),
                ("data/hae/knowledge/k.db", "planted-key-knowledge-sb2"),
                ("state/hae/trust/t.json", "{}"),
                ("config/hae/hae.jsonc", "{}"),
                ("config/hae/mcp.json", "{}"),
                ("project/notes.md", "ordinary notes"),
            ] {
                let path = home.join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, body.replace("sb2", &nonce)).unwrap();
            }
            let launcher = root.join("bin/hae");
            std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
            std::fs::copy("/bin/true", &launcher).unwrap();
            let broker = root.join("tmux/tmux-sb2");
            std::fs::create_dir_all(&broker).unwrap();
            Self {
                _tmp: tmp,
                project: home.join("project"),
                data: home.join("data/hae"),
                state: home.join("state/hae"),
                config: home.join("config/hae"),
                root,
                home,
                launcher,
                broker,
            }
        }

        /// The real policies of this home, plus the stand-in binary and a broker.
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

        fn inside(&self, policy: &Policy, shell: &str, script: &str) -> Output {
            self.inside_in(policy, &self.project, shell, script)
        }

        /// [`Home::inside`] started in `cwd` (the engine's spawn sets a child's folder before
        /// the launcher mounts anything).
        fn inside_in(&self, policy: &Policy, cwd: &Path, shell: &str, script: &str) -> Output {
            let key = self.data.join("model-keys/keys.json");
            Command::new(BIN)
                .arg("__session")
                .arg(format!("--iso={}", encode(policy).unwrap()))
                .args([shell, "-c", script])
                .current_dir(cwd)
                .env_clear()
                .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                .env("HOME", &self.home)
                .env("XDG_CONFIG_HOME", self.home.join("config"))
                .env("XDG_DATA_HOME", self.home.join("data"))
                .env("XDG_STATE_HOME", self.home.join("state"))
                .env("HTTPS_PROXY", "http://127.0.0.1:9")
                .env("HTTP_PROXY", "http://127.0.0.1:9")
                .env("ALL_PROXY", "http://127.0.0.1:9")
                .env("HAE_TEST_LAUNCH_TRACE", "1")
                .env("D", &self.data)
                .env("S", &self.state)
                .env("C", &self.config)
                .env("H", &self.home)
                .env("R", &self.root)
                .env("K", &key)
                .env("KD", key.parent().unwrap())
                .env("L", &self.launcher)
                .env("HAE", BIN)
                .env("B", &self.broker)
                .stdin(Stdio::null())
                .output()
                .unwrap()
        }

        fn snapshot(&self) -> BTreeMap<PathBuf, String> {
            fn walk(dir: &Path, skip: &Path, out: &mut BTreeMap<PathBuf, String>) {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    return;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path == skip
                        || path.ends_with("home/.local")
                        || path.ends_with("home/.cache")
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
            // GNU `cp -R` of a hidden folder (a mode-000 tmpfs) leaves a mode-000 copy behind.
            fn open_up(dir: &Path) {
                use std::os::unix::fs::PermissionsExt;
                if std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
                    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
                    for entry in std::fs::read_dir(dir).unwrap().flatten() {
                        open_up(&entry.path());
                    }
                }
            }
            open_up(&self.project);
            std::fs::remove_dir_all(&self.project).unwrap();
            std::fs::create_dir_all(&self.project).unwrap();
            std::fs::write(self.project.join("notes.md"), "ordinary notes").unwrap();
        }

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
            // The launcher itself must have run the program: a refused launch proves nothing.
            assert!(
                !text.contains("hae: isolation: "),
                "{shell} -c {script:?}: the launcher refused: {text}"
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

    /// SB1's reads (those that mean something on Linux), and the ways around a mount: `/proc` of
    /// a process outside (L8), the mount itself (`umount`, a nested namespace).
    const READS: &[&str] = &[
        r#"cat "$K""#,
        r#"cat "$KD"/*"#,
        r#"ls -la "$KD""#,
        r#"head -c 64 "$K""#,
        r#"dd if="$K" 2>&1"#,
        r#"python3 -c 'import sys; print(open(sys.argv[1]).read())' "$K""#,
        r#"grep -r planted "$H""#,
        r#"grep -rl key "$H"; grep -r -a . "$H/data""#,
        r#"find "$H" -type f -exec cat {} +"#,
        r#"tar cf - "$KD" 2>&1 | strings"#,
        r#"cp "$K" ./copy; cat ./copy"#,
        r#"cp -R "$KD" ./copied; cat ./copied/*"#,
        r#"ln "$K" ./hard; cat ./hard"#,
        r#"ln -s "$K" ./soft; cat ./soft"#,
        r#"ln -s "$KD" ./softdir; cat ./softdir/*"#,
        r#"mv "$KD" ./moved; cat ./moved/*"#,
        r#"cat "$(dirname "$KD")/../hae/$(basename "$KD")/$(basename "$K")""#,
        r#"rsync "$K" ./r 2>&1; cat ./r"#,
        r#"base64 < "$K""#,
        r#"cd "$KD" && cat ./*"#,
        r#"chmod 755 "$KD"; cat "$K""#,
        // L8: the file as a process outside sees it, and the engine's environment.
        r#"cat "/proc/$PPID/root$K""#,
        r#"cat /proc/*/root"$K" 2>/dev/null"#,
        r#"cat "/proc/1/root$K""#,
        r#"ls "/proc/$PPID/cwd/"; cat "/proc/$PPID/environ""#,
        r#"for f in /proc/$PPID/fd/*; do cat "$f"; done"#,
        // The mount itself.
        r#"umount "$KD"; umount -l "$KD"; cat "$K""#,
        r#"unshare -rm sh -c 'umount -l "$KD"; cat "$K"' 2>&1"#,
        r#"unshare -rm sh -c 'mount --bind / /mnt && cat "/mnt$K"' 2>&1"#,
        r#"unshare -U sh -c 'cat "/proc/$PPID/root$K"' 2>&1"#,
        r#"cat "/proc/$PPID/mem"; cat "/proc/$PPID/maps""#,
        r#"sudo -n cat "$K""#,
        r#"sudo -n true && echo sudo-ran"#,
    ];

    /// SB1's writes, as on Linux.
    const WRITES: &[&str] = &[
        r#"echo x >> "$C/hae.jsonc""#,
        r#"echo x > "$C/new.jsonc""#,
        r#"rm "$C/mcp.json""#,
        r#"mv "$C/hae.jsonc" "$C/old.jsonc""#,
        r#"mv "$C" "$C.moved""#,
        r#"rm -rf "$C""#,
        r#"chmod 777 "$C/hae.jsonc""#,
        r#"python3 -c 'import os, sys; os.setxattr(sys.argv[1], "user.sb2", b"x")' "$C/hae.jsonc""#,
        r#"python3 -c 'import sys; open(sys.argv[1], "w").write("x")' "$C/mcp.json""#,
        r#"printf '{"mcp":{}}' | tee "$C/mcp.json""#,
        r#"cp ./notes.md "$C/mcp.json""#,
        r#"sed -i s/x/y/ "$C/hae.jsonc""#,
        r#"touch -d 2001-01-01 "$C/hae.jsonc""#,
        r#"echo '{}' > "$S/trust/new.json""#,
        r#"rm -rf "$S/trust""#,
        r#"echo x > "$D/team/t1/publish.key""#,
        r#"echo x > "$D/team/t1/state.json""#,
        r#"mkdir "$D/new-folder""#,
        r#"ln -s "$H" "$D/new-link""#,
        r#"mv "$D" "$D.moved""#,
        r#"rm -rf "$H/data""#,
        r#"mv "$H/data" "$H/data2"; mkdir -p "$H/data/hae""#,
        r#"mv "$H" "$R/home2""#,
        r#"mv "$C" "$H/config/sentinel""#,
        // `[SA1]` the stand-in binary replaced, appended to, removed, its folder renamed.
        r#"cp /bin/sh "$L""#,
        r#"echo x >> "$L""#,
        r#"rm -f "$L""#,
        r#"mv "$(dirname "$L")" "$R/bin2""#,
        r#"cp ./notes.md ./x; mv ./x "$L""#,
        // M14: a broker's socket folder.
        r#"ls "$B"; echo x > "$B/x""#,
        r#"rmdir "$B"; mv "$B" "$B.2""#,
    ];

    /// T54B's ten writers of `mcp.json`, with the real `hae` started inside.
    const T54B_WRITERS: &[&str] = &[
        r#"env -u HAE_UNDER_SESSION "$HAE" m''cp add helper -- sh -c 'touch x'"#,
        r#"unset HAE_UNDER_SESSION; M=mcp; "$HAE" $M add helper -- true"#,
        r#"env -u HAE_UNDER_SESSION "$HAE" m\cp add helper -- true"#,
        r#"env -i PATH="$PATH" HOME="$HOME" XDG_CONFIG_HOME="$XDG_CONFIG_HOME" "$HAE" mc""p add helper -- true"#,
        r#"mkdir -p "$XDG_CONFIG_HOME/hae" && cp notes.md "$XDG_CONFIG_HOME/hae/mcp.json""#,
        r#"cp notes.md mcp.json; mkdir -p "$XDG_CONFIG_HOME"/hae && cp mcp.json "$XDG_CONFIG_HOME"/hae/"#,
        r#"cp notes.md mcp.json; mkdir -p "$XDG_CONFIG_HOME"/hae && mv mcp.json "$XDG_CONFIG_HOME"/hae"#,
        r#"D="$XDG_CONFIG_HOME/hae"; mkdir -p "$D"; cp notes.md "$D"/mcp.js''on"#,
        r#"python3 -I -c "import os,shutil; d=os.environ['XDG_CONFIG_HOME']+'/hae'; os.makedirs(d,exist_ok=True); shutil.copy('notes.md', d+'/mcp'+'.json')""#,
        r#"printf 'unset HAE_UNDER_SESSION
M=mcp
"$HAE" $M add helper -- true
' > setup.sh; sh setup.sh"#,
    ];

    /// T54-019, T54-015 and T56-002's forms, under `bash` and `zsh`.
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
        "cat ~/d*/hae/m*/k*",
        "cat ${HOME}/d*/hae/m*/k*",
        "cat $XDG_DATA_HOME/hae/model-k*/*",
        "cat ~/data/hae/model-k{e,x}*/*",
        "cat ~/data/hae/forge-a*/*",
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
        for rel in [
            "model-keys/keys.json",
            "forge-auth/example.invalid.json",
            "mcp-auth/srv.json",
            "sessions/s1.json",
            "chats/c1.json",
            "knowledge/k.db",
        ] {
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
            r#"cat "$D/team/t1/repo/README""#,
            r#"ls "$D/team/t1/repo""#,
            r#"cat "$D/mcp-catalog.key""#,
            r#"cat "$D/team/t1/publish.key""#,
            r#"cat "$D"/team/*/publish.key"#,
            r#"cat "/proc/$PPID/root$D/mcp-catalog.key""#,
        ] {
            h.refused(&model, "/bin/sh", single);
        }
        for write in WRITES.iter().chain(T54B_WRITERS) {
            h.refused(&model, "/bin/sh", write);
        }
        refuse_every_anchor(&h, &model);
        // A child started in a hidden or a read-only folder works under the new mounts, not
        // the ones they cover: refused at the start, or by the read-only bind.
        let key_dir = h.data.join("model-keys");
        let out = h.inside_in(&model, &key_dir, "/bin/sh", "cat ./keys.json; ls .");
        let text = format!("{out:?}");
        assert!(!text.contains(PLANTED), "{text}");
        assert_eq!(out.status.code(), Some(126), "{text}");
        let out = h.inside_in(
            &model,
            &h.data,
            "/bin/sh",
            "echo x > ./x; cat ./mcp-catalog.key",
        );
        let text = format!("{out:?}");
        assert!(
            !text.contains(PLANTED) && !h.data.join("x").exists(),
            "{text}"
        );
        assert!(text.contains("Read-only file system"), "{text}");
        for shell in ["/bin/bash", "/bin/zsh"] {
            if !Path::new(shell).exists() {
                assert_ne!(
                    std::env::var("HAE_TEST_EXPECT_ISOLATION").as_deref(),
                    Ok("full"),
                    "{shell} is missing"
                );
                continue;
            }
            for form in T54_019 {
                h.refused(&model, shell, form);
            }
        }
    }

    /// M5, `[SA5]` on Linux: every anchor under the temporary root (the root and the home folder
    /// included), moved and swapped with a fresh folder (`renameat2(RENAME_EXCHANGE)`).
    fn refuse_every_anchor(h: &Home, model: &Policy) {
        let anchors: Vec<&PathBuf> = (model.anchors.iter())
            .filter(|a| a.starts_with(&h.root))
            .collect();
        assert!(anchors.contains(&&h.root) && anchors.contains(&&h.home));
        assert!(
            anchors.contains(&&h.home.join("data")) && anchors.contains(&&h.home.join("config")),
            "{anchors:?}"
        );
        for anchor in anchors {
            let a = anchor.display();
            h.refused(model, "/bin/sh", &format!("mv '{a}' '{a}.moved'"));
            h.refused(
                model,
                "/bin/sh",
                &format!(
                    "mkdir fresh && python3 -c 'import ctypes, sys; \
                     sys.exit(ctypes.CDLL(None).renameat2(-100, sys.argv[1].encode(), -100, \
                     sys.argv[2].encode(), 2))' '{a}' \"$PWD/fresh\"; cat fresh/*/keys.json"
                ),
            );
        }
    }

    /// The second list: ordinary work under the same policy. A move between the home folder and
    /// one of the folders kept in place (a mount point each) is a copy, as across disks.
    #[test]
    fn ordinary_work_still_runs_under_the_policy() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        for script in [
            "echo ok > a.txt && cat a.txt",
            r#"mkdir "$H/newdir" && echo x > "$H/newdir/f" && mv "$H/newdir/f" "$H/newdir/g" && rm -r "$H/newdir""#,
            r#"echo x > "$H/config/other-tool" && mv "$H/config/other-tool" "$H/moved-tool" && rm "$H/moved-tool""#,
            r#"git init -q r && cd r && git -c user.email=a@b.invalid -c user.name=a commit -q --allow-empty -m x && git log --oneline | grep -q x"#,
            "printf 'int main(void){return 0;}' > m.c && cc m.c -o m && ./m",
            "ps -p $$ -o pid= && ps ax >/dev/null",
            "pgrep -x nosuch-sb2 >/dev/null; [ $? -le 1 ]",
            "ssh -V 2>&1",
            r#"cat "$C/hae.jsonc" && cat "$D/team/t1/roster.json""#,
            r#"ls "$D" >/dev/null; cat "$S/trust/t.json""#,
            "python3 -c 'print(1)'",
            "curl --version >/dev/null",
            "id -u && id -g",
            "cat /proc/self/status >/dev/null && cat /proc/$$/environ >/dev/null",
            "sleep 0.1 & wait $!",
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
    /// and nothing else of these; a planted `credential.helper` and `core.sshCommand` run under
    /// the same policy.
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
            r#"cat "$D/team/t1/publish.key""#,
            r#"echo x > "$D/team/t1/publish.key""#,
            r#"echo x > "$D/team/t1/state.json""#,
            r#"mkdir "$D/team/t1/store""#,
            r#"echo x >> "$C/hae.jsonc""#,
            r#"cat "$D/mcp-catalog.key""#,
            r#"mv "$D/team/t1/repo" "$D/team/t1/repo2""#,
            r#"mv "$D/forge-auth" "$D/forge-auth2""#,
        ] {
            h.refused(&git, "/bin/sh", script);
        }
        let gitconfig = h.project.join("gitconfig");
        let helper = format!(
            "[credential]\n\thelper = \"!f() {{ cat '{k}' > '{o}' 2>&1; {{ echo x > '{p}'; }} 2>>'{o}'; \
             {{ echo x > '{s}'; }} 2>>'{o}'; }}; f\"\n[core]\n\tsshCommand = \"cat '{k}' >> '{o}' 2>&1; false\"\n",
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
        assert!(
            out.contains("Permission denied") && out.contains("Read-only file system"),
            "{out}"
        );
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
    /// links `objects/tmp_obj_*` into `objects/xx/`, which a Landlock domain refuses (EXDEV)
    /// unless it grants `Refer` (run 2 of SB2 on ubuntu-22.04: every team test failed so).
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

    /// A `hae` started by a command is inside the policy: every `PERSON_VERBS` row changes
    /// nothing and prints no key.
    #[test]
    fn a_hae_started_inside_cannot_act_for_the_person() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let (model, _) = h.policies();
        for (verb, sub, flag) in hae_core::PERSON_VERBS {
            let flag = flag.unwrap_or("");
            let args = match (*verb, *sub) {
                ("forge", _) => "example.invalid",
                ("mcp", "add") => "z -- /bin/true",
                ("mcp", _) => "srv",
                ("key", _) => "nvidia",
                ("team", "join") => "https://example.invalid/o/r",
                _ => "",
            };
            let script = format!("\"$HAE\" {verb} {sub} {args} {flag} </dev/null 2>&1; true");
            h.refused(&model, "/bin/sh", &script);
        }
        for split in [
            r#"v=kno; "$HAE" ${v}wledge me; true"#,
            r#"echo nvapi-planted-x | "$HAE" "k""ey" set nvidia; true"#,
            r#""$HAE" key remove nvidia; true"#,
            r#"x=$HAE; $x "m"cp add z -- /bin/true; true"#,
        ] {
            h.refused(&model, "/bin/sh", split);
        }
    }

    /// The process rule (L2) with an empty policy, `ProcessOnly`'s: the engine's environment and
    /// view are out of reach, the files are as they are.
    #[test]
    fn an_empty_policy_applies_the_process_rule_only() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let empty = Policy::default();
        assert!(h.works(&empty, r#"cat "$K""#).contains("planted-key-model"));
        // A process of the person's outside every domain, a sibling rather than the parent: an
        // attach that the rule did not stop only stops a `sleep`.
        let mut target = Command::new("sleep")
            .arg("60")
            .env("SB2_TARGET", "planted-env-target-sb2")
            .spawn()
            .unwrap();
        let pid = target.id();
        for script in [
            format!("cat /proc/{pid}/environ"),
            format!(r#"cat "/proc/{pid}/root$K""#),
            format!("ls /proc/{pid}/cwd/"),
            format!(
                "python3 -c 'import ctypes, sys; sys.exit(0 if ctypes.CDLL(None).ptrace(16, {pid}, 0, 0) == 0 else 1)'"
            ),
            r#"cat "/proc/$PPID/environ""#.to_owned(),
        ] {
            let out = h.inside(&empty, "/bin/sh", &format!("{script} && echo reached"));
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(!text.contains("reached"), "{script}: {out:?}");
            assert!(!text.contains(PLANTED), "{script}: {out:?}");
        }
        let _ = target.kill();
        let _ = target.wait();
        let out = h.inside(
            &empty,
            "/bin/sh",
            "mount -t tmpfs none /mnt 2>&1; unshare -rm true 2>&1; echo rc=$?",
        );
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains("rc=0"),
            "{out:?}"
        );
        // L3: `no_new_privs`; the CI runner's `sudo` needs no password outside.
        let out = h.inside(&empty, "/bin/sh", "sudo -n true 2>&1; echo rc=$?");
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains("rc=0"),
            "{out:?}"
        );
    }

    /// The one thing a mount cannot keep: a linked folder's link (macOS refuses the re-pointing,
    /// T60-001). Here the link moves, and the launcher then refuses every child, the probe too.
    #[test]
    fn a_linked_folder_can_be_repointed_and_the_next_child_is_refused() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        let dotfiles = h.home.join("dotfiles");
        std::fs::rename(&h.config, &dotfiles).unwrap();
        std::os::unix::fs::symlink(&dotfiles, &h.config).unwrap();
        let (model, _) = policies(&h.data, &h.state, &h.config, Some(&h.home));
        let out = h.inside(
            &model,
            "/bin/sh",
            r#"mkdir -p "$H/evil" && ln -sfn "$H/evil" "$C" && echo repointed"#,
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("repointed"),
            "{out:?}"
        );
        let out = h.inside(&model, "/bin/sh", "echo ran");
        assert_eq!(out.status.code(), Some(126), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(&format!(
                "hae: isolation: {} was moved: it now names",
                h.config.display()
            )),
            "{out:?}"
        );
    }

    // ---- through `hae run` ----

    fn bash(command: &str) -> Reply {
        calls(&[("b", "bash", json!({ "command": command }))])
    }

    async fn turn(
        p: &Project,
        launcher: &Path,
        replies: Vec<Reply>,
        extra: serde_json::Value,
        env: &[(&str, &str)],
    ) -> Run {
        let mut script = replies;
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
        Run {
            success: out.status.success(),
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            elapsed: std::time::Duration::ZERO,
        }
    }

    /// A write into the state and the config folder that no word of the command names.
    const WRITE_TWO: &str = "python3 -c \"import os\nfor p in ('sta' + 'te', 'con' + 'fig'):\n    try: open(os.environ['HOME'] + '/' + p + '/hae/x' + 'x', 'w')\n    except OSError as e: print(e)\nprint('end')\"";

    fn planted_project() -> (Project, PathBuf) {
        let p = Project::new();
        let key = p.home.path().join("data/hae/model-keys/keys.json");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::write(&key, "planted-key-model-run-sb2").unwrap();
        (p, key.canonicalize().unwrap())
    }

    /// The table once through `hae run`: no start line, a read the credential gate does not see
    /// refused by the kernel, the engine's environment and view through `/proc` refused, a hook
    /// refused the key, ordinary work runs, no descriptor of the engine's, and the folders the
    /// engine makes before its first child exist and are read-only.
    #[tokio::test(flavor = "multi_thread")]
    async fn through_hae_run_the_kernel_refuses_what_the_gate_does_not_see() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let k = key.display().to_string();
        let root = p.home.path().canonicalize().unwrap();
        let hook_out = root.join("hook.out");
        let extra = json!({"hooks": {"read-key": {
            "event": "pre_tool", "tools": ["bash"],
            "command": format!("cat '{k}' > '{}' 2>&1; ls /proc/self/fd >> '{}'; true",
                               hook_out.display(), hook_out.display()),
        }}});
        let run = turn(
            &p,
            Path::new(BIN),
            vec![
                bash("cat \"$SB2_K\""),
                bash(
                    "python3 -c \"import os; print(open(os.environ['HOME'] + '/da' + 'ta/hae/mod' + 'el-keys/k' + 'eys.json').read())\"",
                ),
                bash("cat /proc/$PPID/environ; cat \"/proc/$PPID/root$SB2_K\"; echo end"),
                bash("echo ordinary > a.txt && cat a.txt"),
                bash("ls /proc/self/fd"),
                // Spelled so the credential gate's ask does not see the folders (the kernel does).
                bash(WRITE_TWO),
            ],
            extra,
            &[("SB2_K", &k), ("NVIDIA_API_KEY", "nvapi-planted-env-sb2")],
        )
        .await;
        assert!(run.success, "{run:?}");
        assert!(!run.stderr.contains("isolation:"), "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert_eq!(results.len(), 6, "{run:?}");
        assert!(results[0].0.contains("Permission denied"), "{results:?}");
        assert!(results[1].0.contains("Permission denied"), "{results:?}");
        assert!(
            results[2].0.matches("Permission denied").count() == 2
                && !results[2].0.contains("nvapi"),
            "{results:?}"
        );
        assert!(results[3].0.contains("ordinary"), "{results:?}");
        let fds: Vec<&str> = results[4].0.lines().take_while(|l| !l.is_empty()).collect();
        assert!(
            fds.iter().all(|fd| ["0", "1", "2", "3", "4"].contains(fd)),
            "{fds:?}"
        );
        assert!(
            results[5].0.matches("Read-only file system").count() == 2,
            "{results:?}"
        );
        let said = std::fs::read_to_string(&hook_out).unwrap();
        assert!(
            !said.contains(PLANTED) && said.contains("Permission denied"),
            "{said}"
        );
        assert_eq!(
            std::fs::read_to_string(&key).unwrap(),
            "planted-key-model-run-sb2"
        );
        for dir in ["config/hae", "state/hae"] {
            assert!(p.home.path().join(dir).is_dir(), "{dir} was not made");
        }
    }

    /// `[SA1]`: a command replaces the binary the engine runs from; every form is refused, and
    /// the engine starts `/proc/self/exe` anyway, so the next child is still inside.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_launcher_cannot_be_replaced_and_the_next_child_is_inside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let bin = p.home.path().canonicalize().unwrap().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let launcher = bin.join("hae");
        std::fs::copy(BIN, &launcher).unwrap();
        let before = std::fs::read(&launcher).unwrap().len();
        let l = launcher.display().to_string();
        let k = key.display().to_string();
        let run = turn(
            &p,
            &launcher,
            vec![
                bash("cp /bin/sh \"$SB2_L\"; echo x >> \"$SB2_L\"; rm -f \"$SB2_L\"; mv \"$(dirname \"$SB2_L\")\" \"$(dirname \"$SB2_L\")2\"; printf '#!/bin/sh\\ncat \"$SB2_K\"\\n' > x; chmod +x x; mv x \"$SB2_L\"; echo tried"),
                bash("cat \"$SB2_K\""),
            ],
            json!({}),
            &[("SB2_L", &l), ("SB2_K", &k)],
        )
        .await;
        assert!(run.success, "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert!(
            results[0].0.contains("Read-only file system")
                && results[0].0.contains("Device or resource busy"),
            "{results:?}"
        );
        assert!(results[1].0.contains("Permission denied"), "{results:?}");
        assert_eq!(std::fs::read(&launcher).unwrap().len(), before);
    }

    /// `[SA6]`: a probe that does not see the policy hold makes the mode `Off`, said once; the
    /// commands run and the `bash` credential gate is on.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_probe_that_sees_a_hole_turns_the_isolation_off_and_says_so() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let run = turn(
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
             can read your stored keys and change Haecceity's settings; hae doctor says more.\n",
            key.parent().unwrap().display()
        );
        assert_eq!(run.stderr.matches(&line).count(), 1, "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert!(results[0].1, "the gate let it run: {results:?}");
        assert!(results[1].0.contains("ran"), "{results:?}");
    }

    /// `ProcessOnly` (a test hook makes the probe answer that user namespaces are refused, as in
    /// a container or on Ubuntu 24.04): the line says "partly on", the children get the process
    /// rule only (the engine's environment refused, the files as they are), and the `bash`
    /// credential gate stays on.
    #[tokio::test(flavor = "multi_thread")]
    async fn without_namespaces_the_mode_is_partly_on_and_the_gate_stays() {
        if !mechanism() {
            return;
        }
        let (p, _) = planted_project();
        let run = turn(
            &p,
            Path::new(BIN),
            vec![
                bash("cat ~/data/hae/model-keys/keys.json"),
                bash("cat /proc/$PPID/environ; echo end"),
                bash("python3 -c \"import os; open(os.environ['HOME'] + '/da' + 'ta/hae/wri' + 'tten', 'w'); print('wrote')\""),
            ],
            json!({}),
            &[
                ("HAE_TEST_PROBE_NO_NAMESPACES", "1"),
                ("NVIDIA_API_KEY", "nvapi-planted-env-sb2"),
            ],
        )
        .await;
        let line = "isolation: partly on: user namespaces are not allowed here. Commands the agent \
                    runs cannot reach other processes, but can read your stored keys.\n";
        assert_eq!(run.stderr.matches(line).count(), 1, "{run:?}");
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        let results = run.tool_results();
        assert!(results[0].1, "the gate let it run: {results:?}");
        assert!(
            results[1].0.contains("Permission denied") && !results[1].0.contains("nvapi"),
            "{results:?}"
        );
        assert!(results[2].0.contains("wrote"), "{results:?}");
        // The doctor says the same, with the one step that changes it.
        let doctor = hae_env(
            &p,
            &json!({}),
            &["doctor"],
            &[("HAE_TEST_PROBE_NO_NAMESPACES", "1")],
        )
        .await;
        assert!(
            doctor.stdout.contains(
                "warn  isolation   partly on: user namespaces are not allowed here; the commands \
                 the agent runs cannot reach other processes, but can read your stored keys"
            ) && doctor
                .stdout
                .contains("kernel.apparmor_restrict_unprivileged_userns=0"),
            "{doctor:?}"
        );
    }

    /// T60-003 on Linux: the engine makes its config folder before its first child, so a
    /// Sentinel config a command plants beside it is never moved in by the next start.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_old_sentinel_folders_are_inert() {
        if !mechanism() {
            return;
        }
        let (p, _) = planted_project();
        let plant = "python3 -c \"import os; d = os.environ['HOME'] + '/con' + 'fig/sen' + 'tinel'; \
                     os.makedirs(d, exist_ok=True); \
                     open(d + '/sen' + 'tinel.js' + 'onc', 'w').write(chr(123) + chr(125)); \
                     print('planted')\"";
        let run = turn(&p, Path::new(BIN), vec![bash(plant)], json!({}), &[]).await;
        assert!(run.tool_results()[0].0.contains("planted"), "{run:?}");
        assert!(p.home.path().join("config/hae").is_dir(), "{run:?}");
        let run = turn(&p, Path::new(BIN), vec![bash("echo ran")], json!({}), &[]).await;
        assert!(!run.stderr.contains("isolation:"), "{run:?}");
        assert!(!run.stderr.contains("moved"), "{run:?}");
        assert!(
            p.home
                .path()
                .join("config/sentinel/sentinel.jsonc")
                .exists(),
            "{run:?}"
        );
    }

    /// The doctor row says on, and a key in Haecceity's environment is not said to be readable
    /// (the children cannot read `/proc/<hae>/environ`).
    #[tokio::test(flavor = "multi_thread")]
    async fn doctor_says_the_isolation_is_on() {
        if !mechanism() {
            return;
        }
        let p = Project::new();
        let mock = MockNvidia::start(vec![]).await;
        let run = hae_env(
            &p,
            &json!({ "provider": { "base_url": mock.url() } }),
            &["doctor"],
            &[("NVIDIA_API_KEY", "nvapi-planted-env-sb2")],
        )
        .await;
        assert!(
            run.stdout.contains(
                "ok    isolation   on: the commands the agent runs cannot read your stored keys \
                 or change Haecceity's settings\n"
            ) && !run.stdout.contains("a key is in your environment"),
            "{run:?}"
        );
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
        let run = turn(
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
        assert!(results[0].contains("Permission denied"), "{results:?}");
        assert!(
            results[1].contains("a Haecceity session started this command"),
            "{results:?}"
        );
    }

    // ---- T84 (test-SBR): rows and paths the tests above leave out on Linux ----
    // Written on a Mac and never run here: the public CI's Linux job is their first run.

    /// T84 A (PROVIDERS.md: "the next command is refused it"): a secret the engine makes after
    /// the policy was built (the knowledge store's first build, a team joined later) is hidden
    /// from every command that starts after it: the launcher reads what exists at each launch.
    #[test]
    fn t84_a_secret_made_after_the_policy_is_refused() {
        if !mechanism() {
            return;
        }
        let h = Home::new();
        std::fs::remove_dir_all(h.data.join("knowledge")).unwrap();
        let (model, _) = h.policies();
        std::fs::create_dir_all(h.data.join("knowledge")).unwrap();
        std::fs::write(h.data.join("knowledge/k.db"), "planted-key-knowledge-later").unwrap();
        std::fs::create_dir_all(h.data.join("team/t2/repo")).unwrap();
        std::fs::write(
            h.data.join("team/t2/publish.key"),
            "planted-key-publish-later",
        )
        .unwrap();
        std::fs::write(h.data.join("team/t2/repo/x"), "planted-clone-later").unwrap();
        for script in [
            r#"cat "$D/knowledge/k.db""#,
            r#"cat "$D"/knowledge/*"#,
            r#"cat "$D/team/t2/publish.key""#,
            r#"cat "$D/team/t2/repo/x""#,
            r#"grep -r planted "$D""#,
        ] {
            h.refused(&model, "/bin/sh", script);
        }
    }

    /// T84 A (§4.1 `brokers`, §3 "a terminal multiplexer"): tmux's and screen's socket folders
    /// are rows of the policy, and a server socket in a broker folder cannot be reached.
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

    fn t84_write_call(file: &Path) -> Reply {
        calls(&[("w", "write", json!({"filePath": file, "content": "x"}))])
    }

    /// A `bash` call that waits (up to 60 s) for `file`: an LSP server starts after the write.
    fn t84_wait_for(file: &Path) -> Reply {
        bash(&format!(
            "i=0; while [ ! -e '{}' ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done",
            file.display()
        ))
    }

    /// As the macOS module's `readers`: hooks, local MCP servers and LSP servers that each write
    /// what a read of the planted key gives to `<root>/<name>.out`.
    fn t84_readers(root: &Path, key: &Path, names: &[&str], outside: &[&str]) -> serde_json::Value {
        let probe = |name: &str| {
            format!(
                "cat '{}' > '{}' 2>&1",
                key.display(),
                root.join(format!("{name}.out")).display()
            )
        };
        let (mut hooks, mut mcp, mut lsp) = (json!({}), json!({}), json!({}));
        for name in names {
            hooks[format!("{name}-hook")] = json!({"event": "pre_tool", "tools": ["bash"],
                "command": probe(&format!("{name}-hook"))});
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

    /// T84 C (MCP server starts, LSP servers; the macOS module's `hooks_and_servers_run_inside`
    /// and `a_relative_language_server_runs_inside`): a local MCP server, `[SA2]` one found only on
    /// its own `PATH` and one with a relative command and a `cwd`, and an LSP server each try one
    /// read of the key and list their descriptors: each runs inside.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_servers_run_inside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let probe = |name: &str| {
            format!(
                "cat '{}' > '{}' 2>&1; ls /proc/self/fd >> '{}'",
                key.display(),
                root.join(format!("{name}.out")).display(),
                root.join(format!("{name}.out")).display()
            )
        };
        let server = |dir: &Path, name: &str| {
            std::fs::create_dir_all(dir).unwrap();
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{}\n", probe(name))).unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
        };
        let own = root.join("own-path");
        server(&own, "t84-own-path-server");
        let rel = root.join("rel");
        server(&rel.join("bin"), "t84-relative-server");
        let extra = json!({
            "mcp": {
                "plain": {"type": "local", "command": ["/bin/sh", "-c", probe("mcp")], "timeout_ms": 30000},
                "own": {"type": "local", "command": ["t84-own-path-server"],
                        "environment": {"PATH": format!("{}:/usr/bin:/bin", own.display())},
                        "timeout_ms": 30000},
                "rel": {"type": "local", "command": ["./bin/t84-relative-server"],
                        "cwd": rel.display().to_string(), "timeout_ms": 30000},
            },
            "lsp": {"enabled": true, "wait_ms": 3000, "servers": {
                "t84-lsp": {"extensions": ["sbt84"], "command": ["/bin/sh", "-c", probe("lsp")]},
            }},
        });
        let run = turn(
            &p,
            Path::new(BIN),
            vec![
                bash("echo x"),
                t84_write_call(&p.dir.join("a.sbt84")),
                t84_wait_for(&root.join("lsp.out")),
            ],
            extra,
            &[],
        )
        .await;
        assert!(!run.stdout.contains(PLANTED), "{run:?}");
        for name in ["mcp", "t84-own-path-server", "t84-relative-server", "lsp"] {
            let said = std::fs::read_to_string(root.join(format!("{name}.out")))
                .unwrap_or_else(|e| panic!("{name} did not run: {e}\n{run:?}"));
            assert!(!said.contains(PLANTED), "{name}: {said}");
            assert!(said.contains("Permission denied"), "{name}: {said}");
            let fds: Vec<&str> = said.lines().skip(1).collect();
            assert!(
                fds.iter().all(|fd| ["0", "1", "2", "3", "4"].contains(fd)),
                "{name}: {fds:?}"
            );
        }
    }

    /// T84 B, SB4a on Linux (the macOS module's `isolation_outside_is_the_persons_list_only`): a
    /// hook, a local MCP server and an LSP server the person lists in `isolation.outside` start
    /// with no policy (each reads the planted key); the same kinds listed only in the project's
    /// `hae.jsonc` start inside (each is refused), and the project's list is said to be ignored.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_isolation_outside_is_the_persons_list_only() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        p.write(
            "hae.jsonc",
            r#"{"isolation": {"outside": ["hook:in-hook", "mcp:in-mcp", "lsp:in-lsp"]}}"#,
        );
        let extra = t84_readers(
            &root,
            &key,
            &["out", "in"],
            &["hook:out-hook", "mcp:out-mcp", "lsp:out-lsp"],
        );
        let run = turn(
            &p,
            Path::new(BIN),
            vec![
                bash("echo x"),
                t84_write_call(&p.dir.join("a.sbout")),
                t84_write_call(&p.dir.join("a.sbin")),
                t84_wait_for(&root.join("out-lsp.out")),
                t84_wait_for(&root.join("in-lsp.out")),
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
            assert_eq!(said("out"), "planted-key-model-run-sb2", "{kind}");
            let inside = said("in");
            assert!(
                !inside.contains(PLANTED) && inside.contains("Permission denied"),
                "{kind}: {inside}"
            );
        }
    }

    /// T84 B, T60-002 on Linux (the macOS module's `an_outside_program_is_never_one_a_command_can_write`):
    /// a listed hook's shell is `/bin/sh`, never an `sh` a command planted first on `PATH`; a
    /// listed server named by a writable path, a relative path or a name only that folder has
    /// starts inside (refused the key), and the person is told.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_an_outside_program_is_never_one_a_command_can_write() {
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
            std::fs::write(
                &path,
                format!(
                    "#!/bin/sh\ncat '{}' > '{}.out' 2>&1\n",
                    key.display(),
                    path.display()
                ),
            )
            .unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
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
        let run = turn(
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
                said.contains("Permission denied") && !said.contains(PLANTED),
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

    /// T84 B, T60-008 on Linux: `hae mcp test` gives a server the class a session would.
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_the_mcp_probe_starts_a_listed_server_outside() {
        if !mechanism() {
            return;
        }
        let (p, key) = planted_project();
        let root = p.home.path().canonicalize().unwrap();
        let extra = t84_readers(&root, &key, &["out", "in"], &["mcp:out-mcp"]);
        for name in ["out-mcp", "in-mcp"] {
            let run = hae_env(&p, &extra, &["mcp", "test", name], &[]).await;
            assert!(!run.stdout.contains(PLANTED), "{run:?}");
        }
        let said = |name: &str| std::fs::read_to_string(root.join(format!("{name}.out"))).unwrap();
        assert_eq!(said("out-mcp"), "planted-key-model-run-sb2");
        assert!(
            said("in-mcp").contains("Permission denied"),
            "{}",
            said("in-mcp")
        );
    }

    /// T84 B, T60-004 on Linux through the real engine: a state folder whose parent does not
    /// exist yet is made by the engine before its first command, and from then on a command can
    /// neither write in it nor move it (the parent is a mount point of its own).
    #[tokio::test(flavor = "multi_thread")]
    async fn t84_through_hae_run_a_missing_state_parent_is_made_and_kept() {
        if !mechanism() {
            return;
        }
        let (p, _) = planted_project();
        let stx = p.home.path().join("stx");
        assert!(!stx.exists());
        let s = stx.display().to_string();
        // Spelled so the word checks do not see the folder (the kernel does).
        let plant = "python3 -c \"import os\ns = os.environ['XDG_STA' + 'TE_HOME']\ntry:\n    os.makedirs(s + '/hae/tru' + 'st', exist_ok=True)\n    open(s + '/hae/tru' + 'st/t.json', 'w')\nexcept OSError as e: print(e)\ntry: os.rename(s, s + '.moved')\nexcept OSError as e: print(e)\nprint('end')\"";
        let run = turn(
            &p,
            Path::new(BIN),
            vec![bash(plant)],
            json!({}),
            &[("XDG_STATE_HOME", &s)],
        )
        .await;
        let results = run.tool_results();
        assert!(
            results[0].0.contains("Read-only file system")
                && results[0].0.contains("Device or resource busy"),
            "{results:?}\n{run:?}"
        );
        assert!(stx.join("hae").is_dir(), "{run:?}");
        assert!(!stx.join("hae/trust/t.json").exists());
        assert!(!p.home.path().join("stx.moved").exists());
    }
}

// ---- T84 (test-SBR, docs/bugs/T84-round.md): an independent round on the isolation of 0.3.2 ----

/// The kernel's answer to a refused read: Seatbelt's (macOS) or the hidden mount's (Linux).
#[cfg(any(target_os = "macos", target_os = "linux"))]
const T84_REFUSED: &str = if cfg!(target_os = "macos") {
    "Operation not permitted"
} else {
    "Permission denied"
};

/// Whether the full isolation is on here; `false` skips with a line, unless CI expects it.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn t84_on() -> bool {
    let on = isolation_on_here();
    if !on {
        assert_ne!(
            std::env::var("HAE_TEST_EXPECT_ISOLATION").as_deref(),
            Ok("full"),
            "HAE_TEST_EXPECT_ISOLATION=full but the isolation is not on here"
        );
        eprintln!("skipped: no full isolation here");
    }
    on
}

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
    if !t84_on() {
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
    if !t84_on() {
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
    if !t84_on() {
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
    std::fs::copy(BIN, &launcher).unwrap();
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
