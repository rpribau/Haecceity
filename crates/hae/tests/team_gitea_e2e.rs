//! GT5 (docs/design/V0.3.1.md §3.8): the scenario of `team_e2e.rs` on the fake Gitea over TLS,
//! as `forge."localhost:<port>"` with `allow_private` and `ca_file`, the team repository a
//! **personal** one (`alice/team-knowledge`, owned by the lead) served **over HTTPS** by the
//! fake's git routes. Two people with their own homes (the lead `alice`, the member `bob`) and a
//! scratch clone for the hand-made edit. Every sign-in is `hae forge login` with PKCE, the test
//! playing the browser; every clone, fetch and push goes through hae's askpass and trusts the
//! test root through `GIT_SSL_CAINFO` only. The scripted mock model; no real host, forge or
//! model. This is the rehearsal of `docs/TEAM-GITEA-TEST.md`.
#![cfg(unix)]

mod common;

use std::io::BufRead;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::*;
use futures::{SinkExt, StreamExt};
use hae_fixture_forge::{FakeForge, GITEA_ACCESS_TOKEN, GITEA_CLIENT_ID, GITEA_REFRESH_TOKEN};
use hae_team::views::Lane;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const BILLING: &str = "repo:localhost/acme/billing";
const LEDGER: &str = "repo:localhost/acme/ledger";

fn card(n: u64) -> String {
    format!("card:localhost/acme/billing#{n}")
}

/// Every token the fake hands out in this test (alice signs in first, then bob).
fn secrets() -> Vec<String> {
    let mut out = vec!["fake-gitea-code-".to_owned()];
    for base in [GITEA_ACCESS_TOKEN, GITEA_REFRESH_TOKEN] {
        out.push(base.to_owned());
        out.push(format!("{base}-2"));
    }
    out
}

fn clean(run: &Run) {
    for s in secrets() {
        assert!(
            !run.stdout.contains(&s) && !run.stderr.contains(&s),
            "a secret in the output: {run:?}"
        );
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// `at` as Gitea writes it on a host whose zone is `+01:00`.
fn gitea_time(at: u64) -> String {
    hae_forge::github::format_time(at + 3_600).replace('Z', "+01:00")
}

/// One person: a HOME, a project (a repository of `acme/billing` on the fake), the forge entry.
struct Person {
    p: Project,
    host: String,
    remote: String,
}

impl Person {
    fn new(f: &FakeForge, branch: &str) -> Self {
        let p = Project::new();
        git(&p.dir, &["init", "-q", "-b", "main"]);
        let billing = format!("{}/acme/billing.git", f.url());
        git(&p.dir, &["remote", "add", "origin", &billing]);
        p.write("src/fix.rs", "pub fn fix() {}\n");
        git(&p.dir, &["add", "."]);
        git(&p.dir, &["commit", "-q", "-m", "start"]);
        git(&p.dir, &["checkout", "-q", "-b", branch]);
        Self {
            p,
            host: f.url().trim_start_matches("https://").to_owned(),
            remote: format!("{}/alice/team-knowledge.git", f.url()),
        }
    }

    fn data(&self) -> PathBuf {
        self.p.home.path().join("data/hae")
    }

    fn paths(&self) -> hae_team::TeamPaths {
        hae_team::TeamPaths::new(&self.data(), &self.remote)
    }

    fn store(&self) -> hae_knowledge::SqliteStore {
        let t = self.paths();
        hae_knowledge::SqliteStore::open(&t.store_dir(), &t.clone_dir(), now()).unwrap()
    }

    fn lane(&self, n: u64) -> Lane {
        hae_team::kanban::status(&self.store(), &card(n), 7, now())
            .unwrap()
            .lane
    }

    /// The user layer as `docs/TEAM.md` writes it: the Gitea entry, the team, no model.
    fn config(&self, joined: bool) -> Value {
        let mut c = json!({
            "forge": {&self.host: {"kind": "gitea", "client_id": GITEA_CLIENT_ID,
                                   "allow_private": true, "ca_file": FakeForge::root_pem_path()}},
            "knowledge": {"model": {"mode": "off"}},
        });
        if joined {
            c["team"] = json!({"repository": self.remote});
        }
        c
    }

    async fn cli(&self, config: &Value, args: &[&str]) -> Run {
        let run = hae_env(&self.p, config, args, &[("BROWSER", "true")]).await;
        clean(&run);
        run
    }

    async fn team(&self, args: &[&str]) -> Run {
        let args: Vec<&str> = [&["team"], args].concat();
        let run = self.cli(&self.config(true), &args).await;
        assert!(run.success, "team {args:?}: {run:?}");
        run
    }

    /// `hae knowledge open <key>`: the text.
    async fn shown(&self, key: &str) -> String {
        let run = self
            .cli(&self.config(true), &["knowledge", "open", key])
            .await;
        assert!(run.success, "{key}: {run:?}");
        run.stdout
    }

    /// `hae knowledge open --json <key>` through a pipe: the node's kind, and `(relation,
    /// member's key)` of its outgoing links. An answer that holds a session is framed text there
    /// (T61-001), read line by line.
    async fn opened(&self, key: &str) -> (String, Vec<(String, String)>) {
        let run = self
            .cli(&self.config(true), &["knowledge", "open", "--json", key])
            .await;
        assert!(run.success, "{key}: {run:?}");
        let v = json_of(&run);
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let mut out = Vec::new();
        let Some(framed) = v["framed"].as_str() else {
            for g in v["groups"].as_array().into_iter().flatten() {
                for n in g["nodes"].as_array().into_iter().flatten() {
                    if g["outgoing"] == true {
                        out.push((text(&g["relation"]), text(&n["key"])));
                    }
                }
            }
            return (text(&v["node"]["kind"]), out);
        };
        let (mut kind, mut relation) = (String::new(), None);
        for line in framed.lines() {
            if let Some(node) = line.strip_prefix("opened ") {
                kind = text(&serde_json::from_str::<Value>(node).unwrap()["kind"]);
            } else if let Some(member) = line.strip_prefix("  ") {
                let member: Value = serde_json::from_str(member).unwrap();
                out.extend(relation.clone().map(|r| (r, text(&member["key"]))));
            } else {
                relation = (line.strip_prefix('-').and_then(|l| l.split_once("->")))
                    .map(|(r, _)| r.to_owned());
            }
        }
        (kind, out)
    }

    async fn sync(&self) -> Value {
        json_of(&self.team(&["sync", "--json"]).await)
    }

    /// `hae forge login <host>`, the test playing the browser: the authorize address printed on
    /// stderr is requested (curl, trusting the test root only) and its 303 followed to the
    /// loopback listener.
    async fn login(&self, f: &FakeForge, login: &str) -> Run {
        f.with(|s| s.gitea.authorize_as = login.to_owned());
        let mut cmd = std::process::Command::new(BIN);
        cmd.args(["forge", "login", &self.host])
            .current_dir(&self.p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", self.p.home.path())
            .env("BROWSER", "true")
            .env("HAE_CONFIG_CONTENT", self.config(false).to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, self.p.home.path().join(dir));
        }
        let run = tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            let mut child = cmd.spawn().unwrap();
            let mut stdout = child.stdout.take().unwrap();
            let out = std::thread::spawn(move || {
                let mut s = String::new();
                let _ = std::io::Read::read_to_string(&mut stdout, &mut s);
                s
            });
            let mut err = String::new();
            for line in std::io::BufReader::new(child.stderr.take().unwrap()).lines() {
                let line = line.unwrap();
                let address = line.trim();
                if address.starts_with("https://") && address.contains("/login/oauth/authorize?") {
                    let to = std::process::Command::new("curl")
                        .args(["-s", "-o", "/dev/null", "-w", "%{redirect_url}", "--cacert"])
                        .arg(FakeForge::root_pem_path())
                        .arg(address)
                        .output()
                        .expect("curl");
                    let to = String::from_utf8(to.stdout).unwrap();
                    let _ = std::process::Command::new("curl")
                        .args(["-s", "-o", "/dev/null", &to])
                        .status();
                }
                err.push_str(&line);
                err.push('\n');
                assert!(start.elapsed() < Duration::from_secs(120), "{err}");
            }
            let status = child.wait().unwrap();
            Run {
                success: status.success(),
                code: status.code(),
                stdout: out.join().unwrap(),
                stderr: err,
                elapsed: start.elapsed(),
            }
        })
        .await
        .unwrap();
        clean(&run);
        run
    }
}

