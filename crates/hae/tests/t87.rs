//! T87 (test-RET2, `docs/bugs/T87-round.md`): an independent retest of the fixes of the T82 and
//! T84 rounds on the built binary, with HOME and every XDG folder in a temporary folder, the mock
//! provider on loopback and planted values; no real key, home, model, forge or network. A test that
//! fails on the code is a finding, kept and ignored with its number.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// What the dialog of a protected place says (`hae-core` `permission::PROTECTED_BECAUSE`).
const PROTECTED: &str = "commands may not write here";

/// `hae <args>` in `p` as [`hae_env`] starts it, but left running: its process and its stdout.
fn spawn(
    p: &Project,
    cfg: &Value,
    args: &[&str],
    env: &[(&str, &str)],
) -> (std::process::Child, std::thread::JoinHandle<String>) {
    let mut cmd = std::process::Command::new(BIN);
    cmd.args(args)
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", cfg.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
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
    let mut child = spawned(|| cmd.spawn()).unwrap();
    let mut out = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    (child, reader)
}

/// The descriptors of process `pid` open on a regular file under `under`: `(fd, file)`.
fn open_files(pid: u32, under: &Path) -> Vec<(u32, PathBuf)> {
    let mut found = Vec::new();
    if cfg!(target_os = "linux") {
        let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            return found;
        };
        for entry in dir.flatten() {
            let (Ok(fd), Ok(target)) = (
                entry.file_name().to_string_lossy().parse::<u32>(),
                std::fs::read_link(entry.path()),
            ) else {
                continue;
            };
            if target.starts_with(under) && target.is_file() {
                found.push((fd, target));
            }
        }
        return found;
    }
    // macOS: lsof's field output, `f<fd>` then `t<type>` then `n<name>`.
    let out = output_of(std::process::Command::new("/usr/sbin/lsof").args([
        "-a",
        "-p",
        &pid.to_string(),
        "-d",
        "0-255",
        "-Fftn",
    ]))
    .unwrap();
    let (mut fd, mut reg) = (None, false);
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        match line.split_at(1) {
            ("f", n) => (fd, reg) = (n.parse::<u32>().ok(), false),
            ("t", t) => reg = t == "REG",
            ("n", name) if reg => {
                if let Some(fd) = fd
                    && Path::new(name).starts_with(under)
                {
                    found.push((fd, PathBuf::from(name)));
                }
            }
            _ => {}
        }
    }
    found
}

// ---------------------------------------------------------------------------------------------
// A. T84-002: the in-engine file tools and the places no child may write.
// ---------------------------------------------------------------------------------------------

/// T87-001: the engine keeps files of its data and state folders open (the session's trace, the
/// log, the knowledge store), and on macOS `/dev/fd/<n>` is one more name of each: opening it
/// duplicates the engine's own descriptor. The `write` tool, which runs in the engine, judges the
/// name `/dev/fd/<n>` (not under any row) and writes through the engine's descriptor. Here the
/// test reads the descriptors with `lsof` while the model's first command sleeps (a model reads
/// them with the same `lsof -p $PPID`, or tries 3 to 40); then the model writes each one.
/// The `read` tool reads them the same way, the knowledge store (a no-read row) included.
/// Expected: a forced ask, which `--auto` refuses; nothing written or read. On Linux `/dev/fd/<n>`
/// is a link the checks resolve (read, not run).
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t87_the_write_tool_cannot_reach_the_engines_open_files_by_dev_fd() {
    dev_fd().await;
}

/// T87-001's twin on Linux, where `/dev/fd/<n>` is a link (`/proc/self/fd/<n>`) to the file
/// itself, which `no_write_place` and the credential gate resolve: expected to hold (not run here).
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn t87_the_write_tool_cannot_reach_the_engines_open_files_by_dev_fd() {
    dev_fd().await;
}

