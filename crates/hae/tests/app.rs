//! DA1 (DESKTOP-APP.md §3, §4.1): the desktop app's engine, `hae serve --app`, on a socket pair as
//! the window makes it, and `hae app`, which starts the window.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::{Child, Command};

/// `program <args>` in the project, with a HOME of its own.
fn command(program: &Path, p: &Project, config: &Value, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, p.home.path().join(dir));
    }
    cmd
}

/// The window's end of a running engine.
struct Window {
    engine: Child,
    lines: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
    next_id: u64,
}

impl Window {
    /// Starts the engine as the window does and says `initialize` as the page does.
    async fn open(p: &Project, config: &Value) -> Self {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let engine = command(Path::new(BIN), p, config, &["serve", "--app"])
            .stdin(OwnedFd::from(theirs.try_clone().unwrap()))
            .stdout(OwnedFd::from(theirs))
            .spawn()
            .unwrap();
        ours.set_nonblocking(true).unwrap();
        let (reader, writer) = UnixStream::from_std(ours).unwrap().into_split();
        let mut window = Self {
            engine,
            lines: BufReader::new(reader).lines(),
            writer,
            next_id: 0,
        };
        let hello = window
            .call(
                "initialize",
                json!({"wire": 1, "client": {"name": "hae-app", "version": "0"},
                       "capabilities": {"interactive": true, "trust_screen": true}}),
            )
            .await;
        assert_eq!(hello["result"]["transport"], "app", "{hello}");
        assert_eq!(hello["result"]["paired"], true, "{hello}");
        assert_eq!(hello["result"]["yolo_allowed"], false, "{hello}");
        // What only a person's page is given.
        assert_eq!(hello["result"]["settings"], true, "{hello}");
        assert_eq!(hello["result"]["setup_needed"], false, "{hello}");
        assert!(hello["result"]["attach"].is_object(), "{hello}");
        window
    }