fn json_of(run: &Run) -> Value {
    serde_json::from_str(run.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {run:?}"))
}

fn reasons(sync: &Value) -> Vec<(String, String)> {
    (sync["withheld"].as_array().unwrap().iter())
        .map(|w| {
            (
                w["file"].as_str().unwrap().to_owned(),
                w["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// `SHA256:…` on the line of `run`'s stdout that contains `prefix`.
fn fingerprint(run: &Run, prefix: &str) -> String {
    let line = (run.stdout.lines())
        .find(|l| l.contains(prefix))
        .unwrap_or_else(|| panic!("{run:?}"));
    let at = line.find("SHA256:").unwrap();
    line[at..]
        .split_whitespace()
        .next()
        .unwrap()
        .trim_end_matches([')', ':'])
        .to_owned()
}

fn event_type(v: &Value) -> &str {
    v["params"]["event"]["type"].as_str().unwrap_or("")
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

// ------------------------------------------------------------------------ an engine on stdio

/// `hae serve --stdio` in the person's project: the engine a terminal or the web page drives.
struct Engine {
    child: Child,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: u64,
    slot: String,
}

impl Engine {
    async fn start(p: &Person, config: &Value) -> Self {
        let mut cmd = Command::new(BIN);
        cmd.args(["serve", "--stdio"])
            .current_dir(&p.p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.p.home.path())
            .env("HAE_CONFIG_CONTENT", config.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, p.p.home.path().join(dir));
        }
        let mut child = cmd.spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut e = Self {
            child,
            lines,
            id: 0,
            slot: String::new(),
        };
        e.call(
            "initialize",
            json!({"wire": 1, "client": {"name": "e2e", "version": "1"},
                   "capabilities": {"interactive": true}}),
        )
        .await;
        let opened = e.call("session/open", json!({})).await;
        e.slot = opened["result"]["slot"].as_str().unwrap().to_owned();
        e
    }

    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(60), self.lines.next_line())
            .await
            .expect("a line within 60 s")
            .unwrap()
            .expect("the server ended");
        for s in secrets() {
            assert!(!line.contains(&s), "a secret on the wire: {line}");
        }
        serde_json::from_str(&line).unwrap()
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        let stdin = self.child.stdin.as_mut().unwrap();
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
        loop {
            let v = self.read().await;
            if v["id"] == id {
                return v;
            }
        }
    }

    async fn op(&mut self, op: Value) {
        let slot = self.slot.clone();
        let r = self
            .call("session/op", json!({"slot": slot, "op": op}))
            .await;
        assert_eq!(r["result"]["accepted"], true, "{r}");
    }

    /// A prompt; every permission ask answered "once"; the events until `turn_finished`.
    async fn turn(&mut self, text: &str) {
        self.op(json!({"type": "user_input", "text": text})).await;
        loop {
            let v = self.read().await;
            if event_type(&v) == "permission_requested" {
                let id = v["params"]["event"]["request"]["id"].clone();
                self.op(json!({"type": "permission_reply", "request_id": id,
                               "reply": {"type": "once"}}))
                    .await;
            }
            if event_type(&v) == "turn_finished" {
                return;
            }
        }
    }

    /// `/name args`: `(text, is_error, data)` of its reply.
    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value) {
        self.op(json!({"type": "command", "name": name, "args": args}))
            .await;
        loop {
            let v = self.read().await;
            if event_type(&v) == "command_reply" {
                let e = &v["params"]["event"];
                return (
                    e["text"].as_str().unwrap_or("").to_owned(),
                    e["is_error"].as_bool().unwrap_or(false),
                    e["data"].clone(),
                );
            }
        }
    }

    async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}

/// `hae serve` with a paired page: a person at the front end, so `/note` and `/card new` run
/// ([`Engine`]'s stdio has none).
struct Paged {
    _child: Child,
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    id: u64,
    slot: String,
}

impl Paged {
    async fn start(p: &Person, config: &Value) -> Self {
        let mut cmd = Command::new(BIN);
        cmd.args(["serve", "--port", "0"])
            .current_dir(&p.p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.p.home.path())
            .env("HAE_CONFIG_CONTENT", config.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, p.p.home.path().join(dir));
        }
        let mut child = cmd.spawn().unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let (port, secret) = loop {
            let line = tokio::time::timeout(Duration::from_secs(60), lines.next_line())
                .await
                .expect("the pairing link within 60 s")
                .unwrap()
                .expect("hae serve ended before the link");
            if let Some(link) = line.trim().strip_prefix("http://127.0.0.1:") {
                let (port, secret) = link.split_once("/#pair=").unwrap();
                break (port.to_owned(), secret.to_owned());
            }
        };
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        let at = format!("127.0.0.1:{port}");
        let body = json!({ "secret": secret }).to_string();
        let mut stream = tokio::net::TcpStream::connect(&at).await.unwrap();
        let head = format!(
            "POST /pair HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\n\
             Sec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nUser-Agent: e2e\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut reply = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut reply)
            .await
            .unwrap();
        let paired: Value =
            serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap().trim()).unwrap();
        let mut request = format!("ws://{at}/ws").into_client_request().unwrap();
        request
            .headers_mut()
            .insert("origin", format!("http://{at}").parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let mut page = Self {
            _child: child,
            ws,
            id: 0,
            slot: String::new(),
        };
        let init = json!({"wire": 1, "token": paired["token"],
                          "client": {"name": "e2e", "version": "1"},
                          "capabilities": {"interactive": true, "trust_screen": true}});
        page.call("initialize", init).await;
        let opened = page.call("session/open", json!({})).await;
        page.slot = opened["result"]["slot"].as_str().unwrap().to_owned();
        page
    }

    async fn read(&mut self) -> Value {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(60), self.ws.next())
                .await
                .expect("a frame within 60 s")
                .expect("the server ended")
                .unwrap();
            if let Message::Text(t) = frame {
                for s in secrets() {
                    assert!(!t.as_str().contains(&s), "a secret on the wire: {t}");
                }
                return serde_json::from_str(t.as_str()).unwrap();
            }
        }
    }

    /// The answer of `method`; the events before it are dropped.
    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let sent = self.ws.send(Message::text(frame.to_string()));
        sent.await.unwrap();
        loop {
            let v = self.read().await;
            if v["id"] == id {
                return v;
            }
        }
    }

    /// `/name args`: `(text, is_error, data)` of its reply, which may come before the answer to
    /// the call.
    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value) {
        self.id += 1;
        let op = json!({"type": "command", "name": name, "args": args});
        let frame = json!({"jsonrpc": "2.0", "id": self.id, "method": "session/op",
                           "params": {"slot": self.slot, "op": op}});
        let sent = self.ws.send(Message::text(frame.to_string()));
        sent.await.unwrap();
        loop {
            let v = self.read().await;
            if event_type(&v) == "command_reply" {
                let e = &v["params"]["event"];
                return (
                    e["text"].as_str().unwrap_or("").to_owned(),
                    e["is_error"].as_bool().unwrap_or(false),
                    e["data"].clone(),
                );
            }
        }
    }
}

