//! SB2 (SIDEBAR.md §2.3): one engine for several pages. The test is the parent: it carries numbered
//! lines on the socket pair and hears the engine's own words.
#![cfg(unix)]

mod common;

use std::os::fd::OwnedFd;
use std::process::Stdio;
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::{Child, Command};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What came on the channel.
#[derive(Debug, Clone, PartialEq)]
enum Heard {
    Word(String),
    Line(u64, Value),
}

struct Parent {
    engine: Child,
    lines: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
    next_id: u64,
    /// Everything, in its order.
    heard: Vec<Heard>,
}

impl Parent {
    fn start(p: &Project, config: &Value, args: &[&str]) -> Self {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut engine = Command::new(BIN);
        engine
            .args(["serve", "--app"])
            .args(args)
            .current_dir(&p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.home.path())
            .env("HAE_CONFIG_CONTENT", config.to_string())
            .stdin(OwnedFd::from(theirs.try_clone().unwrap()))
            .stdout(OwnedFd::from(theirs))
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for dir in ["config", "data", "state"] {
            let var = format!("XDG_{}_HOME", dir.to_uppercase());
            engine.env(var, p.home.path().join(dir));
        }
        let child = engine.spawn().unwrap();
        // With it goes our copy of the engine's end.
        drop(engine);
        ours.set_nonblocking(true).unwrap();
        let (reader, writer) = UnixStream::from_std(ours).unwrap().into_split();
        Self {
            engine: child,
            lines: BufReader::new(reader).lines(),
            writer,
            next_id: 0,
            heard: Vec::new(),
        }
    }

    /// The next line; `None`: the engine closed the channel.
    async fn next(&mut self) -> Option<Heard> {
        let line = tokio::time::timeout(Duration::from_secs(60), self.lines.next_line())
            .await
            .expect("a line within 60 s")
            .unwrap()?;
        let (who, what) = line.split_once('\t').expect("a tab in every line");
        let heard = match who {
            "!" => Heard::Word(what.to_owned()),
            n => Heard::Line(n.parse().unwrap(), serde_json::from_str(what).unwrap()),
        };
        self.heard.push(heard.clone());
        Some(heard)
    }

    async fn until(&mut self, pred: impl Fn(&Heard) -> bool) -> Heard {
        loop {
            let heard = self.next().await.expect("the engine ended");
            if pred(&heard) {
                return heard;
            }
        }
    }

    async fn write(&mut self, text: &str) {
        self.writer.write_all(text.as_bytes()).await.unwrap();
    }

    /// A request of page `n`; its id.
    async fn ask(&mut self, n: u64, method: &str, params: Value) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.write(&format!("{n}\t{line}\n")).await;
        id
    }

    /// And its answer, which must come to that page.
    async fn call(&mut self, n: u64, method: &str, params: Value) -> Value {
        let id = self.ask(n, method, params).await;
        match self
            .until(|h| matches!(h, Heard::Line(_, v) if v["id"] == id))
            .await
        {
            Heard::Line(to, v) if to == n => v,
            other => panic!("page {n} asked: {other:?}"),
        }
    }

    async fn page(&mut self, n: u64) {
        let hello = self.call(n, "initialize", hello()).await;
        assert_eq!(hello["result"]["transport"], "app", "{hello}");
    }

    /// A page behind `hae serve`: the parent's own first line, then the page's.
    async fn paired(&mut self, n: u64, pairing: u32) -> Value {
        self.write(&format!("{n}\t!{{\"pairing\":\"{pairing}\"}}\n"))
            .await;
        self.call(n, "initialize", hello()).await
    }

    async fn chat(&mut self, n: u64) -> String {
        let opened = self.call(n, "session/open", json!({})).await;
        let slot = opened["result"]["slot"].as_str();
        slot.unwrap_or_else(|| panic!("{opened}")).to_owned()
    }

    async fn say(&mut self, n: u64, slot: &str, text: &str) {
        let op = json!({"slot": slot, "op": {"type": "user_input", "text": text}});
        let sent = self.call(n, "session/op", op).await;
        assert!(sent["error"].is_null(), "{sent}");
    }

    /// What came to page `n`, as text.
    fn told(&self, n: u64) -> String {
        (self.heard.iter())
            .filter_map(|h| match h {
                Heard::Line(to, v) if *to == n => Some(format!("{v}\n")),
                _ => None,
            })
            .collect()
    }

    fn words(&self) -> Vec<&str> {
        (self.heard.iter())
            .filter_map(|h| match h {
                Heard::Word(w) => Some(w.as_str()),
                Heard::Line(..) => None,
            })
            .collect()
    }

    async fn close(self) {
        let Self {
            mut engine,
            lines,
            writer,
            ..
        } = self;
        drop((lines, writer));
        let ended = tokio::time::timeout(Duration::from_secs(60), engine.wait()).await;
        assert_eq!(
            ended.expect("it ends with its channel").unwrap().code(),
            Some(0)
        );
    }
}

