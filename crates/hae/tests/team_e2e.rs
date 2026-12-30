//! TK6: the team knowledge core end to end through the real binary (docs/design/
//! KNOWLEDGE-CORE-2.md §1, §12 row Real binary): a bare `file://` team repository, the loopback
//! fake GitHub (`hae-fixture-forge`, through `HAE_FORGE_TEST_URL`), the scripted mock
//! model, and three data directories: the lead `bob`, the member `alice`, and `mallory`, who was
//! never vouched. Alice's sessions run in `hae serve` paired over a WebSocket (a person drives
//! it, as the web UI does); the lead uses the CLI and `serve --stdio`. No real host, forge or model.
#![cfg(unix)]

mod common;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use common::*;
use futures::{SinkExt, StreamExt};
use hae_fixture_forge::{ALICE_TOKEN, BOB_TOKEN, FakeForge};
use hae_knowledge::Store;
use hae_protocol::text::NOT_INSTRUCTIONS;
use hae_team::views::Lane;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const BILLING: &str = "repo:github.com/acme/billing";
const CARD4: &str = "card:github.com/acme/billing#4";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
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

/// One person: a HOME, a project folder (a clone-like repository of `acme/billing`), a config.
struct Person {
    p: Project,
    login: &'static str,
    token: &'static str,
}

impl Person {
    fn new(login: &'static str, token: &'static str, branch: &str) -> Self {
        let p = Project::new();
        git(&p.dir, &["init", "-q", "-b", "main"]);
        git(
            &p.dir,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/billing.git",
            ],
        );
        p.write("src/retry.rs", "pub fn retry() {}\n");
        git(&p.dir, &["add", "."]);
        git(&p.dir, &["commit", "-q", "-m", "start"]);
        git(&p.dir, &["checkout", "-q", "-b", branch]);
        Self { p, login, token }
    }

    fn data(&self) -> PathBuf {
        self.p.home.path().join("data/hae")
    }

    fn team(&self, url: &str) -> hae_team::TeamPaths {
        hae_team::TeamPaths::new(&self.data(), url)
    }

    /// The team store as the binary left it (read here, never written).
    fn store(&self, url: &str) -> hae_knowledge::SqliteStore {
        let t = self.team(url);
        hae_knowledge::SqliteStore::open(&t.store_dir(), &t.clone_dir(), now()).unwrap()
    }

    fn config(&self, url: &str, extra: Value) -> Value {
        let mut c = json!({
            "team": {"repository": url},
            "forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}},
            "knowledge": {"model": {"mode": "off"}},
        });
        merge(&mut c, &extra);
        c
    }

    async fn cli(&self, f: &FakeForge, config: &Value, args: &[&str]) -> Run {
        let url = f.url();
        let run = hae_env(
            &self.p,
            config,
            args,
            &[("HAE_FORGE_TEST_URL", &url), ("E2E_FORGE_PAT", self.token)],
        )
        .await;
        for t in [ALICE_TOKEN, BOB_TOKEN] {
            assert!(
                !run.stdout.contains(t) && !run.stderr.contains(t),
                "{run:?}"
            );
        }
        run
    }

    async fn team_cli(&self, f: &FakeForge, url: &str, args: &[&str]) -> Run {
        let config = self.config(url, json!({}));
        let args: Vec<&str> = [&["team"], args].concat();
        let run = self.cli(f, &config, &args).await;
        assert!(run.success, "{} team {args:?}: {run:?}", self.login);
        run
    }

    fn fingerprint(&self, url: &str) -> String {
        let key = hae_team::sign::load_key(&self.team(url).publish_key())
            .unwrap()
            .unwrap();
        hae_team::sign::fingerprint(key.public_key())
    }

    fn public(&self, url: &str) -> String {
        let key = hae_team::sign::load_key(&self.team(url).publish_key())
            .unwrap()
            .unwrap();
        key.public_key().to_openssh().unwrap()
    }
}