// ------------------------------------------------------------------------ the story

#[tokio::test(flavor = "multi_thread")]
async fn a_team_on_the_fake_gitea_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let f = FakeForge::start_tls().await;
    let srv = tmp.path().join("srv");
    gitea_repo(&f, &srv, "alice", "team-knowledge");
    // Issue #9, assigned to bob, in the host's own zone.
    let opened = gitea_time(now() - 600);
    f.with(|s| {
        s.issues.get_mut("acme/billing").unwrap().push(json!({
            "id": 1009, "number": 9, "title": "Fix it",
            "body": "Rounding again.\n\nBuilds on acme/ledger#1 (`acme/ledger#7` is no card).",
            "state": "open", "labels": [], "assignees": [{"login": "bob", "id": 2}],
            "milestone": null, "created_at": opened, "updated_at": opened,
            "user": {"login": "alice", "id": 1}, "comments": 0,
        }));
        // T97-002: a second repository of the organisation, named by the issue above.
        let mut ledger = s.repos["acme/billing"].clone();
        ledger["id"] = json!(902);
        ledger["name"] = json!("ledger");
        ledger["full_name"] = json!("acme/ledger");
        s.repos.insert("acme/ledger".into(), ledger);
        for (login, role) in [("alice", "admin"), ("bob", "write")] {
            s.roles
                .insert(("acme/ledger".into(), login.into()), role.into());
        }
        let mut first = s.issues["acme/billing"].last().unwrap().clone();
        first["id"] = json!(1101);
        first["number"] = json!(1);
        first["title"] = json!("Amounts in cents");
        first["body"] = json!("Closes nothing yet.");
        first["assignees"] = json!([]);
        s.issues.insert("acme/ledger".into(), vec![first]);
    });
    let alice = Person::new(&f, "main-work");
    let bob = Person::new(&f, "9-fix-it");
    let host = alice.host.clone();

    // ---- with no entry, the sign-in says what to add; without the opt-in, which key
    let run = alice.cli(&json!({}), &["forge", "login", &host]).await;
    assert!(
        !run.success
            && run
                .stderr
                .contains("Settings › Team and forges › Add your own Gitea"),
        "{run:?}"
    );
    let mut entry = alice.config(false);
    entry["forge"][&host]["allow_private"] = json!(false);
    let run = alice.cli(&entry, &["forge", "login", &host]).await;
    assert!(
        !run.success
            && run.stderr.contains(&format!(
                "Settings › Team and forges › {host} (or Add your own Gitea) › It is on my own network"
            )),
        "{run:?}"
    );
    assert!(f.seen().is_empty(), "nothing was sent before the opt-in");

    // ---- sign-in with PKCE for each, on a random loopback port
    for (p, login) in [(&alice, "alice"), (&bob, "bob")] {
        let run = p.login(&f, login).await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stdout
                .starts_with(&format!("signed in to {host} as {login}\nThis sign-in can read and write every repository {login} can on {host}")),
            "{run:?}"
        );
        let file = p.data().join(format!("forge-auth/{host}/{login}.json"));
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let authorize: Vec<String> = (f.seen().into_iter())
        .filter(|s| s.uri.starts_with("/login/oauth/authorize?"))
        .map(|s| s.uri)
        .collect();
    assert_eq!(authorize.len(), 2, "{authorize:?}");
    for uri in &authorize {
        assert!(
            uri.contains("code_challenge_method=S256") && uri.contains("redirect_uri=http"),
            "{uri}"
        );
    }

    // ---- forge check: every row ok; a project's copy of the entry is ignored with a warning
    let project_entry = json!({"forge": {&host: {"kind": "gitea", "allow_private": true}}});
    alice.p.write("hae.jsonc", project_entry.to_string());
    for p in [&alice, &bob] {
        let run = p.cli(&p.config(false), &["forge", "check", &host]).await;
        assert!(run.success, "{run:?}");
        for check in [
            "config",
            "allow_private",
            "ca_file",
            "addresses",
            "tls",
            "version",
            "sign-in",
        ] {
            assert!(
                (run.stdout.lines())
                    .any(|l| l.starts_with("ok") && l.contains(&format!("{check}: "))),
                "{check}: {run:?}"
            );
        }
    }
    let run = alice.cli(&alice.config(false), &["extensions"]).await;
    assert!(
        run.stdout.contains(&format!(
            "hae.jsonc: forge.{host} from a project config is ignored"
        )),
        "{run:?}"
    );
    std::fs::remove_file(alice.p.path("hae.jsonc")).unwrap();

    // ---- init: alice owns the personal team repository; Gitea's wording
    let run = alice
        .cli(
            &alice.config(false),
            &["team", "init", &alice.remote, "--as", "localhost/alice"],
        )
        .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout
            .contains("on Gitea: the team repository › Settings › Branches › protect main"),
        "{run:?}"
    );
    let lead_fp = fingerprint(&run, "your lead key");
    alice.team(&["roster", "scope", "add", BILLING]).await;
    alice.team(&["roster", "scope", "add", LEDGER]).await;

    // ---- join with the compared lead key; the roster vouches bob's key (no key on Gitea)
    let run = bob
        .cli(
            &bob.config(false),
            &[
                "team",
                "join",
                &bob.remote,
                "--as",
                "localhost/bob",
                "--lead-key",
                &lead_fp,
            ],
        )
        .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains("Gitea has no signing-only keys"),
        "{run:?}"
    );
    let bob_fp = fingerprint(&run, "your publishing key");
    alice
        .team(&["roster", "add", "bob", "--key", &bob_fp])
        .await;
    assert!(
        f.with(|s| s.gitea.keys.get("bob").is_none_or(Vec::is_empty)),
        "no key was added to Gitea"
    );
    // the roles as forge check reads them, and git over HTTPS with the same sign-in
    for (p, role) in [(&alice, "alice is lead"), (&bob, "bob is member")] {
        let run = (p.cli(
            &p.config(true),
            &["forge", "check", &host, "--repo", "alice/team-knowledge"],
        ))
        .await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stdout
                .contains(&format!("role: {role} on alice/team-knowledge")),
            "{run:?}"
        );
        assert!(
            run.stdout.contains("ok    git: git ls-remote reaches"),
            "{run:?}"
        );
    }
    // a directive, before bob's next turn
    alice
        .team(&[
            "directive",
            "new",
            "--title",
            "Use retries",
            "--body",
            "Retry three times.",
            "--important",
        ])
        .await;

    // ---- bob's sync: the owner of a personal repository is its lead, asked of no endpoint
    let sync = bob.sync().await;
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let st = hae_team::state::State::load(&bob.paths()).unwrap();
    assert_eq!(st.forge_leads, vec!["alice".to_owned()], "{st:?}");
    assert!(
        !f.seen()
            .iter()
            .any(|s| s.uri.contains("/collaborators/alice/permission")),
        "the owner's role needs no permission request"
    );
    let status: hae_team::TeamStatus =
        serde_json::from_str(bob.team(&["status", "--json"]).await.stdout.trim()).unwrap();
    assert_eq!(status.role, hae_team::Role::Member);
    assert_eq!(reasons(&alice.sync().await), vec![]);
    let status: hae_team::TeamStatus =
        serde_json::from_str(alice.team(&["status", "--json"]).await.stdout.trim()).unwrap();
    assert_eq!(status.role, hae_team::Role::Lead);

    // ---- bob works a session on the branch named for #9; the directive is in its prompt
    let model = MockNvidia::start(vec![
        calls(&[(
            "w1",
            "write",
            json!({"filePath": bob.p.path("src/fix.rs").display().to_string(),
                   "content": "pub fn fix() { /* round half even */ }\n"}),
        )]),
        answer("Fixed the rounding."),
    ])
    .await;
    let mut engine = Engine::start(&bob, &config(&model, bob.config(true))).await;
    engine.turn("fix the rounding of #9").await;
    let sys = system(&model.requests()[0]);
    let at = sys.find("<team_directives").expect("the directives block");
    assert!(sys[at..].contains("Use retries"), "{sys}");
    assert!(!sys[at..].contains("Retry three times."), "titles only");
    engine.op(json!({"type": "new_session"})).await;
    let mut pending = false;
    for _ in 0..40 {
        let (_, _, data) = engine.command("team", "").await;
        if let Some(p) = data["pending_publish"].as_array().and_then(|p| p.first()) {
            assert_eq!(p["card"], card(9), "{data}");
            pending = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(pending, "a pending publish after the session ended");
    let (view, error, _) = engine.command("team", "publish --view").await;
    assert!(!error && view.contains("src/fix.rs"), "{view}");
    let (text, error, _) = engine.command("team", "publish").await;
    assert!(!error && text.starts_with("published "), "{text}");
    // CH8 (CHATS-IN-ONTOLOGY.md §8.2): sharing a piece of a chat is a person's gesture on a
    // paired page; `serve --stdio` (an editor, a script) is refused before the engine.
    let slot = engine.slot.clone();
    let op = json!({"type": "command", "name": "team", "args": "share note 019b0000"});
    let r = engine
        .call("session/op", json!({"slot": slot, "op": op}))
        .await;
    assert!(
        r["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("comes only from a paired browser")),
        "{r}"
    );
    engine.stop().await;
    assert!(
        f.seen().iter().any(
            |s| s.uri.contains("/alice/team-knowledge.git/git-receive-pack") && s.status == 200
        ),
        "the record went over HTTPS"
    );

    // ---- alice syncs: bob's record verified, #9 in Doing by its branch
    let sync = alice.sync().await;
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let session = hae_team::kanban::nodes_of(&alice.store(), &[hae_knowledge::NodeKind::Session])
        .unwrap()
        .into_iter()
        .find(|s| s.author.as_deref() == Some("acct:localhost/bob"))
        .expect("bob's session in alice's team store");
    assert_eq!(session.extra["branch"], "9-fix-it");
    assert_eq!(alice.lane(9), Lane::Doing);

    // ---- T97-001: what bob published opens on alice's machine, from the binary, before her
    // project has a store and after
    let bobs = "person:localhost/bob";
    for built in [false, true] {
        if built {
            let run = alice
                .cli(&alice.config(true), &["knowledge", "build"])
                .await;
            assert!(run.success, "{run:?}");
        }
        for (key, kind) in [
            (session.key.as_str(), "session"),
            ("branch:localhost/acme/billing@9-fix-it", "branch"),
            ("acct:localhost/bob", "account"),
            ("file:localhost/acme/billing:src/fix.rs", "file"),
            ("sym:localhost/acme/billing:src/fix.rs::fix", "symbol"),
            (bobs, "person"),
        ] {
            assert_eq!(alice.opened(key).await.0, kind, "{key} (built: {built})");
        }
    }

    // ---- T97-002: the issue names a card of another repository: card to card, repository to
    // repository; T97-003: bob is on his card, his file
    let link = |relation: &str, to: &str| (relation.to_owned(), to.to_owned());
    let (_, nine) = alice.opened(&card(9)).await;
    assert!(
        nine.contains(&link("references", "card:localhost/acme/ledger#1")),
        "{nine:?}"
    );
    let (_, billing) = alice.opened(BILLING).await;
    assert!(billing.contains(&link("references", LEDGER)), "{billing:?}");
    let (_, bob_links) = alice.opened(bobs).await;
    for (relation, to) in [
        ("works_on", card(9).as_str()),
        ("works_on", BILLING),
        ("touches", "file:localhost/acme/billing:src/fix.rs"),
        ("authored", session.key.as_str()),
    ] {
        assert!(bob_links.contains(&link(relation, to)), "{bob_links:?}");
    }

    // ---- T101-001, T101-005: a concept is joined to what names it, a directive to the card and
    // the repository it names; the page, the terminal and the command say with which words
    alice.team(&["ontology", "new", "Rounding"]).await;
    let body = "Rounding is settled in acme/ledger; see billing#9.";
    alice
        .team(&["directive", "new", "--title", "Ask first", "--body", body])
        .await;
    // framed as data when the answer holds a session (T61-001): JSON lines
    let rounding = alice.shown("concept:rounding").await;
    assert!(
        rounding.contains(r#""why":"its text says \"Rounding\"""#),
        "{rounding}"
    );
    let directive = rounding.split(r#""key":"directive:"#).nth(1);
    let id = directive.and_then(|d| d.split('"').next()).unwrap();
    let directive = format!("directive:{id}");
    let (_, names) = alice.opened(&directive).await;
    for to in [card(9).as_str(), LEDGER] {
        assert!(names.contains(&link("references", to)), "{names:?}");
    }

    // ---- T101-006: a file says its repository and folder
    // (`more`: with T100-007 `open` of the symbol holds bob's record, so a pipe gets it framed)
    let sym = "sym:localhost/acme/billing:src/fix.rs::fix";
    let more = ["knowledge", "more", sym, "defines", "--in"];
    let published = alice.cli(&alice.config(true), &more).await.stdout;
    assert!(published.contains("fix.rs (billing/src)"), "{published}");

    // ---- bob opens a pull request "Closes #9": Review; the fake merges it: Done
    let t = gitea_time(now());
    f.with(|s| {
        let mut pr = s.issues["acme/billing"]
            .iter()
            .find(|i| i["number"] == 9)
            .unwrap()
            .clone();
        pr["id"] = json!(1010);
        pr["number"] = json!(10);
        pr["title"] = json!("Fix the rounding");
        pr["body"] = json!("Closes #9");
        pr["created_at"] = json!(t);
        pr["updated_at"] = json!(t);
        pr["pull_request"] = json!({"merged": false, "merged_at": null, "draft": false});
        s.issues.get_mut("acme/billing").unwrap().push(pr);
        s.pulls.insert(
            ("acme/billing".into(), 10),
            json!({"number": 10, "state": "open", "merged": false, "merged_at": null,
                   "draft": false, "body": "Closes #9",
                   "head": {"ref": "9-fix-it", "sha": "7f7f7f7", "label": "9-fix-it"},
                   "base": {"ref": "main", "label": "main"}, "updated_at": t}),
        );
    });
    alice.sync().await;
    assert_eq!(alice.lane(9), Lane::Review);
    let (kind, _) = alice.opened("pr:localhost/acme/billing#10").await;
    assert_eq!(kind, "pull_request");
    let (_, ten) = alice.opened(&card(10)).await;
    assert!(ten.contains(&link("closes", &card(9))), "{ten:?}");
    // T101-002: the repository lists the issue, not the pull request's card beside it.
    let billing = alice.shown(BILLING).await;
    assert!(billing.contains(&card(9)), "{billing}");
    assert!(!billing.contains(&card(10)), "{billing}");
    let t = gitea_time(now());
    f.with(|s| {
        for i in s.issues.get_mut("acme/billing").unwrap() {
            if i["number"] == 10 {
                i["state"] = json!("closed");
                i["updated_at"] = json!(t);
                i["pull_request"] = json!({"merged": true, "merged_at": t, "draft": false});
            }
        }
        let pr = s.pulls.get_mut(&("acme/billing".to_owned(), 10)).unwrap();
        pr["state"] = json!("closed");
        pr["merged"] = json!(true);
        pr["merged_at"] = json!(t);
        pr["updated_at"] = json!(t);
    });
    alice.sync().await;
    assert_eq!(alice.lane(9), Lane::Done, "merged on the Gitea");

    // ---- alice closes #1 with a comment: the two writes (201 each)
    let idle = MockNvidia::start(vec![]).await;
    let mut engine = Engine::start(&alice, &config(&idle, alice.config(true))).await;
    let (text, error, _) = engine.command("card", "close 1 done in 7f7f7f7").await;
    assert!(!error, "{text}");
    for _ in 0..80 {
        if f.with(|s| !s.comments.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    engine.stop().await;
    assert!(
        f.with(|s| s
            .comments
            .contains(&("acme/billing".into(), 1, "done in 7f7f7f7".into()))),
        "the comment reached the fake: {text} {:?}",
        f.seen()
            .iter()
            .rev()
            .take(5)
            .map(|s| (&s.method, &s.uri, s.status))
            .collect::<Vec<_>>()
    );
    let writes: Vec<(String, u16)> = (f.seen().into_iter())
        .filter(|s| s.method != "GET" && s.uri.starts_with("/api/v1/repos/acme/billing/issues/1"))
        .map(|s| (format!("{} {}", s.method, s.uri), s.status))
        .collect();
    assert_eq!(
        writes,
        vec![
            (
                "POST /api/v1/repos/acme/billing/issues/1/comments".into(),
                201
            ),
            ("PATCH /api/v1/repos/acme/billing/issues/1".into(), 201),
        ]
    );

    // ---- an unsigned edit of team/ (pushed by hand, beside hae) is withheld
    let scratch = tmp.path().join("scratch");
    let bare = srv.join("alice/team-knowledge.git");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            scratch.to_str().unwrap(),
        ],
    );
    let roster = scratch.join("team/roster.json");
    let text = std::fs::read_to_string(&roster).unwrap();
    std::fs::write(&roster, text.replacen("\"lead\"", "\"lead\" ", 1) + " ").unwrap();
    git(&scratch, &["commit", "-qam", "make myself lead"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
    let sync = alice.sync().await;
    assert!(
        reasons(&sync).iter().any(|(f, _)| f == "team/roster.json"),
        "{sync}"
    );
    // the script's undo: reverted, the signed roster verifies again
    git(&scratch, &["revert", "--no-edit", "HEAD"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
    assert_eq!(reasons(&alice.sync().await), vec![], "the revert verifies");

    // ---- no ca_file: the sync names it (T57-001), and says nothing of a token
    let mut bare = bob.config(true);
    bare["forge"][&bob.host]
        .as_object_mut()
        .unwrap()
        .remove("ca_file");
    let run = bob.cli(&bare, &["team", "sync"]).await;
    assert!(
        run.stdout.contains("(offline: git does not trust ")
            && run
                .stdout
                .contains("choose its certificate in the web page")
            && !run.stdout.contains("the clone as it is")
            && !run.stdout.contains(GITEA_ACCESS_TOKEN),
        "{run:?}"
    );

    // ---- bob's grant revoked: needs sign-in, once; the board answers from his cache
    let bob_token = format!("{GITEA_ACCESS_TOKEN}-2");
    f.with(|s| s.tokens.remove(&bob_token));
    let before = f.seen().len();
    let run = bob.team(&["sync"]).await;
    // The sync's own line names the sign-in (git's 401 ends the fetch), as `forge status` does.
    assert!(
        run.stdout.contains(&format!(
            "(offline: needs sign-in (web page: Settings › Team and forges › {host}, or hae forge login {host}))"
        )) && !run.stdout.contains(GITEA_ACCESS_TOKEN),
        "{run:?}"
    );
    assert!(
        f.seen()[before..].iter().any(|s| s.status == 401),
        "the fake refused the revoked grant"
    );
    let stored = hae_forge::auth::load(&bob.data(), &host).unwrap();
    assert!(
        stored.refused,
        "marked needs sign-in after the 401: {run:?}"
    );
    let run = bob.cli(&bob.config(true), &["forge", "status"]).await;
    assert!(
        run.stdout
            .contains(&format!("needs sign-in (web page: Settings › Team and forges › {host}, or hae forge login {host})")),
        "{run:?}"
    );
    let before = f.seen().len();
    bob.team(&["sync"]).await;
    assert!(
        f.seen()[before..].iter().all(|s| s.authorization.is_none()),
        "no retry with the refused token: {:?}",
        &f.seen()[before..]
    );
    let idle = MockNvidia::start(vec![]).await;
    let mut engine = Engine::start(&bob, &config(&idle, bob.config(true))).await;
    let (board, error, _) = engine.command("kanban", "").await;
    engine.stop().await;
    assert!(!error && board.contains("#9"), "{board}");

    // ---- the Gitea down: one offline line, no loop
    f.down();
    let run = alice.team(&["sync"]).await;
    assert_eq!(
        (run.stdout.lines())
            .filter(|l| l.contains("offline"))
            .count(),
        1,
        "{run:?}"
    );

    // ---- logout: the token files and the host's cache are gone
    for (p, login) in [(&alice, "alice"), (&bob, "bob")] {
        let run = p.cli(&p.config(true), &["forge", "logout", &host]).await;
        assert!(run.success, "{run:?}");
        assert!(
            !p.data()
                .join(format!("forge-auth/{host}/{login}.json"))
                .exists()
                && !p.data().join(format!("forge-cache/{host}")).exists(),
            "{run:?}"
        );
    }

    // ---- no token in any file of either home
    for p in [&alice, &bob] {
        let mut stack = vec![p.p.home.path().to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = e.path();
                if e.file_type().unwrap().is_dir() {
                    stack.push(path);
                } else if let Ok(bytes) = std::fs::read(&path) {
                    let text = String::from_utf8_lossy(&bytes);
                    for s in secrets() {
                        assert!(!text.contains(&s), "{} holds a token", path.display());
                    }
                }
            }
        }
    }
}

/// T96: one person's board follows their work with no extra sync, and tells one story per issue:
/// a headless run on the branch named for the issue, its record published from the shell, the
/// pull request that closes it, pins made and taken back, and a rebuild.
#[tokio::test(flavor = "multi_thread")]
async fn the_board_follows_the_work() {
    let tmp = tempfile::tempdir().unwrap();
    let f = FakeForge::start_tls().await;
    gitea_repo(&f, &tmp.path().join("srv"), "alice", "team-knowledge");
    let item = |n: u64, title: &str, pull: Option<Value>| {
        let t = gitea_time(now());
        let mut v = json!({
            "id": 1000 + n, "number": n, "title": title, "body": "", "state": "open",
            "labels": [], "assignees": [], "milestone": null, "created_at": t, "updated_at": t,
            "user": {"login": "alice", "id": 1}, "comments": 0,
        });
        if let Some(pull) = pull {
            v["pull_request"] = pull;
        }
        v
    };
    f.with(|s| {
        let issues = s.issues.get_mut("acme/billing").unwrap();
        issues.push(item(9, "Fix it", None));
    });
    let alice = Person::new(&f, "9-fix-it");
    assert!(alice.login(&f, "alice").await.success);
    let run = alice
        .cli(
            &alice.config(false),
            &["team", "init", &alice.remote, "--as", "localhost/alice"],
        )
        .await;
    assert!(run.success, "{run:?}");
    // the whole organization, as the owner's team has it
    alice
        .team(&["roster", "scope", "add", "localhost/acme"])
        .await;
    assert_eq!(reasons(&alice.sync().await), vec![]);
    let idle = MockNvidia::start(vec![]).await;
    // `hae run` for the read, one open session for the rest
    let said = async |args: &str| {
        let cfg = config(&idle, alice.config(true));
        let run = alice.cli(&cfg, &["run", args]).await;
        run.stdout
    };
    /// The card's lane, sessions, "maybe" and pull requests; `None`: not on the board.
    fn row(p: &Person, n: u64) -> Option<(Lane, u64, u64, Vec<u64>)> {
        let board = hae_team::kanban::board(&p.store(), Some(BILLING), 7, now()).unwrap();
        (board.lanes.into_iter().flat_map(|l| l.cards))
            .find(|c| c.number == Some(n))
            .map(|c| (c.lane, c.sessions, c.maybe, c.pull_requests))
    }
    assert_eq!(row(&alice, 9), Some((Lane::Backlog, 0, 0, vec![])));

    // ---- T96-002: the work moves the card on this person's board, and nothing was published
    let model = MockNvidia::start(vec![
        calls(&[(
            "w1",
            "write",
            json!({"filePath": alice.p.path("src/fix.rs").display().to_string(),
                   "content": "pub fn fix() { /* round half even */ }\n"}),
        )]),
        answer("Fixed the rounding."),
    ])
    .await;
    let cfg = config(&model, alice.config(true));
    let run = alice
        .cli(
            &cfg,
            &["run", "--auto", "--format", "json", "fix the rounding"],
        )
        .await;
    assert!(run.success, "{run:?}");
    let session = (run.stdout.split('"'))
        .find(|w| w.starts_with("ses_"))
        .unwrap_or_else(|| panic!("{run:?}"))
        .to_owned();
    assert_eq!(
        row(&alice, 9),
        Some((Lane::Doing, 0, 0, vec![])),
        "a headless run on 9-fix-it"
    );
    let clone = alice.paths().clone_dir();
    assert!(!git(&clone, &["ls-files"]).contains("/packets/"));

    // ---- the record from the shell names the card, and the board has it at once
    git(&alice.p.dir, &["checkout", "-q", "main"]);
    let run = alice
        .cli(&cfg, &["team", "publish", "--session", &session, "--yes"])
        .await;
    assert!(run.success && run.stdout.contains(&card(9)), "{run:?}");
    assert_eq!(row(&alice, 9), Some((Lane::Doing, 1, 0, vec![])));

    // ---- T96-003, T96-004: its pull request is a chip on it, in review, whatever was pinned
    let mut engine = Engine::start(&alice, &config(&idle, alice.config(true))).await;
    let (text, _, _) = engine.command("card", "pin 9 next").await;
    assert!(text.contains("pinned") && text.contains("pushed"), "{text}");
    assert_eq!(row(&alice, 9).unwrap().0, Lane::Next);
    let t = gitea_time(now());
    f.with(|s| {
        let pull = json!({"merged": false, "merged_at": null, "draft": false});
        let issues = s.issues.get_mut("acme/billing").unwrap();
        issues.push(item(10, "Fix the rounding (#9)", Some(pull)));
        s.pulls.insert(
            ("acme/billing".into(), 10),
            json!({"number": 10, "state": "open", "merged": false, "merged_at": null,
                   "draft": false, "body": "Closes #9",
                   "head": {"ref": "9-fix-it", "sha": "7f7f7f7", "label": "9-fix-it"},
                   "base": {"ref": "main", "label": "main"}, "updated_at": t}),
        );
    });
    alice.sync().await;
    let review = Some((Lane::Review, 1, 0, vec![10]));
    assert_eq!(row(&alice, 9), review);
    assert_eq!(row(&alice, 10), None, "no second card");
    let (text, error, _) = engine.command("card", "pin 9 next").await;
    assert!(error && text.contains("open pull request"), "{text}");

    // ---- T96-005: only a card that exists
    for (args, why) in [
        ("pin 999 next", "no card acme/billing#999"),
        ("pin card:0123456789abcdef/made-up next", "no card"),
        ("999", "no card acme/billing#999"),
        ("pin 10 next", "the pull request of acme/billing#9"),
        ("unpin 4", "acme/billing#4 is not pinned"),
    ] {
        let (text, error, _) = engine.command("card", args).await;
        assert!(error && text.contains(why), "{args}: {text}");
    }
    assert_eq!(row(&alice, 999), None);

    // ---- T96-004: a pin is taken back
    let text = engine.command("card", "pin 4 done").await.0;
    assert!(text.contains("pushed"), "{text}");
    assert_eq!(row(&alice, 4).unwrap().0, Lane::Done);
    assert!(alice.shown(&card(4)).await.contains("pinned"));
    let text = engine.command("card", "unpin 4").await.0;
    assert!(
        text.contains("unpinned") && text.contains("pushed"),
        "{text}"
    );
    let shown = alice.shown(&card(4)).await;
    assert!(!shown.contains("pinned"), "T101-004: {shown}");
    assert_eq!(row(&alice, 4).unwrap().0, Lane::Review);

    engine.stop().await;

    // ---- T96-006: a rebuild keeps the board
    let before = said("/kanban").await;
    assert!(before.contains("#9 Fix it [PR #10]"), "{before}");
    alice.team(&["rebuild"]).await;
    // The first line says how long ago the forge was read.
    let cards = |board: &str| board.split_once('\n').unwrap().1.to_owned();
    assert_eq!(cards(&said("/kanban").await), cards(&before));

    // ---- T96-008: the text names each card's repository, and --json is the board
    let all = said("/kanban --all").await;
    assert!(all.contains("  acme/billing#9 Fix it [PR #10]"), "{all}");
    let json = alice
        .cli(
            &config(&idle, alice.config(true)),
            &["run", "/kanban --json"],
        )
        .await;
    let board: hae_team::views::Board =
        serde_json::from_str(json.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {json:?}"));
    assert_eq!(board.repository.as_deref(), Some(BILLING));
}

/// T100: what one person publishes serves the other. Bob works on issue #9 and publishes the
/// record; Alice, on her own clone of the code, gets from the file, the method and the commit to
/// his session, reads the whole issue with its state, and has what she needs to continue.
#[tokio::test(flavor = "multi_thread")]
async fn what_one_person_publishes_serves_the_other() {
    let tmp = tempfile::tempdir().unwrap();
    let f = FakeForge::start_tls().await;
    gitea_repo(&f, &tmp.path().join("srv"), "alice", "team-knowledge");
    let opened = gitea_time(now() - 600);
    let body = format!(
        "Products are counted.\n\n{}\n\nAcceptance: a negative count is refused.",
        "The count is kept per warehouse. ".repeat(40)
    );
    let issue = json!({
        "id": 1009, "number": 9, "title": "Count the stock", "body": body,
        "state": "open", "labels": [], "assignees": [], "milestone": null,
        "created_at": opened, "updated_at": opened,
        "user": {"login": "alice", "id": 1}, "comments": 0,
    });
    f.with(|s| {
        s.issues
            .get_mut("acme/billing")
            .unwrap()
            .push(issue.clone())
    });
    let (alice, bob) = (Person::new(&f, "reading"), Person::new(&f, "9-count-stock"));
    for (p, login) in [(&alice, "alice"), (&bob, "bob")] {
        assert!(p.login(&f, login).await.success);
    }
    let run = alice
        .cli(
            &alice.config(false),
            &["team", "init", &alice.remote, "--as", "localhost/alice"],
        )
        .await;
    assert!(run.success, "{run:?}");
    let lead = fingerprint(&run, "your lead key");
    alice.team(&["roster", "scope", "add", BILLING]).await;
    let run = bob
        .cli(
            &bob.config(false),
            &[
                "team",
                "join",
                &bob.remote,
                "--as",
                "localhost/bob",
                "--lead-key",
                &lead,
            ],
        )
        .await;
    assert!(run.success, "{run:?}");
    let key = fingerprint(&run, "your publishing key");
    alice.team(&["roster", "add", "bob", "--key", &key]).await;
    assert_eq!(reasons(&bob.sync().await), vec![]);

    // ---- bob's work: a file, its commit, the record
    let code = "pub struct StockStore;\n\nimpl StockStore {\n    pub fn add_product(&self, count: i64) -> bool {\n        count >= 0\n    }\n}\n";
    let model = MockNvidia::start(vec![
        calls(&[(
            "w1",
            "write",
            json!({"filePath": bob.p.path("src/stock.rs").display().to_string(), "content": code}),
        )]),
        answer("Products are counted."),
    ])
    .await;
    let cfg = config(&model, bob.config(true));
    let run = bob
        .cli(
            &cfg,
            &["run", "--auto", "--format", "json", "count the stock"],
        )
        .await;
    assert!(run.success, "{run:?}");
    let session = (run.stdout.split('"'))
        .find(|w| w.starts_with("ses_"))
        .unwrap()
        .to_owned();
    git(&bob.p.dir, &["add", "src/stock.rs"]);
    git(&bob.p.dir, &["commit", "-q", "-m", "Count the stock"]);
    let sha = git(&bob.p.dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let run = bob
        .cli(&cfg, &["team", "publish", "--session", &session, "--yes"])
        .await;
    assert!(run.success && run.stdout.contains(&sha), "{run:?}");

    // ---- alice has the code and the record
    let from = bob.p.dir.display().to_string();
    git(&alice.p.dir, &["fetch", "-q", &from, "9-count-stock"]);
    let cfg = alice.config(true);
    assert_eq!(reasons(&alice.sync().await), vec![]);

    // ---- T107-002: in a clone with no map built and a branch without the file, by any name
    for (verb, name) in [
        ("open", "stock.rs"),
        ("open", "src/stock.rs"),
        ("open", "add_product"),
        ("open", "sym:src/stock.rs::StockStore::add_product"),
        ("made", "add_product"),
        ("find", "add_product"),
        ("open", "9-count-stock"),
    ] {
        let run = alice.cli(&cfg, &["knowledge", verb, name]).await;
        assert!(
            run.success && (verb == "find" || run.stdout.contains("Count the stock")),
            "{verb} {name}: {run:?}"
        );
        assert!(
            run.stdout.contains("localhost/acme/billing"),
            "{verb} {name}: {run:?}"
        );
    }
    let run = alice.cli(&cfg, &["knowledge", "open", "bob"]).await;
    assert!(run.stdout.contains("person:localhost/bob"), "{run:?}");

    git(&alice.p.dir, &["reset", "-q", "--hard", "FETCH_HEAD"]);
    assert!(alice.cli(&cfg, &["knowledge", "build"]).await.success);
    let idle = MockNvidia::start(vec![]).await;
    let ask = async |verb: &str, name: &str| {
        // `/`: the command of a session (`recent` is one only).
        let run = match verb.strip_prefix('/') {
            Some(verb) => {
                let cfg = config(&idle, cfg.clone());
                let ask = format!("/knowledge {verb} {name}");
                alice.cli(&cfg, &["run", &ask]).await
            }
            _ => alice.cli(&cfg, &["knowledge", verb, name]).await,
        };
        assert!(run.success, "{verb} {name}: {run:?}");
        run.stdout
    };

    // ---- T100-001, T100-008: from her own file, method and commit to his session
    for name in [
        "src/stock.rs",
        "StockStore::add_product",
        "src/stock.rs::StockStore::add_product",
        &sha,
        &sha[..8],
    ] {
        for verb in ["made", "/recent", "open"] {
            let said = ask(verb, name).await;
            assert!(
                said.contains("Count the stock") && said.contains("acct:localhost/bob"),
                "{verb} {name}: {said}"
            );
        }
        let said = ask("made", name).await;
        assert!(said.contains("in 1 chat"), "{name}: {said}");
    }

    // ---- T100-002: the session has its commit, and no reason that is not so
    for verb in ["made", "/made"] {
        let said = ask(verb, &card(9)).await;
        assert!(said.contains(&sha[..12]), "{verb}: {said}");
        assert!(!said.contains("0.3.1"), "{verb}: {said}");
    }

    // ---- T100-006, T100-005: the card by the names hae prints, with its whole text
    for name in ["acme/billing#9", "localhost/acme/billing#9", "#9"] {
        let said = ask("open", name).await;
        assert!(
            said.contains("Acceptance: a negative count is refused."),
            "{name}: {said}"
        );
    }

    // ---- T100-003: its lane and its pull request's state, as of the last sync, for the model
    let t = gitea_time(now());
    f.with(|s| {
        let mut pr = issue.clone();
        pr["id"] = json!(1010);
        pr["number"] = json!(10);
        pr["title"] = json!("Count the stock (#9)");
        pr["body"] = json!("Closes #9");
        pr["state"] = json!("closed");
        pr["created_at"] = json!(t);
        pr["updated_at"] = json!(t);
        pr["pull_request"] = json!({"merged": true, "merged_at": t, "draft": false});
        s.issues.get_mut("acme/billing").unwrap().push(pr);
        s.pulls.insert(
            ("acme/billing".into(), 10),
            json!({"number": 10, "state": "closed", "merged": true, "merged_at": t,
                   "draft": false, "body": "Closes #9",
                   "head": {"ref": "9-count-stock", "sha": sha, "label": "9-count-stock"},
                   "base": {"ref": "main", "label": "main"}, "updated_at": t}),
        );
    });
    alice.sync().await;
    let model = MockNvidia::start(vec![
        calls(&[(
            "k1",
            "knowledge",
            json!({"action": "open", "name": "acme/billing#9"}),
        )]),
        answer("It is merged."),
    ])
    .await;
    let run = alice
        .cli(&config(&model, cfg.clone()), &["run", "is #9 merged?"])
        .await;
    assert!(run.success, "{run:?}");
    let got = model.requests()[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["content"].as_str())
        .collect::<String>();
    assert!(
        got.contains("lane done") && got.contains("#10 merged"),
        "{got}"
    );
    assert!(got.contains("the forge as of"), "{got}");
    assert!(got.contains("a negative count is refused."), "{got}");
    // T107-003: what a person asks a card for comes first
    assert!(
        got.find("<-links-").unwrap() < got.find("-in_repository->").unwrap(),
        "{got}"
    );
    // T107-015: the pull request by its number is the pull request
    // (T109-003: its title is a teammate's words, so a pipe gets it framed)
    let ten = ask("open", "#10").await;
    let opened = ten.lines().find_map(|l| l.strip_prefix("opened "));
    let opened: Value = serde_json::from_str(opened.expect("framed")).unwrap();
    assert_eq!(opened["kind"], "pull_request", "{ten}");
    assert_eq!(opened["label"], "Count the stock (#9)", "{ten}");

    // ---- T100-007: what she needs to continue: branch, commit, files and their symbols
    for part in [
        "9-count-stock",
        &sha,
        "src/stock.rs",
        "created",
        "StockStore::add_product",
        "acct:localhost/bob",
    ] {
        assert!(got.contains(part), "{part}: {got}");
    }
}

/// FI1 (docs/design/V0.3.2-PART-B.md §1): a note becomes an issue of the project's repository on
/// the Gitea, only with the hash of what was shown, and the next sync puts it on the board.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_becomes_an_issue_and_a_card_on_the_board() {
    let tmp = tempfile::tempdir().unwrap();
    let f = FakeForge::start_tls().await;
    gitea_repo(&f, &tmp.path().join("srv"), "alice", "team-knowledge");
    f.with(|s| s.gitea.root_url = format!("{}/", f.url()));
    let alice = Person::new(&f, "main-work");
    assert!(alice.login(&f, "alice").await.success);
    let run = alice
        .cli(
            &alice.config(false),
            &["team", "init", &alice.remote, "--as", "localhost/alice"],
        )
        .await;
    assert!(run.success, "{run:?}");
    let scope = ["roster", "scope", "add", "localhost/acme"];
    alice.team(&scope).await;
    alice.sync().await;
    let posts = || -> Vec<(String, u16, String)> {
        (f.seen().into_iter())
            .filter(|s| s.method == "POST" && s.uri.starts_with("/api/v1/"))
            .map(|s| (s.uri, s.status, s.body))
            .collect()
    };

    let idle = MockNvidia::start(vec![]).await;
    let mut page = Paged::start(&alice, &config(&idle, alice.config(true))).await;
    let text = "Retry three times before failing the export\nAsk @bob";
    let (said, error, note) = page.command("note", text).await;
    assert!(!error, "{said}");
    let id = note["id"].as_str().unwrap().to_owned();
    let new = format!("new --forge --from {id}");
    let (view, error, data) = page.command("card", &new).await;
    assert!(!error, "{view}");
    let to = format!(
        "This issue would be opened in acme/billing on {}, as you (alice):",
        alice.host
    );
    assert!(view.starts_with(&to), "{view}");
    assert!(view.contains("will notify: @bob"), "{view}");
    let (said, error, _) = page
        .command("card", &format!("{new} --yes 000000000000"))
        .await;
    assert!(error && said.contains("changed since"), "{said}");
    assert_eq!(posts(), vec![]);

    let hash = data["hash"].as_str().unwrap();
    let (said, error, data) = page.command("card", &format!("{new} --yes {hash}")).await;
    let address = format!("{}/acme/billing/issues/7", f.url());
    assert_eq!(
        (said, error),
        (
            format!("opened acme/billing#7: {address} · from note {id}"),
            false
        )
    );
    assert_eq!(data["card"], card(7));
    let posts = posts();
    assert_eq!(posts.len(), 1, "{posts:?}");
    let (uri, status, body) = &posts[0];
    assert_eq!(
        (uri.as_str(), *status),
        ("/api/v1/repos/acme/billing/issues", 201)
    );
    assert_eq!(
        serde_json::from_str::<Value>(body).unwrap(),
        json!({"title": "Retry three times before failing the export", "body": text})
    );
    let (list, _, _) = page.command("note", "").await;
    assert!(list.contains(&card(7)), "{list}");

    alice.sync().await;
    let board = hae_team::kanban::board(&alice.store(), Some(BILLING), 7, now()).unwrap();
    let row = (board.lanes.iter().flat_map(|l| &l.cards)).find(|c| c.number == Some(7));
    assert!(row.is_some(), "{board:?}");
}
