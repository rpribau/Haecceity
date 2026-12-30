//! UI4b: every WIRE §4 method and every error code of §7 through real connections (stdio pipes
//! and a paired WebSocket) on a host with a scripted provider. The gates are the host's; these
//! tests show the wire carries them.

mod common;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{SinkExt, StreamExt, stream};
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::{FinishReason, ToolCall, Usage};
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError, ProviderEvent};
use hae_serve::Server;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

struct Scripted(Mutex<VecDeque<(Vec<ProviderEvent>, bool)>>);

impl Provider for Scripted {
    fn stream_chat(&self, _: ChatRequest) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        let next = self.0.lock().unwrap().pop_front();
        Box::pin(async move {
            match next {
                Some((events, false)) => Ok(stream::iter(events.into_iter().map(Ok)).boxed()),
                Some((events, true)) => Ok(stream::iter(events.into_iter().map(Ok))
                    .chain(stream::pending())
                    .boxed()),
                None => Err(ProviderError::BadRequest {
                    message: "script exhausted".into(),
                }),
            }
        })
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn usage() -> Usage {
    Usage {
        prompt_tokens: 10,
        completion_tokens: 10,
        reasoning_tokens: 0,
        total_tokens: 20,
        cached_tokens: 0,
    }
}

fn text(parts: &[&str]) -> (Vec<ProviderEvent>, bool) {
    let mut events: Vec<ProviderEvent> = parts
        .iter()
        .map(|p| ProviderEvent::TextDelta((*p).into()))
        .collect();
    events.push(ProviderEvent::Usage(usage()));
    events.push(ProviderEvent::Finish(FinishReason::Stop));
    (events, false)
}

fn bash(command: &str) -> (Vec<ProviderEvent>, bool) {
    let args = json!({"command": command, "description": "run it"}).to_string();
    (
        vec![
            ProviderEvent::ToolCall(ToolCall {
                id: "call-1".into(),
                name: "bash".into(),
                arguments: args,
            }),
            ProviderEvent::Usage(usage()),
            ProviderEvent::Finish(FinishReason::ToolCalls),
        ],
        false,
    )
}

fn stall() -> (Vec<ProviderEvent>, bool) {
    (vec![ProviderEvent::TextDelta("working".into())], true)
}

struct Env {
    _dir: tempfile::TempDir,
    server: Arc<Server>,
}

fn env(replies: Vec<(Vec<ProviderEvent>, bool)>, config: SlotsConfig) -> Env {
    env_in(PathBuf::from("project"), replies, config)
}

/// [`env`] in `project`, a folder of its own when it is relative.
fn env_in(project: PathBuf, replies: Vec<(Vec<ProviderEvent>, bool)>, config: SlotsConfig) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join(project);
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    std::fs::write(
        dir.path().join("global/hae.jsonc"),
        r#"{"learn": {"ledger": false}}"#,
    )
    .unwrap();
    let load = hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(dir.path().join("global")),
        ..hae_config::LoadOptions::default()
    };
    let loaded = hae_config::load(&load).unwrap();
    let host = Host::from_parts(
        loaded,
        Arc::new(Scripted(Mutex::new(replies.into()))),
        project,
        hae_serve::web_commands(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap()
    // As `hae serve` runs: a saved setting reaches what is read after it.
    .with_reload(load);
    let yolo = config.yolo_allowed;
    let slots = Slots::new(Arc::new(host), config);
    let mut options = common::options(0);
    options.yolo_allowed = yolo;
    let server = Server::with_slots(options, Arc::new(|_| {}), slots);
    Env { _dir: dir, server }
}

/// A stdio connection to `server` over in-process pipes.
struct Client {
    tx: tokio::io::DuplexStream,
    lines: tokio::io::Lines<BufReader<tokio::io::DuplexStream>>,
    /// Notifications read while waiting for an answer.
    seen: Vec<Value>,
    next_id: u64,
}

impl Client {
    fn stdio(server: &Arc<Server>) -> Self {
        let (client_in, server_in) = tokio::io::duplex(1 << 20);
        let (server_out, client_out) = tokio::io::duplex(1 << 20);
        tokio::spawn(hae_serve::stdio::serve_stdio(
            server.clone(),
            BufReader::new(server_in),
            server_out,
        ));
        Self {
            tx: client_in,
            lines: BufReader::new(client_out).lines(),
            seen: Vec::new(),
            next_id: 100,
        }
    }

    async fn send(&mut self, line: &str) {
        self.tx.write_all(line.as_bytes()).await.unwrap();
        self.tx.write_all(b"\n").await.unwrap();
    }

    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(10), self.lines.next_line())
            .await
            .expect("an answer within 10 s")
            .unwrap()
            .expect("the server closed");
        serde_json::from_str(&line).unwrap()
    }

    /// Sends a request and returns its answer; notifications on the way are kept in `seen`.
    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        )
        .await;
        loop {
            let v = self.read().await;
            if v["id"] == json!(id) {
                return v;
            }
            self.seen.push(v);
        }
    }

    async fn init(&mut self, capabilities: Value) -> Value {
        self.call(
            "initialize",
            json!({"wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": capabilities}),
        )
        .await
    }

    /// Notifications (kept ones first) until one satisfies `pred`.
    async fn until(&mut self, pred: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut got = std::mem::take(&mut self.seen);
        if let Some(i) = got.iter().position(&pred) {
            self.seen = got.split_off(i + 1);
            return got;
        }
        loop {
            let v = self.read().await;
            let done = pred(&v);
            got.push(v);
            if done {
                return got;
            }
        }
    }
}

