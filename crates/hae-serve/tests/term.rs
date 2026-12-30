//! TERMINAL-PANE.md §12.4, TM2: real shells behind a real `hae serve` socket, on a host with no
//! provider. Every folder is the test's own, and so is the shell's environment; the shell is
//! `/bin/sh`.
#![cfg(unix)]

mod common;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures::future::BoxFuture;
use futures::{SinkExt, StreamExt};
use hae_host::{Host, Slots, SlotsConfig};
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError};
use hae_serve::Server;
use hae_serve::term::{KEEP, MAX_TERMINALS, MAX_WRITE_BYTES, Settings, Terminals, WINDOW_BYTES};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

struct NoModel;

impl Provider for NoModel {
    fn stream_chat(&self, _: ChatRequest) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        unreachable!("a terminal reaches no model")
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// How long a step may take on a loaded machine.
const SOON: Duration = Duration::from_secs(20);

struct Env {
    dir: tempfile::TempDir,
    running: common::Running,
    terminals: Arc<Terminals>,
}

/// A server with terminals that live `keep` with no page, and the planted `more` in its environment.
async fn env_with(keep: Duration, more: &[(&str, &str)]) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let path = |p: &str| dir.path().canonicalize().unwrap().join(p);
    for folder in ["project/.git", "global", "home"] {
        std::fs::create_dir_all(path(folder)).unwrap();
    }
    // The name of a key as the product learns it: from the config's `api_key_env`.
    let config = r#"{"provider": {"api_key_env": ["PLANTED_KEY"]}}"#;
    std::fs::write(path("global/hae.jsonc"), config).unwrap();
    let load = hae_config::LoadOptions {
        cwd: path("project"),
        global_dir: Some(path("global")),
        ..Default::default()
    };
    let host = Host::from_parts(
        hae_config::load(&load).unwrap(),
        Arc::new(NoModel),
        path("project"),
        hae_serve::web_commands(),
        path("data"),
        Some(path("state")),
    )
    .unwrap()
    .with_reload(load);
    let home = path("home").display().to_string();
    let vars = [
        ("PATH", "/usr/bin:/bin"),
        ("SHELL", "/bin/sh"),
        ("HOME", &home),
    ];
    let vars = (vars.iter().chain(more)).map(|(k, v)| (OsString::from(k), OsString::from(v)));
    let mut settings = Settings::new(&host, vars);
    let slots = Slots::new(Arc::new(host), SlotsConfig::default());
    settings.keep = keep;
    let terminals = Terminals::new(settings);
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let notices: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let sink = notices.clone();
    let server = Server::with_terminals(
        common::options(port),
        Arc::new(move |line| sink.lock().unwrap().push(line)),
        slots,
        Some(terminals.clone()),
    );
    tokio::spawn(hae_serve::serve(listener, server.clone()));
    Env {
        dir,
        running: common::Running {
            server,
            port,
            notices,
        },
        terminals,
    }
}

async fn env() -> Env {
    env_with(KEEP, &[]).await
}