fn json_of(run: &Run) -> Value {
    serde_json::from_str(run.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {run:?}"))
}

fn reasons(sync: &Value) -> Vec<(String, String)> {
    sync["withheld"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["file"].as_str().unwrap().to_owned(),
                w["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

// ------------------------------------------------------------------------ a paired WebSocket

/// The longest one wait for `hae serve` may last (T88-001). Ping and pong frames do not extend
/// it: a server that is stuck but still pings every 20 s must fail here, not hang the run.
const WAIT: Duration = Duration::from_secs(120);

/// `fut`, or a panic naming what it waited for once [`WAIT`] has passed.
async fn within<T>(what: &str, fut: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(WAIT, fut)
        .await
        .unwrap_or_else(|_| panic!("no {what} within {WAIT:?}"))
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Served {
    child: Child,
    ws: Ws,
    slot: String,
    id: u64,
    events: Vec<Value>,
    /// What came before the answer to a call, still to be read.
    unread: VecDeque<Value>,
}

/// `hae serve` for a browser, or over `--stdio` with its output piped.
fn serve(p: &Project, config: &Value, env: &[(&str, &str)], stdio: bool) -> Child {
    let mut cmd = Command::new(BIN);
    let how: &[&str] = if stdio {
        &["--stdio"]
    } else {
        &["--port", "0"]
    };
    cmd.arg("serve")
        .args(how)
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .stdin(Stdio::piped())
        // Nothing in web mode writes stdout; a pipe nobody reads could only fill and stall it.
        .stdout(if stdio { Stdio::piped() } else { Stdio::null() })
        // Nobody reads it over stdio.
        .stderr(if stdio { Stdio::null() } else { Stdio::piped() })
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
    cmd.spawn().unwrap()
}

async fn pairing_link(child: &mut Child) -> (u16, String) {
    let err = child.stderr.take().unwrap();
    let mut lines = BufReader::new(err).lines();
    within("pairing link on hae serve's stderr", async move {
        loop {
            let line = lines
                .next_line()
                .await
                .unwrap()
                .expect("hae serve's stderr ended before the link");
            if let Some(link) = line.trim().strip_prefix("http://127.0.0.1:") {
                let (port, secret) = link.split_once("/#pair=").unwrap();
                tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
                return (port.parse().unwrap(), secret.to_owned());
            }
        }
    })
    .await
}

async fn pair(port: u16, secret: &str) -> String {
    let body = json!({ "secret": secret }).to_string();
    let request = format!(
        "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nUser-Agent: e2e\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let reply = within("answer to POST /pair", async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut reply)
            .await
            .unwrap();
        reply
    })
    .await;
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    let body = reply.split("\r\n\r\n").nth(1).unwrap();
    let v: Value = serde_json::from_str(body.trim()).unwrap();
    v["token"].as_str().unwrap().to_owned()
}

fn event_type(v: &Value) -> &str {
    v["params"]["event"]["type"].as_str().unwrap_or("")
}

impl Served {
    async fn start(p: &Project, config: &Value, env: &[(&str, &str)]) -> Self {
        let mut child = serve(p, config, env, false);
        let (port, secret) = pairing_link(&mut child).await;
        let token = pair(port, &secret).await;
        let mut request = format!("ws://127.0.0.1:{port}/ws")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            "origin",
            format!("http://127.0.0.1:{port}").parse().unwrap(),
        );
        let (ws, _) = within(
            "WebSocket handshake with hae serve",
            tokio_tungstenite::connect_async(request),
        )
        .await
        .unwrap();
        let mut s = Self {
            child,
            ws,
            slot: String::new(),
            id: 0,
            events: Vec::new(),
            unread: VecDeque::new(),
        };
        let init = s
            .call(
                "initialize",
                json!({"wire": 1, "token": token, "client": {"name": "e2e", "version": "1"},
                       "capabilities": {"interactive": true, "trust_screen": true}}),
            )
            .await;
        assert_eq!(init["result"]["paired"], true, "{init}");
        let opened = s.call("session/open", json!({})).await;
        // Empty when the session did not open: the caller looks.
        s.slot = opened["result"]["slot"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        s
    }

    async fn next(&mut self) -> Value {
        match self.unread.pop_front() {
            Some(v) => v,
            None => within("a frame", self.arrival()).await,
        }
    }

    async fn arrival(&mut self) -> Value {
        loop {
            if let Message::Text(t) = self.ws.next().await.unwrap().unwrap() {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                self.events.push(v.clone());
                return v;
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        let sent = self.ws.send(Message::text(
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        ));
        within(&format!("request {method} written to hae serve"), sent)
            .await
            .unwrap();
        within(method, async {
            loop {
                let v = self.arrival().await;
                if v["id"] == id {
                    return v;
                }
                self.unread.push_back(v);
            }
        })
        .await
    }

    /// An op of a new step: what came before it is not read any more.
    async fn op(&mut self, op: Value) {
        self.unread.clear();
        self.send_op(op).await;
    }

    async fn send_op(&mut self, op: Value) {
        let slot = self.slot.clone();
        let r = self
            .call("session/op", json!({"slot": slot, "op": op}))
            .await;
        assert_eq!(r["result"]["accepted"], true, "{r}");
    }

    /// The first event that `pred` accepts; `what` names it in the panic if it never comes.
    async fn until(&mut self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        within(what, async {
            loop {
                let v = self.next().await;
                if pred(&v) {
                    return v;
                }
            }
        })
        .await
    }

    /// A prompt; every permission ask answered "once"; the events until `turn_finished`.
    async fn turn(&mut self, text: &str) {
        self.op(json!({"type": "user_input", "text": text})).await;
        within("the turn's end", async {
            loop {
                let v = self.next().await;
                if event_type(&v) == "permission_requested" {
                    let id = v["params"]["event"]["request"]["id"].clone();
                    self.send_op(json!({"type": "permission_reply", "request_id": id,
                                        "reply": {"type": "once"}}))
                        .await;
                }
                if event_type(&v) == "turn_finished" {
                    return;
                }
            }
        })
        .await;
    }

    /// `/name args`: `(text, is_error, data)` of its reply.
    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value) {
        self.op(json!({"type": "command", "name": name, "args": args}))
            .await;
        let what = format!("command_reply to /{name}");
        let v = self
            .until(&what, |v| event_type(v) == "command_reply")
            .await;
        let e = &v["params"]["event"];
        (
            e["text"].as_str().unwrap_or("").to_owned(),
            e["is_error"].as_bool().unwrap_or(false),
            e["data"].clone(),
        )
    }
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

fn write_call(p: &Project, file: &str, content: &str) -> Reply {
    calls(&[(
        "w1",
        "write",
        json!({"filePath": p.path(file).display().to_string(), "content": content}),
    )])
}

/// The server answers a command beside the op that asked for it, so its reply may come first.
#[tokio::test]
async fn a_reply_before_the_answer_to_its_op_is_read() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        ws.next().await.unwrap().unwrap();
        for v in [
            json!({"params": {"event": {"type": "command_reply", "text": "first", "data": 1}}}),
            json!({"id": 1, "result": {"accepted": true}}),
        ] {
            ws.send(Message::text(v.to_string())).await.unwrap();
        }
        ws.next().await
    });
    let (ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let mut s = Served {
        child: Command::new("true").spawn().unwrap(),
        ws,
        slot: String::new(),
        id: 0,
        events: Vec::new(),
        unread: VecDeque::new(),
    };
    let said = tokio::time::timeout(Duration::from_secs(20), s.command("team", "")).await;
    assert_eq!(said.expect("read"), ("first".into(), false, json!(1)));
    server.abort();
}

// ------------------------------------------------------------------------ the story

#[tokio::test(flavor = "multi_thread")]
async fn a_team_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "main-work");
    let alice = Person::new("alice", ALICE_TOKEN, "feat/4-retry-webhooks");
    let mallory = Person::new("mallory", ALICE_TOKEN, "main-work");

    // ---- init: the lead's repository, scope and first directive
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = bob
        .cli(
            &forge,
            &none,
            &["team", "init", &url, "--as", "github.com/bob"],
        )
        .await;
    assert!(run.success, "{run:?}");
    let lead_fp = bob.fingerprint(&url);
    assert!(
        run.stdout.contains(&lead_fp),
        "init prints the lead key: {run:?}"
    );
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    // the lead's signing key on the forge (route (a) of §3.5)
    let bob_public = bob.public(&url);
    forge.with(|s| {
        s.signing_keys.insert(
            "bob".into(),
            vec![
                json!({"id": 1, "title": "hae", "created_at": "2026-12-18T00:00:00Z",
                        "key": bob_public}),
            ],
        );
    });

    // ---- join: the forge lists the lead key, but every member's key is listed too (T48-002);
    // a `file://` team repository has no forge role, so alice passes the key `init` printed
    let run = alice
        .cli(
            &forge,
            &none,
            &[
                "team",
                "join",
                &url,
                "--as",
                "github.com/alice",
                "--name",
                "Alice",
                "--lead-key",
                &lead_fp,
            ],
        )
        .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains(
            "add it to your forge account as an SSH signing key (not an authentication key)"
        ),
        "{run:?}"
    );
    let alice_fp = alice.fingerprint(&url);
    bob.team_cli(
        &forge,
        &url,
        &["roster", "add", "alice", "--key", &alice_fp],
    )
    .await;
    // a directive, written by the lead before alice's next turn
    bob.team_cli(
        &forge,
        &url,
        &[
            "directive",
            "new",
            "--title",
            "Retries use the shared backoff helper",
            "--body",
            "Call backoff::delay; never sleep in a loop.",
            "--important",
        ],
    )
    .await;
    let sync = json_of(&alice.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let st = hae_team::state::State::load(&alice.team(&url)).unwrap();
    assert_eq!(
        st.forge_keys.get("bob"),
        Some(&vec![lead_fp.clone()]),
        "state.forge_keys from the adapter"
    );

    // ---- a session on a branch named for card #4, in a paired web session
    let server = MockNvidia::start(vec![
        write_call(&alice.p, "src/backoff.rs", "pub fn delay() {}\n"),
        answer("Retries now use the backoff helper."),
    ])
    .await;
    let alice_cfg = |extra: Value| alice.config(&url, config(&server, extra));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", ALICE_TOKEN),
    ];
    let mut web = Served::start(&alice.p, &alice_cfg(json!({})), &env).await;
    web.turn("make the webhook retries use the backoff helper")
        .await;
    // the directive is in this turn's system prompt: the block, after memory, before the map
    let requests = server.requests();
    let sys = system(&requests[0]);
    let at = sys
        .find("<team_directives")
        .expect("the block in the prompt");
    let block = &sys[at..sys[at..].find("</team_directives>").unwrap() + at];
    assert!(
        block.contains("Retries use the shared backoff helper"),
        "{block}"
    );
    assert!(block.contains("[important · lead"), "{block}");
    assert!(
        !block.contains("never sleep in a loop"),
        "titles only: {block}"
    );
    assert!(
        block.len() <= 400 * 4,
        "within team.directives_tokens: {}",
        block.len()
    );
    if let Some(map) = sys.find("<knowledge_map") {
        assert!(at < map, "before the project map");
    }
    if let Some(memory) = sys.find("<memory") {
        assert!(memory < at, "after the memory");
    }
    // the session ends (a new chat): its work record waits for the person
    web.op(json!({"type": "new_session"})).await;
    let mut pending = false;
    for _ in 0..20 {
        let (_, _, data) = web.command("team", "").await;
        if data["pending_publish"]
            .as_array()
            .is_some_and(|p| !p.is_empty())
        {
            pending = true;
            assert_eq!(data["pending_publish"][0]["card"], CARD4, "{data}");
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(pending, "a pending publish after the session end");
    let (view, error, _) = web.command("team", "publish --view").await;
    assert!(!error, "{view}");
    assert!(
        view.contains("src/backoff.rs") && view.contains(CARD4),
        "{view}"
    );
    assert!(view.contains("\"delay\""), "the touched symbol: {view}");
    // neither the person's words nor the agent's answer leave
    assert!(!view.contains("make the webhook retries"), "{view}");
    assert!(
        !view.contains("Retries now use the backoff helper"),
        "{view}"
    );
    let (text, error, _) = web.command("team", "publish").await;
    assert!(!error && text.starts_with("published "), "{text}");
    web.child.kill().await.unwrap();

    // ---- the lead's sync: the packet, the card on the board from the forge
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let store = bob.store(&url);
    let links = store.card_links(CARD4).unwrap();
    assert!(
        links
            .iter()
            .any(|l| l.trust == hae_knowledge::Trust::Structural && l.extra["by"] == "branch"),
        "the branch linked the session: {links:?}"
    );
    let lane =
        |s: &hae_knowledge::SqliteStore| hae_team::kanban::status(s, CARD4, 7, now()).unwrap().lane;
    assert_eq!(lane(&store), Lane::Review, "PR #5 is open and resolves #4");
    // the packet's symbols reached the team store
    let session = (hae_team::kanban::nodes_of(&store, &[hae_knowledge::NodeKind::Session]))
        .unwrap()
        .into_iter()
        .find(|s| s.author.as_deref() == Some("acct:github.com/alice"))
        .expect("alice's session");
    assert_eq!(session.extra["branch"], "feat/4-retry-webhooks");
    drop(store);
    // PR #5 merges on the forge: #4 moves to Done at the next sync
    forge.with(|s| {
        let t = hae_forge::github::format_time(now());
        for i in s.issues.get_mut("acme/billing").unwrap().iter_mut() {
            if i["number"] == 5 {
                i["state"] = json!("closed");
                i["updated_at"] = json!(t);
                i["pull_request"]["merged_at"] = json!(t);
            }
        }
        let pr = s.pulls.get_mut(&("acme/billing".to_owned(), 5)).unwrap();
        pr["merged"] = json!(true);
        pr["merged_at"] = json!(t);
    });
    bob.team_cli(&forge, &url, &["sync", "--json"]).await;
    assert_eq!(lane(&bob.store(&url)), Lane::Done, "merged on the forge");

    // ---- a session with no card: the proposer's link, confirmed by the lead in triage
    git(&alice.p.dir, &["checkout", "-q", "-b", "chore-webhooks"]);
    let server2 = MockNvidia::start(vec![
        write_call(
            &alice.p,
            "src/backoff.rs",
            "pub fn delay() {}\npub fn jitter() {}\n",
        ),
        answer("Tuned."),
    ])
    .await;
    let cfg2 = alice.config(&url, config(&server2, json!({})));
    let mut web = Served::start(&alice.p, &cfg2, &env).await;
    web.turn("tune the retry delay").await;
    let proposed = web
        .until("card_proposed event", |v| event_type(v) == "card_proposed")
        .await;
    assert_eq!(proposed["params"]["event"]["card"], CARD4, "{proposed}");
    web.op(json!({"type": "new_session"})).await;
    let mut published = None;
    for _ in 0..20 {
        let (text, error, _) = web.command("team", "publish").await;
        if !error && text.starts_with("published ") {
            published = Some(text);
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(published.is_some(), "the second record published");
    web.child.kill().await.unwrap();
    bob.team_cli(&forge, &url, &["sync", "--json"]).await;
    // the lead's triage through the engine (`serve --stdio`): one gesture confirms the branch
    let lead_server = MockNvidia::start(vec![]).await;
    let lead_cfg = bob.config(&url, config(&lead_server, json!({})));
    let mut lead = StdioClient::start(&bob, &lead_cfg, &forge).await;
    let (_, _, triage) = lead.command("team", "triage --json").await;
    let group = triage["groups"]
        .as_array()
        .and_then(|g| g.iter().find(|g| g["branch"] == "chore-webhooks"))
        .unwrap_or_else(|| panic!("the proposal's group: {triage}"))
        .clone();
    assert_eq!(group["proposals"][0]["card"], CARD4, "{group}");
    let (text, error, _) = lead
        .command(
            "team",
            &format!("triage confirm {BILLING} chore-webhooks {CARD4}"),
        )
        .await;
    assert!(!error, "{text}");
    // the lead renames a concept and locks it
    for args in [
        "new Webhook delivery -- How events reach subscribers.",
        "rename webhook-delivery Event delivery",
        "lock webhook-delivery",
    ] {
        let (text, error, _) = lead.command("ontology", args).await;
        assert!(!error, "/ontology {args}: {text}");
    }
    lead.stop().await;
    let sync = json_of(&alice.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let store = alice.store(&url);
    assert!(
        store
            .card_links(CARD4)
            .unwrap()
            .iter()
            .any(|l| l.trust == hae_knowledge::Trust::Confirmed
                && l.author.as_deref() == Some("acct:github.com/bob")),
        "the lead's confirmation reached alice"
    );
    let vocabulary = hae_team::build::vocabulary(&alice.team(&url), now())
        .unwrap()
        .unwrap();
    let concept = vocabulary
        .concepts
        .iter()
        .find(|c| c.slug == "webhook-delivery")
        .unwrap();
    assert_eq!(concept.label, "Event delivery");
    assert!(concept.locked);
    drop(store);

    // ---- no directive in an unattended run (`hae run`, auto)
    let server3 = MockNvidia::start(vec![answer("ok")]).await;
    let cfg3 = alice.config(&url, config(&server3, json!({})));
    let run = alice.cli(&forge, &cfg3, &["run", "--auto", "hello"]).await;
    assert!(run.success, "{run:?}");
    assert!(
        !system(&server3.requests()[0]).contains("<team_directives"),
        "no block in --auto"
    );

    // ---- a forged packet and an unvouched key are withheld
    let run = mallory
        .cli(
            &forge,
            &none,
            &["team", "join", &url, "--as", "github.com/mallory"],
        )
        .await;
    assert!(run.success, "{run:?}");
    let scratch = tmp.path().join("forge-scratch");
    git(
        tmp.path(),
        &["clone", "-q", &url, scratch.to_str().unwrap()],
    );
    let forged =
        scratch.join("people/alice/packets/2026/12/019b0000-0000-7000-8000-00000000f0f0.json");
    std::fs::create_dir_all(forged.parent().unwrap()).unwrap();
    std::fs::write(&forged, b"{\"v\":1}\n").unwrap();
    std::fs::write(
        forged.with_extension("json.sig"),
        b"-----BEGIN SSH SIGNATURE-----\nAAAA\n-----END SSH SIGNATURE-----\n",
    )
    .unwrap();
    git(&scratch, &["add", "."]);
    git(&scratch, &["commit", "-q", "-m", "forged"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    let withheld = reasons(&sync);
    assert!(
        withheld
            .iter()
            .any(|(f, _)| f.ends_with("00000000f0f0.json")),
        "the forged packet: {withheld:?}"
    );
    assert!(
        withheld
            .iter()
            .any(|(f, r)| f == "people/mallory/identity.json" && r == "unknown key"),
        "mallory's unvouched key: {withheld:?}"
    );

    // ---- key rotation: alice's next record verifies under her new key
    let run = alice
        .team_cli(&forge, &url, &["rotate-key", "--json"])
        .await;
    assert!(run.stdout.contains("pushed"), "{run:?}");
    let new_fp = alice.fingerprint(&url);
    assert_ne!(new_fp, alice_fp);
    let rotated = packet_of(&alice, &url, "after the rotation");
    let out = alice_publish(&alice, &url, &rotated);
    assert!(
        matches!(out, hae_team::VerbOutcome::Pushed { .. }),
        "{out:?}"
    );
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    let ses = format!("ses:{}", rotated.session.reference);
    assert!(
        bob.store(&url).node(&ses).unwrap().is_some(),
        "after the rotation: {sync}"
    );

    // ---- offline publish, then recovery at the next sync
    let away = tmp.path().join("team.git.away");
    std::fs::rename(&bare, &away).unwrap();
    let offline = packet_of(&alice, &url, "while offline");
    let out = alice_publish(&alice, &url, &offline);
    assert!(
        matches!(out, hae_team::VerbOutcome::Queued { .. }),
        "{out:?}"
    );
    let run = alice.team_cli(&forge, &url, &["status", "--json"]).await;
    assert!(json_of(&run)["outbox"].as_u64().unwrap() >= 1, "{run:?}");
    std::fs::rename(&away, &bare).unwrap();
    alice.team_cli(&forge, &url, &["sync", "--json"]).await;
    assert_eq!(
        json_of(&alice.team_cli(&forge, &url, &["status", "--json"]).await)["outbox"],
        0
    );
    bob.team_cli(&forge, &url, &["sync", "--json"]).await;
    let ses = format!("ses:{}", offline.session.reference);
    assert!(bob.store(&url).node(&ses).unwrap().is_some(), "recovered");

    // ---- a member removed: what they sign afterwards is withheld
    bob.team_cli(&forge, &url, &["remove", "alice"]).await;
    alice.team_cli(&forge, &url, &["sync", "--json"]).await;
    let late = packet_of(&alice, &url, "after leaving");
    alice_publish(&alice, &url, &late);
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    let ses = format!("ses:{}", late.session.reference);
    assert!(bob.store(&url).node(&ses).unwrap().is_none());
    assert!(reasons(&sync).iter().any(|(_, r)| r == "left"), "{sync}");
}

/// A packet of alice's built by hand, signed with her current key (the builder has its own
/// tests; the session ones above went through it).
fn packet_of(p: &Person, url: &str, title: &str) -> hae_team::Packet {
    let at = now();
    hae_team::Packet {
        v: 1,
        id: uuid_v7(),
        author: format!("acct:github.com/{}", p.login),
        key: p.fingerprint(url),
        level: hae_team::packet::Level::Work,
        built_at: at - at % 3_600,
        session: hae_team::packet::PacketSession {
            reference: hae_team::packet::session_ref(&p.team(url).hash, title),
            title: title.into(),
            day: hae_team::day_of(at),
            verdict: None,
        },
        repository: hae_team::packet::PacketRepository {
            key: BILLING.into(),
            branch: Some("main".into()),
            base: None,
            head: None,
        },
        touched: vec![],
        commits: vec!["3f9c00000000000000000000000000000000abcd".into()],
        cards: vec![],
        concepts: vec![],
        notes: vec![],
    }
}

fn alice_publish(p: &Person, url: &str, packet: &hae_team::Packet) -> hae_team::VerbOutcome {
    // `hae team publish --session` builds from a project session; a hand-made packet goes
    // through the same library call the engine and the CLI use.
    hae_team::publish(&p.team(url), packet, now()).unwrap()
}

fn uuid_v7() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("{:08x}-{:04x}-7000-8000-{:012x}", ms >> 16, ms & 0xffff, n)
}

// ------------------------------------------------------------------------ the lead's stdio engine

struct StdioClient {
    child: Child,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: u64,
    slot: String,
    unread: VecDeque<Value>,
}

impl StdioClient {
    async fn start(p: &Person, config: &Value, forge: &FakeForge) -> Self {
        let url = forge.url();
        let mut cmd = Command::new(BIN);
        cmd.args(["serve", "--stdio"])
            .current_dir(&p.p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.p.home.path())
            .env("HAE_CONFIG_CONTENT", config.to_string())
            .env("HAE_FORGE_TEST_URL", url)
            .env("E2E_FORGE_PAT", p.token)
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
        let mut c = Self {
            child,
            lines,
            id: 0,
            slot: String::new(),
            unread: VecDeque::new(),
        };
        c.call(
            "initialize",
            json!({"wire": 1, "client": {"name": "e2e", "version": "1"},
                   "capabilities": {"interactive": true}}),
        )
        .await;
        let opened = c.call("session/open", json!({})).await;
        c.slot = opened["result"]["slot"].as_str().unwrap().to_owned();
        c
    }

    async fn read(&mut self) -> Value {
        let line = self.lines.next_line().await.unwrap();
        serde_json::from_str(&line.expect("the server ended")).unwrap()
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
        within(method, async {
            loop {
                let v = self.read().await;
                if v["id"] == id {
                    return v;
                }
                self.unread.push_back(v);
            }
        })
        .await
    }

    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value) {
        let slot = self.slot.clone();
        self.unread.clear();
        self.call(
            "session/op",
            json!({"slot": slot, "op": {"type": "command", "name": name, "args": args}}),
        )
        .await;
        within("the command's reply", async {
            loop {
                let v = match self.unread.pop_front() {
                    Some(v) => v,
                    None => self.read().await,
                };
                if event_type(&v) == "command_reply" {
                    let e = &v["params"]["event"];
                    return (
                        e["text"].as_str().unwrap_or("").to_owned(),
                        e["is_error"].as_bool().unwrap_or(false),
                        e["data"].clone(),
                    );
                }
            }
        })
        .await
    }

    async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}

/// T48-002 end to end (the retest's coverage gap): a team repository **on the forge**
/// (`https://github.com/acme/team.git`, served from a bare repository through git's
/// `url.<base>.insteadOf` in each person's own git config, which the team clone keeps) anchors the
/// first lead by the forge role. `carol` joins while the fake GitHub names nobody admin or
/// maintainer of `acme/team`: the lead key is listed on the forge, but the roster stays
/// `unanchored` and she is not on it. Then the forge names `bob` admin: `alice` joins with no
/// `--lead-key`, `team sync` reads the role (`state.forge_leads`) and she is on the roster.
#[tokio::test(flavor = "multi_thread")]
async fn the_forge_role_anchors_the_first_lead() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = "https://github.com/acme/team.git";
    let forge = FakeForge::start().await;
    forge.with(|s| {
        s.repos.insert(
            "acme/team".into(),
            json!({"id": 901, "name": "team", "full_name": "acme/team",
                   "owner": {"login": "acme", "type": "Organization"},
                   "default_branch": "main", "has_issues": false, "size": 1}),
        );
    });
    let bob = Person::new("bob", BOB_TOKEN, "main-work");
    let carol = Person::new("carol", ALICE_TOKEN, "main-work");
    let alice = Person::new("alice", ALICE_TOKEN, "main-work");
    for p in [&bob, &carol, &alice] {
        std::fs::write(
            p.p.home.path().join(".gitconfig"),
            // Closed proxy: a missed `insteadOf` must never reach github.com (T59-008).
            format!(
                "[http]\n\tproxy = http://127.0.0.1:9\n[url \"file://{}\"]\n\tinsteadOf = {url}\n",
                bare.display()
            ),
        )
        .unwrap();
    }
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = bob
        .cli(
            &forge,
            &none,
            &["team", "init", url, "--as", "github.com/bob"],
        )
        .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains("tick \"Require linear history\""),
        "{run:?}"
    );
    let bob_public = bob.public(url);
    forge.with(|s| {
        s.signing_keys.insert(
            "bob".into(),
            vec![
                json!({"id": 1, "title": "hae", "created_at": "2026-12-18T00:00:00Z",
                        "key": bob_public}),
            ],
        );
    });
    let join = |p: &Person, name: &str| {
        let account = format!("github.com/{}", p.login);
        let args = ["team", "join", url, "--as", &account, "--name", name];
        args.map(str::to_owned)
    };
    let on_roster = |p: &Person| {
        hae_team::state::State::load(&p.team(url))
            .unwrap()
            .roster
            .is_some_and(|r| r.members.iter().any(|m| m.account.ends_with(p.login)))
    };

    // ---- no role: the forge's key alone does not anchor the first lead
    let args = join(&carol, "Carol");
    let run = (carol.cli(&forge, &none, &args.each_ref().map(String::as_str))).await;
    assert!(run.success, "{run:?}");
    let fp = carol.fingerprint(url);
    bob.team_cli(&forge, url, &["roster", "add", "carol", "--key", &fp])
        .await;
    let sync = json_of(&carol.team_cli(&forge, url, &["sync", "--json"]).await);
    assert!(
        reasons(&sync)
            .iter()
            .any(|(f, why)| f == "team/roster.json" && why.starts_with("unanchored")),
        "{sync}"
    );
    assert!(!on_roster(&carol), "{sync}");

    // ---- the forge names bob admin of the team repository: the first lead is anchored
    forge.with(|s| {
        s.roles
            .insert(("acme/team".into(), "bob".into()), "admin".into());
    });
    let args = join(&alice, "Alice");
    let run = (alice.cli(&forge, &none, &args.each_ref().map(String::as_str))).await;
    assert!(run.success, "{run:?}");
    let fp = alice.fingerprint(url);
    bob.team_cli(&forge, url, &["roster", "add", "alice", "--key", &fp])
        .await;
    let sync = json_of(&alice.team_cli(&forge, url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let st = hae_team::state::State::load(&alice.team(url)).unwrap();
    assert_eq!(st.forge_leads, vec!["bob".to_owned()]);
    assert!(on_roster(&alice), "{sync}");
}

// ------------------------------------------------------------------------ CH4: a card from a note

/// CHATS-IN-ONTOLOGY.md §7.3 (CH4): alice keeps a note in a paired web session and puts it on the
/// board as a team-only card, after reading the file as it leaves; bob's sync shows it signed and
/// owned. `from_session` rides along only with `team.chats.share` on in alice's own config file,
/// resolves only to her own published chat (`[A17]`), and a 0.3.0-shaped reader still reads the
/// card. A card holding a credential shape is refused with the reason (`[A15]`).
#[tokio::test(flavor = "multi_thread")]
async fn a_card_from_a_note_reaches_the_board() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "main-work");
    let alice = Person::new("alice", ALICE_TOKEN, "main-work");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = (bob.cli(
        &forge,
        &none,
        &["team", "init", &url, "--as", "github.com/bob"],
    ))
    .await;
    assert!(run.success, "{run:?}");
    let lead_fp = bob.fingerprint(&url);
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    let args = [
        "team",
        "join",
        &url,
        "--as",
        "github.com/alice",
        "--name",
        "Alice",
        "--lead-key",
        &lead_fp,
    ];
    let run = alice.cli(&forge, &none, &args).await;
    assert!(run.success, "{run:?}");
    let alice_fp = alice.fingerprint(&url);
    bob.team_cli(
        &forge,
        &url,
        &["roster", "add", "alice", "--key", &alice_fp],
    )
    .await;
    alice.team_cli(&forge, &url, &["sync"]).await;

    let server = MockNvidia::start(vec![answer("Retry three times, then fail.")]).await;
    let cfg = alice.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", ALICE_TOKEN),
    ];

    // ---- sharing off (the default): the card carries no pointer back
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    web.turn("why does the export time out").await;
    let (said, error, note) = web
        .command("note", "Retry three times before failing the export")
        .await;
    assert!(!error && said.contains("turn 1 of this chat"), "{said}");
    let id = note["id"].as_str().unwrap().to_owned();
    let (view, error, data) = web.command("card", &format!("new --from {id}")).await;
    assert!(!error, "{view}");
    assert!(
        view.contains("Retry three times before failing the export"),
        "{view}"
    );
    assert!(view.contains("Everyone who can read"), "{view}");
    assert!(data["card"].get("from_session").is_none(), "{data}");
    let (said, error, _) = web
        .command(
            "card",
            concat!(
                "new Rotate gh",
                "p_abcdefghijklmnopqrstuvwxyz0123456789 now"
            ),
        )
        .await;
    assert!(error && said.contains("shaped like a credential"), "{said}");
    web.child.kill().await.unwrap();

    // ---- sharing on in alice's own config file: the pointer rides along
    user_config(&alice.p, &json!({"team": {"chats": {"share": "notes"}}}));
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    let (view, error, data) = web.command("card", &format!("new --from {id}")).await;
    assert!(!error, "{view}");
    let reference = data["card"]["from_session"]
        .as_str()
        .expect("the pointer")
        .to_owned();
    assert!(reference.starts_with("s:"), "{data}");
    let hash = data["hash"].as_str().unwrap().to_owned();
    let (said, error, _) = web
        .command("card", &format!("new --from {id} --yes 000000000000"))
        .await;
    assert!(error && said.contains("changed since"), "{said}");
    let (said, error, data) = web
        .command("card", &format!("new --from {id} --yes {hash}"))
        .await;
    assert!(!error && said.contains("on the board: pushed"), "{said}");
    let card = data["card"].as_str().unwrap().to_owned();
    let (list, _, _) = web.command("note", "").await;
    assert!(list.contains(&card), "the note knows its card: {list}");
    web.child.kill().await.unwrap();

    // ---- bob's board: the card, signed and owned by alice; no origin while her chat is private
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let store = bob.store(&url);
    let node = store.node(&card).unwrap().expect("the card on bob's board");
    assert_eq!(node.author.as_deref(), Some("acct:github.com/alice"));
    assert_eq!(node.label, "Retry three times before failing the export");
    assert_eq!(node.extra["from_session"], reference.as_str());
    assert!(
        hae_team::cards::origin(&store, &node).is_none(),
        "her chat is not published"
    );

    // ---- `[A17]`: alice's record of that chat makes the origin; a card naming bob's chat has none
    let session = note["session"].as_str().unwrap();
    let mut own = packet_of(&alice, &url, session);
    own.session.title = "Fix the invoice export timeout".into();
    assert_eq!(own.session.reference, reference);
    alice_publish(&alice, &url, &own);
    let theirs = packet_of(&bob, &url, "bob-chat");
    hae_team::publish(&bob.team(&url), &theirs, now()).unwrap();
    let forged = hae_team::CardFile {
        v: 1,
        id: uuid_v7(),
        title: "Came from bob's chat, says alice".into(),
        body: String::new(),
        author: "acct:github.com/alice".into(),
        created: "2026-12-22T10:00:00Z".into(),
        state: "open".into(),
        repository: Some(BILLING.into()),
        labels: vec![],
        assignees: vec![],
        from_session: Some(theirs.session.reference.clone()),
    };
    let forged_key = format!("card:{}/{}", alice.team(&url).hash, forged.id);
    hae_team::run_verb(
        &alice.team(&url),
        "acct:github.com/alice",
        &hae_team::Verb::TeamCard(forged),
        now(),
    )
    .unwrap();
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let store = bob.store(&url);
    let node = store.node(&card).unwrap().unwrap();
    let came = hae_team::cards::origin(&store, &node).expect("her own published chat");
    assert_eq!(came.label, "Fix the invoice export timeout");
    let forged = store
        .node(&forged_key)
        .unwrap()
        .expect("the forged card is a card");
    assert!(
        hae_team::cards::origin(&store, &forged).is_none(),
        "not bob's chat"
    );

    // ---- a 0.3.0-shaped reader (the frozen type, no `from_session`) reads the card's bytes
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct CardFile030 {
        v: u32,
        id: String,
        title: String,
        #[serde(default)]
        body: String,
        author: String,
        created: String,
        state: String,
        #[serde(default)]
        repository: Option<String>,
        #[serde(default)]
        labels: Vec<String>,
        #[serde(default)]
        assignees: Vec<String>,
    }
    let file = card.rsplit('/').next().unwrap();
    let bytes = std::fs::read(
        bob.team(&url)
            .clone_dir()
            .join(format!("cards/{file}.json")),
    )
    .unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("from_session"));
    let old: CardFile030 = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(old.title, "Retry three times before failing the export");
}

// ------------------------------------------------------------------------ CH8: a piece of a chat

/// CHATS-IN-ONTOLOGY.md §8 (CH8): with `team.chats.share` off (the default) no share verb builds
/// anything, and turning it on anywhere but alice's own config file (`HAE_CONFIG_CONTENT`,
/// `HAE_CONFIG`, a project `hae.jsonc`) changes nothing (`[A11]`). On in her file: the piece is
/// shown as it leaves, a stale hash is refused (`[A14]`), the confirm reaches bob as alice's
/// confirmed text, carries no title or reference of a chat whose record is private, and her
/// `/team withdraw` takes it off bob's map (`[A16]`). Level 3 answers as this build's switch says.
#[tokio::test(flavor = "multi_thread")]
async fn a_piece_of_a_chat_leaves_only_by_its_authors_gesture() {
    use hae_team::chat::{EXCERPTS_IN_THIS_BUILD, EXCERPTS_OFF, SHARING_OFF};
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "main-work");
    let alice = Person::new("alice", ALICE_TOKEN, "main-work");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = (bob.cli(
        &forge,
        &none,
        &["team", "init", &url, "--as", "github.com/bob"],
    ))
    .await;
    assert!(run.success, "{run:?}");
    let lead_fp = bob.fingerprint(&url);
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    let args = [
        "team",
        "join",
        &url,
        "--as",
        "github.com/alice",
        "--name",
        "Alice",
        "--lead-key",
        &lead_fp,
    ];
    let run = alice.cli(&forge, &none, &args).await;
    assert!(run.success, "{run:?}");
    let alice_fp = alice.fingerprint(&url);
    bob.team_cli(
        &forge,
        &url,
        &["roster", "add", "alice", "--key", &alice_fp],
    )
    .await;
    alice.team_cli(&forge, &url, &["sync"]).await;

    let said =
        "The export waits on each invoice.\nRetry three times with a doubling wait, then fail.";
    let server = MockNvidia::start(vec![answer(said), answer(said)]).await;
    let cfg = alice.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", ALICE_TOKEN),
    ];

    // ---- off (the default): nothing is built, by any verb
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    web.turn("why does the export time out").await;
    let (said, error, note) = web
        .command("note", "Retry three times before failing the export")
        .await;
    assert!(!error, "{said}");
    let id = note["id"].as_str().unwrap().to_owned();
    for args in [
        format!("share note {id}"),
        format!("share note {id} --yes 0000000000000000"),
        "share turn 1".to_owned(),
        "share turn 1 --from 1 --to 1 --text why".to_owned(),
    ] {
        let (said, error, _) = web.command("team", &args).await;
        assert!(error && said == SHARING_OFF, "{args}: {said}");
    }
    let (status, _, data) = web.command("team", "").await;
    assert!(status.contains("chat sharing: off"), "{status}");
    assert_eq!(data["chats_share"], "off");
    web.child.kill().await.unwrap();

    // ---- `[A11]`: the key from any layer but alice's own file changes nothing
    let mut loud = cfg.clone();
    loud["team"]["chats"] = json!({"share": "excerpts"});
    let file = tmp.path().join("other-config.jsonc");
    std::fs::write(
        &file,
        json!({"team": {"chats": {"share": "excerpts"}}}).to_string(),
    )
    .unwrap();
    std::fs::write(
        alice.p.dir.join("hae.jsonc"),
        json!({"team": {"chats": {"share": "excerpts"}}}).to_string(),
    )
    .unwrap();
    let file = file.display().to_string();
    let with_file: [(&str, &str); 3] = [env[0], env[1], ("HAE_CONFIG", &file)];
    let mut web = Served::start(&alice.p, &loud, &with_file).await;
    let (said, error, _) = web.command("team", &format!("share note {id}")).await;
    assert!(error && said == SHARING_OFF, "{said}");
    web.child.kill().await.unwrap();
    std::fs::remove_file(alice.p.dir.join("hae.jsonc")).unwrap();

    // ---- notes, in alice's own config file
    user_config(&alice.p, &json!({"team": {"chats": {"share": "notes"}}}));
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    let (status, _, _) = web.command("team", "").await;
    assert!(status.contains("chat sharing: notes"), "{status}");
    let (view, error, data) = web.command("team", &format!("share note {id}")).await;
    assert!(!error, "{view}");
    assert!(view.contains("Everyone who can read"), "{view}");
    assert!(
        view.contains("stays in that repository's history"),
        "{view}"
    );
    let piece = &data["piece"];
    assert_eq!(piece["text"], "Retry three times before failing the export");
    assert_eq!(piece["kind"], "note");
    assert_eq!(piece["session"]["title"], "", "her record is not published");
    assert!(piece["session"].get("ref").is_none(), "{piece}");
    assert_eq!(piece["about"], json!([]));
    let session = note["session"].as_str().unwrap();
    assert!(!data.to_string().contains(session), "no session id: {data}");
    let hash = data["hash"].as_str().unwrap().to_owned();
    // a level-3 gesture at level 2
    let (said, error, _) = web.command("team", "share turn 1").await;
    assert!(
        error && (said == EXCERPTS_OFF || said.contains("Notes and excerpts")),
        "{said}"
    );
    // `[A14]` rule 3: a confirm names the bytes it was shown
    let (said, error, _) = web
        .command("team", &format!("share note {id} --yes 0000000000000000"))
        .await;
    assert!(error && said.contains("changed since"), "{said}");
    let (said, error, data) = web
        .command("team", &format!("share note {id} --yes {hash}"))
        .await;
    assert!(!error && said.contains("shared piece"), "{said}");
    let piece_id = data["id"].as_str().unwrap().to_owned();
    // T65-002: the same confirm sent again is the same piece, pushed once
    let (said, error, data) = web
        .command("team", &format!("share note {id} --yes {hash}"))
        .await;
    assert!(!error, "{said}");
    assert_eq!(data["id"], piece_id.as_str(), "{said}");
    web.child.kill().await.unwrap();

    // ---- bob's map: alice's confirmed words, nothing withheld
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let pieces = count_files(&bob.team(&url).clone_dir().join("people/alice/chat"));
    assert_eq!(pieces, 1, "the repeated confirm pushed no second piece");
    let key = hae_team::build::piece_key(&piece_id);
    let node = bob.store(&url).node(&key).unwrap().expect("the piece");
    assert_eq!(node.text, "Retry three times before failing the export");
    assert_eq!(node.author.as_deref(), Some("acct:github.com/alice"));
    assert_eq!(node.trust, hae_knowledge::Trust::Confirmed);

    // ---- excerpts: as this build's switch says
    user_config(&alice.p, &json!({"team": {"chats": {"share": "excerpts"}}}));
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    web.turn("why does the export time out").await;
    let (said, error, data) = web.command("team", "share turn 1 --from 3 --to 3").await;
    if EXCERPTS_IN_THIS_BUILD {
        assert!(!error, "{said}");
        assert_eq!(data["piece"]["kind"], "excerpt");
        assert_eq!(
            data["piece"]["text"],
            "Retry three times with a doubling wait, then fail."
        );
    } else {
        assert!(error && said == EXCERPTS_OFF, "{said}");
    }
    // ---- `[A16]` withdraw: off bob's map at his next sync
    let (said, error, _) = web.command("team", &format!("withdraw {piece_id}")).await;
    assert!(!error, "{said}");
    web.child.kill().await.unwrap();
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let gone = bob.store(&url).node(&key).unwrap();
    assert!(gone.is_none_or(|n| !n.live()), "withdrawn");
}