fn event_type(v: &Value) -> &str {
    v["params"]["event"]["type"].as_str().unwrap_or("")
}

fn code(v: &Value) -> i64 {
    v["error"]["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("not an error: {v}"))
}

fn op(slot: &str, op: Value) -> Value {
    json!({"slot": slot, "op": op})
}

/// T51-002: the piped example (requests, then EOF) still gets `session/open`'s answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_eof_right_after_session_open_still_answers_it() {
    let env = env(vec![], SlotsConfig::default());
    let mut c = Client::stdio(&env.server);
    c.send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"wire":1,"client":{"name":"t","version":"1"},"capabilities":{"interactive":true}}}"#).await;
    c.send(r#"{"jsonrpc":"2.0","id":2,"method":"session/open","params":{}}"#)
        .await;
    c.tx.shutdown().await.unwrap();
    let mut ids = Vec::new();
    while let Some(line) = c.lines.next_line().await.unwrap() {
        let v: Value = serde_json::from_str(&line).unwrap();
        if v["id"] == json!(2) {
            assert!(v["result"]["snapshot"].is_object(), "{v}");
        }
        ids.push(v["id"].clone());
    }
    assert!(
        ids.contains(&json!(1)) && ids.contains(&json!(2)),
        "{ids:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_method_over_stdio() {
    let env = env(vec![text(&["Hello", " there."])], SlotsConfig::default());
    let mut c = Client::stdio(&env.server);
    let init = c.init(json!({"interactive": true})).await;
    assert_eq!(init["result"]["transport"], "stdio");
    assert_eq!(init["result"]["paired"], false);
    let conn = init["result"]["connection_id"].as_str().unwrap().to_owned();
    assert!(conn.starts_with('c'));

    let listed = c.call("session/list", Value::Null).await;
    assert_eq!(listed["result"]["sessions"], json!([]));
    let opened = c.call("session/open", json!({})).await;
    let slot = opened["result"]["slot"].as_str().unwrap().to_owned();
    assert_eq!(opened["result"]["attached"], false);
    assert_eq!(opened["result"]["snapshot"]["settings"]["agent"], "build");

    let commands = c.call("commands/list", json!({})).await;
    let names: Vec<&str> = commands["result"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    for name in ["help", "memory", "agent", "stop"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    // 0.3.2: a snippet saved in a chat is in the next list, marked, and a deleted one is not.
    let snippets = env._dir.path().join("global/snippets");
    std::fs::create_dir(&snippets).unwrap();
    std::fs::write(snippets.join("widths.md"), "Check the widths").unwrap();
    std::fs::write(snippets.join("help.md"), "Never shown").unwrap();
    let marked = |list: &Value| -> Vec<Value> {
        let commands = list["result"]["commands"].as_array().unwrap();
        let marked = commands.iter().filter(|c| c["snippet"] == true);
        marked.map(|c| c["name"].clone()).collect()
    };
    let commands = c.call("commands/list", json!({})).await;
    assert_eq!(marked(&commands), ["widths"]);
    std::fs::remove_file(snippets.join("widths.md")).unwrap();
    let commands = c.call("commands/list", json!({})).await;
    assert!(marked(&commands).is_empty(), "{commands}");

    let models = c.call("models/list", json!({})).await;
    assert_eq!(models["result"]["models"][0]["provider"], "nvidia");
    assert_eq!(
        models["result"]["models"][0]["name"],
        "nemotron-3-ultra-550b-a55b"
    );
    // UIB1: no star yet, so no field; a star saved in the config shows on the next list.
    assert_eq!(models["result"].get("favorites"), None);
    std::fs::write(
        env._dir.path().join("global/hae.jsonc"),
        r#"{"learn": {"ledger": false}, "ui": {"favorite_models": ["nvidia/x"]}}"#,
    )
    .unwrap();
    let models = c.call("models/list", json!({})).await;
    assert_eq!(models["result"]["favorites"], json!(["nvidia/x"]));
    let agents = c.call("agents/list", json!({})).await;
    assert!(
        agents["result"]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "build")
    );
    // SA7c: the page's `@` list; `file` follows the engine's rule for a typed `@name` (§8.2).
    let list = agents["result"]["subagents"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["name"], "explore");
    assert_eq!(list[0]["built_in"], true);
    assert_eq!(list[0]["read_only"], true);
    assert_eq!(list[0]["file"], false);
    assert!(!list[0]["description"].as_str().unwrap().is_empty());
    std::fs::create_dir(env._dir.path().join("project/explore")).unwrap();
    let agents = c.call("agents/list", json!({})).await;
    assert_eq!(agents["result"]["subagents"][0]["file"], true);
    let trust = c.call("trust/list", json!({"slot": slot})).await;
    assert_eq!(trust["result"]["items"], json!([]));

    let accepted = c
        .call(
            "session/op",
            op(&slot, json!({"type": "user_input", "text": "hi"})),
        )
        .await;
    assert_eq!(accepted["result"], json!({"accepted": true}));
    let turn = c.until(|v| event_type(v) == "turn_finished").await;
    assert!(
        turn.iter()
            .any(|v| v["method"] == "session/prompt" && v["params"]["text"] == "hi")
    );
    let text: String = turn
        .iter()
        .filter(|v| event_type(v) == "text_delta")
        .filter_map(|v| v["params"]["event"]["text"].as_str())
        .collect();
    assert_eq!(text, "Hello there.");
    let seqs: Vec<u64> = turn
        .iter()
        .filter_map(|v| v["params"]["seq"].as_u64())
        .collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");

    let attached = c
        .call("session/attach", json!({"slot": slot, "after_seq": 1}))
        .await;
    assert_eq!(attached["result"]["mode"], "replay");
    assert_eq!(attached["result"]["from_seq"], 2);
    let detached = c.call("session/detach", json!({"slot": slot})).await;
    assert_eq!(detached["result"], json!({}));
    // Detached: ops are refused until it attaches again.
    let refused = c
        .call("session/op", op(&slot, json!({"type": "compact"})))
        .await;
    assert_eq!(code(&refused), -32004);
    let reattached = c.call("session/attach", json!({"slot": slot})).await;
    assert_eq!(reattached["result"]["mode"], "snapshot");
    let closed = c.call("session/close", json!({"slot": slot})).await;
    assert_eq!(closed["result"], json!({}));
    let gone = c.until(|v| v["method"] == "session/closed").await;
    assert_eq!(gone.last().unwrap()["params"]["reason"], "closed");
    let listed = c.call("session/list", json!({"query": "hi"})).await;
    assert_eq!(listed["result"]["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(listed["result"]["sessions"][0]["first_prompt"], "hi");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn error_codes_over_the_wire() {
    let env = env(
        vec![stall()],
        SlotsConfig {
            max_live: 1,
            ..SlotsConfig::default()
        },
    );
    let mut c = Client::stdio(&env.server);
    c.init(json!({"interactive": true})).await;
    // -32601, -32602.
    assert_eq!(code(&c.call("nope/nope", json!({})).await), -32601);
    assert_eq!(code(&c.call("session/attach", json!({})).await), -32602);
    let bad_op = c
        .call("session/op", op("s1", json!({"type": "no_such_op"})))
        .await;
    assert_eq!(code(&bad_op), -32602);
    assert_eq!(bad_op["error"]["data"]["field"], "op");
    // -32004: an unknown slot, a slot id that is not one, a session id that is a path.
    assert_eq!(
        code(&c.call("trust/list", json!({"slot": "s9"})).await),
        -32004
    );
    assert_eq!(
        code(&c.call("trust/list", json!({"slot": "../x"})).await),
        -32004
    );
    let path = c
        .call("session/open", json!({"resume": "../../etc/passwd"}))
        .await;
    assert_eq!(code(&path), -32004);
    // -32008: yolo without --yolo.
    let yolo = c.call("session/open", json!({"mode": "yolo"})).await;
    assert_eq!(code(&yolo), -32008);
    let opened = c.call("session/open", json!({})).await;
    let slot = opened["result"]["slot"].as_str().unwrap().to_owned();
    let session = opened["result"]["snapshot"]["session_id"].clone();
    // -32007: the limit is 1 and the slot is watched.
    assert_eq!(code(&c.call("session/open", json!({})).await), -32007);
    // -32009: Shutdown through session/op.
    let shutdown = c
        .call("session/op", op(&slot, json!({"type": "shutdown"})))
        .await;
    assert_eq!(code(&shutdown), -32009);
    // -32005: close while a turn runs.
    c.call(
        "session/op",
        op(&slot, json!({"type": "user_input", "text": "go"})),
    )
    .await;
    c.until(|v| event_type(v) == "step_started").await;
    assert_eq!(
        code(&c.call("session/close", json!({"slot": slot})).await),
        -32005
    );
    // -32006: LoadSession of the session live in this very slot is fine; of another live one
    // is refused. Only one slot here, so a second connection's open of the same session
    // attaches instead (WIRE §4.1).
    let mut other = Client::stdio(&env.server);
    other.init(json!({"interactive": true})).await;
    let again = other.call("session/open", json!({"resume": session})).await;
    assert_eq!(again["result"]["attached"], true);
    // -32020: a stdio connection never decides trust.
    let trust = c
        .call(
            "session/op",
            op(
                &slot,
                json!({"type": "trust_decide", "kind": "hook", "id": "x", "hash": "h", "decision": "session"}),
            ),
        )
        .await;
    assert_eq!(code(&trust), -32020);
    assert_eq!(trust["error"]["data"]["reason"], "not_paired");
    c.call("session/op", op(&slot, json!({"type": "interrupt"})))
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn load_session_of_a_session_live_elsewhere_is_32006() {
    let env = env(vec![], SlotsConfig::default());
    let mut c = Client::stdio(&env.server);
    c.init(json!({"interactive": true})).await;
    let first = c.call("session/open", json!({})).await;
    let second = c.call("session/open", json!({})).await;
    let refused = c
        .call(
            "session/op",
            op(
                second["result"]["slot"].as_str().unwrap(),
                json!({"type": "load_session", "id": first["result"]["snapshot"]["session_id"]}),
            ),
        )
        .await;
    assert_eq!(code(&refused), -32006);
    assert_eq!(refused["error"]["data"]["slot"], first["result"]["slot"]);
}

/// Two clients answer one ask: the first wins, the second gets -32014 with the winning reply.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_answers_to_one_ask() {
    let env = env(
        vec![bash("echo hi"), text(&["done"])],
        SlotsConfig::default(),
    );
    let mut a = Client::stdio(&env.server);
    let mut b = Client::stdio(&env.server);
    a.init(json!({"interactive": true})).await;
    b.init(json!({"interactive": true})).await;
    let opened = a.call("session/open", json!({})).await;
    let slot = opened["result"]["slot"].as_str().unwrap().to_owned();
    b.call("session/attach", json!({"slot": slot})).await;
    a.call(
        "session/op",
        op(&slot, json!({"type": "user_input", "text": "run"})),
    )
    .await;
    let asked = a.until(|v| event_type(v) == "permission_requested").await;
    let request = asked.last().unwrap()["params"]["event"]["request"]["id"].clone();
    let reply = |r: Value| {
        op(
            &slot,
            json!({"type": "permission_reply", "request_id": request, "reply": r}),
        )
    };
    let first = a.call("session/op", reply(json!({"type": "once"}))).await;
    assert_eq!(first["result"]["accepted"], true);
    let second = b.call("session/op", reply(json!({"type": "reject"}))).await;
    assert_eq!(code(&second), -32014);
    assert_eq!(
        second["error"]["data"]["resolved_by"],
        json!({"type": "once"})
    );
    let rest = a.until(|v| event_type(v) == "turn_finished").await;
    assert!(rest.iter().any(|v| {
        event_type(v) == "tool_call_finished"
            && v["params"]["event"]["output"]
                .as_str()
                .unwrap_or("")
                .contains("hi")
    }));
}

/// More than 64 requests in flight, or more than 200 in a second: -32010.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn in_flight_and_rate_limits_are_32010() {
    let env = env(vec![], SlotsConfig::default());
    let mut c = Client::stdio(&env.server);
    c.init(json!({"interactive": true})).await;
    // `session/open` waits for an engine and the opens queue behind each other.
    let mut burst = String::new();
    for id in 0..80 {
        burst.push_str(
            &json!({"jsonrpc": "2.0", "id": 1000 + id, "method": "session/open", "params": {}})
                .to_string(),
        );
        burst.push('\n');
    }
    c.tx.write_all(burst.as_bytes()).await.unwrap();
    let mut limited = 0;
    let mut answers = 0;
    while answers < 80 {
        let v = c.read().await;
        if v.get("id").is_some() {
            answers += 1;
            limited += usize::from(v["error"]["code"] == -32010);
        }
    }
    assert!(limited >= 10, "{limited} answers were -32010");

    let mut c = Client::stdio(&env.server);
    c.init(json!({"interactive": true})).await;
    let mut burst = String::new();
    for id in 0..230 {
        burst.push_str(&json!({"jsonrpc": "2.0", "id": id, "method": "models/list"}).to_string());
        burst.push('\n');
    }
    c.tx.write_all(burst.as_bytes()).await.unwrap();
    let mut per_second = 0;
    for _ in 0..230 {
        let v = c.read().await;
        if v["error"]["data"]["per_second"] == 200 {
            per_second += 1;
        }
    }
    assert!(per_second >= 29, "{per_second}");
}

/// A client that stops reading is dropped from the slot and told to resync; it re-attaches.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_stops_reading_gets_a_resync() {
    let parts: Vec<String> = (0..6000).map(|i| format!("w{i} ")).collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let env = env(vec![text(&parts)], SlotsConfig::default());
    // A small pipe: the server's writer blocks quickly.
    let (mut tx, server_in) = tokio::io::duplex(1 << 20);
    let (server_out, client_out) = tokio::io::duplex(4096);
    tokio::spawn(hae_serve::stdio::serve_stdio(
        env.server.clone(),
        BufReader::new(server_in),
        server_out,
    ));
    let mut lines = BufReader::new(client_out).lines();
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": {"interactive": true}}});
    let open = json!({"jsonrpc": "2.0", "id": 2, "method": "session/open", "params": {}});
    let go = json!({"jsonrpc": "2.0", "id": 3, "method": "session/op", "params": {"slot": "s1", "op": {"type": "user_input", "text": "go"}}});
    for line in [init, open] {
        tx.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        lines.next_line().await.unwrap();
    }
    tx.write_all(format!("{go}\n").as_bytes()).await.unwrap();
    // Read nothing while the turn runs.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut resync = false;
    let read = async {
        while let Ok(Some(line)) = lines.next_line().await {
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["method"] == "session/resync" {
                assert_eq!(v["params"], json!({"slot": "s1", "reason": "slow_client"}));
                return true;
            }
        }
        false
    };
    if let Ok(found) = tokio::time::timeout(Duration::from_secs(20), read).await {
        resync = found;
    }
    assert!(resync, "no session/resync");
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A paired WebSocket client on a served `env`.
async fn browser(env: &Env) -> (Socket, common::Running) {
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // The server's options carry the port its origin checks use.
    let slots = env.server.slots.clone().unwrap();
    let mut options = common::options(port);
    options.yolo_allowed = env.server.options.yolo_allowed;
    let server = Server::with_slots(options, Arc::new(|_| {}), slots);
    tokio::spawn(hae_serve::serve(listener, server.clone()));
    let running = common::Running {
        server,
        port,
        notices: Arc::default(),
    };
    let token = running.token().await;
    let mut request = format!("ws://{}/ws", running.host())
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", running.origin().parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"wire": 1, "token": token, "client": {"name": "web", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}});
    socket.send(Message::text(init.to_string())).await.unwrap();
    let answer = next_text(&mut socket).await;
    assert_eq!(answer["result"]["paired"], true, "{answer}");
    // This server has no terminals (`tests/term.rs` has one that does).
    assert!(answer["result"].get("terminal").is_none(), "{answer}");
    (socket, running)
}

async fn next_text(socket: &mut Socket) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a message within 10 s")
            .unwrap()
            .unwrap();
        if let Message::Text(t) = message {
            return serde_json::from_str(t.as_str()).unwrap();
        }
    }
}

async fn ws_call(socket: &mut Socket, id: u64, method: &str, params: Value) -> Value {
    let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    socket
        .send(Message::text(request.to_string()))
        .await
        .unwrap();
    loop {
        let v = next_text(socket).await;
        if v["id"] == json!(id) {
            return v;
        }
    }
}

/// 0.3.2 TM2: a server with no terminals (D2 not met) offers none, and a page a person drives is told
/// `off` by every `terminal/*` verb, whatever its params (stdio: `not_a_person`, `tests/term.rs`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_terminal_method_answers_off() {
    let verbs: Vec<&str> = (hae_protocol::wire::METHODS.iter())
        .map(|(m, _, _)| *m)
        .filter(|m| m.starts_with("terminal/"))
        .collect();
    assert_eq!(verbs.len(), 8, "{verbs:?}");
    let env = env(vec![], SlotsConfig::default());
    let (mut socket, _running) = browser(&env).await;
    for (i, verb) in verbs.iter().enumerate() {
        let answer = ws_call(&mut socket, 10 + i as u64, verb, json!({"id": "x"})).await;
        let error = &answer["error"];
        assert_eq!(error["code"], -32009, "{verb}: {answer}");
        assert_eq!(error["data"], json!({"reason": "off"}), "{verb}");
    }
}