fn hello() -> Value {
    json!({"wire": 1, "client": {"name": "hae-app", "version": "0"},
           "capabilities": {"interactive": true, "trust_screen": true}})
}

fn turn_over(n: u64) -> impl Fn(&Heard) -> bool {
    move |h| matches!(h, Heard::Line(to, v) if *to == n && v["params"]["event"]["type"] == "turn_finished")
}

fn word(word: &'static str) -> impl Fn(&Heard) -> bool {
    move |h| *h == Heard::Word(word.into())
}

const PARENT: [&str; 2] = ["--parent", VERSION];
const BEHIND: [&str; 4] = ["--parent", VERSION, "--behind", "29760"];
const SLEEPS: [&str; 3] = ["--parent", VERSION, "--sleeps"];

/// R20.
#[tokio::test(flavor = "multi_thread")]
async fn lines_of_one_connection_never_reach_another() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("ALPHA"), answer("BETA")]).await;
    let mut parent = Parent::start(&p, &config(&server, json!({})), &PARENT);
    // A page that did not say who it is gets nothing, whatever the other one did.
    parent.page(7).await;
    let early = parent.call(9, "session/list", json!({})).await;
    assert_eq!(early["error"]["code"], -32001, "{early}");
    parent.page(9).await;
    let (a, b) = (parent.chat(7).await, parent.chat(9).await);
    parent.say(7, &a, "first").await;
    parent.until(turn_over(7)).await;
    parent.say(9, &b, "second").await;
    parent.until(turn_over(9)).await;
    let (seven, nine) = (parent.told(7), parent.told(9));
    assert!(
        seven.contains("ALPHA") && !seven.contains("BETA"),
        "{seven}"
    );
    assert!(nine.contains("BETA") && !nine.contains("ALPHA"), "{nine}");
    // A chat both show goes to both.
    let id = json!({"slot": a});
    let attached = parent.call(9, "session/attach", id).await;
    assert!(attached["result"].is_object(), "{attached}");
    // Lines with no number, or none that is one, are nobody's: the next one is answered.
    parent
        .write("no number\n{\"id\":1}\n-1\t{}\n\t{}\n!\t{\"pairing\":\"x\"}\n7\n")
        .await;
    parent.call(7, "session/list", json!({})).await;
    // Broken words go back to the page that sent them.
    parent.write("9\tnot json\n").await;
    parent
        .until(|h| matches!(h, Heard::Line(9, v) if v["error"]["code"] == -32700))
        .await;
    assert_eq!(
        parent.words(),
        [""; 0],
        "it was not told to say when it rests"
    );
    // R21: 32 pages at most; the others go on.
    for n in 100..130 {
        parent.page(n).await;
    }
    let refused = parent.call(200, "initialize", hello()).await;
    assert_eq!(refused["error"]["code"], -32010, "{refused}");
    parent.write("100\t\n").await;
    parent.page(200).await;
    parent.close().await;
}