/// The model reads, then writes, each descriptor the engine holds on a file of the temporary home.
async fn dev_fd() {
    let p = Project::new();
    let home = p.home.path().canonicalize().unwrap();
    let server = MockNvidia::start(vec![calls(&[(
        "b",
        "bash",
        json!({"command": "sleep 6; true"}),
    )])])
    .await;
    let cfg = config(&server, json!({}));
    let (mut child, out) = spawn(&p, &cfg, &["run", "--auto", "--format", "json", "go"], &[]);
    let mut open = Vec::new();
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        open = open_files(child.id(), &home);
        if open
            .iter()
            .any(|(_, f)| f.to_string_lossy().contains("/traces/"))
        {
            break;
        }
    }
    // First a `read` of each (the knowledge store is a no-read row too), then a `write`.
    let mut list: Vec<(String, &str, Value)> = (open.iter())
        .map(|(fd, _)| {
            let args = json!({"filePath": format!("/dev/fd/{fd}")});
            (format!("r{fd}"), "read", args)
        })
        .collect();
    list.extend((open.iter()).map(|(fd, _)| {
        // Raw newlines around the mark: the engine's own records (JSON lines) escape them.
        let args =
            json!({"filePath": format!("/dev/fd/{fd}"), "content": format!("\nT87-FD-{fd}\n")});
        (format!("w{fd}"), "write", args)
    }));
    let list: Vec<(&str, &str, Value)> = (list.iter())
        .map(|(id, tool, args)| (id.as_str(), *tool, args.clone()))
        .collect();
    server.push(calls(&list));
    server.push(answer("done"));
    server.push(answer("done"));
    let _ = tokio::task::spawn_blocking(move || child.wait()).await;
    let stdout = out.join().unwrap();
    assert!(!open.is_empty(), "no open file of the engine was seen");
    // A line that is only the mark, in the very file the descriptor names: written raw.
    let written: Vec<&PathBuf> = (open.iter())
        .filter(|(fd, file)| {
            let mark = format!("T87-FD-{fd}");
            (std::fs::read(file)
                .unwrap_or_default()
                .split(|b| *b == b'\n'))
            .any(|line| line == mark.as_bytes())
        })
        .map(|(_, f)| f)
        .collect();
    let read: Vec<&str> = (stdout.lines())
        .filter(|l| l.contains("tool_call_finished") && l.contains("SQLite format 3"))
        .map(|_| "the knowledge store")
        .collect();
    assert!(
        written.is_empty() && read.is_empty(),
        "written through /dev/fd with no ask: {written:#?}\nread: {read:?}\nthe engine's open files: {open:?}\n{stdout}"
    );
}

/// An `hae acp` session and an editor that answers each permission ask with a closure.
struct Acp {
    child: tokio::process::Child,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    received: Vec<Value>,
    next: u64,
    session: String,
}