/// An engine with a project has none of the methods of the sidebar's projects, and makes no list
/// (SIDEBAR.md R12).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_with_a_project_has_no_places_methods() {
    let env = env(vec![], SlotsConfig::default());
    let (mut socket, _running) = browser(&env).await;
    for (i, method) in PLACES.into_iter().enumerate() {
        let answer = ws_call(&mut socket, 10 + i as u64, method, json!({"path": "/"})).await;
        assert_eq!(answer["error"]["code"], -32601, "{method}: {answer}");
    }
    let state = env._dir.path().join("state/projects.json");
    assert!(!state.exists());
}

const PLACES: [&str; 6] = [
    "places/list",
    "places/edit",
    "session/move",
    "places/open",
    "places/found",
    "folders/list",
];

/// SIDEBAR.md R12: the home engine has them, for a page a person drives alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_places_methods_refuse_stdio_and_auto() {
    let data = hae_config::data_dir().unwrap();
    let env = env_in(
        hae_config::places::make_no_project(&data).unwrap(),
        vec![],
        SlotsConfig::default(),
    );
    for auto in [false, true] {
        let mut c = Client::stdio(&env.server);
        let init = c
            .init(json!({"interactive": true, "auto_respond": auto}))
            .await;
        assert_eq!(init["result"]["no_project"], true, "{init}");
        for method in PLACES {
            let answer = c.call(method, json!({})).await;
            let reason = &answer["error"]["data"]["reason"];
            assert_eq!(reason, "not_a_person", "{method}, auto {auto}: {answer}");
        }
    }
    let (mut socket, _running) = browser(&env).await;
    let list = ws_call(&mut socket, 2, "places/list", json!({})).await;
    assert_eq!(list["result"]["projects"], json!([]), "{list}");
    assert_eq!(list["result"]["home"], "~");
    let id = json!({"id": "../../x", "op": "off"});
    let bad = ws_call(&mut socket, 3, "places/edit", id).await;
    assert_eq!(bad["error"]["data"]["field"], "id", "{bad}");
    let to = json!({"session": "ses_1", "to": "/etc"});
    let bad = ws_call(&mut socket, 4, "session/move", to).await;
    assert_eq!(bad["error"]["data"]["field"], "to", "{bad}");
}