/// R20.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_connection_gets_no_line() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("one"), answer("two")]).await;
    let mut parent = Parent::start(&p, &config(&server, json!({})), &PARENT);
    parent.page(1).await;
    parent.page(2).await;
    let slot = parent.chat(1).await;
    let attached = parent
        .call(2, "session/attach", json!({"slot": slot}))
        .await;
    assert!(attached["result"].is_object(), "{attached}");
    parent.say(1, &slot, "go").await;
    parent.until(turn_over(2)).await;
    // The chat goes on for the page that is left, and nothing of it reaches the closed one.
    parent.write("1\t\n").await;
    parent.call(2, "session/list", json!({})).await;
    let before = parent.heard.len();
    // Its number is never another page's, nor its own again.
    parent.ask(1, "initialize", hello()).await;
    parent.say(2, &slot, "again").await;
    parent.until(turn_over(2)).await;
    parent.call(2, "session/list", json!({})).await;
    let late: Vec<_> = (parent.heard[before..].iter())
        .filter(|h| matches!(h, Heard::Line(1, _)))
        .collect();
    assert!(late.is_empty(), "{late:?}");
    parent.close().await;
}

/// D7: chats and requests, not pages, keep an engine awake; it says each once and never ends itself.
#[tokio::test(flavor = "multi_thread")]
async fn an_engine_says_idle_when_its_last_chat_closed() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let mut parent = Parent::start(&p, &config(&server, json!({})), &SLEEPS);
    // Woken for nothing yet.
    parent.until(word("idle")).await;
    parent.page(1).await;
    let (a, b) = (parent.chat(1).await, parent.chat(1).await);
    parent.say(1, &a, "go").await;
    parent.until(turn_over(1)).await;
    assert_eq!(parent.words().last(), Some(&"busy"));
    parent.call(1, "session/close", json!({"slot": a})).await;
    parent.call(1, "session/list", json!({})).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    parent.call(1, "session/list", json!({})).await;
    assert_eq!(parent.words().last(), Some(&"busy"), "one chat is left");
    let before = parent.words().len();
    parent.ask(1, "session/close", json!({"slot": b})).await;
    parent.until(word("idle")).await;
    assert_eq!(parent.words()[before..], ["idle"]);
    for pair in parent.words().windows(2) {
        assert_ne!(pair[0], pair[1], "each is said once");
    }
    parent.close().await;
}

/// S109: `idle` is a word, not an end: a line that crossed with it is answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_sent_as_an_engine_goes_idle_is_answered() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let mut parent = Parent::start(&p, &config(&server, json!({})), &SLEEPS);
    parent.page(1).await;
    for _ in 0..5 {
        let slot = parent.chat(1).await;
        // Both are on their way before the engine rests.
        parent.ask(1, "session/close", json!({"slot": slot})).await;
        parent.until(word("idle")).await;
        let listed = parent.call(1, "session/list", json!({})).await;
        assert!(listed["result"]["sessions"].is_array(), "{listed}");
    }
    assert!(parent.engine.try_wait().unwrap().is_none(), "it runs");
    parent.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_with_a_terminal_is_not_idle() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    // Terminals are there with no isolation at all, on every machine.
    let cfg = json!({"isolation": {"children": "off"}});
    let mut parent = Parent::start(&p, &config(&server, cfg), &SLEEPS);
    parent.page(1).await;
    let slot = parent.chat(1).await;
    let size = json!({"cols": 80, "rows": 24, "folder": "project"});
    let opened = parent.call(1, "terminal/open", size).await;
    let id = opened["result"]["terminal"]["id"].clone();
    assert!(id.is_string(), "{opened}");
    parent.call(1, "session/close", json!({"slot": slot})).await;
    // Longer than it looks at its terminals.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    parent.call(1, "terminal/list", json!({})).await;
    assert_eq!(parent.words().last(), Some(&"busy"));
    // It ends by itself, which is no request.
    parent
        .call(1, "terminal/write", json!({"id": id, "data": "exit\n"}))
        .await;
    parent.until(word("idle")).await;
    parent.close().await;
}