/// `.json` files under `dir`, at any depth.
fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .fold(0, |n, e| {
            n + if e.file_type().unwrap().is_dir() {
                count_files(&e.path())
            } else {
                usize::from(e.path().extension().is_some_and(|x| x == "json"))
            }
        })
}

// ------------------------------------------------------------- CH6: forget a shared chat, two homes

/// Every regular file under `root` whose bytes (lower-cased) hold `word`, never through a link.
fn holding(root: &Path, word: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let (path, kind) = (e.path(), e.file_type().unwrap());
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file()
                && let Ok(bytes) = std::fs::read(&path)
                && bytes
                    .to_ascii_lowercase()
                    .windows(word.len())
                    .any(|w| w == word.as_bytes())
            {
                out.push(path);
            }
        }
    }
    out
}

/// CHATS-IN-ONTOLOGY.md §9.4 across two homes (CH7's notes leave it for after CH8): alice shares
/// a note of a chat whose record is published, bob syncs and has it; alice forgets the chat; at
/// bob's next sync the piece and the record are withdrawn from his map. Then the planted words
/// (one in the prompt, one in the answer, one in the note) are in neither home, except where
/// forget's ask says it cannot reach: the team repository's history and every clone of it.
#[tokio::test(flavor = "multi_thread")]
async fn forgetting_a_shared_chat_withdraws_its_piece_from_a_teammate() {
    const PROMPT: &str = "zorbluxprompt";
    const ANSWER: &str = "quexanswerword";
    const NOTE: &str = "vaxnoteword";
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "main-work");
    let alice = Person::new("alice", ALICE_TOKEN, "main-work");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = (bob.cli(
        &forge,
        &none,
        &["team", "init", &url, "--as", "github.com/bob"],
    ))
    .await;
    assert!(run.success, "{run:?}");
    let lead_fp = bob.fingerprint(&url);
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    let args = [
        "team",
        "join",
        &url,
        "--as",
        "github.com/alice",
        "--name",
        "Alice",
        "--lead-key",
        &lead_fp,
    ];
    let run = alice.cli(&forge, &none, &args).await;
    assert!(run.success, "{run:?}");
    let alice_fp = alice.fingerprint(&url);
    bob.team_cli(
        &forge,
        &url,
        &["roster", "add", "alice", "--key", &alice_fp],
    )
    .await;
    alice.team_cli(&forge, &url, &["sync"]).await;

    let server = MockNvidia::start(vec![answer(&format!("Retry with {ANSWER}, then fail."))]).await;
    let cfg = alice.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", ALICE_TOKEN),
    ];
    user_config(&alice.p, &json!({"team": {"chats": {"share": "notes"}}}));

    // ---- the chat, its note, its record published (so the piece names the chat)
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    web.turn(&format!("why does {PROMPT} time out")).await;
    let (said, error, note) = web
        .command("note", &format!("Retry with {NOTE} before failing"))
        .await;
    assert!(!error, "{said}");
    let (id, chat) = (
        note["id"].as_str().unwrap().to_owned(),
        note["session"].as_str().unwrap().to_owned(),
    );
    web.child.kill().await.unwrap();
    let record = packet_of(&alice, &url, &chat);
    alice_publish(&alice, &url, &record);
    alice.team_cli(&forge, &url, &["sync"]).await;
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    let (view, error, data) = web.command("team", &format!("share note {id}")).await;
    assert!(!error, "{view}");
    assert!(data["piece"]["session"]["ref"].is_string(), "{data}");
    let hash = data["hash"].as_str().unwrap().to_owned();
    let (said, error, data) = web
        .command("team", &format!("share note {id} --yes {hash}"))
        .await;
    assert!(!error, "{said}");
    let piece = data["id"].as_str().unwrap().to_owned();
    // (a) the chat says a piece of it is shared
    let (list, _, data) = web.command("knowledge", "chats --json").await;
    let row = (data["chats"].as_array().unwrap().iter())
        .find(|r| r["session"]["key"] == format!("ses:{chat}"))
        .unwrap_or_else(|| panic!("{list}"))
        .clone();
    assert_eq!(row["shared"], 1, "{list}");
    web.child.kill().await.unwrap();

    // ---- bob has the piece and the record
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let key = hae_team::build::piece_key(&piece);
    let row = bob
        .store(&url)
        .node(&key)
        .unwrap()
        .expect("the piece on bob's map");
    assert!(row.live() && row.text.contains(NOTE), "{row:?}");
    let session_row = format!("ses:{}", record.session.reference);
    assert!(
        bob.store(&url)
            .node(&session_row)
            .unwrap()
            .is_some_and(|n| n.live())
    );

    // ---- alice forgets the chat (another chat is the open one)
    let mut web = Served::start(&alice.p, &cfg, &env).await;
    let (ask, error, data) = web.command("knowledge", &format!("forget {chat}")).await;
    assert!(!error, "{ask}");
    assert_eq!(data["forget"]["shared"], json!([record.id, piece]), "{ask}");
    let (done, error, _) = web
        .command("knowledge", &format!("forget {chat} --notes --yes"))
        .await;
    assert!(!error, "{done}");
    assert!(done.contains("2 shared items withdrawn"), "{done}");
    web.child.kill().await.unwrap();

    // ---- bob's next sync withdraws both
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let store = bob.store(&url);
    assert!(
        store.node(&key).unwrap().is_none_or(|n| !n.live()),
        "the piece is withdrawn"
    );
    assert!(
        store.node(&session_row).unwrap().is_none_or(|n| !n.live()),
        "the record too"
    );
    drop(store);

    // ---- the planted words, in neither home but the team repository's history and its clones
    let reach = |p: &Path| {
        let s = p.to_string_lossy();
        !(s.contains("/team/") && s.contains("/repo/"))
    };
    for (who, home) in [("alice", alice.p.home.path()), ("bob", bob.p.home.path())] {
        for word in [PROMPT, ANSWER, NOTE] {
            let found: Vec<PathBuf> = holding(home, word)
                .into_iter()
                .filter(|p| reach(p))
                .collect();
            assert!(found.is_empty(), "{who}: {word} is still in {found:?}");
        }
    }
    // what forget says it cannot reach holds the shared words only, never the chat's own
    let history = git(&bare, &["log", "-p", "--all"]).to_ascii_lowercase();
    assert!(history.contains(NOTE), "the team history keeps the piece");
    for word in [PROMPT, ANSWER] {
        assert!(!history.contains(word), "{word} never left alice's machine");
    }
}