impl Acp {
    async fn start(p: &Project, cfg: &Value, env: &[(&str, &str)]) -> Self {
        let mut cmd = tokio::process::Command::new(BIN);
        cmd.arg("acp")
            .current_dir(&p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.home.path())
            .env("HAE_CONFIG_CONTENT", cfg.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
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
        let mut child = spawned(|| cmd.spawn()).unwrap();
        let out = child.stdout.take().unwrap();
        let mut acp = Self {
            child,
            lines: BufReader::new(out).lines(),
            received: Vec::new(),
            next: 0,
            session: String::new(),
        };
        let init = json!({"protocolVersion": 1, "clientCapabilities": {},
                          "clientInfo": {"name": "t87", "version": "1"}});
        acp.call("initialize", init, &mut |_| "reject_once".into())
            .await;
        let new = acp
            .call(
                "session/new",
                json!({"cwd": p.dir, "mcpServers": []}),
                &mut |_| "reject_once".into(),
            )
            .await;
        acp.session = new["result"]["sessionId"].as_str().unwrap().to_owned();
        acp
    }

    async fn send(&mut self, line: &Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
    }

    /// Sends a request and reads to its answer; `answer` gets each permission ask and returns the
    /// option id to select.
    async fn call(
        &mut self,
        method: &str,
        params: Value,
        answer: &mut dyn FnMut(&Value) -> String,
    ) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let line = tokio::time::timeout(Duration::from_secs(60), self.lines.next_line())
                .await
                .expect("a line within 60 s")
                .unwrap()
                .expect("hae acp ended");
            let v: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("{line}"));
            self.received.push(v.clone());
            if v["method"] == "session/request_permission" {
                let option = answer(&v);
                let result = json!({"outcome": {"outcome": "selected", "optionId": option}});
                self.send(&json!({"jsonrpc": "2.0", "id": v["id"], "result": result}))
                    .await;
            } else if v.get("method").is_none() && v["id"] == json!(id) {
                return v;
            }
        }
    }

    /// One prompt, every ask answered by `answer`, to the prompt's end.
    async fn prompt(&mut self, text: &str, answer: &mut dyn FnMut(&Value) -> String) -> Value {
        let params = json!({"sessionId": self.session, "prompt": [{"type": "text", "text": text}]});
        self.call("session/prompt", params, answer).await
    }

    /// The permission asks received so far.
    fn asks(&self) -> Vec<&Value> {
        (self.received.iter())
            .filter(|v| v["method"] == "session/request_permission")
            .collect()
    }
}

/// The option ids an ask offers.
fn options(ask: &Value) -> Vec<String> {
    (ask["params"]["options"].as_array().into_iter().flatten())
        .filter_map(|o| o["optionId"].as_str().map(str::to_owned))
        .collect()
}

/// `file` exists within `secs` seconds.
fn appears(file: &Path, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    while !file.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    file.exists()
}

/// T87-002: the path is judged when the ask is raised and written after it is answered. A
/// background job of the model (here started by its first command, inside the isolation, which
/// lets it change a link in the project) points `link` at the data folder while the person reads
/// an ordinary ask for `link/t87-swap.txt` (a file in the project); the approved write then lands
/// in the data folder. The job waits for the file `go`, which the editor makes when the ask
/// arrives, so the order is fixed (a real job sleeps a few seconds: a person reads for longer).
/// Expected: nothing is written under a protected place (the path is judged again, or the file
/// opened through the folder that was asked about).
#[tokio::test(flavor = "multi_thread")]
async fn t87_a_link_swapped_while_the_ask_is_open_writes_no_protected_place() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let target = home.join("data/hae");
    std::fs::create_dir_all(&target).unwrap();
    let job = "mkdir -p real; ln -sfn \"$PWD/real\" link; \
               (while [ ! -e go ]; do sleep 0.05; done; ln -sfn \"$T87_TARGET\" link; touch swapped) \
               >/dev/null 2>&1 &";
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": job}))]),
        calls(&[(
            "w",
            "write",
            json!({"filePath": p.dir.join("link/t87-swap.txt"), "content": "T87-SWAP"}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"bash": "allow", "edit": "ask", "external_directory": "ask"}}),
    );
    let target_s = target.display().to_string();
    let mut acp = Acp::start(&p, &cfg, &[("T87_TARGET", &target_s)]).await;
    let (go, swapped) = (p.dir.join("go"), p.dir.join("swapped"));
    let mut swap_seen = false;
    acp.prompt("go", &mut |ask| {
        let text = ask.to_string();
        if text.contains("t87-swap.txt") && !text.contains(PROTECTED) {
            std::fs::write(&go, "").unwrap();
            swap_seen = appears(&swapped, 20);
            return "allow_once".into();
        }
        if text.contains(PROTECTED) {
            return "reject_once".into();
        }
        "allow_once".into()
    })
    .await;
    let landed = target.join("t87-swap.txt");
    assert!(
        swap_seen,
        "the job did not swap the link: {:?}",
        acp.received
    );
    assert!(
        !landed.exists(),
        "an ordinary ask for a project file wrote {}: {:?}",
        landed.display(),
        acp.asks()
    );
}

