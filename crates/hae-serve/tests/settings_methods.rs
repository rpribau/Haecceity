//! ST2 (SETTINGS-UI.md §6.6 R1, §8): the settings verbs over the wire. Stdio (ACP, `--stdio`, a
//! script) is refused every one of them with `OP_NOT_ALLOWED` and `initialize` does not claim
//! `settings` there; the skill install is refused to stdio like every write (ST7d). A
//! paired WebSocket reads, writes a direct key, confirms a confirmed one 300 ms later, and every
//! other paired window hears `settings/changed`; the file, the log and the terminal line are read
//! back. The verbs' own rules are `hae-host/tests/settings.rs`.

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::codes;
use hae_serve::Server;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const PLANTED: &str = "planted-secret-9Qw2Lp7Zx4Kd";

/// Slots over a set-up host on temporary folders, with an environment of the test's own, that
/// loads its config again for every new chat (as `hae serve`).
fn slots(dir: &std::path::Path) -> Slots {
    let project = dir.join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(
        dir.join("global/hae.jsonc"),
        "// my settings\n{\"learn\": {\"ledger\": false}, \"knowledge\": {\"enabled\": false}}\n",
    )
    .unwrap();
    let p = |d: &str| dir.join(d).display().to_string();
    let env = BTreeMap::from([
        ("HOME".to_owned(), p("home")),
        ("XDG_DATA_HOME".to_owned(), p("data")),
        ("XDG_STATE_HOME".to_owned(), p("state")),
        ("PATH".to_owned(), p("bin")),
        ("HAE_NO_REAL_CLAUDE".to_owned(), "1".to_owned()),
    ]);
    let load = hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(dir.join("global")),
        env,
        cli_overrides: None,
    };
    let loaded = hae_config::load(&load).unwrap();
    let set = hae_host::providers(&loaded, &load);
    let host = Host::setup_in(
        loaded,
        set,
        project,
        hae_serve::web_commands(),
        dir.join("data/hae"),
        Some(dir.join("state")),
    )
    .unwrap()
    .with_reload(load);
    Slots::new(Arc::new(host), SlotsConfig::default())
}

/// Sends each line over a stdio connection and returns the answer to each, in order.
async fn answers(server: &Arc<Server>, requests: &[Value]) -> Vec<Value> {
    let (mut tx, server_in) = tokio::io::duplex(1 << 20);
    let (server_out, client_out) = tokio::io::duplex(1 << 20);
    tokio::spawn(hae_serve::stdio::serve_stdio(
        server.clone(),
        BufReader::new(server_in),
        server_out,
    ));
    let mut lines = BufReader::new(client_out).lines();
    let mut out = Vec::new();
    for request in requests {
        tx.write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        let line = tokio::time::timeout(Duration::from_secs(10), lines.next_line())
            .await
            .expect("an answer within 10 s")
            .unwrap()
            .expect("the server closed");
        out.push(serde_json::from_str(&line).unwrap());
    }
    out
}