// ------------------------------------------------------------------------ T78-001

/// T78-001, the owner's path: the scope is a user account, the team is made with `hae team init`
/// from the shell, the session runs in one of that account's repositories in `hae serve` under
/// the isolation as shipped. A card made with `/card new` is on the board at once, and the
/// account's repositories are the team's.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_card_of_a_user_accounts_team_is_on_the_board() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = "https://github.com/alice/team-knowledge.git";
    let forge = FakeForge::start().await;
    forge.with(|s| {
        for (id, name) in [(901, "team-knowledge"), (902, "billing"), (903, "site")] {
            s.repos.insert(
                format!("alice/{name}"),
                json!({"id": id, "name": name, "full_name": format!("alice/{name}"),
                       "owner": {"login": "alice", "type": "User"},
                       "default_branch": "main", "has_issues": true, "size": 1}),
            );
            s.issues.insert(format!("alice/{name}"), Vec::new());
        }
        s.roles.insert(
            ("alice/team-knowledge".into(), "alice".into()),
            "admin".into(),
        );
    });
    let alice = Person::new("alice", ALICE_TOKEN, "work");
    git(
        &alice.p.dir,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/alice/billing.git",
        ],
    );
    std::fs::write(
        alice.p.home.path().join(".gitconfig"),
        // Closed proxy: a missed `insteadOf` must never reach github.com (T59-008).
        format!(
            "[http]\n\tproxy = http://127.0.0.1:9\n[url \"file://{}\"]\n\tinsteadOf = {url}\n",
            bare.display()
        ),
    )
    .unwrap();
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}},
                      "knowledge": {"model": {"mode": "off"}}});
    let run = alice
        .cli(
            &forge,
            &none,
            &["team", "init", url, "--as", "github.com/alice"],
        )
        .await;
    assert!(run.success, "{run:?}");
    let public = alice.public(url);
    forge.with(|s| {
        s.signing_keys.insert(
            "alice".into(),
            vec![
                json!({"id": 1, "title": "hae", "created_at": "2026-12-18T00:00:00Z",
                        "key": public}),
            ],
        );
    });
    // the config line, in the user's own config file
    let mut config = none.clone();
    config["team"] = json!({"repository": url});
    user_config(&alice.p, &config);
    let forge_url = forge.url();
    let mut env = vec![
        ("HAE_FORGE_TEST_URL", forge_url.as_str()),
        ("E2E_FORGE_PAT", ALICE_TOKEN),
    ];
    let isolation = std::env::var("HAE_ISOLATION").unwrap_or_default();
    if !isolation.is_empty() {
        env.push(("HAE_ISOLATION", &isolation));
    }
    let mut s = Served::start(&alice.p, &json!({}), &env).await;
    let (text, error, _) = s.command("team", "sync").await;
    assert!(!error, "{text}");
    for _ in 0..600 {
        let (text, error, status) = s.command("team", "").await;
        assert!(!error, "{text}");
        if !status["last_sync"].is_null() && status["syncing"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let (text, error, shown) = s.command("card", "new Ship the landing page").await;
    assert!(!error, "{text}");
    let hash = shown["hash"].as_str().unwrap().to_owned();
    let (text, error, made) = s
        .command("card", &format!("new Ship the landing page --yes {hash}"))
        .await;
    assert!(!error, "{text}");
    let card = made["card"].as_str().unwrap().to_owned();
    let (text, error, board) = s.command("kanban", "").await;
    assert!(!error, "{text}");
    assert!(
        lane_of(&board, &card).is_some(),
        "the new card is not on the board: {board}"
    );
    let (_, _, status) = s.command("team", "").await;
    assert_eq!(
        status["repositories"],
        json!([
            "repo:github.com/alice/billing",
            "repo:github.com/alice/site",
            "repo:github.com/alice/team-knowledge"
        ]),
        "{status}"
    );
    let _ = s.child.kill().await;
}

fn lane_of(board: &Value, card: &str) -> Option<String> {
    (board["lanes"].as_array()?.iter())
        .find(|l| {
            l["cards"]
                .as_array()
                .is_some_and(|c| c.iter().any(|c| c["key"] == card))
        })
        .map(|l| l["lane"].as_str().unwrap_or_default().to_owned())
}

/// T93-002: the board's writes (`/card pin`, New card) and its read answer while a turn runs.
#[tokio::test(flavor = "multi_thread")]
async fn the_board_takes_a_move_while_a_turn_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "main-work");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = bob
        .cli(
            &forge,
            &none,
            &["team", "init", &url, "--as", "github.com/bob"],
        )
        .await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let server = MockNvidia::start(vec![Reply::Stall(vec![text("working on it")])]).await;
    let cfg = bob.config(
        &url,
        config(
            &server,
            json!({"provider": {"stream_idle_timeout_ms": 300_000}}),
        ),
    );
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    let new_card = async |web: &mut Served, title: &str| {
        let (text, error, shown) = web.command("card", &format!("new {title}")).await;
        assert!(!error, "{text}");
        let hash = shown["hash"].as_str().unwrap().to_owned();
        let (text, error, made) = web
            .command("card", &format!("new {title} --yes {hash}"))
            .await;
        assert!(!error, "{text}");
        made["card"].as_str().unwrap().to_owned()
    };
    let card = new_card(&mut web, "Ship the landing page").await;
    for (name, args) in [
        ("card", format!("pin {card} next")),
        ("kanban", String::new()),
    ] {
        let at = std::time::Instant::now();
        let (text, error, _) = web.command(name, &args).await;
        assert!(!error, "{text}");
        eprintln!("idle /{name}: {:?}", at.elapsed());
    }

    web.op(json!({"type": "user_input", "text": "work for a long time"}))
        .await;
    web.until("text_delta", |v| event_type(v) == "text_delta")
        .await;
    let lane_of = |board: &Value, key: &str| {
        board["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| {
                l["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["key"] == key)
            })
            .map(|l| l["lane"].as_str().unwrap().to_owned())
    };
    let at = std::time::Instant::now();
    // Before the fix this answered when the turn ended (the mock holds it for two minutes).
    let (text, error, _) = tokio::time::timeout(
        Duration::from_secs(20),
        web.command("card", &format!("pin {card} doing")),
    )
    .await
    .expect("/card pin answers while the turn runs");
    assert!(!error, "{text}");
    eprintln!("turn running /card pin: {:?}", at.elapsed());
    let (_, _, board) = web.command("kanban", "").await;
    assert_eq!(lane_of(&board, &card).as_deref(), Some("doing"), "{board}");
    let second = new_card(&mut web, "Write the release notes").await;
    let (_, _, board) = web.command("kanban", "").await;
    assert!(lane_of(&board, &second).is_some(), "{board}");

    // A push the repository refuses is a refusal, not a pin.
    std::fs::rename(&bare, tmp.path().join("gone.git")).unwrap();
    let (text, error, _) = web.command("card", &format!("pin {card} review")).await;
    assert!(error && text.contains("not done"), "{text}");
}

