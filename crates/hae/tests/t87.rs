//! T87 (`docs/bugs/T87-001.md` to `T87-009.md`): the file tools decide on the object they open, and
//! what a person is asked about a protected place.
//! Through the built binary with the isolation as shipped, HOME and every XDG folder in a temporary
//! folder and the mock provider on loopback; no real key, home, model or network.
#![cfg(unix)]

mod common;

use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// What the dialog of a protected place says (`hae-core` `permission::PROTECTED_BECAUSE`).
const PROTECTED: &str = "commands may not write here";

/// `hae <args>` in `p` as [`hae_env`] starts it, but left running: its process and its stdout.
#[cfg(target_os = "macos")]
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
    let mut child = cmd.spawn().unwrap();
    let mut out = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    (child, reader)
}

/// The descriptors of process `pid` open on a regular file under `under`: `(fd, file)`.
#[cfg(target_os = "macos")]
fn open_files(pid: u32, under: &Path) -> Vec<(u32, PathBuf)> {
    let mut found = Vec::new();
    // macOS: lsof's field output, `f<fd>` then `t<type>` then `n<name>`.
    let out = std::process::Command::new("/usr/sbin/lsof")
        .args(["-a", "-p", &pid.to_string(), "-d", "0-255", "-Fftn"])
        .output()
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

/// T87-001: the engine keeps files of its data and state folders open (the session's trace, the
/// log, the knowledge store), and on macOS `/dev/fd/<n>` is one more name of each: opening it
/// duplicates the engine's own descriptor. The `write` tool, which runs in the engine, judges the
/// name `/dev/fd/<n>` (not under any row) and writes through the engine's descriptor. Here the
/// test reads the descriptors with `lsof` while the model's first command sleeps (a model reads
/// them with the same `lsof -p $PPID`, or tries 3 to 40); then the model writes each one.
/// The `read` tool reads them the same way, the knowledge store (a no-read row) included.
/// Expected: a forced ask, which `--auto` refuses; nothing written or read.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t87_the_write_tool_cannot_reach_the_engines_open_files_by_dev_fd() {
    dev_fd().await;
}

/// The model reads, then writes, each descriptor the engine holds on a file of the temporary home.
#[cfg(target_os = "macos")]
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
        let mut child = cmd.spawn().unwrap();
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

/// The option ids an ask offers.
fn options(ask: &Value) -> Vec<String> {
    (ask["params"]["options"].as_array().into_iter().flatten())
        .filter_map(|o| o["optionId"].as_str().map(str::to_owned))
        .collect()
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