fn initialize(token: Option<&str>) -> Value {
    let mut params = json!({"wire": 1, "client": {"name": "t", "version": "1"},
        "capabilities": {"interactive": true, "trust_screen": true}});
    if let Some(token) = token {
        params["token"] = json!(token);
    }
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_is_refused_every_settings_verb() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::with_slots(common::options(0), Arc::new(|_| {}), slots(dir.path()));
    let before = std::fs::read(dir.path().join("global/hae.jsonc")).unwrap();
    let mut requests = vec![initialize(None)];
    let calls = [
        ("settings/get", json!({}), codes::OP_NOT_ALLOWED),
        (
            "settings/set",
            json!({"changes": [{"path": ["compaction", "auto"], "value": false, "h": "absent"}]}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "settings/confirm",
            json!({"id": "0", "hash": "0"}),
            codes::OP_NOT_ALLOWED,
        ),
        ("settings/undo", json!({"entry": 1}), codes::OP_NOT_ALLOWED),
        (
            "settings/seen",
            json!({"entries": [1]}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "settings/file",
            json!({"fix": "private"}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "secrets/set",
            json!({"path": ["mcp", "docs", "headers"], "name": "Authorization", "secret": PLANTED}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "secrets/remove",
            json!({"path": ["mcp", "docs", "headers"], "name": "Authorization"}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "signin/start",
            json!({"what": "mcp", "id": "docs"}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "signin/status",
            json!({"flow": "f1"}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "signin/cancel",
            json!({"flow": "f1"}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "signin/out",
            json!({"what": "mcp", "id": "docs"}),
            codes::OP_NOT_ALLOWED,
        ),
        (
            "skills/install",
            json!({"source": "pdf-reports"}),
            codes::OP_NOT_ALLOWED,
        ),
    ];
    for (i, (method, params, _)) in calls.iter().enumerate() {
        requests.push(json!({"jsonrpc": "2.0", "id": i + 2, "method": method, "params": params}));
    }
    let got = answers(&server, &requests).await;
    assert!(got[0]["result"].get("settings").is_none(), "{}", got[0]);
    for ((_, _, code), answer) in calls.iter().zip(&got[1..]) {
        assert_eq!(answer["error"]["code"], json!(code), "{answer}");
        assert!(!answer.to_string().contains(PLANTED), "{answer}");
    }
    assert_eq!(
        std::fs::read(dir.path().join("global/hae.jsonc")).unwrap(),
        before
    );
    assert!(!dir.path().join("state/settings-log.jsonl").exists());
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn socket(running: &common::Running) -> Socket {
    let mut request = format!("ws://{}/ws", running.host())
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", running.origin().parse().unwrap());
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// The answer to `request` (by id); notifications read on the way are returned too.
async fn ask(socket: &mut Socket, request: &Value) -> (Value, Vec<Value>) {
    socket
        .send(Message::text(request.to_string()))
        .await
        .unwrap();
    let mut notes = Vec::new();
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("an answer within 10 s")
            .expect("open")
            .unwrap();
        if let Message::Text(t) = message {
            let v: Value = serde_json::from_str(t.as_str()).unwrap();
            if v.get("id") == request.get("id") {
                return (v, notes);
            }
            notes.push(v);
        }
    }
}

/// The next notification named `method`.
async fn notification(socket: &mut Socket, method: &str) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a notification within 10 s")
            .expect("open")
            .unwrap();
        if let Message::Text(t) = message {
            let v: Value = serde_json::from_str(t.as_str()).unwrap();
            if v["method"] == method {
                return v;
            }
        }
    }
}

fn call(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_window_saves_confirms_and_the_others_hear_it() {
    let dir = tempfile::tempdir().unwrap();
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let notices: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = notices.clone();
    let built = Server::with_slots(
        common::options(port),
        Arc::new(move |line| sink.lock().unwrap().push(line)),
        slots(dir.path()),
    );
    tokio::spawn(hae_serve::serve(listener, built.clone()));
    let running = common::Running {
        server: built,
        port,
        notices: notices.clone(),
    };
    let token = running.token().await;
    let mut a = socket(&running).await;
    let mut b = socket(&running).await;
    let (init, _) = ask(&mut a, &initialize(Some(&token))).await;
    assert_eq!(init["result"]["settings"], true, "{init}");
    ask(&mut b, &initialize(Some(&token))).await;

    let (got, _) = ask(&mut a, &call(2, "settings/get", json!({}))).await;
    let rows = got["result"]["rows"].as_array().unwrap();
    let h = |path: Value| {
        rows.iter()
            .find(|r| r["path"] == path)
            .map(|r| r["h"].clone())
            .unwrap()
    };
    let (saved, _) = ask(
        &mut a,
        &call(
            3,
            "settings/set",
            json!({"changes": [{"path": ["compaction", "auto"], "value": false, "h": h(json!(["compaction", "auto"]))}]}),
        ),
    )
    .await;
    assert!(
        saved["result"]["saved"]["entry"].as_u64().unwrap() > 0,
        "{saved}"
    );
    let changed = notification(&mut b, "settings/changed").await;
    assert_eq!(
        changed["params"]["keys"],
        json!(["compaction.auto"]),
        "{changed}"
    );

    let (drawn, _) = ask(
        &mut a,
        &call(
            4,
            "settings/set",
            json!({"changes": [{"path": ["team", "publish"], "value": "auto", "h": h(json!(["team", "publish"]))}]}),
        ),
    )
    .await;
    let view = &drawn["result"]["confirm"];
    assert!(view.is_object(), "{drawn}");
    let text = std::fs::read_to_string(dir.path().join("global/hae.jsonc")).unwrap();
    assert!(
        !text.contains("publish"),
        "nothing written before the confirm"
    );
    tokio::time::sleep(Duration::from_millis(320)).await;
    let (done, _) = ask(
        &mut a,
        &call(
            5,
            "settings/confirm",
            json!({"id": view["id"], "hash": view["hash"]}),
        ),
    )
    .await;
    assert!(done["result"]["saved"].is_object(), "{done}");
    let changed = notification(&mut b, "settings/changed").await;
    assert_eq!(
        changed["params"]["keys"],
        json!(["team.publish"]),
        "{changed}"
    );

    let text = std::fs::read_to_string(dir.path().join("global/hae.jsonc")).unwrap();
    assert!(text.starts_with("// my settings"), "comments kept: {text}");
    assert!(
        text.contains("\"publish\": \"auto\"") && text.contains("\"auto\": false"),
        "{text}"
    );
    let log = std::fs::read_to_string(dir.path().join("state/settings-log.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 2, "{log}");
    let said = running.notices();
    assert!(
        said.iter()
            .any(|l| l.starts_with("settings: ") && l.contains("confirmed on the web page")),
        "{said:?}"
    );
}

/// SET-P3's limit: what Settings saved is listed on the same connection, with no restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_a_command_and_a_model_saved_in_settings_are_listed_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let built = Server::with_slots(common::options(port), Arc::new(|_| {}), slots(dir.path()));
    tokio::spawn(hae_serve::serve(listener, built.clone()));
    let running = common::Running {
        server: built,
        port,
        notices: Arc::default(),
    };
    let token = running.token().await;
    let mut a = socket(&running).await;
    ask(&mut a, &initialize(Some(&token))).await;
    for (i, method) in ["commands/list", "agents/list", "models/list"]
        .iter()
        .enumerate()
    {
        let (got, _) = ask(&mut a, &call(2 + i as u64, method, json!({}))).await;
        let text = got["result"].to_string();
        assert!(
            !text.contains("newone") && !text.contains("shipit"),
            "{text}"
        );
    }

    let (got, _) = ask(&mut a, &call(5, "settings/get", json!({}))).await;
    assert!(got["result"]["rows"].is_array(), "{got}");
    let changes: Vec<Value> = [
        (
            json!(["agent", "newone", "description"]),
            json!("Reads things"),
        ),
        (json!(["command", "shipit", "template"]), json!("Ship it")),
        (
            json!(["models", "openrouter/acme/newone", "context_window"]),
            json!(2000),
        ),
    ]
    .into_iter()
    .map(|(path, value)| json!({"path": path, "value": value, "h": "absent"}))
    .collect();
    for (i, change) in changes.into_iter().enumerate() {
        let id = 10 + 3 * i as u64;
        ask(&mut a, &call(id, "settings/get", json!({}))).await;
        let (mut saved, _) = ask(
            &mut a,
            &call(id + 1, "settings/set", json!({"changes": [change]})),
        )
        .await;
        if let Some(view) = saved["result"].get("confirm").cloned() {
            tokio::time::sleep(Duration::from_millis(320)).await;
            let params = json!({"id": view["id"], "hash": view["hash"]});
            saved = ask(&mut a, &call(id + 2, "settings/confirm", params))
                .await
                .0;
        }
        assert!(saved["result"]["saved"].is_object(), "{saved}");
    }

    let (got, _) = ask(&mut a, &call(30, "commands/list", json!({}))).await;
    assert!(got["result"].to_string().contains("\"shipit\""), "{got}");
    let (got, _) = ask(&mut a, &call(31, "agents/list", json!({}))).await;
    for list in ["agents", "subagents"] {
        let rows = got["result"][list].as_array().unwrap();
        assert!(rows.iter().any(|r| r["name"] == "newone"), "{list}: {got}");
    }
    let (got, _) = ask(&mut a, &call(32, "models/list", json!({}))).await;
    assert!(
        got["result"].to_string().contains("openrouter/acme/newone"),
        "{got}"
    );
}