/// S109: the engine of another version says which, and reads and makes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_of_another_version_runs_nothing() {
    let p = Project::new();
    // It would refuse this one with another exit code and more words.
    let broken = json!({"no_such_key": 1});
    let args = ["--no-project", "--parent", "0.0.1", "--sleeps"];
    let mut parent = Parent::start(&p, &broken, &args);
    let said = parent.next().await;
    assert_eq!(said, Some(Heard::Word(format!("version\t{VERSION}"))));
    assert_eq!(parent.next().await, None);
    let out = parent.engine.wait_with_output().await.unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("was updated"), "{stderr}");
    assert!(!p.home.path().join("data/hae/no-project").exists());

    // The flags are the window's alone.
    for (args, why) in [
        (
            &["serve", "--app", "--parent", VERSION][..],
            "use `hae app`",
        ),
        (&["serve", "--parent", VERSION], "--app"),
        (&["serve", "--app", "--sleeps"], "--parent"),
    ] {
        let run = hae(&p, &json!({}), args).await;
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
        assert!(run.stderr.contains(why), "{args:?}: {}", run.stderr);
    }
}

/// R19 [S113]: whose page it is, is the parent's word alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_cannot_name_its_own_pairing() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({"isolation": {"children": "off"}}));
    let mut parent = Parent::start(&p, &cfg, &BEHIND);
    let first = parent.paired(1, 0).await;
    assert_eq!(first["result"]["transport"], "behind", "{first}");
    assert_eq!(first["result"]["paired"], true, "{first}");
    let size = json!({"cols": 80, "rows": 24});
    let opened = parent.call(1, "terminal/open", size).await;
    assert!(opened["result"]["terminal"].is_object(), "{opened}");
    // Another browser says that it is the first one.
    parent.paired(2, 1).await;
    parent.write("2\t!{\"pairing\":\"0\"}\n").await;
    parent
        .until(|h| matches!(h, Heard::Line(2, v) if v["error"]["code"] == -32700))
        .await;
    let theirs = parent.call(2, "terminal/list", json!({})).await;
    assert_eq!(theirs["result"]["terminals"], json!([]), "{theirs}");
    // The same browser in another tab has its terminal.
    parent.paired(3, 0).await;
    let own = parent.call(3, "terminal/list", json!({})).await;
    assert_eq!(own["result"]["terminals"].as_array().unwrap().len(), 1);
    // With no word of the parent there is no connection, whatever the page sends.
    parent.ask(4, "initialize", hello()).await;
    parent.ask(4, "initialize", hello()).await;
    parent.call(3, "session/list", json!({})).await;
    assert_eq!(parent.told(4), "");
    parent.close().await;
}

/// R19: a paired browser's, never the app's.
#[tokio::test(flavor = "multi_thread")]
async fn an_engine_behind_serve_refuses_update_start() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let mut parent = Parent::start(&p, &config(&server, json!({})), &BEHIND);
    parent.paired(1, 0).await;
    let refused = parent.call(1, "update/start", json!({})).await;
    assert_eq!(refused["error"]["code"], -32009, "{refused}");
    assert_eq!(refused["error"]["data"]["reason"], "not_a_person");
    parent.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn behind_is_refused_from_a_shell() {
    let p = Project::new();
    for (args, why) in [
        (
            &["serve", "--app", "--parent", VERSION, "--behind", "29760"][..],
            "use `hae app`",
        ),
        (&["serve", "--behind", "29760"], "--parent"),
        (&["serve", "--app", "--yolo"], "--yolo"),
    ] {
        let run = hae(&p, &json!({}), args).await;
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
        assert!(run.stderr.contains(why), "{args:?}: {}", run.stderr);
    }
}