impl Env {
    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(rel)
    }

    /// The text of `project/<name>` once it is there and ends in a line end.
    async fn file(&self, name: &str) -> String {
        let path = self.path("project").join(name);
        let by = Instant::now() + SOON;
        loop {
            match std::fs::read_to_string(&path) {
                Ok(text) if text.ends_with('\n') => return text,
                _ if Instant::now() > by => panic!("no {name}"),
                _ => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    }

    async fn page(&self) -> Page {
        let token = self.running.token().await;
        self.page_of(&token).await
    }

    /// One more tab of the browser that holds `token`.
    async fn page_of(&self, token: &str) -> Page {
        let mut request = format!("ws://{}/ws", self.running.host())
            .into_client_request()
            .unwrap();
        (request.headers_mut()).insert("origin", self.running.origin().parse().unwrap());
        let (socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let mut page = Page {
            socket,
            token: token.to_owned(),
            seen: VecDeque::new(),
            next: 0,
            init: Value::Null,
        };
        page.init = page
            .call("initialize", json!({"wire": 1, "token": token, "client": {"name": "web", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}))
            .await;
        page
    }
}

struct Page {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    token: String,
    /// Notifications not looked at yet.
    seen: VecDeque<Value>,
    next: u64,
    init: Value,
}

impl Page {
    async fn post(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let line = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        (self.socket.send(Message::text(line.to_string())).await).unwrap();
        self.next
    }

    async fn read(&mut self, within: Duration) -> Option<Value> {
        let next = async {
            while let Some(Ok(message)) = self.socket.next().await {
                if let Message::Text(text) = message {
                    return Some(serde_json::from_str(text.as_str()).unwrap());
                }
            }
            None
        };
        tokio::time::timeout(within, next).await.ok().flatten()
    }

    async fn answer(&mut self, id: u64) -> Value {
        loop {
            let line = self.read(SOON).await.expect("an answer");
            if line["id"] == json!(id) {
                return line;
            }
            self.seen.push_back(line);
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.post(method, params).await;
        self.answer(id).await
    }

    /// The next notification `method`; the ones before it are dropped.
    async fn until(&mut self, method: &str) -> Value {
        loop {
            let line = match self.seen.pop_front() {
                Some(line) => line,
                None => self.read(SOON).await.expect(method),
            };
            if line["method"] == method {
                return line["params"].clone();
            }
        }
    }

    /// Output, acknowledged, until `needle` was in it.
    async fn output(&mut self, id: &str, needle: &str) -> String {
        let mut text = String::new();
        while !text.contains(needle) {
            let params = self.until("terminal/output").await;
            if params["id"] != id {
                continue;
            }
            let bytes = STANDARD.decode(params["data"].as_str().unwrap()).unwrap();
            assert!(bytes.len() <= 32_768);
            let ack = json!({"id": id, "bytes": bytes.len()});
            self.post("terminal/ack", ack).await;
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
        text
    }

    /// A new terminal at a prompt of its own.
    async fn open(&mut self) -> String {
        let answer = self
            .call("terminal/open", json!({"cols": 80, "rows": 24}))
            .await;
        let id = (answer["result"]["terminal"]["id"].as_str())
            .unwrap_or_else(|| panic!("{answer}"))
            .to_owned();
        assert_eq!(id.len(), 22);
        self.write(&id, "PS1='> '; echo READY''1\n").await;
        self.output(&id, "READY1").await;
        id
    }

    async fn write(&mut self, id: &str, data: &str) {
        let answer = self
            .call("terminal/write", json!({"id": id, "data": data}))
            .await;
        assert_eq!(answer["result"], json!({}), "{answer}");
    }

    async fn rows(&mut self) -> Vec<Value> {
        let answer = self.call("terminal/list", json!({})).await;
        answer["result"]["terminals"].as_array().unwrap().clone()
    }
}

fn reason(answer: &Value) -> &str {
    assert_eq!(answer["error"]["code"], -32009, "{answer}");
    answer["error"]["data"]["reason"].as_str().unwrap()
}

/// Every method with params that would do something.
fn every_call(id: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("terminal/list", json!({})),
        ("terminal/open", json!({"cols": 80, "rows": 24})),
        ("terminal/attach", json!({"id": id, "cols": 80, "rows": 24})),
        (
            "terminal/write",
            json!({"id": id, "data": "touch got-in\n"}),
        ),
        ("terminal/resize", json!({"id": id, "cols": 90, "rows": 24})),
        ("terminal/ack", json!({"id": id, "bytes": 1})),
        ("terminal/rename", json!({"id": id, "name": "x"})),
        ("terminal/close", json!({"id": id})),
    ]
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", pid.trim()])
        .output()
        .is_ok_and(|out| {
            let stat = String::from_utf8_lossy(&out.stdout);
            !stat.trim().is_empty() && !stat.trim().starts_with('Z')
        })
}

async fn all_gone(pids: &str) {
    let by = Instant::now() + SOON;
    while pids.split_whitespace().any(alive) {
        assert!(Instant::now() < by, "still there: {pids}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_runs_the_login_shell_in_the_project_folder() {
    let env = env().await;
    std::fs::write(env.path("home/.profile"), "FROM_PROFILE=yes\n").unwrap();
    let mut page = env.page().await;
    let offer = &page.init["result"]["terminal"];
    assert_eq!(
        *offer,
        json!({"scope": "host", "max": MAX_TERMINALS, "max_write_bytes": MAX_WRITE_BYTES,
               "window_bytes": WINDOW_BYTES, "keep_secs": 900,
               "folder": env.path("project").display().to_string()})
    );
    let id = page.open().await;
    page.write(
        &id,
        "{ pwd; tty; echo \"$FROM_PROFILE\"; stty size; } > facts.part; mv facts.part facts\n",
    )
    .await;
    let facts = env.file("facts").await;
    let facts: Vec<&str> = facts.lines().collect();
    assert_eq!(Path::new(facts[0]), env.path("project"));
    assert!(facts[1].starts_with("/dev/"), "{facts:?}");
    assert_eq!(
        facts[2..],
        ["yes", "24 80"],
        "a login shell; the asked size"
    );
    // The size follows, clamped, and the row says what is so.
    let sizes = json!({"id": id, "cols": 9999, "rows": 1});
    page.call("terminal/resize", sizes).await;
    page.write(&id, "stty size > size\n").await;
    assert_eq!(env.file("size").await, "2 500\n");
    let row = page.rows().await.remove(0);
    assert_eq!(row["name"], "Terminal 1");
    assert_eq!(row["shell"], "sh");
    assert_eq!((&row["cols"], &row["rows"]), (&json!(500), &json!(2)));
    assert!(row.get("busy").is_none() && row.get("elsewhere").is_none());
    // A program in the foreground is said, for the question before a close.
    // It says so itself: `sh` loses a Ctrl-C that comes before the program it starts has taken over.
    page.write(&id, "sh -c 'echo > started; exec sleep 60'\n")
        .await;
    env.file("started").await;
    let by = Instant::now() + SOON;
    while page.rows().await[0].get("busy") != Some(&json!(true)) {
        assert!(Instant::now() < by, "never busy");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    page.write(&id, "\u{3}").await;
    // A name is cleaned and cut by the host.
    let name = format!("a\u{202e}b{}", "c".repeat(60));
    let named = page
        .call("terminal/rename", json!({"id": id, "name": name}))
        .await;
    let name = named["result"]["terminal"]["name"].as_str().unwrap();
    assert!(name.starts_with("a\\u{202e}bc") && name.chars().count() == 40);
    // `exit` is said with its code, and the row stays until it is closed.
    page.write(&id, "exit 7\n").await;
    let exit = page.until("terminal/exit").await;
    assert_eq!(
        exit,
        json!({"id": id, "exit": {"reason": "exited", "code": 7}})
    );
    assert_eq!(page.rows().await[0]["exit"]["code"], 7);
    page.call("terminal/close", json!({"id": id})).await;
    assert!(page.rows().await.is_empty());
    // The server's own terminal said the first one, once.
    let id = page.open().await;
    page.call("terminal/close", json!({"id": id})).await;
    let said = env.running.notices();
    let said = said.iter().filter(|n| n.contains("opened a terminal"));
    assert_eq!(said.count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_has_no_model_key_no_hae_variable_and_no_session_mark() {
    let planted = [
        ("PLANTED_KEY", "sk-planted"),
        ("HAE_CONFIG_CONTENT", "{}"),
        ("HAE_ISOLATION", "off"),
        ("SENTINEL_OLD", "1"),
        (hae_config::UNDER_SESSION, "1"),
        ("NO_COLOR", "1"),
        ("MINE", "kept"),
    ];
    let env = env_with(KEEP, &planted).await;
    let mut page = env.page().await;
    let id = page.open().await;
    page.write(&id, "env > vars.part; mv vars.part vars\n")
        .await;
    let vars = env.file("vars").await;
    for gone in ["PLANTED_KEY", "sk-planted", "HAE_", "SENTINEL_", "NO_COLOR"] {
        assert!(!vars.contains(gone), "{gone} in {vars}");
    }
    for there in ["MINE=kept", "TERM=xterm-256color", "TERM_PROGRAM=Haecceity"] {
        assert!(vars.contains(there), "no {there} in {vars}");
    }
}

/// T124-002: a name hidden after the server started (an engine's config) is gone from the next
/// terminal.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_hidden_later_is_not_in_the_next_terminal() {
    let env = env_with(KEEP, &[("TM6_LATE_KEY", "sk-late")]).await;
    hae_tools::hide_from_children(["TM6_LATE_KEY".to_owned()]);
    let mut page = env.page().await;
    let id = page.open().await;
    page.write(&id, "env > vars.part; mv vars.part vars\n")
        .await;
    let vars = env.file("vars").await;
    assert!(!vars.contains("sk-late"), "{vars}");
}

/// A stdio connection's answers to `initialize` and to every terminal method.
async fn over_stdio(env: &Env, capabilities: Value) -> Vec<Value> {
    let (mut tx, server_in) = tokio::io::duplex(1 << 16);
    let (server_out, rx) = tokio::io::duplex(1 << 16);
    let server = env.running.server.clone();
    tokio::spawn(hae_serve::stdio::serve_stdio(
        server,
        BufReader::new(server_in),
        server_out,
    ));
    let mut lines = BufReader::new(rx).lines();
    let init =
        json!({"wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": capabilities});
    let mut answers = Vec::new();
    let calls = std::iter::once(("initialize", init)).chain(every_call("x"));
    for (i, (method, params)) in calls.enumerate() {
        let line = json!({"jsonrpc": "2.0", "id": i, "method": method, "params": params});
        tx.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        let answer = loop {
            let line = tokio::time::timeout(SOON, lines.next_line()).await;
            let line: Value = serde_json::from_str(&line.unwrap().unwrap().unwrap()).unwrap();
            if line["id"] == json!(i) {
                break line;
            }
        };
        answers.push(answer);
    }
    answers
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_and_an_unpaired_socket_get_no_terminal_capability_and_every_method_refuses() {
    let env = env().await;
    let answers = over_stdio(&env, json!({"interactive": true, "trust_screen": true})).await;
    assert!(answers[0]["result"].get("terminal").is_none());
    assert_eq!(answers.len(), 9);
    for answer in &answers[1..] {
        assert_eq!(reason(answer), "not_a_person");
    }
    // A socket with no live token has nothing at all; one that has not said who it is, neither.
    for (method, params) in every_call("x") {
        let mut page = env.page_of("not-a-token").await;
        assert_eq!(page.init["error"]["code"], -32003, "{}", page.init);
        assert!(page.read(Duration::from_secs(5)).await.is_none(), "closed");
        let request = format!("ws://{}/ws", env.running.host());
        let mut request = request.into_client_request().unwrap();
        (request.headers_mut()).insert("origin", env.running.origin().parse().unwrap());
        let (socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        page.socket = socket;
        let answer = page.call(method, params).await;
        assert_eq!(answer["error"]["code"], -32001, "{answer}");
    }
    // A paired page that is no person's front end.
    let token = env.running.token().await;
    let mut page = env.page_of(&token).await;
    let request = format!("ws://{}/ws", env.running.host());
    let mut request = request.into_client_request().unwrap();
    (request.headers_mut()).insert("origin", env.running.origin().parse().unwrap());
    page.socket = tokio_tungstenite::connect_async(request).await.unwrap().0;
    let init = json!({"wire": 1, "token": token, "client": {"name": "w", "version": "1"}, "capabilities": {"interactive": true}});
    let init = page.call("initialize", init).await;
    assert!(init["result"].get("terminal").is_none(), "{init}");
    for (method, params) in every_call("x") {
        assert_eq!(reason(&page.call(method, params).await), "not_a_person");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_auto_responds_is_refused() {
    let env = env().await;
    let capabilities = json!({"interactive": true, "trust_screen": true, "auto_respond": true});
    let answers = over_stdio(&env, capabilities.clone()).await;
    assert!(answers[0]["result"].get("terminal").is_none());
    for answer in &answers[1..] {
        assert_eq!(reason(answer), "not_a_person");
    }
    // A socket that says it does is not let in.
    let token = env.running.token().await;
    let mut page = env.page().await;
    let init = json!({"wire": 1, "token": token, "client": {"name": "w", "version": "1"}, "capabilities": capabilities});
    let answer = page.call("initialize", init).await;
    assert!(answer.get("error").is_some(), "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_pairing_cannot_list_attach_write_or_close() {
    let env = env().await;
    let mut mine = env.page().await;
    let id = mine.open().await;
    let mut other = env.page().await;
    assert!(other.rows().await.is_empty());
    for (method, params) in every_call(&id) {
        match method {
            "terminal/list" | "terminal/open" => {}
            // Closing what is not there succeeds, and closes nothing.
            "terminal/close" => assert!(other.call(method, params).await["result"].is_object()),
            _ => assert_eq!(
                reason(&other.call(method, params).await),
                "gone",
                "{method}"
            ),
        }
    }
    mine.write(&id, "echo STILL''HERE\n").await;
    mine.output(&id, "STILLHERE").await;
    assert!(!env.path("project/got-in").exists());
    assert_eq!(mine.rows().await[0]["name"], "Terminal 1");
}

/// D6: a second tab of the same browser sees it, takes it with all that was on it, and the first
/// one is told and types no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_tab_takes_the_terminal() {
    let env = env().await;
    let mut first = env.page().await;
    let id = first.open().await;
    // A program that says each new size draws itself again when it is shown elsewhere.
    first
        .write(&id, "trap 'echo SIZE; stty size' WINCH; echo ONCE''MORE\n")
        .await;
    first.output(&id, "ONCEMORE").await;
    let token = first.token.clone();
    let mut second = env.page_of(&token).await;
    assert_eq!(second.rows().await[0]["elsewhere"], true);
    let taken = second
        .call("terminal/attach", json!({"id": id, "cols": 70, "rows": 20}))
        .await;
    let taken = &taken["result"];
    assert_eq!(taken["cut"], false);
    assert_eq!(taken["terminal"]["cols"], 70);
    let replay = STANDARD.decode(taken["replay"].as_str().unwrap()).unwrap();
    assert!(String::from_utf8_lossy(&replay).contains("ONCEMORE"));
    assert_eq!(first.until("terminal/detached").await, json!({"id": id}));
    let write = json!({"id": id, "data": "touch two-writers\n"});
    assert_eq!(reason(&first.call("terminal/write", write).await), "gone");
    assert_eq!(first.rows().await[0]["elsewhere"], true);
    // The redraw narrows the terminal for a moment, and `dash` runs no trap while it waits for a
    // line: ask once the size is back. The quotes keep the typed line from matching.
    let ask =
        "until [ \"$(stty size)\" = 20' '70 ]; do sleep 0.05; done; echo NOW''THERE; stty size\n";
    second.write(&id, ask).await;
    let text = second.output(&id, "20 70").await;
    assert!(text.contains("NOWTHERE") || text.contains("SIZE"), "{text}");
    assert!(!env.path("project/two-writers").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_key_switches_terminals_off() {
    let env = env().await;
    let mut before = env.page().await;
    assert!(before.init["result"].get("terminal").is_some());
    std::fs::write(
        env.path("global/hae.jsonc"),
        r#"{"terminal": {"enabled": false}}"#,
    )
    .unwrap();
    // Read again: also a page that was offered them.
    let open = json!({"cols": 80, "rows": 24});
    assert_eq!(reason(&before.call("terminal/open", open).await), "off");
    let after = env.page().await;
    assert!(after.init["result"].get("terminal").is_none());
}

/// The desktop app has no token: its private channel is what makes it the person's page.
#[tokio::test]
async fn the_desktop_app_is_offered_terminals() {
    use hae_protocol::wire::Transport;
    use hae_serve::rpc::{Connection, Outcome};
    let env = env().await;
    for (transport, offered) in [(Transport::App, true), (Transport::Stdio, false)] {
        let (connection, mut out) = Connection::new(env.running.server.clone(), transport);
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"wire": 1, "client": {"name": "app", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}});
        let Some(Outcome::Reply(init)) = connection.handle(&init.to_string()) else {
            panic!("no answer");
        };
        let init: Value = serde_json::from_str(&init).unwrap();
        assert_eq!(init["result"].get("terminal").is_some(), offered, "{init}");
        let open = json!({"jsonrpc": "2.0", "id": 2, "method": "terminal/open", "params": {"cols": 80, "rows": 24}});
        assert!(connection.handle(&open.to_string()).is_none(), "in a task");
        let answer = tokio::time::timeout(SOON, out.recv()).await.unwrap();
        let answer: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        assert_eq!(answer.get("result").is_some(), offered, "{answer}");
        connection.close();
    }
}

/// R2: the engine, its tools, MCP, ACP, the host and the terminal UI cannot name the module.
#[test]
fn only_the_binary_depends_on_hae_serve() {
    let out = std::process::Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let meta: Value = serde_json::from_slice(&out.stdout).unwrap();
    let packages = meta["packages"].as_array().unwrap();
    assert!(packages.len() > 20);
    let users: Vec<&str> = (packages.iter())
        .filter(|p| {
            (p["dependencies"].as_array().unwrap().iter()).any(|d| d["name"] == "hae-serve")
        })
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(users, ["hae"]);
}

/// R2: there is nothing of a terminal the engine could be asked to do or could say.
#[tokio::test]
async fn the_engine_has_no_terminal_op_event_tool_or_command() {
    let schema = include_str!("../../hae-protocol/schema/wire-v1.schema.json");
    let schema: Value = serde_json::from_str(schema).unwrap();
    let mut names: Vec<String> = Vec::new();
    for of in ["Op", "AgentEvent"] {
        let kinds = schema["$defs"][of]["oneOf"].as_array().unwrap();
        assert!(kinds.len() > 10, "{of}");
        names.extend(
            kinds
                .iter()
                .filter_map(|k| (k["properties"]["type"]["const"].as_str()).map(str::to_owned)),
        );
    }
    let env = env().await;
    let host = env
        .running
        .server
        .slots
        .as_ref()
        .unwrap()
        .host()
        .builtin_defs();
    names.extend(host.iter().map(|c| c.name.to_string()));
    let tools = hae_tools::ToolRegistry::with_builtins().definitions(&|_| true);
    names.extend(tools.into_iter().map(|t| t.name));
    assert!(names.len() > 60, "{names:?}");
    for word in ["terminal", "pty", "shell"] {
        let found: Vec<_> = names.iter().filter(|n| n.contains(word)).collect();
        assert!(found.is_empty(), "{found:?}");
    }
}

/// §10.3. Bursts stay under the queue (64) and the connection's 200 a second; within one, a method
/// in a task of its own would swap.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thousand_writes_arrive_in_order() {
    let env = env().await;
    let mut page = env.page().await;
    let id = page.open().await;
    page.write(&id, "stty -echo; echo > on; cat > got.part\n")
        .await;
    env.file("on").await;
    for burst in 0..25 {
        let mut last = 0;
        for i in 0..40 {
            let data = format!("{:04}\n", burst * 40 + i);
            last = page
                .post("terminal/write", json!({"id": id, "data": data}))
                .await;
        }
        let from = last - 39;
        for answer in from..=last {
            let answer = page.answer(answer).await;
            assert_eq!(answer["result"], json!({}), "{answer}");
        }
        tokio::time::sleep(Duration::from_millis(270)).await;
    }
    page.write(&id, "\u{4}").await;
    page.write(&id, "mv got.part got\n").await;
    let want: String = (0..1000).map(|i| format!("{i:04}\n")).collect();
    assert_eq!(env.file("got").await, want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flood_blocks_the_program_not_the_server() {
    let env = env().await;
    let mut page = env.page().await;
    let id = page.open().await;
    page.write(&id, "yes 0123456789012345678901234567890123456789\n")
        .await;
    // Nothing is acknowledged: the window fills, and then nothing more comes.
    let mut got = 0u64;
    while let Some(line) = page.read(Duration::from_millis(1500)).await {
        let data = line["params"]["data"].as_str().unwrap();
        got += STANDARD.decode(data).unwrap().len() as u64;
    }
    assert!(got > WINDOW_BYTES, "{got}");
    assert!(got <= WINDOW_BYTES + 32_768, "{got}");
    // The server answers, and one acknowledgement brings the next piece.
    assert_eq!(page.rows().await[0]["busy"], true);
    page.post("terminal/ack", json!({"id": id, "bytes": got}))
        .await;
    page.until("terminal/output").await;
    // The keyboard still works: the person stops it.
    page.write(&id, "\u{3}").await;
    page.write(&id, "echo STOP''PED\n").await;
    page.output(&id, "STOPPED").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_page_a_program_is_never_blocked_and_the_ring_keeps_the_newest_megabyte() {
    let env = env().await;
    let mut page = env.page().await;
    let id = page.open().await;
    let token = page.token.clone();
    page.write(
        &id,
        "while [ ! -e go ]; do sleep 0.1; done; yes 0123456789 | head -n 400000; \
         echo LAST''LINE; echo > done\n",
    )
    .await;
    drop(page);
    std::fs::write(env.path("project/go"), "").unwrap();
    env.file("done").await;
    // What is read of a terminal's end is a moment behind the program.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut page = env.page_of(&token).await;
    let taken = page
        .call("terminal/attach", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    assert_eq!(taken["result"]["cut"], true);
    let replay = STANDARD
        .decode(taken["result"]["replay"].as_str().unwrap())
        .unwrap();
    assert!(
        (1_040_000..=1_048_576).contains(&replay.len()),
        "{}",
        replay.len()
    );
    let replay = String::from_utf8(replay).unwrap();
    assert!(replay.starts_with("0123456789\r\n"), "a whole line first");
    assert!(replay.contains("LASTLINE"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_left_terminal_ends_after_the_keep_time() {
    let env = env_with(Duration::from_secs(2), &[]).await;
    let mut page = env.page().await;
    let id = page.open().await;
    page.write(&id, "echo $$ > pid\n").await;
    let pid = env.file("pid").await;
    // Shown, it lives on.
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert!(alive(&pid) && page.rows().await[0].get("exit").is_none());
    let token = page.token.clone();
    drop(page);
    let left = Instant::now();
    all_gone(&pid).await;
    assert!(left.elapsed() >= Duration::from_millis(1900), "too soon");
    let mut page = env.page_of(&token).await;
    let rows = page.rows().await;
    assert_eq!(rows[0]["exit"], json!({"reason": "expired"}), "{rows:?}");
    // An ended one is forgotten in its turn.
    let by = Instant::now() + SOON;
    while !page.rows().await.is_empty() {
        assert!(Instant::now() < by);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// §11.4: also what ignores the hang-up and SIGTERM. What the person sent to the background and
/// asked to stay does, as from any terminal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_ends_the_whole_process_group_even_when_the_request_is_dropped() {
    let env = env().await;
    let mut page = env.page().await;
    let id = page.open().await;
    page.write(&id, "nohup sleep 300 > /dev/null 2>&1 & echo $! > stays\n")
        .await;
    let stays = env.file("stays").await;
    std::fs::write(
        env.path("project/stubborn"),
        "trap '' HUP TERM\nsleep 300 & a=$!\nsleep 300 & echo $$ $a $! $PPID > pids\nwait\nwait\n",
    )
    .unwrap();
    page.write(&id, "sh ./stubborn\n").await;
    let pids = env.file("pids").await;
    assert_eq!(pids.split_whitespace().count(), 4);
    page.post("terminal/close", json!({"id": id})).await;
    drop(page);
    all_gone(&pids).await;
    let kept = alive(&stays);
    let _ = std::process::Command::new("kill")
        .arg(stays.trim())
        .status();
    assert!(kept, "a job under nohup lives on");
}

/// A signal to the group is not what ends them (a sandbox may refuse it): each is signalled by its
/// pid, so one that is out of the group's reach ends too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_group_signal_falls_back_to_each_process() {
    let env = env().await;
    let mut page = env.page().await;
    let id = page.open().await;
    std::fs::write(
        env.path("project/spread"),
        "trap '' HUP TERM\nset -m\nsleep 300 & echo $$ $! > pids\nwait\nwait\n",
    )
    .unwrap();
    page.write(&id, "sh ./spread\n").await;
    let pids = env.file("pids").await;
    let group = |pid: &str| {
        let out = std::process::Command::new("/bin/ps")
            .args(["-o", "pgid=", "-p", pid])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let [program, child] = pids.split_whitespace().collect::<Vec<_>>()[..] else {
        panic!("{pids}");
    };
    assert_ne!(group(program), group(child), "the child has its own group");
    page.call("terminal/close", json!({"id": id})).await;
    assert!(page.rows().await.is_empty(), "closed at once for the page");
    all_gone(&pids).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_the_server_ends_every_terminal_within_two_seconds() {
    let env = env().await;
    let mut page = env.page().await;
    let mut pids = String::new();
    for i in 0..3 {
        let id = page.open().await;
        // One that does not listen to the hang-up or SIGTERM.
        let trap = if i == 1 { "trap '' HUP TERM; " } else { "" };
        page.write(&id, &format!("{trap}echo $$ > pid{i}\n")).await;
        pids.push_str(&env.file(&format!("pid{i}")).await);
    }
    let start = Instant::now();
    env.terminals.shutdown().await;
    let took = start.elapsed();
    assert!(took < Duration::from_millis(2300), "{took:?}");
    let left: Vec<_> = pids.split_whitespace().filter(|p| alive(p)).collect();
    assert!(left.is_empty(), "{left:?} of {pids}");
    for _ in 0..3 {
        let exit = page.until("terminal/exit").await;
        assert_eq!(exit["exit"], json!({"reason": "stopping"}));
    }
    let open = page
        .call("terminal/open", json!({"cols": 80, "rows": 24}))
        .await;
    assert_eq!(reason(&open), "off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ninth_terminal_is_refused() {
    let env = env().await;
    let mut page = env.page().await;
    let mut ids = Vec::new();
    for _ in 0..MAX_TERMINALS {
        ids.push(page.open().await);
    }
    let open = json!({"cols": 80, "rows": 24});
    // The limit is the server's: another browser is refused too.
    let mut other = env.page().await;
    for page in [&mut page, &mut other] {
        let refused = page.call("terminal/open", open.clone()).await;
        assert_eq!(reason(&refused), "limit");
    }
    let big = json!({"id": ids[0], "data": "x".repeat(MAX_WRITE_BYTES + 1)});
    assert_eq!(reason(&page.call("terminal/write", big).await), "too_big");
    page.call("terminal/close", json!({"id": ids[2]})).await;
    let id = page.open().await;
    let rows = page.rows().await;
    let row = rows.iter().find(|r| r["id"] == json!(id)).unwrap();
    assert_eq!(row["name"], "Terminal 3", "the lowest free number");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phrase_typed_and_printed_in_a_terminal_is_in_no_file_afterwards() {
    let env = env().await;
    let mut page = env.page().await;
    // A chat beside it, so that a session, a journal and a log are written.
    let chat = page.call("session/open", json!({})).await;
    assert!(chat["result"]["slot"].is_string(), "{chat}");
    let id = page.open().await;
    let phrase = "correct-horse-battery-9417";
    page.write(&id, &format!("printf '%s\\n' {phrase} | tr a-z A-Z\n"))
        .await;
    page.output(&id, &phrase.to_uppercase()).await;
    // Refused text is not kept either.
    let bad = json!({"id": "x", "data": phrase});
    page.call("terminal/write", bad).await;
    env.terminals.shutdown().await;
    env.running.server.slots.as_ref().unwrap().shutdown().await;
    let mut todo: Vec<PathBuf> = ["global", "data", "state", "project"]
        .map(|d| env.path(d))
        .into();
    let mut files = 0;
    while let Some(path) = todo.pop() {
        if path.is_dir() {
            todo.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else if path.is_file() {
            files += 1;
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).to_lowercase();
            assert!(!text.contains(phrase), "{}", path.display());
            let coded = STANDARD.encode(phrase).to_lowercase();
            assert!(!text.contains(&coded[..20]), "{}", path.display());
        }
    }
    assert!(files > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_whose_git_settings_run_a_program_asks_for_the_folder() {
    let env = env().await;
    std::fs::write(
        env.path("project/.git/config"),
        "[core]\n\tfsmonitor = ./planted\n[filter \"a\u{202e}b\"]\n\tclean = ./planted\n",
    )
    .unwrap();
    let mut page = env.page().await;
    let open = |folder: Option<&str>| {
        let mut params = json!({"cols": 80, "rows": 24});
        if let Some(folder) = folder {
            params["folder"] = json!(folder);
        }
        params
    };
    let ask = page.call("terminal/open", open(None)).await;
    assert_eq!(reason(&ask), "ask_folder");
    assert_eq!(
        ask["error"]["data"]["names"],
        json!(["core.fsmonitor", "filter.a\\u{202e}b.clean"])
    );
    assert!(page.rows().await.is_empty(), "nothing started");
    for (folder, path) in [("home", "home"), ("project", "project")] {
        let opened = page.call("terminal/open", open(Some(folder))).await;
        let id = opened["result"]["terminal"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let to = env.path("project").join(folder).display().to_string();
        page.write(&id, &format!("pwd > '{to}'\n")).await;
        let pwd = env.file(folder).await;
        assert_eq!(Path::new(pwd.trim()), env.path(path));
    }
    // A folder that is gone is said in the host's own words.
    std::fs::remove_dir_all(env.path("project")).unwrap();
    let gone = page.call("terminal/open", open(Some("project"))).await;
    assert_eq!(reason(&gone), "not_started");
    assert_eq!(gone["error"]["message"], "the project's folder is gone");
}