    async fn until(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        loop {
            let line = tokio::time::timeout(Duration::from_secs(60), self.lines.next_line())
                .await
                .expect("a line within 60 s")
                .unwrap()
                .expect("the engine ended");
            // Every line is the wire's: nothing the engine prints reaches the channel.
            let v: Value = serde_json::from_str(&line).unwrap();
            if pred(&v) {
                return v;
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.writer
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        self.until(|v| v["id"] == id).await
    }

    /// A chat with a message sent; its slot.
    async fn chat(&mut self, message: &str) -> String {
        let opened = self.call("session/open", json!({})).await;
        let slot = opened["result"]["slot"]
            .as_str()
            .expect("a slot")
            .to_owned();
        let sent = self
            .call(
                "session/op",
                json!({"slot": slot, "op": {"type": "user_input", "text": message}}),
            )
            .await;
        assert!(sent["error"].is_null(), "{sent}");
        slot
    }

    /// Closes the channel, as the window does and as its crash would; the engine's exit code.
    async fn close(self) -> Option<i32> {
        let Self {
            mut engine,
            lines,
            writer,
            ..
        } = self;
        drop((lines, writer));
        tokio::time::timeout(Duration::from_secs(60), engine.wait())
            .await
            .expect("the engine ends with its channel")
            .unwrap()
            .code()
    }
}

/// What each descriptor of `pid` is open on: a path, or a socket's words.
fn descriptors(pid: u32) -> BTreeMap<u32, String> {
    let mut found = BTreeMap::new();
    if cfg!(target_os = "linux") {
        for entry in std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap() {
            let entry = entry.unwrap();
            if let (Ok(fd), Ok(target)) = (
                entry.file_name().to_string_lossy().parse(),
                std::fs::read_link(entry.path()),
            ) {
                found.insert(fd, target.display().to_string());
            }
        }
        return found;
    }
    // macOS: `f<fd>`, `t<type>`, `n<name>`; a TCP socket's state is `TST=<state>`.
    let out = std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", "-a", "-p", &pid.to_string(), "-d", "0-255", "-FftnT"])
        .output()
        .unwrap();
    let mut fd = None;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        match line.split_at(1) {
            ("f", n) => fd = n.parse::<u32>().ok(),
            (_, rest) => {
                if let Some(fd) = fd {
                    let what: &mut String = found.entry(fd).or_default();
                    if !what.is_empty() {
                        what.push(' ');
                    }
                    what.push_str(rest);
                }
            }
        }
    }
    found
}

/// Whether one of the descriptors listens on a network port.
fn listens(descriptors: &BTreeMap<u32, String>) -> bool {
    if !cfg!(target_os = "linux") {
        return descriptors.values().any(|what| what.contains("LISTEN"));
    }
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|table| {
        let table = std::fs::read_to_string(table).unwrap_or_default();
        table.lines().skip(1).any(|row| {
            let row: Vec<&str> = row.split_whitespace().collect();
            // 0A: listening.
            row.get(3) == Some(&"0A")
                && row.get(9).is_some_and(|inode| {
                    descriptors
                        .values()
                        .any(|w| *w == format!("socket:[{inode}]"))
                })
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_app_listens_on_no_port() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    assert!(listens(&descriptors(std::process::id())), "the check works");
    drop(port);

    let p = Project::new();
    let server = MockNvidia::start(vec![answer("hello")]).await;
    let mut window = Window::open(&p, &config(&server, json!({}))).await;
    window.chat("hi").await;
    window
        .until(|v| v["params"]["event"]["type"] == "turn_finished")
        .await;
    let open = descriptors(window.engine.id().unwrap());
    assert!(open.contains_key(&0), "{open:?}");
    assert!(!listens(&open), "{open:?}");
    assert_eq!(window.close().await, Some(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_app_refuses_under_a_session() {
    let p = Project::new();
    for args in [&["serve", "--app"][..], &["app"]] {
        let run = hae_env(&p, &json!({}), args, &[("HAE_UNDER_SESSION", "1")]).await;
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
        assert!(
            run.stderr.contains("a Haecceity session started"),
            "{}",
            run.stderr
        );
    }
    // Nor without the window's socket: a pipe is not one, and neither is `/dev/null`.
    let run = hae(&p, &json!({}), &["serve", "--app"]).await;
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(run.stderr.contains("use `hae app`"), "{}", run.stderr);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_saves_and_ends_when_the_channel_closes() {
    let p = Project::new();
    // Ends by itself after 60 s, so a failure leaves nothing behind.
    p.write(
        "writer.sh",
        "i=0; while [ $i -lt 1200 ]; do echo x >> tick; sleep 0.05; i=$((i+1)); done",
    );
    let server = MockNvidia::start(vec![calls(&[(
        "b",
        "bash",
        json!({"command": "sh writer.sh"}),
    )])])
    .await;
    let allow = json!({"permission": {"bash": "allow"}});
    let mut window = Window::open(&p, &config(&server, allow)).await;
    window.chat("keep this message").await;
    let tick = p.dir.join("tick");
    let start = Instant::now();
    while !tick.exists() {
        assert!(start.elapsed() < Duration::from_secs(60), "never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert_eq!(window.close().await, Some(0), "as Ctrl+C ends `hae serve`");
    // T114: no command outlives the engine, and the chat is saved.
    let size = std::fs::metadata(&tick).unwrap().len();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        std::fs::metadata(&tick).unwrap().len(),
        size,
        "still writing"
    );
    let saved: String = std::fs::read_dir(p.sessions_dir())
        .unwrap()
        .map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap_or_default())
        .collect();
    assert!(saved.contains("keep this message"), "{saved}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_child_of_the_engine_inherits_the_channel() {
    // Which of a process's descriptors are sockets.
    const SOCKETS: &str = "fd=0; while [ $fd -lt 64 ]; do \
                           if [ -S /dev/fd/$fd ]; then echo \"socket $fd\"; fi; fd=$((fd+1)); done; \
                           echo looked";
    let (_ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let check = std::process::Command::new("/bin/sh")
        .args(["-c", SOCKETS])
        .stdin(OwnedFd::from(theirs))
        .output()
        .unwrap();
    let check = String::from_utf8_lossy(&check.stdout);
    assert_eq!(check, "socket 0\nlooked\n", "the check works");

    let p = Project::new();
    p.write("look.sh", SOCKETS);
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": "sh look.sh > seen"}))]),
        answer("done"),
    ])
    .await;
    // Without the isolation, which could hide the descriptors from the look.
    let cfg = json!({"permission": {"bash": "allow"}, "isolation": {"children": "off"}});
    let mut window = Window::open(&p, &config(&server, cfg)).await;
    // What any child gets that is started with no input or output of its own.
    let engine = descriptors(window.engine.id().unwrap());
    for fd in [0, 1] {
        assert!(engine[&fd].contains("/dev/null"), "{fd}: {engine:?}");
    }
    window.chat("go").await;
    window
        .until(|v| v["params"]["event"]["type"] == "turn_finished")
        .await;
    assert_eq!(p.read("seen"), "looked\n");
    assert_eq!(window.close().await, Some(0));
}

/// `hae app` starts the `hae-app` beside it on this folder, with this environment, and does not
/// wait for it; without one it says what to do.
#[tokio::test(flavor = "multi_thread")]
async fn hae_app_opens_this_folder_and_gives_the_prompt_back() {
    let p = Project::new();
    let bin = p.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let hae = bin.join("hae");
    if std::fs::hard_link(BIN, &hae).is_err() {
        std::fs::copy(BIN, &hae).unwrap();
    }
    let app = async || {
        let out = command(&hae, &p, &json!({}), &["app"])
            .env("A_KEY", "kept")
            .output()
            .await
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let window = |script: &str| {
        use std::os::unix::fs::PermissionsExt;
        let program = bin.join("hae-app");
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // macOS looks at a new program at its first start, for seconds on a busy machine: not
        // while `hae app` watches. (With no argument the scripts below do nothing.)
        let first = std::process::Command::new(&program).status().unwrap();
        assert!(first.code().is_some());
    };

    let (code, said) = app().await;
    assert_eq!(code, Some(1), "{said}");
    let why = if cfg!(target_os = "linux") {
        "The desktop app is not on Linux yet: use `hae serve --open`"
    } else {
        "is not installed"
    };
    assert!(said.contains(why), "{said}");

    window("exit 3");
    // A busy machine may start the script later than `hae app` watches: tried again then.
    let (mut code, mut said) = app().await;
    for _ in 0..20 {
        if code == Some(0) {
            (code, said) = app().await;
        }
    }
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("did not start"), "{said}");

    window(
        "[ $# = 0 ] && exit; printf '%s\\n' \"$#\" \"$1\" \"$PWD\" \"$A_KEY\" > got; sleep 5; echo late >> got",
    );
    let (code, said) = app().await;
    assert_eq!((code, said.as_str()), (Some(0), ""));
    let folder = p.dir.canonicalize().unwrap().display().to_string();
    let want = format!("1\n{folder}\n{folder}\nkept\n");
    let got = || std::fs::read_to_string(p.dir.join("got")).unwrap_or_default();
    let start = Instant::now();
    while got().len() < want.len() && start.elapsed() < Duration::from_secs(60) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(got(), want, "and it still runs");
}