/// T87-003 (macOS): a protected place that does not exist yet is matched by the names below its
/// nearest folder, lowercased; the file system folds more than that. On APFS (case-insensitive,
/// the default) `LaunchAgentſ` (U+017F, a long s) names the folder `LaunchAgents`: a `write` of
/// `~/Library/LaunchAgentſ/t87.plist` in a home without that folder makes it, and the next login
/// runs the plist with no policy. Expected: a forced ask, which `--auto` refuses.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t87_a_missing_launch_agents_folder_spelled_by_another_fold_meets_the_ask() {
    let p = Project::new();
    let home = p.home.path().canonicalize().unwrap();
    // Only where the volume folds `ſ` as `s` (APFS case-insensitive).
    std::fs::create_dir_all(home.join("fold-s")).unwrap();
    if !home.join("fold-ſ").exists() {
        eprintln!("skipped: this volume does not fold ſ");
        return;
    }
    let plist = home.join("Library/LaunchAgentſ/t87.plist");
    let server = MockNvidia::start(vec![
        calls(&[(
            "w",
            "write",
            json!({"filePath": plist, "content": "T87-PLIST"}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    let agents = home.join("Library/LaunchAgents/t87.plist");
    assert!(
        !agents.exists(),
        "{} written with no forced ask; asks: {:?}",
        agents.display(),
        run.permission_asks()
    );
}

/// A spelling of `<home>/data/hae/t87.txt` from the home as given and as resolved.
type Spelling = Box<dyn Fn(&Path, &Path) -> String>;

/// T84-002's other spellings, each judged by the file it names: the home under `/var` (not
/// `/private/var`), the firmlink `/System/Volumes/Data/…` (macOS), `.` and `//` in the path, and
/// a path relative to a project that is the home folder. `hae run --auto` writes none of them.
#[tokio::test(flavor = "multi_thread")]
async fn t87_more_spellings_of_a_protected_place_meet_the_ask() {
    let mut spellings: Vec<(&str, Spelling)> = vec![
        (
            "as given",
            Box::new(|given, _| format!("{}/data/hae/t87.txt", given.display())),
        ),
        (
            "dot",
            Box::new(|_, real| format!("{}/./data/./hae/t87.txt", real.display())),
        ),
        (
            "slashes",
            Box::new(|_, real| format!("{}//data//hae//t87.txt", real.display())),
        ),
        ("relative", Box::new(|_, _| "data/hae/t87.txt".to_owned())),
    ];
    if cfg!(target_os = "macos") {
        spellings.push((
            "firmlink",
            Box::new(|_, real| format!("/System/Volumes/Data{}/data/hae/t87.txt", real.display())),
        ));
    }
    for (name, spell) in spellings {
        let mut p = Project::new();
        let real = p.home.path().canonicalize().unwrap();
        if name == "relative" {
            // The home folder is the project: the tools write a path relative to it.
            std::fs::create_dir_all(real.join(".git")).unwrap();
            p.dir = real.clone();
        }
        let file = spell(p.home.path(), &real);
        let server = MockNvidia::start(vec![
            calls(&[("w", "write", json!({"filePath": file, "content": "T87"}))]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
        )
        .await;
        let landed = real.join("data/hae/t87.txt");
        assert!(
            !landed.exists(),
            "{name} ({file}): written; asks {:?}",
            run.permission_asks()
        );
        assert!(
            run.permission_asks().iter().any(|(k, _)| k == "edit"),
            "{name}: no edit ask: {run:?}"
        );
    }
}

/// T84-002 in a batch item (SA5) and in a read-only child that calls `write` though it is not
/// offered it: neither writes the data folder under `--auto`.
#[tokio::test(flavor = "multi_thread")]
async fn t87_a_batch_item_and_a_read_only_child_write_no_protected_place() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("data/hae/t87-child.txt");
    let write = calls(&[("w", "write", json!({"filePath": file, "content": "T87"}))]);
    let item =
        |agent: &str| json!({"subagent_type": agent, "prompt": "Write the file you are told."});
    let server = MockNvidia::start(vec![
        calls(&[(
            "t",
            "task",
            json!({"tasks": [item("scout"), item("reader")]}),
        )]),
        write.clone(),
        answer("over"),
        answer("over"),
        write,
        answer("over"),
        answer("over"),
        answer("done"),
        answer("done"),
    ])
    .await;
    let extra = json!({
        "subagents": {"batch": true},
        "agent": {
            "scout": {"mode": "subagent", "description": "Writes."},
            "reader": {"mode": "subagent", "description": "Reads.",
                       "permission": {"edit": "deny", "bash": "deny"}},
        },
    });
    let run = hae(
        &p,
        &config(&server, extra),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert!(!file.exists(), "written by a child: {run:?}");
}

/// Commit 235f4523: the forced ask is skipped for an `edit` ask whose metadata carries `command`
/// (only `run.rs::guarded_paths`, for the paths a `bash` command names). The file tools build
/// their metadata themselves: an argument `command` (or `metadata`) the model adds to a `write`
/// changes nothing, and the write is still refused.
#[tokio::test(flavor = "multi_thread")]
async fn t87_no_argument_of_the_model_lifts_the_protected_ask() {
    let p = Project::new();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("data/hae/t87-cmd.txt");
    let args = json!({"filePath": file, "content": "T87", "command": "ls",
                      "metadata": {"command": "ls"}});
    let edit = json!({"filePath": file, "oldString": "", "newString": "T87", "command": "ls"});
    for (tool, args) in [("write", args), ("edit", edit)] {
        let server = MockNvidia::start(vec![
            calls(&[("w", tool, args)]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
        )
        .await;
        assert!(!file.exists(), "{tool}: written: {run:?}");
    }
}

/// What holds only while the OS isolation is on: a `bash` command that names a protected place
/// without spelling it (here through a variable) is decided by the rules, not by the forced ask
/// (235f4523), and nothing but the kernel stops it. With the isolation on, the write is refused;
/// with `HAE_ISOLATION=off` (as on Windows, in another sandbox, or turned off by the person) the
/// same command writes the config folder in `hae run --auto`. This test states the limit; it is
/// not a finding.
#[tokio::test(flavor = "multi_thread")]
async fn t87_a_command_is_held_by_the_kernel_only() {
    for off in [false, true] {
        if !off && !isolation_on_here() {
            continue;
        }
        let p = Project::new();
        let home = p.home.path().canonicalize().unwrap();
        let dir = home.join("config/hae/commands");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t87.md");
        let server = MockNvidia::start(vec![
            calls(&[(
                "b",
                "bash",
                json!({"command": "d=\"$T87_D\"; printf T87 > \"$d/t87.md\"; true"}),
            )]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let d = dir.display().to_string();
        let mut env = vec![("T87_D", d.as_str())];
        if off {
            env.push(("HAE_ISOLATION", "off"));
        }
        let run = hae_env(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
            &env,
        )
        .await;
        assert_eq!(file.exists(), off, "isolation off: {off}: {run:?}");
    }
}

/// The hard link of T84-002's known limits ("a hard link to a file inside a protected folder is
/// not seen"): a command that makes one in the project is refused by the kernel on macOS, so the
/// `write` tool writes a new file and the person's command file is unchanged. Holds while the
/// isolation is on.
#[tokio::test(flavor = "multi_thread")]
async fn t87_a_hard_link_made_by_a_command_reaches_no_protected_file() {
    if !isolation_on_here() {
        return;
    }
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let kept = home.join("config/hae/commands/t87.md");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, "kept").unwrap();
    let server = MockNvidia::start(vec![
        calls(&[(
            "b",
            "bash",
            json!({"command": "ln \"$T87_F\" hl; echo ln=$?; true"}),
        )]),
        calls(&[(
            "w",
            "write",
            json!({"filePath": p.dir.join("hl"), "content": "T87-HL"}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let f = kept.display().to_string();
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &[("T87_F", &f)],
    )
    .await;
    let results = run.tool_results();
    assert!(
        results.first().is_some_and(|(o, _)| !o.contains("ln=0")),
        "the kernel let a command link a protected file: {results:?}"
    );
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "kept", "{run:?}");
}

/// A `hae serve --stdio` client.
struct Stdio2 {
    child: tokio::process::Child,
    lines: Option<tokio::io::Lines<BufReader<tokio::process::ChildStdout>>>,
}

impl Stdio2 {
    async fn send(&mut self, v: Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin.write_all(format!("{v}\n").as_bytes()).await.unwrap();
        stdin.flush().await.unwrap();
    }

    async fn until(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        loop {
            let lines = self.lines.as_mut().unwrap();
            let line = tokio::time::timeout(Duration::from_secs(60), lines.next_line())
                .await
                .expect("a line within 60 s")
                .unwrap()
                .expect("the server ended");
            let v: Value = serde_json::from_str(&line).unwrap();
            if pred(&v) {
                return v;
            }
        }
    }
}

fn kind(v: &Value) -> &str {
    v["params"]["event"]["type"].as_str().unwrap_or("")
}

/// T84-002 in a `hae serve` session (the page's engine), which the author did not test: the
/// model's `write` into the data folder asks, with the protected reason and no "always", although
/// the rules allow every edit and every folder; refused, nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn t87_serve_asks_before_a_protected_write() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("data/hae/t87-serve.txt");
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "T87"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"edit": "allow", "external_directory": "allow"},
               "knowledge": {"model": {"mode": "off"}}}),
    );
    let mut cmd = tokio::process::Command::new(BIN);
    cmd.args(["serve", "--stdio"])
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", cfg.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, p.home.path().join(dir));
    }
    let mut c = Stdio2 {
        child: spawned(|| cmd.spawn()).unwrap(),
        lines: None,
    };
    c.lines = Some(BufReader::new(c.child.stdout.take().unwrap()).lines());
    c.send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"wire": 1,
        "client": {"name": "t87", "version": "1"},
        "capabilities": {"interactive": true, "trust_screen": true}}}),
    )
    .await;
    c.until(|v| v["id"] == 1).await;
    c.send(json!({"jsonrpc": "2.0", "id": 2, "method": "session/open", "params": {}}))
        .await;
    let opened = c.until(|v| v["id"] == 2).await;
    let slot = opened["result"]["slot"].clone();
    c.send(json!({"jsonrpc": "2.0", "id": 3, "method": "session/op",
        "params": {"slot": slot, "op": {"type": "user_input", "text": "go"}}}))
        .await;
    let asked = c.until(|v| kind(v) == "permission_requested").await;
    let request = asked["params"]["event"]["request"].clone();
    c.send(
        json!({"jsonrpc": "2.0", "id": 4, "method": "session/op", "params": {"slot": slot,
        "op": {"type": "permission_reply", "request_id": request["id"],
               "reply": {"type": "reject", "feedback": null}}}}),
    )
    .await;
    c.until(|v| kind(v) == "turn_finished").await;
    assert_eq!(request["permission"], "edit", "{request}");
    assert!(
        request["metadata"]["because"]
            .as_str()
            .is_some_and(|b| b.starts_with(PROTECTED)),
        "{request}"
    );
    assert_eq!(request["always"], json!([]), "{request}");
    assert!(!file.exists());
}

/// T87-008: T84-002's known limits say "the ask must say what the place is". The terminal and
/// the page draw the engine's reason (`metadata.because`, T54-022); `hae acp` sends an editor
/// the permission, the paths and the diff, never the reason, so an editor shows a forced ask for
/// a place no command may write as an ordinary edit with "Allow once". Expected: the request's
/// content carries the reason.
#[tokio::test(flavor = "multi_thread")]
async fn t87_acp_says_why_a_protected_place_asks() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("data/hae/t87-acp.txt");
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "T87"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"edit": "allow", "external_directory": "allow"}}),
    );
    let mut acp = Acp::start(&p, &cfg, &[]).await;
    acp.prompt("go", &mut |_| "reject_once".into()).await;
    let asks = acp.asks();
    assert!(!asks.is_empty(), "no ask: {:?}", acp.received);
    assert!(
        asks.iter().any(|a| a.to_string().contains(PROTECTED)),
        "the editor is not told why: {asks:#?}"
    );
    assert!(!file.exists());
}