/// T93-003: every other write of the Team place answers while a turn runs, and a sync ends and
/// says so during it. This chat's own work record is not published half done.
#[tokio::test(flavor = "multi_thread")]
async fn the_team_place_answers_while_a_turn_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = bob
        .cli(
            &forge,
            &none,
            &["team", "init", &url, "--as", "github.com/bob"],
        )
        .await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let server = MockNvidia::start(vec![
        write_call(&bob.p, "src/backoff.rs", "pub fn delay() {}\n"),
        answer("Retries now use the backoff helper."),
        Reply::Stall(vec![text("working on it")]),
    ])
    .await;
    let cfg = bob.config(
        &url,
        config(
            &server,
            json!({"provider": {"stream_idle_timeout_ms": 300_000}}),
        ),
    );
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    web.turn("make the webhook retries use the backoff helper")
        .await;
    let (text, error, _) = web
        .command("note", "Retry three times before failing the export")
        .await;
    assert!(!error, "{text}");
    let (_, _, notes) = web.command("note", "").await;
    let note = notes["notes"][0]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{notes}"))
        .to_owned();
    // the first chat ends: its work record waits for the person
    web.op(json!({"type": "new_session"})).await;
    let mut pending = false;
    for _ in 0..40 {
        let (_, _, data) = web.command("team", "").await;
        pending = data["pending_publish"]
            .as_array()
            .is_some_and(|p| !p.is_empty());
        if pending {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(pending, "a pending publish after the session end");
    web.op(json!({"type": "user_input", "text": "work for a long time"}))
        .await;
    web.until("text_delta", |v| event_type(v) == "text_delta")
        .await;

    // Before the fix each of these answered when the turn ended (the mock holds it).
    let run = async |web: &mut Served, name: &str, args: &str| {
        let at = std::time::Instant::now();
        let reply = tokio::time::timeout(Duration::from_secs(20), web.command(name, args))
            .await
            .unwrap_or_else(|_| panic!("/{name} {args} answers while the turn runs"));
        eprintln!("turn running /{name} {args}: {:?}", at.elapsed());
        reply
    };
    let ok = async |web: &mut Served, name: &str, args: &str| {
        let (text, error, data) = run(web, name, args).await;
        assert!(!error, "/{name} {args}: {text}");
        (text, data)
    };

    // Sync: the reply, and then its end, both while the turn runs.
    web.op(json!({"type": "command", "name": "team", "args": "sync"}))
        .await;
    let (mut replied, mut synced) = (false, false);
    tokio::time::timeout(Duration::from_secs(20), async {
        while !(replied && synced) {
            let v = web.next().await;
            replied |= event_type(&v) == "command_reply";
            synced |= event_type(&v) == "team_updated" && v["params"]["event"]["syncing"] == false;
            assert_ne!(event_type(&v), "turn_finished");
        }
    })
    .await
    .expect("/team sync runs while the turn runs");

    // The ended chat's record publishes; this chat's is not finished.
    ok(&mut web, "team", "publish --view").await;
    let (published, _) = ok(&mut web, "team", "publish").await;
    assert!(published.starts_with("published "), "{published}");
    let packet = published.split_whitespace().nth(1).unwrap().to_owned();
    let (text, error, _) = run(&mut web, "team", "publish").await;
    assert!(
        error && text.contains("when the agent has finished"),
        "{text}"
    );
    // T133-004: nor with a view's hash.
    let (text, error, _) = run(&mut web, "team", "publish --yes 000000000000").await;
    assert!(
        error && text.contains("when the agent has finished"),
        "{text}"
    );

    ok(&mut web, "team", &format!("withdraw {packet}")).await;
    ok(&mut web, "team", "distrust acct:github.com/mallory").await;
    ok(&mut web, "team", "trust acct:github.com/mallory").await;
    ok(&mut web, "team", "triage").await;
    ok(&mut web, "team", "triage --evaluate").await;
    // nothing is left to triage: the engine's own refusal, at once
    for args in [
        format!("triage confirm {BILLING} chore-webhooks {CARD4}"),
        format!("triage none {BILLING} chore-webhooks"),
    ] {
        let (text, error, _) = run(&mut web, "team", &args).await;
        assert!(error && !text.is_empty(), "{args}: {text}");
    }

    ok(&mut web, "directive", "new Ship it | Small changes.").await;
    let (_, status) = ok(&mut web, "team", "").await;
    let id = status["directives"][0]["key"]
        .as_str()
        .unwrap_or_else(|| panic!("{status}"))
        .trim_start_matches("directive:")
        .to_owned();
    for verb in ["show", "mute", "unmute", "allow"] {
        ok(&mut web, "team", &format!("{verb} {id}")).await;
    }

    ok(&mut web, "ontology", "new Webhooks -- delivery").await;
    ok(&mut web, "ontology", "new Billing").await;
    ok(&mut web, "ontology", "rename webhooks Outgoing hooks").await;
    // T107-004: its old name is said, and a lead takes it away
    let (text, _) = ok(&mut web, "ontology", "").await;
    assert!(text.contains("also Webhooks"), "{text}");
    ok(&mut web, "ontology", "unalias webhooks webhooks").await;
    let (text, view) = ok(&mut web, "ontology", "").await;
    assert!(!text.contains("also Webhooks"), "{text}");
    assert_eq!(view["concepts"][0]["aliases"], json!([]), "{view}");
    ok(&mut web, "ontology", "lock billing").await;
    ok(&mut web, "ontology", "unlock billing").await;
    ok(&mut web, "ontology", "propose Retries").await;
    let (_, view) = ok(&mut web, "ontology", "").await;
    let proposal = view["proposals"][0]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{view}"))
        .to_owned();
    ok(&mut web, "ontology", &format!("accept {proposal}")).await;
    ok(&mut web, "ontology", "retire billing").await;

    // this chat is not in the store before its first turn ends: an answer either way, at once
    run(&mut web, "card", "4").await;
    ok(&mut web, "card", "").await;
    ok(&mut web, "card", "comment 4 looks good").await;
    ok(&mut web, "card", "close 4").await;
    let from = format!("new --from {note}");
    let (_, shown) = ok(&mut web, "card", &from).await;
    let hash = shown["hash"].as_str().unwrap().to_owned();
    let (text, _) = ok(&mut web, "card", &format!("{from} --yes {hash}")).await;
    assert!(text.contains("from note"), "{text}");
    ok(&mut web, "kanban", "").await;
    // the start page's verbs, here with a team already open: its refusal, at once
    for args in ["start file:///nowhere --plan", "people --forge"] {
        let (text, error, _) = run(&mut web, "team", args).await;
        assert!(!text.is_empty(), "{args}: {error}");
    }
}

/// T93-004: a team remote that refuses every push. A write that stored nothing is a refusal that
/// says so; a packet, which is kept, is reported as waiting and goes with the next sync.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_push_is_never_reported_as_done() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let run = bob
        .cli(
            &forge,
            &none,
            &["team", "init", &url, "--as", "github.com/bob"],
        )
        .await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let server = MockNvidia::start(vec![
        write_call(&bob.p, "src/backoff.rs", "pub fn delay() {}\n"),
        answer("Done."),
        write_call(
            &bob.p,
            "src/backoff.rs",
            "pub fn delay() {}\npub fn jitter() {}\n",
        ),
        answer("Done."),
        write_call(&bob.p, "src/other.rs", "pub fn other() {}\n"),
        answer("Done."),
    ])
    .await;
    let cfg = bob.config(&url, config(&server, json!({})));
    user_config(&bob.p, &json!({"team": {"chats": {"share": "notes"}}}));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    let ended_chat = async |web: &mut Served, prompt: &str| {
        web.turn(prompt).await;
        web.op(json!({"type": "new_session"})).await;
        for _ in 0..40 {
            let (_, _, data) = web.command("team", "").await;
            if data["pending_publish"]
                .as_array()
                .is_some_and(|p| !p.is_empty())
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        panic!("no pending publish after the session end");
    };
    let ok = async |web: &mut Served, name: &str, args: &str| {
        let (text, error, data) = web.command(name, args).await;
        assert!(!error, "/{name} {args}: {text}");
        (text, data)
    };
    // What a publish pushed reaches this machine's team store at the next sync.
    let synced = async |web: &mut Served, sessions: u64| {
        ok(web, "team", "sync").await;
        for _ in 0..100 {
            let (_, status) = ok(web, "team", "").await;
            if status["syncing"] == false && !status["last_sync"].is_null() {
                let store = bob.store(&url);
                let kinds = [hae_knowledge::NodeKind::Session];
                if hae_team::kanban::nodes_of(&store, &kinds).unwrap().len() as u64 >= sessions {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the sync did not bring {sessions} sessions");
    };
    // card #4 from the forge; this chat is on its branch, so its record anchors the card
    ok(&mut web, "team", "sync").await;
    for _ in 0..100 {
        let (_, board) = ok(&mut web, "kanban", "").await;
        if lane_of(&board, CARD4).is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    ended_chat(&mut web, "add a backoff helper").await;
    let (published, _) = ok(&mut web, "team", "publish").await;
    let packet = published.split_whitespace().nth(1).unwrap().to_owned();
    synced(&mut web, 1).await;
    ok(&mut web, "ontology", "new Webhooks").await;
    ok(&mut web, "ontology", "new Billing").await;
    ok(&mut web, "ontology", "propose Retries").await;
    ok(&mut web, "directive", "new Ship it | Small changes.").await;
    let (_, shown) = ok(&mut web, "card", "new Retry the webhooks").await;
    let hash = shown["hash"].as_str().unwrap().to_owned();
    let (_, made) = ok(
        &mut web,
        "card",
        &format!("new Retry the webhooks --yes {hash}"),
    )
    .await;
    let card = made["card"].as_str().unwrap().to_owned();
    ok(&mut web, "note", "Retry three times").await;
    let (_, notes) = ok(&mut web, "note", "").await;
    let note = notes["notes"][0]["id"].as_str().unwrap().to_owned();
    // a branch that names no card: its session waits in triage
    git(&bob.p.dir, &["checkout", "-q", "-b", "chore-webhooks"]);
    ended_chat(&mut web, "tune the retry delay").await;
    ok(&mut web, "team", "publish").await;
    synced(&mut web, 2).await;
    let (_, triage) = ok(&mut web, "team", "triage").await;
    assert_eq!(triage["groups"][0]["branch"], "chore-webhooks", "{triage}");
    // and one more record, still waiting for its publish
    ended_chat(&mut web, "and something else").await;
    let (_, share) = ok(&mut web, "team", &format!("share note {note}")).await;
    let share_hash = share["hash"].as_str().unwrap().to_owned();
    let (_, new_card) = ok(&mut web, "card", "new Another").await;
    let card_hash = new_card["hash"].as_str().unwrap().to_owned();
    let (_, view) = ok(&mut web, "ontology", "").await;
    let proposal = view["proposals"][0]["id"].as_str().unwrap().to_owned();
    let directives = |status: &Value| status["directives"].as_array().unwrap().len();
    let (_, before) = ok(&mut web, "team", "").await;

    let hook = bare.join("hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    hae_testkit::write_program(&hook, "#!/bin/sh\necho closed for the day >&2\nexit 1\n").unwrap();
    let head = git(&bare, &["rev-parse", "main"]);

    let mut wrong = Vec::new();
    for (name, args) in [
        ("directive", "new Second | More.".to_owned()),
        ("ontology", "new Exports".to_owned()),
        ("ontology", "rename webhooks Hooks".to_owned()),
        ("ontology", "lock billing".to_owned()),
        ("ontology", "propose Timeouts".to_owned()),
        ("ontology", format!("accept {proposal}")),
        ("ontology", format!("reject {proposal}")),
        ("ontology", "merge webhooks into billing".to_owned()),
        ("ontology", "retire billing".to_owned()),
        ("ontology", "approve retries".to_owned()),
        (
            "team",
            format!("triage confirm {BILLING} chore-webhooks {card}"),
        ),
        ("team", format!("triage none {BILLING} chore-webhooks")),
        ("team", format!("withdraw {packet}")),
        ("team", format!("share note {note} --yes {share_hash}")),
        ("card", format!("pin {card} doing")),
        ("card", format!("new Another --yes {card_hash}")),
    ] {
        let (text, error, _) = web.command(name, &args).await;
        eprintln!("refused push /{name} {args}: error={error} {text}");
        if !(error && text.contains("not done") && text.contains("nothing was changed")) {
            wrong.push(format!("/{name} {args}: {text}"));
        }
    }
    assert_eq!(git(&bare, &["rev-parse", "main"]), head);
    assert!(wrong.is_empty(), "shown as done:\n{}", wrong.join("\n"));

    // a packet is kept: said, counted as waiting and not as published
    let (text, error, _) = web.command("team", "publish").await;
    eprintln!("refused push /team publish: error={error} {text}");
    assert!(
        !error && text.contains("not published yet") && text.contains("next sync"),
        "{text}"
    );
    let (_, after) = ok(&mut web, "team", "").await;
    assert_eq!(after["outbox"], 1, "{after}");
    assert_eq!(after["packets_published"], before["packets_published"]);
    assert_eq!(directives(&after), directives(&before), "{after}");

    // the same from the command line, which keeps its packet too
    let (_, chats) = ok(&mut web, "knowledge", "chats --json").await;
    let chat = (chats["chats"].as_array().unwrap().iter())
        .filter_map(|c| c["session"]["key"].as_str()?.strip_prefix("ses:"))
        .next_back()
        .unwrap_or_else(|| panic!("{chats}"))
        .to_owned();
    let run = bob
        .cli(
            &forge,
            &cfg,
            &["team", "publish", "--session", &chat, "--yes"],
        )
        .await;
    assert!(run.stdout.contains("not published yet"), "{run:?}");
    // a forge write is not sent when the reply leaves, and does not say it was
    let (said, _) = ok(&mut web, "card", "comment 4 looks good").await;
    assert!(said.contains("sending to the forge"), "{said}");

    std::fs::remove_file(&hook).unwrap();
    ok(&mut web, "team", "sync").await;
    for _ in 0..100 {
        let (_, status) = ok(&mut web, "team", "").await;
        if status["outbox"] == 0 {
            // Four were published, two of them of one chat: it has one record (T106-001).
            assert_eq!(status["packets_published"], 3, "{status}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the kept packet was not sent by the next sync");
}

/// A home folder with a source file in it, as the folder `hae` is started in.
fn home_project() -> Project {
    let mut p = Project::new();
    p.dir = p.home.path().canonicalize().unwrap();
    p.write("src/retry.rs", "pub fn retry() {}\n");
    p
}

/// SIDEBAR.md D10 (T146-007): the page of `hae serve` started in the home has a chat with no folder,
/// which has no knowledge core: nothing is walked and no store is made.
#[tokio::test(flavor = "multi_thread")]
async fn a_home_folder_is_served_without_a_walk() {
    let p = home_project();
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let mut s = Served::start(&p, &config(&server, json!({})), &[]).await;
    assert!(!s.slot.is_empty(), "{:?}", s.events);
    s.turn("hello").await;
    let (text, is_error, _) = s.command("knowledge", "").await;
    assert!(is_error, "{text}");
    assert_eq!(text, "/knowledge: this chat has no folder");
    let store = p.home.path().join("data/hae/knowledge");
    assert!(!store.exists(), "a store was made: {}", store.display());
}

/// T94-001, D12: over `--stdio` the home is the project as before: the core is on, it is said at once
/// and the home's files are never walked.
#[tokio::test(flavor = "multi_thread")]
async fn a_home_folder_over_stdio_is_the_project_and_is_not_walked() {
    let p = home_project();
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let mut child = serve(&p, &config(&server, json!({})), &[], true);
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut seen: Vec<Value> = Vec::new();
    macro_rules! send {
        ($id:expr, $method:expr, $params:expr) => {
            let line = json!({"jsonrpc": "2.0", "id": $id, "method": $method, "params": $params});
            stdin
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        };
    }
    macro_rules! until {
        ($what:expr, $pred:expr) => {
            within($what, async {
                loop {
                    let line = lines.next_line().await.unwrap().expect("the server ended");
                    let v: Value = serde_json::from_str(&line).unwrap();
                    seen.push(v.clone());
                    if $pred(&v) {
                        break v;
                    }
                }
            })
            .await
        };
    }
    send!(
        1,
        "initialize",
        json!({"wire": 1, "client": {"name": "e2e", "version": "1"},
               "capabilities": {"interactive": true}})
    );
    until!("initialize", |v: &Value| v["id"] == 1);
    send!(2, "session/open", json!({}));
    let opened = until!("session/open", |v: &Value| v["id"] == 2);
    let slot = opened["result"]["slot"].clone();
    assert!(slot.is_string(), "{opened}");
    // A turn settles the start build before the map is read.
    let op = json!({"type": "user_input", "text": "hello"});
    send!(3, "session/op", json!({"slot": slot, "op": op}));
    until!("the turn's end", |v: &Value| event_type(v)
        == "turn_finished");
    let op = json!({"type": "command", "name": "knowledge", "args": ""});
    send!(4, "session/op", json!({"slot": slot, "op": op}));
    let reply = until!("/knowledge", |v: &Value| event_type(v) == "command_reply");
    let e = &reply["params"]["event"];
    assert_ne!(e["is_error"], true, "{reply}");
    assert_eq!(e["data"]["map"]["files"], 0, "{reply}");
    let said = seen
        .iter()
        .any(|v| v.to_string().contains("is your home folder"));
    assert!(said, "{seen:?}");
}

/// T94-001: why a session did not open reaches the page, which used to get "engine exit".
#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_cannot_open_says_why() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let mut s = Served::start(&p, &config(&server, json!({})), &[]).await;
    // Written after the start: a new session reads the configuration again.
    user_config(&p, &json!({"default_agent": "nosuch"}));
    let opened = s.call("session/open", json!({})).await;
    let why = opened["error"]["message"].as_str().unwrap_or_default();
    assert!(why.contains("nosuch"), "{opened}");
}

/// T94-002: a headless run ends cleanly while the start sync still waits for a silent forge.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_ends_cleanly_while_the_team_sync_waits_for_the_forge() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "main-work");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let args = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &args).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    // The board knows issue 4: a write to a number it does not know is not kept (T102-005).
    bob.team_cli(&forge, &url, &["sync"]).await;

    // Accepted by the system's backlog, never answered.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let silent_url = format!("http://{}", silent.local_addr().unwrap());
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let env = [
        ("HAE_FORGE_TEST_URL", silent_url.as_str()),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let started = std::time::Instant::now();
    let run = hae_env(&bob.p, &cfg, &["run", "hello"], &env).await;
    assert!(run.success, "{run:?}");
    assert!(!run.stderr.contains("panicked"), "{run:?}");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );

    // A write the forge never answers is kept for the next sync when the run ends.
    let run = hae_env(&bob.p, &cfg, &["run", "/card close 4"], &env).await;
    assert!(run.success, "{run:?}");
    assert!(!run.stderr.contains("panicked"), "{run:?}");
    let kept: Vec<_> = std::fs::read_dir(bob.team(&url).outbox())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("forge-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?} {run:?}");
}

/// T99-001: what a person asks of a headless run is done, or said to be waiting, before it ends:
/// a comment, a close, a sync, the branch's card, a rebuild; and the sync from a shell sends the
/// writes kept for "the next sync".
#[tokio::test(flavor = "multi_thread")]
async fn a_headless_run_finishes_what_it_was_asked_before_it_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let args = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &args).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    let server = MockNvidia::start(vec![answer("done")]).await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let comments = || forge.with(|s| s.comments.iter().map(|c| c.2.clone()).collect::<Vec<_>>());
    let kept = || {
        std::fs::read_dir(bob.team(&url).outbox()).map_or(0, |d| {
            d.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("forge-"))
                .count()
        })
    };

    let run = bob.cli(&forge, &cfg, &["run", "/team sync"]).await;
    assert!(
        run.success && run.stdout.contains("synced the team"),
        "{run:?}"
    );
    let run = bob
        .cli(&forge, &cfg, &["run", "/card comment 4 looks  good"])
        .await;
    assert!(
        run.success && run.stdout.contains("comment #4: sent to the forge"),
        "{run:?}"
    );
    assert_eq!(comments(), ["looks  good"]);

    // no answer now: kept, and sent by the next sync
    forge.with(|s| s.throttle = Some((429, Some(60))));
    let run = bob.cli(&forge, &cfg, &["run", "/card close 4 fixed"]).await;
    assert!(
        run.success && run.stdout.contains("close #4: not sent yet"),
        "{run:?}"
    );
    assert_eq!((comments().len(), kept()), (1, 1));
    forge.with(|s| (s.throttle, s.remaining) = (None, 5_000));
    let sync = json_of(&bob.team_cli(&forge, &url, &["sync", "--json"]).await);
    assert_eq!(
        sync["forge_writes"],
        json!({"sent": 1, "waiting": 0, "refused": []}),
        "{sync}"
    );
    assert_eq!(comments(), ["looks  good", "fixed"]);
    assert_eq!(kept(), 0);

    // T102-005: refused for good (forbidden, no such issue): said with a failing exit, not kept
    forge.with(|s| s.forbid = Some("no".into()));
    let run = bob.cli(&forge, &cfg, &["run", "/card close 4 again"]).await;
    let refused = |run: &Run, why: &str| {
        !run.success && run.stderr.contains("the forge refused it") && run.stderr.contains(why)
    };
    assert!(refused(&run, "forbidden"), "{run:?}");
    forge.with(|s| s.forbid = None);
    let run = bob
        .cli(&forge, &cfg, &["run", "/card comment 999 hi"])
        .await;
    assert!(refused(&run, "acme/billing#999: \"hi\""), "{run:?}");
    assert_eq!((comments().len(), kept()), (2, 0));
    // one an older build kept is refused at the next sync, once
    let old = json!({"repo": BILLING, "number": 999, "kind": "comment", "text": "old"});
    let file = bob.team(&url).outbox().join("forge-1-999-00000001.json");
    std::fs::write(file, old.to_string()).unwrap();
    let run = bob.cli(&forge, &cfg, &["team", "sync"]).await;
    assert!(refused(&run, "not found"), "{run:?}");
    assert_eq!(kept(), 0);
    let run = bob.cli(&forge, &cfg, &["team", "sync"]).await;
    assert!(run.success, "{run:?}");

    // T106-002: dropped by a run with nobody at it: `hae team status` says so, the next sync
    // says it with its text and fails, once; `/team outbox` lists it until the person drops it
    let news = "comment acme/billing#999: \"unheard\": the forge refused it";
    let old = json!({"repo": BILLING, "number": 999, "kind": "comment", "text": "unheard"});
    let file = bob.team(&url).outbox().join("forge-2-999-00000002.json");
    std::fs::write(file, old.to_string()).unwrap();
    for _ in 0..10 {
        server.push(answer("hello"));
        let run = bob.cli(&forge, &cfg, &["run", "hello"]).await;
        assert!(run.success, "{run:?}");
        if kept() == 0 {
            break;
        }
    }
    assert_eq!(kept(), 0, "the run's own sync asked the forge");
    let run = bob.cli(&forge, &cfg, &["team", "status"]).await;
    assert!(run.stdout.contains(news), "{run:?}");
    let run = bob.cli(&forge, &cfg, &["team", "sync"]).await;
    assert!(!run.success && run.stderr.contains(news), "{run:?}");
    let run = bob.cli(&forge, &cfg, &["team", "sync"]).await;
    assert!(run.success && !run.stderr.contains(news), "{run:?}");
    let run = bob.cli(&forge, &cfg, &["run", "/team outbox"]).await;
    assert!(run.success && run.stdout.contains(news), "{run:?}");
    let run = (bob.cli(&forge, &cfg, &["run", "/team outbox drop all"])).await;
    assert!(run.success, "{run:?}");
    let run = bob.cli(&forge, &cfg, &["run", "/team outbox"]).await;
    assert!(!run.stdout.contains("unheard"), "{run:?}");

    // T102-008: the issue closes on the forge; a board whose rows are old reads it again
    let issue_4 = |s: &mut hae_fixture_forge::State| {
        let issue = (s.issues.get_mut("acme/billing").unwrap().iter_mut())
            .find(|i| i["number"] == 4)
            .unwrap();
        issue["state"] = "closed".into();
        issue["closed_at"] = "2099-01-01T00:00:00Z".into();
        issue["updated_at"] = "2099-01-01T00:00:00Z".into();
    };
    forge.with(issue_4);
    let run = bob.cli(&forge, &cfg, &["run", "/kanban"]).await;
    assert!(run.stdout.contains("the forge was read"), "{run:?}");
    {
        let store = bob.store(&url);
        let repo = store.node(BILLING).unwrap().unwrap();
        let mut extra = repo.extra.clone();
        extra["forge_polled_at"] = json!(now() - 600);
        let row = hae_knowledge::NewNode {
            key: repo.key,
            kind: repo.kind,
            label: repo.label,
            text: repo.text,
            origin: repo.origin,
            source: repo.source,
            confidence: repo.confidence,
            evidence: repo.evidence,
            valid_from: repo.valid_from,
            extra,
            trust: repo.trust,
            author: repo.author,
            packet: repo.packet,
        };
        let batch = hae_knowledge::Batch {
            nodes: vec![row],
            ..Default::default()
        };
        store.apply(batch, now()).unwrap();
    }
    let run = bob.cli(&forge, &cfg, &["run", "/kanban --json"]).await;
    let board: Value = serde_json::from_str(&run.stdout).unwrap_or_else(|e| panic!("{e}: {run:?}"));
    assert_eq!(lane_of(&board, CARD4).as_deref(), Some("done"), "{board}");
    assert!(board["cached_age"].as_u64().unwrap() < 60, "{board}");

    // a wrong form is still answered by its usage
    let run = bob.cli(&forge, &cfg, &["run", "/card comment 4"]).await;
    assert!(
        !run.success && run.stderr.contains("usage: /card"),
        "{run:?}"
    );

    // the branch names card #4: the headless turn's session is linked when the run ends
    let run = bob.cli(&forge, &cfg, &["run", "hello"]).await;
    assert!(run.success, "{run:?}");
    let run = bob.cli(&forge, &cfg, &["run", "-c", "/card"]).await;
    assert!(
        run.stdout
            .contains("linked by branch: card:github.com/acme/billing#4"),
        "{run:?}"
    );

    // T99-008: the link is taken back, and the branch does not make it again
    let run = bob
        .cli(&forge, &cfg, &["run", "-c", "/card unlink 9"])
        .await;
    assert!(
        !run.success && run.stderr.contains("not linked to"),
        "{run:?}"
    );
    let run = bob
        .cli(&forge, &cfg, &["run", "-c", "/card unlink 4"])
        .await;
    assert!(run.success, "{run:?}");
    server.push(answer("again"));
    let run = bob.cli(&forge, &cfg, &["run", "-c", "more"]).await;
    assert!(run.success, "{run:?}");
    let run = bob.cli(&forge, &cfg, &["run", "-c", "/card"]).await;
    assert!(run.stdout.contains("no card for this session"), "{run:?}");
    let run = bob.cli(&forge, &cfg, &["run", "-c", "/card 4"]).await;
    assert!(run.success, "{run:?}");
    let run = bob.cli(&forge, &cfg, &["run", "-c", "/card"]).await;
    assert!(
        run.stdout
            .contains("linked: card:github.com/acme/billing#4"),
        "{run:?}"
    );

    // T99-004, T99-009: `/team status` is `/team`; `--json` prints the data; a mistyped chat is named
    let run = bob.cli(&forge, &cfg, &["run", "/team status"]).await;
    assert!(run.success && run.stdout.contains("last sync"), "{run:?}");
    let run = bob.cli(&forge, &cfg, &["run", "/kanban --json"]).await;
    assert!(json_of(&run)["lanes"].is_array(), "{run:?}");
    let run = bob
        .cli(
            &forge,
            &cfg,
            &["team", "publish", "--session", "nope", "--view"],
        )
        .await;
    assert!(run.stdout.contains("no chat nope"), "{run:?}");

    let run = bob.cli(&forge, &cfg, &["run", "/knowledge rebuild"]).await;
    assert!(run.success && !run.stdout.contains("rebuilding"), "{run:?}");
}

// ------------------------------------------------------------------------ T98

/// T98-004, -005, -006, -007: the record of a session is its work. Built by the page and by the
/// shell alike: the commit made after the turn, the new file `created`, the one symbol the edit
/// was in, the card's title for a title, and neither a word of the prompt nor a trace of the file
/// outside the project; `--view` is readable JSON; and every screen says the same count at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_record_is_the_sessions_work() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let two = "pub fn alpha() -> u32 {\n    1\n}\n\npub fn beta() -> u32 {\n    2\n}\n";
    bob.p.write("src/two.rs", two);
    git(&bob.p.dir, &["add", "."]);
    git(&bob.p.dir, &["commit", "-q", "-m", "two"]);
    let outside = tmp.path().join("elsewhere.txt");
    std::fs::write(&outside, "elsewhere\n").unwrap();
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let init = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &init).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let card = bob
        .store(&url)
        .node(CARD4)
        .unwrap()
        .expect("mirrored")
        .label;
    // T109-003: a card nobody has a record of holds its author's words, so a pipe gets it framed.
    let piped = async |args: &[&str]| {
        let args = [&["knowledge"], args].concat();
        let run = bob.cli(&forge, &bob.config(&url, json!({})), &args).await;
        assert!(run.success, "{args:?}: {run:?}");
        run.stdout
    };
    for args in [
        &["open", CARD4][..],
        &["open", "--json", CARD4],
        &["more", BILLING, "in_repository", "--in"],
        &["find", "retry", "webhooks"],
        &["made", CARD4],
    ] {
        let out = piped(args).await;
        assert!(
            out.contains(&card) && out.contains(NOT_INSTRUCTIONS),
            "{args:?}: {out}"
        );
    }

    let file = |f: &str| bob.p.path(f).display().to_string();
    let server = MockNvidia::start(vec![
        calls(&[
            ("r1", "read", json!({"filePath": file("src/two.rs")})),
            ("r2", "read", json!({"filePath": outside.display().to_string()})),
        ]),
        calls(&[
            (
                "e1",
                "edit",
                json!({"filePath": file("src/two.rs"), "oldString": "    2\n", "newString": "    3\n"}),
            ),
            (
                "w1",
                "write",
                json!({"filePath": file("src/backoff.rs"), "content": "pub fn delay() {}\n"}),
            ),
        ]),
        answer("Done."),
    ])
    .await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    web.turn("my customer Zanzibar is furious, sort the retries")
        .await;
    // The person commits it after the turn, in their own shell.
    git(&bob.p.dir, &["add", "."]);
    git(&bob.p.dir, &["commit", "-q", "-m", "retries"]);
    let head = git(&bob.p.dir, &["rev-parse", "HEAD"]).trim().to_owned();

    let (view, error, data) = web.command("team", "publish --view").await;
    assert!(!error, "{view}");
    let record: Value = serde_json::from_str(&view).unwrap_or_else(|e| panic!("{e}: {view}"));
    assert!(view.lines().count() > 20, "{view}");
    // T133-004: the data is the record and the hash that `--yes` sends back.
    let mut data = data;
    let hash = data.as_object_mut().and_then(|d| d.remove("hash"));
    assert_eq!(hash.and_then(|h| h.as_str().map(str::len)), Some(12));
    assert_eq!(record, data);
    assert_eq!(record["commits"], json!([head]), "{view}");
    assert_eq!(record["repository"]["head"], head, "{view}");
    assert_eq!(record["session"]["title"], card, "{view}");
    assert_eq!(
        record["touched"],
        json!([
            {"path": "src/backoff.rs", "change": "created", "symbols": ["delay"]},
            {"path": "src/two.rs", "change": "edited", "symbols": ["beta"]},
        ]),
        "{view}"
    );
    for absent in ["Zanzibar", "furious", "outside", "elsewhere"] {
        assert!(!view.contains(absent), "{absent}: {view}");
    }

    // T102-004: another branch checked out and the map built again: the files are not in the
    // folder, and the chat's record is what it was.
    git(&bob.p.dir, &["checkout", "-q", "main"]);
    assert!(!bob.p.path("src/backoff.rs").exists());
    let config = bob.config(&url, json!({}));
    let run = bob.cli(&forge, &config, &["knowledge", "build"]).await;
    assert!(run.success, "{run:?}");
    let (elsewhere, error, _) = web.command("team", "publish --view").await;
    assert!(!error, "{elsewhere}");
    let elsewhere: Value = serde_json::from_str(&elsewhere).unwrap();
    assert_eq!(elsewhere["touched"], record["touched"]);
    // T109-002: nor is its branch the one checked out now.
    assert_eq!(elsewhere["repository"], record["repository"]);
    git(&bob.p.dir, &["checkout", "-q", "feat/4-retry-webhooks"]);

    // The shell builds the same record (its id and hour aside).
    let config = bob.config(&url, json!({}));
    let run = bob
        .cli(&forge, &config, &["knowledge", "chats", "--json"])
        .await;
    let session = json_of(&run)[0]["session"]["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let run = bob
        .team_cli(&forge, &url, &["publish", "--session", &session, "--view"])
        .await;
    let shell: Value = serde_json::from_str(&run.stdout).unwrap_or_else(|e| panic!("{e}: {run:?}"));
    for key in ["session", "repository", "touched", "commits", "cards"] {
        assert_eq!(shell[key], record[key], "{key}");
    }

    // Published: counted, and in the team store before any sync.
    let count = async || {
        let run = bob.team_cli(&forge, &url, &["status", "--json"]).await;
        json_of(&run)["packets_published"].clone()
    };
    assert_eq!(count().await, 0);
    let (text, error, _) = web.command("team", "publish").await;
    assert!(!error && text.starts_with("published "), "{text}");
    let packet = text.split(' ').nth(1).unwrap().to_owned();
    let (text, _, status) = web.command("team", "status").await;
    assert_eq!(status["packets_published"], 1, "{text}");
    assert_eq!(status["team"]["vocabulary_version"], 1, "{status}");
    assert_eq!(count().await, 1);
    let ses = format!("ses:{}", record["session"]["ref"].as_str().unwrap());
    assert!(bob.store(&url).node(&ses).unwrap().is_some());
    // T109-003: `me` names the card he works on; the list of chats, read row by row, its key.
    for args in [&["me"][..], &["me", "--json"]] {
        let out = piped(args).await;
        assert!(
            out.contains(&card) && out.contains(NOT_INSTRUCTIONS),
            "{args:?}: {out}"
        );
    }
    let chats = piped(&["chats", "--json"]).await;
    assert!(chats.contains(CARD4) && !chats.contains(&card), "{chats}");

    // What a member proposes is in the text, not only in the page's data.
    web.command("ontology", "propose Webhook delivery").await;
    let (text, _, view) = web.command("ontology", "").await;
    assert_eq!(view["version"], 1, "{view}");
    let id = view["proposals"][0]["id"].as_str().unwrap();
    assert!(text.contains("proposed: Webhook delivery"), "{text}");
    assert!(text.contains(id), "{text}");

    bob.team_cli(&forge, &url, &["withdraw", &packet]).await;
    assert_eq!(count().await, 0);
    let (_, _, status) = web.command("team", "").await;
    assert_eq!(status["packets_published"], 0, "{status}");
    web.child.kill().await.unwrap();
}

/// T102-001, T102-003: a web chat, a second process and the shell share this machine's state of
/// the team. What each saved outlives the others' writes; a chat published from the shell no
/// longer waits; `/team publish` with no name is this chat, or this folder's own.
#[tokio::test(flavor = "multi_thread")]
async fn what_one_process_saved_outlives_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let init = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &init).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let server = MockNvidia::start(vec![
        write_call(&bob.p, "src/backoff.rs", "pub fn delay() {}\n"),
        answer("One."),
        write_call(&bob.p, "src/jitter.rs", "pub fn jitter() {}\n"),
        answer("Two."),
    ])
    .await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    let mut other = StdioClient::start(&bob, &cfg, &forge).await;
    // Both engines have read the state by now.
    other.command("team", "").await;
    web.turn("write the backoff").await;
    web.op(json!({"type": "new_session"})).await;
    let mut waits = Vec::new();
    for _ in 0..40 {
        let (_, _, data) = web.command("team", "").await;
        waits = data["pending_publish"].as_array().unwrap().clone();
        if !waits.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(waits.len(), 1, "the ended chat waits");
    let first = waits[0]["session"].as_str().unwrap().to_owned();

    // The second process writes the same file: the chat still waits, for both.
    let mallory = "acct:github.com/mallory";
    let (text, error, _) = other.command("team", &format!("distrust {mallory}")).await;
    assert!(!error, "{text}");
    let (text, _, data) = web.command("team", "").await;
    assert_eq!(
        data["pending_publish"][0]["session"],
        first.as_str(),
        "{text}"
    );
    // And the web's next write keeps what the second process distrusts.
    let (text, error, _) = web.command("team", "distrust acct:github.com/eve").await;
    assert!(!error, "{text}");
    let (text, error, _) = web.command("team", &format!("trust {mallory}")).await;
    assert!(!error, "{text}");

    // A newer record of another folder does not stand before this folder's own (T102-003).
    let file = bob.team(&url).outbox().with_file_name("engine.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let mut elsewhere = state["pending"][0].clone();
    elsewhere["session"] = json!("ses_elsewhere");
    elsewhere["folder"] = json!("/work/other");
    state["pending"].as_array_mut().unwrap().push(elsewhere);
    std::fs::write(&file, state.to_string()).unwrap();
    let (view, error, _) = web.command("team", "publish --view").await;
    assert!(!error && view.contains("src/backoff.rs"), "{view}");
    let (text, _, _) = web.command("team", "").await;
    assert!(text.contains("made in /work/other: open hae"), "{text}");
    state["pending"].as_array_mut().unwrap().pop();
    std::fs::write(&file, state.to_string()).unwrap();

    // This chat has work of its own: it is what `/team publish` means now, not the one that waits.
    web.turn("write the jitter").await;
    let (view, error, _) = web.command("team", "publish --view").await;
    assert!(!error && view.contains("src/jitter.rs"), "{view}");
    assert!(!view.contains("src/backoff.rs"), "{view}");
    let named = format!("publish {first} --view");
    let (view, error, _) = web.command("team", &named).await;
    assert!(!error && view.contains("src/backoff.rs"), "{view}");
    let (text, error, _) = web.command("team", "publish ses_nope").await;
    assert!(
        error && text.contains("no chat ses_nope in this folder"),
        "{text}"
    );

    // Published from the shell: it no longer waits anywhere.
    let run = bob
        .team_cli(&forge, &url, &["publish", "--session", &first, "--yes"])
        .await;
    assert!(run.success, "{run:?}");
    for (text, _, data) in [
        web.command("team", "").await,
        other.command("team", "").await,
    ] {
        assert_eq!(data["pending_publish"], json!([]), "{text}");
    }
    other.stop().await;
    web.child.kill().await.unwrap();
}

/// T134-008 (test-RT134, fix-T133's T133-004): two spellings the running turn's refusal does not
/// read. (a) `/team publish ses:<this chat>` (the map's and `/knowledge chats`' name for a chat, which
/// `named_to_publish` takes) is not "this chat" to `answer_beside`, so the unfinished record of the
/// chat whose agent is working leaves. (b) `/team publish --yes <hash>` with another chat waiting
/// publishes that other chat's record by the T102-003 rule, and the hash, which names the record the
/// person saw, is dropped: a record nobody was shown leaves.
#[tokio::test(flavor = "multi_thread")]
async fn t134_008_a_running_chat_or_an_unseen_record_is_not_published() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let init = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &init).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let server = MockNvidia::start(vec![
        write_call(&bob.p, "src/backoff.rs", "pub fn delay() {}\n"),
        answer("One."),
        write_call(&bob.p, "src/jitter.rs", "pub fn jitter() {}\n"),
        answer("Two."),
        Reply::Stall(vec![text("working on it")]),
    ])
    .await;
    let cfg = bob.config(
        &url,
        config(
            &server,
            json!({"provider": {"stream_idle_timeout_ms": 300_000}}),
        ),
    );
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    web.turn("write the backoff").await;
    web.op(json!({"type": "new_session"})).await;
    let mut waits = Vec::new();
    for _ in 0..40 {
        let (_, _, data) = web.command("team", "").await;
        waits = data["pending_publish"].as_array().unwrap().clone();
        if !waits.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(waits.len(), 1, "the ended chat waits");
    let first = waits[0]["session"].as_str().unwrap().to_owned();
    web.turn("write the jitter").await;
    let (_, _, chats) = web.command("knowledge", "chats --json").await;
    let this = (chats["chats"].as_array().unwrap().iter())
        .filter_map(|c| c["session"]["key"].as_str()?.strip_prefix("ses:"))
        .find(|id| *id != first)
        .unwrap_or_else(|| panic!("{chats}"))
        .to_owned();
    web.op(json!({"type": "user_input", "text": "work for a long time"}))
        .await;
    web.until("text_delta", |v| event_type(v) == "text_delta")
        .await;

    // The refusal is there for this chat as it is named elsewhere.
    let (refused, error, _) = web.command("team", &format!("publish {this}")).await;
    assert!(
        error && refused.contains("when the agent has finished"),
        "{refused}"
    );
    let mut open = Vec::new();
    // (b) A hash that names no record shown: the waiting chat's record goes.
    let (said, error, _) = web.command("team", "publish --yes 000000000000").await;
    println!("T134-008 --yes with a chat waiting: {error} {said}");
    if !error {
        open.push(format!("--yes <hash>: {said}"));
    }
    // (a) This chat, as `ses:<id>`.
    let (said, error, _) = web.command("team", &format!("publish ses:{this}")).await;
    println!("T134-008 ses:<this chat> while it runs: {error} {said}");
    if !error {
        open.push(format!("ses:{this}: {said}"));
    }
    web.child.kill().await.unwrap();
    assert!(open.is_empty(), "published: {open:?}");
}

/// `/team publish` right after `turn_finished`: under load the engine may still be leaving the turn.
async fn publish_after_turn(web: &mut Served) -> (String, bool, Value) {
    for _ in 0..50 {
        let said = web.command("team", "publish").await;
        if !said.0.contains("still working") {
            return said;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the turn never ended");
}

/// T106-001, T106-003, T106-004: a chat has one record. Published from inside, it does not wait
/// again when it ends; with new work it does, also when it ends by a closed tab while `hae serve`
/// goes on; published again, the new record replaces the old one. A record names its branch's base.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_has_one_record_and_a_closed_tab_ends_it() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let init = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &init).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let server = MockNvidia::start(vec![
        write_call(&bob.p, "src/backoff.rs", "pub fn delay() {}\n"),
        answer("One."),
        write_call(&bob.p, "src/jitter.rs", "pub fn jitter() {}\n"),
        answer("Two."),
        write_call(&bob.p, "src/cap.rs", "pub fn cap() {}\n"),
        answer("Three."),
    ])
    .await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    let status = async || json_of(&bob.team_cli(&forge, &url, &["status", "--json"]).await);

    web.turn("write the backoff").await;
    let (view, error, record) = web.command("team", "publish --view").await;
    assert!(!error, "{view}");
    assert_eq!(record["repository"]["base"], "main", "{view}");
    // T106-006: the chat has its branch's card on this machine before anything is published.
    let (_, _, chats) = web.command("knowledge", "chats --json").await;
    let chat = chats["chats"][0]["session"]["key"].as_str().unwrap();
    let (opened, _, _) = web.command("knowledge", &format!("open {chat}")).await;
    assert!(opened.contains(CARD4), "{opened}");
    let (text, error, _) = publish_after_turn(&mut web).await;
    assert!(!error && !text.contains("replaces"), "{text}");
    web.op(json!({"type": "new_session"})).await;

    // The second chat goes on after it was published, and its tab is closed: nothing else.
    web.turn("write the jitter").await;
    let (text, error, _) = publish_after_turn(&mut web).await;
    assert!(!error, "{text}");
    web.turn("write the cap").await;
    web.ws.close(None).await.unwrap();
    let mut waits = Vec::new();
    for _ in 0..120 {
        waits = status().await["pending_publish"]
            .as_array()
            .unwrap()
            .clone();
        if waits.iter().any(|w| w["files"] == 2) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(web.child.try_wait().unwrap().is_none(), "it still serves");
    assert_eq!(waits.len(), 1, "only the chat with new work: {waits:?}");
    assert_eq!(waits[0]["files"], 2, "{waits:?}");
    let session = waits[0]["session"].as_str().unwrap();
    let run = bob
        .team_cli(&forge, &url, &["publish", "--session", session, "--yes"])
        .await;
    assert!(run.stdout.contains("it replaces the record"), "{run:?}");
    let now = status().await;
    assert_eq!(now["packets_published"], 2, "one a chat: {now}");
    assert_eq!(now["pending_publish"], json!([]), "{now}");
    let live = hae_team::kanban::nodes_of(&bob.store(&url), &[hae_knowledge::NodeKind::Session]);
    assert_eq!(live.unwrap().len(), 2);
    web.child.kill().await.unwrap();
}

/// T109-002: a chat that starts on `main`, makes its branch and commits there: its record names that
/// branch, what it was made from and the commit, also when it is published later from `main`.
#[tokio::test(flavor = "multi_thread")]
async fn t109_002_a_record_names_the_branch_the_work_ended_on() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    git(&bob.p.dir, &["checkout", "-q", "main"]);
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let init = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &init).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let server = MockNvidia::start(vec![
        write_call(&bob.p, "src/order.rs", "pub fn order() {}\n"),
        answer("Done."),
    ])
    .await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let env: [(&str, &str); 2] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    web.turn("write the order").await;
    let (view, error, record) = web.command("team", "publish --view").await;
    assert!(!error, "{view}");
    assert_eq!(record["repository"]["branch"], "main", "{view}");

    git(&bob.p.dir, &["switch", "-q", "-c", "14-order-summary"]);
    git(&bob.p.dir, &["add", "."]);
    git(&bob.p.dir, &["commit", "-q", "-m", "order"]);
    let head = git(&bob.p.dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let (view, error, record) = web.command("team", "publish --view").await;
    assert!(!error, "{view}");
    let work = json!({"key": record["repository"]["key"], "branch": "14-order-summary",
        "base": "main", "head": head});
    assert_eq!(record["repository"], work, "{view}");

    git(&bob.p.dir, &["checkout", "-q", "main"]);
    let config = bob.config(&url, json!({}));
    let run = bob
        .cli(&forge, &config, &["knowledge", "chats", "--json"])
        .await;
    let session = json_of(&run)[0]["session"]["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let run = bob
        .team_cli(&forge, &url, &["publish", "--session", &session, "--view"])
        .await;
    let shell = json_of(&run);
    assert_eq!(shell["repository"], work, "{run:?}");
    web.child.kill().await.unwrap();
}

/// T119-008: after a headless chat, `hae run "/team publish --view"` names the command that
/// publishes it.
#[tokio::test]
async fn t119_008_nothing_to_publish_names_the_earlier_chat() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let args = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &args).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;
    let file = bob.p.path("src/backoff.rs").display().to_string();
    let server = MockNvidia::start(vec![
        calls(&[(
            "w1",
            "write",
            json!({"filePath": file, "content": "pub fn delay() {}\n"}),
        )]),
        answer("Done."),
    ])
    .await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let run = bob
        .cli(&forge, &cfg, &["run", "--auto", "add a delay"])
        .await;
    assert!(run.success, "{run:?}");
    let run = bob
        .cli(&forge, &cfg, &["run", "/team publish --view"])
        .await;
    let said = format!("{}{}", run.stdout, run.stderr);
    assert!(said.contains("/team publish ses_"), "{run:?}");
}