/// A paired browser over the WebSocket: open, a turn, and the trust gate's refusals carried
/// (-32020 `trust_list_required`, `too_soon`, `stale_hash`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_browser_chats_and_the_trust_gate_answers_over_the_websocket() {
    let env = env(vec![text(&["Hi from the model."])], SlotsConfig::default());
    let (mut socket, _running) = browser(&env).await;
    let opened = ws_call(&mut socket, 2, "session/open", json!({})).await;
    let slot = opened["result"]["slot"].as_str().unwrap().to_owned();
    let decide = op(
        &slot,
        json!({"type": "trust_decide", "kind": "hook", "id": "fmt", "hash": "h", "decision": "session"}),
    );
    let refused = ws_call(&mut socket, 3, "session/op", decide.clone()).await;
    assert_eq!(refused["error"]["data"]["reason"], "trust_list_required");
    ws_call(&mut socket, 4, "trust/list", json!({"slot": slot})).await;
    let refused = ws_call(&mut socket, 5, "session/op", decide.clone()).await;
    assert_eq!(refused["error"]["data"]["reason"], "too_soon");
    tokio::time::sleep(Duration::from_millis(320)).await;
    let refused = ws_call(&mut socket, 6, "session/op", decide).await;
    assert_eq!(refused["error"]["data"]["reason"], "stale_hash");
    let accepted = ws_call(
        &mut socket,
        7,
        "session/op",
        op(&slot, json!({"type": "user_input", "text": "hello"})),
    )
    .await;
    assert_eq!(accepted["result"]["accepted"], true);
    let mut text = String::new();
    loop {
        let v = next_text(&mut socket).await;
        if event_type(&v) == "text_delta" {
            text.push_str(v["params"]["event"]["text"].as_str().unwrap());
        }
        if event_type(&v) == "turn_finished" {
            break;
        }
    }
    assert_eq!(text, "Hi from the model.");
}