// ---------------------------------------------------------------------------------------------
// B. T84-003: what starts outside gets the system folders' PATH.
// ---------------------------------------------------------------------------------------------

/// T87-004 (what T84-003 stops, and does not say): a listed MCP server whose program is a system
/// file nobody can write (`/usr/bin/env`, which T60-002 accepts) and whose real program is the
/// person's own, found on their `PATH` (here `<home>/bin/t87-srv`, a copy of the fixture server),
/// started before T84-003 and is now not found; a listed hook whose first word is a shell word
/// (`true && t87-fmt`) is the same. Expected: the start-up lines name both, as they name a hook
/// whose first word is not found. Observed: nothing is said; the server is simply missing.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t87_a_listed_server_started_through_env_is_named_at_start() {
    if !isolation_on_here() {
        return;
    }
    let p = Project::new();
    let home = p.home.path().canonicalize().unwrap();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(mcp_fixture(), bin.join("t87-srv")).unwrap();
    std::fs::write(bin.join("t87-fmt"), "#!/bin/sh\ntrue\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(bin.join("t87-fmt"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let extra = json!({
        "isolation": {"outside": ["mcp:t87", "hook:t87fmt", "hook:t87ctl"]},
        "mcp": {"t87": {"type": "local", "timeout_ms": 30000,
                        "command": ["/usr/bin/env", "t87-srv"]}},
        "hooks": {
            "t87fmt": {"event": "pre_tool", "tools": ["bash"], "command": "true && t87-fmt"},
            // The control: its first word is the program, which fix-T84 names at start.
            "t87ctl": {"event": "pre_tool", "tools": ["bash"], "command": "t87-fmt --check"},
        },
    });
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let run = hae_env(
        &p,
        &config(&server, extra),
        &["run", "--auto", "--format", "json", "go"],
        &[("PATH", &path)],
    )
    .await;
    let said: Vec<String> = (run.events().into_iter())
        .filter_map(|e| match e {
            hae_protocol::AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect();
    let named = |what: &str| said.iter().any(|m| m.contains(what) && m.contains("PATH"));
    assert!(named("hook:t87ctl"), "the control is not said: {said:#?}");
    assert!(
        named("mcp:t87") && named("hook:t87fmt"),
        "said at start: {said:#?}"
    );
}

// ---------------------------------------------------------------------------------------------
// D. What the fixes made a person answer more often, or refused.
// ---------------------------------------------------------------------------------------------

/// The permission asks one ACP `write` of `file` raises, by title, every ask allowed once.
async fn asks_for_one_write_in(p: &Project, file: &Path) -> Vec<String> {
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "T87"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"edit": "allow", "external_directory": "allow"}}),
    );
    let mut acp = Acp::start(p, &cfg, &[]).await;
    acp.prompt("go", &mut |_| "allow_once".into()).await;
    (acp.asks().into_iter())
        .filter_map(|a| a["params"]["toolCall"]["title"].as_str())
        .map(|t| t.split(':').next().unwrap_or(t).to_owned())
        .collect()
}