/// T132-002: git slower than the identity's deadline is said as that, not as "outside the team's
/// scope"; a git slower than the old 2 s is waited for, and the chat gets its repository then.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn t132_002_a_slow_git_is_said_and_waited_for() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let forge = FakeForge::start().await;
    let bob = Person::new("bob", BOB_TOKEN, "feat/4-retry-webhooks");
    let none = json!({"forge": {"github.com": {"token_env": "E2E_FORGE_PAT"}}});
    let init = ["team", "init", &url, "--as", "github.com/bob"];
    let run = bob.cli(&forge, &none, &init).await;
    assert!(run.success, "{run:?}");
    bob.team_cli(&forge, &url, &["roster", "scope", "add", BILLING])
        .await;
    bob.team_cli(&forge, &url, &["sync"]).await;

    // A stand-in `git`: in the project's folder it takes `slow` seconds first.
    let path = std::env::var("PATH").unwrap();
    let real = std::env::split_paths(&path)
        .map(|d| d.join("git"))
        .find(|p| p.is_file())
        .unwrap();
    let slow = tmp.path().join("slow");
    let stand_in = tmp.path().join("bin/git");
    std::fs::create_dir_all(stand_in.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$(pwd -P)\" = \"{dir}\" ]; then\n  s=$(cat \"{slow}\")\n  \
         [ \"$s\" = hang ] && exec sleep 30\n  sleep \"$s\"\nfi\nexec \"{real}\" \"$@\"\n",
        dir = std::fs::canonicalize(&bob.p.dir).unwrap().display(),
        slow = slow.display(),
        real = real.display(),
    );
    hae_testkit::write_program(&stand_in, script).unwrap();
    std::fs::write(&slow, "hang").unwrap();
    let server = MockNvidia::start(vec![
        write_call(&bob.p, "src/order.rs", "pub fn order() {}\n"),
        answer("Done."),
    ])
    .await;
    let cfg = bob.config(&url, config(&server, json!({})));
    let forge_url = forge.url();
    let path = format!("{}:{path}", stand_in.parent().unwrap().display());
    let env: [(&str, &str); 3] = [
        ("HAE_FORGE_TEST_URL", &forge_url),
        ("E2E_FORGE_PAT", BOB_TOKEN),
        ("PATH", &path),
    ];
    let mut web = Served::start(&bob.p, &cfg, &env).await;
    web.turn("write the order").await;
    let (said, error, _) = web.command("team", "publish --view").await;
    assert!(
        error && said.contains("git did not answer in time"),
        "{said}"
    );
    assert!(!said.contains("scope"), "{said}");
    // T134-009: the other reader of the repository says the same.
    let (said, error, _) = web.command("team", "people --forge").await;
    assert!(
        error && said.contains("git did not answer in time"),
        "{said}"
    );

    // Seven commands at 0.6 s: past the old 2 s, within the deadline.
    std::fs::write(&slow, "0.6").unwrap();
    let (view, error, record) = web.command("team", "publish --view").await;
    assert!(!error, "{view}");
    assert_eq!(record["repository"]["key"], BILLING, "{view}");
}
