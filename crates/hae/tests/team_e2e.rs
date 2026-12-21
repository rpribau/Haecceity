//! TK6: the team knowledge core end to end through the real binary (docs/design/
//! KNOWLEDGE-CORE-2.md §1, §12 row Real binary): a bare `file://` team repository, the loopback
//! fake GitHub (`hae-fixture-forge`, through `HAE_FORGE_TEST_URL`), the scripted mock
//! model, and three data directories: the lead `bob`, the member `alice`, and `mallory`, who was
//! never vouched. Alice's sessions run in `hae serve` paired over a WebSocket (a person drives
//! it, as the web UI does); the lead uses the CLI and `serve --stdio`. No real host, forge or model.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use common::*;
use futures::{SinkExt, StreamExt};
use hae_fixture_forge::{ALICE_TOKEN, BOB_TOKEN, FakeForge};
use hae_knowledge::Store;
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

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Served {
    child: Child,
    ws: Ws,
    slot: String,
    id: u64,
    events: Vec<Value>,
}

fn serve(p: &Project, config: &Value, env: &[(&str, &str)]) -> Child {
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", "0"])
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .stdin(Stdio::piped())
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
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.spawn().unwrap()
}

async fn pairing_link(child: &mut Child) -> (u16, String) {
    let err = child.stderr.take().unwrap();
    let mut lines = BufReader::new(err).lines();
    loop {
        let line = tokio::time::timeout(Duration::from_secs(30), lines.next_line())
            .await
            .expect("the link within 30 s")
            .unwrap()
            .expect("stderr ended");
        if let Some(link) = line.trim().strip_prefix("http://127.0.0.1:") {
            let (port, secret) = link.split_once("/#pair=").unwrap();
            tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
            return (port.parse().unwrap(), secret.to_owned());
        }
    }
}

async fn pair(port: u16, secret: &str) -> String {
    let body = json!({ "secret": secret }).to_string();
    let request = format!(
        "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nUser-Agent: e2e\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut reply)
        .await
        .unwrap();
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
        let mut child = serve(p, config, env);
        let (port, secret) = pairing_link(&mut child).await;
        let token = pair(port, &secret).await;
        let mut request = format!("ws://127.0.0.1:{port}/ws")
            .into_client_request()
            .unwrap();
        request.headers_mut().insert(
            "origin",
            format!("http://127.0.0.1:{port}").parse().unwrap(),
        );
        let (ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let mut s = Self {
            child,
            ws,
            slot: String::new(),
            id: 0,
            events: Vec::new(),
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
        s.slot = opened["result"]["slot"].as_str().unwrap().to_owned();
        s
    }

    async fn next(&mut self) -> Value {
        loop {
            let m = tokio::time::timeout(Duration::from_secs(30), self.ws.next())
                .await
                .expect("a frame within 30 s")
                .unwrap()
                .unwrap();
            if let Message::Text(t) = m {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                self.events.push(v.clone());
                return v;
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.ws
            .send(Message::text(
                json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
            ))
            .await
            .unwrap();
        loop {
            let v = self.next().await;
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

    async fn until(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        loop {
            let v = self.next().await;
            if pred(&v) {
                return v;
            }
        }
    }

    /// A prompt; every permission ask answered "once"; the events until `turn_finished`.
    async fn turn(&mut self, text: &str) {
        self.op(json!({"type": "user_input", "text": text})).await;
        loop {
            let v = self.next().await;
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
        let v = self.until(|v| event_type(v) == "command_reply").await;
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
    // the title is the session's (as the guide says); the agent's answer never leaves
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
    let proposed = web.until(|v| event_type(v) == "card_proposed").await;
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
        let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
            .await
            .expect("a line within 30 s")
            .unwrap()
            .expect("the server ended");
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

    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value) {
        let slot = self.slot.clone();
        self.call(
            "session/op",
            json!({"slot": slot, "op": {"type": "command", "name": name, "args": args}}),
        )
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
            format!("[url \"file://{}\"]\n\tinsteadOf = {url}\n", bare.display()),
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