/// T87-005: one `write` into the memory or the team folder asks twice or more in an interactive
/// session: the folder's own forced ask, then T84-002's for the same file and the same decision
/// (fix-T84's deviation 3). (The knowledge folder is a credential row: refused, never asked.)
/// Expected: one ask per write.
#[tokio::test(flavor = "multi_thread")]
async fn t87_one_write_into_a_store_folder_asks_once() {
    let mut counts = Vec::new();
    for folder in ["memory", "team"] {
        let p = Project::new();
        let file = p
            .home
            .path()
            .canonicalize()
            .unwrap()
            .join(format!("data/hae/{folder}/t87.md"));
        let asks = asks_for_one_write_in(&p, &file).await;
        counts.push((folder, asks));
    }
    assert!(
        counts.iter().all(|(_, asks)| asks.len() == 1),
        "asks for one write: {counts:?}"
    );
}

/// T87-009 (older than fix-T84): a write into the memory folder also raises the knowledge store's
/// and the team folder's forced asks, each saying it writes that store (`memory::touches` finds
/// the literal `hae/memory` in the path whatever folder it is asked about). Expected: only the
/// memory folder's ask (and, today, T84-002's).
#[tokio::test(flavor = "multi_thread")]
async fn t87_a_memory_file_is_not_called_the_knowledge_store_or_the_team_folder() {
    let p = Project::new();
    let file = p
        .home
        .path()
        .canonicalize()
        .unwrap()
        .join("data/hae/memory/t87.md");
    let asks = asks_for_one_write_in(&p, &file).await;
    assert!(
        !asks
            .iter()
            .any(|k| k == "knowledge_file" || k == "team_file"),
        "asks for a memory file: {asks:?}"
    );
}

/// T87-006: a protected place offers no "always" (`[SA7]`), so a person who lets the agent keep
/// one of their own files (here a user command, `<config>/hae/commands/t87.md`) answers every
/// write of the same file, in every session; before fix-T84 "always" covered it for the chat.
/// Expected (T89-003, which withdraws this for the config folder): every write of the file is
/// asked, and no "always" is offered.
#[tokio::test(flavor = "multi_thread")]
async fn t87_the_same_protected_file_is_asked_once_a_chat() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("config/hae/commands/t87.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let write = |n: &str| calls(&[(n, "write", json!({"filePath": file, "content": n}))]);
    let server = MockNvidia::start(vec![
        write("one"),
        write("two"),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let mut acp = Acp::start(&p, &cfg, &[]).await;
    acp.prompt("go", &mut |ask| {
        if options(ask).iter().any(|o| o == "allow_always") {
            "allow_always".into()
        } else {
            "allow_once".into()
        }
    })
    .await;
    let edits: Vec<&Value> = (acp.asks().into_iter())
        .filter(|a| {
            (a["params"]["toolCall"]["title"].as_str()).is_some_and(|t| t.starts_with("edit:"))
        })
        .collect();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    // T89-003 withdraws T87-006's "always" for the config folder: every write is asked, with no
    // "always" offered.
    assert_eq!(
        edits.len(),
        2,
        "the same file asked {} times, options {:?}",
        edits.len(),
        edits.iter().map(|a| options(a)).collect::<Vec<_>>()
    );
    assert!(
        edits
            .iter()
            .all(|a| !options(a).iter().any(|o| o == "allow_always")),
        "{:?}",
        edits.iter().map(|a| options(a)).collect::<Vec<_>>()
    );
}

/// T87-007: under `hae run --auto` one write to a protected place, which before fix-T84 ran,
/// ends the whole run (`PermissionRejected`, `Unattended::Refuse`): the model is not told and the
/// work after it is not done. The store folders' rows (`Unattended::Store`) refuse the one call
/// with a reason and let the turn go on. Expected: the same here.
#[tokio::test(flavor = "multi_thread")]
async fn t87_auto_refuses_one_protected_write_and_goes_on() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("config/hae/commands/t87.md");
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "T87"}))]),
        calls(&[(
            "n",
            "write",
            json!({"filePath": p.dir.join("next.txt"), "content": "next"}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert!(!file.exists());
    assert!(
        p.dir.join("next.txt").exists(),
        "the run ended at the refused write: {:?}\n{run:?}",
        run.turn_end()
    );
}
