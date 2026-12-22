//! The catalog verbs over the wire (`catalog/search`, `get`, `add`, `remove`; 0.3.1 §4.5): their
//! dispatch, and the refusals a transport decides (stdio is never paired; the catalog off). The verbs
//! against a registry are `hae-host/tests/catalog.rs` (the fixture registry) and, over a real
//! WebSocket with a planted secret, `hae/tests/serve_e2e.rs`. No test here reaches a registry: every
//! refusal below comes before the fetcher is asked for (`docs/design/V0.3.1.md` §7.2: this file is
//! MC3's).

mod common;

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::codes;
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError};
use hae_serve::Server;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// No model is ever called here.
struct NoModel;

impl Provider for NoModel {
    fn stream_chat(&self, _: ChatRequest) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        Box::pin(async {
            Err(ProviderError::BadRequest {
                message: "no model in this test".into(),
            })
        })
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn slots(dir: &std::path::Path, user: &str) -> Slots {
    let project = dir.join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(dir.join("global/hae.jsonc"), user).unwrap();
    let load = hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(dir.join("global")),
        ..hae_config::LoadOptions::default()
    };
    let host = Host::from_parts(
        hae_config::load(&load).unwrap(),
        Arc::new(NoModel),
        project,
        hae_serve::web_commands(),
        dir.join("data"),
        Some(dir.join("state")),
    )
    .unwrap();
    Slots::new(Arc::new(host), SlotsConfig::default())
}

fn server(dir: &std::path::Path, user: &str) -> Arc<Server> {
    Server::with_slots(common::options(0), Arc::new(|_| {}), slots(dir, user))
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

const USER: &str = r#"{"learn": {"ledger": false}}"#;

/// One request of each verb, with ids from 2.
fn requests() -> Vec<Value> {
    [
        ("catalog/search", json!({"query": "issues"})),
        (
            "catalog/get",
            json!({"name": "io.github.acme/issues", "version": "1.0.0"}),
        ),
        (
            "catalog/add",
            json!({"name": "io.github.acme/issues", "version": "1.0.0", "remote": 0,
            "recipe_hash": "h", "local_name": "acme", "vars": {}}),
        ),
        ("catalog/remove", json!({"local_name": "acme"})),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (method, params))| json!({"jsonrpc": "2.0", "id": i + 2, "method": method, "params": params}))
    .collect()
}

fn initialize(token: Option<&str>) -> Value {
    let mut params = json!({"wire": 1, "client": {"name": "t", "version": "1"},
        "capabilities": {"interactive": true, "trust_screen": true}});
    if let Some(token) = token {
        params["token"] = json!(token);
    }
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params})
}

fn reasons(requests: &[Value], got: &[Value]) -> Vec<String> {
    requests
        .iter()
        .zip(got)
        .map(|(request, answer)| {
            assert_eq!(answer["id"], request["id"], "{answer}");
            assert_eq!(
                answer["error"]["code"],
                json!(codes::CATALOG_REFUSED),
                "{}: {answer}",
                request["method"]
            );
            answer["error"]["data"]["reason"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stdio_connection_is_never_paired() {
    let dir = tempfile::tempdir().unwrap();
    let server = server(dir.path(), USER);
    let mut all = vec![initialize(None)];
    all.extend(requests());
    let got = answers(&server, &all).await;
    assert!(got[0]["result"].is_object(), "{}", got[0]);
    assert_eq!(reasons(&all[1..], &got[1..]), ["not_paired"; 4]);
    assert!(!dir.path().join("global/mcp.json").exists());
    assert!(!dir.path().join("data/mcp-catalog.json").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_catalog_off_refuses_every_verb_first() {
    let dir = tempfile::tempdir().unwrap();
    let server = server(
        dir.path(),
        r#"{"learn": {"ledger": false}, "mcp_catalog": {"enabled": false}}"#,
    );
    let mut all = vec![initialize(None)];
    all.extend(requests());
    let got = answers(&server, &all).await;
    assert_eq!(reasons(&all[1..], &got[1..]), ["disabled"; 4]);
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ask(socket: &mut Socket, request: &Value) -> Value {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    socket
        .send(Message::text(request.to_string()))
        .await
        .unwrap();
    loop {
        match socket.next().await.expect("an answer").unwrap() {
            Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

/// A paired browser gets past the transport's half of the gate: an `add` without a `get` and a
/// `remove` of a server the catalog did not add are the gate's own refusals; bad params are -32602.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_websocket_reaches_the_gate() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let dir = tempfile::tempdir().unwrap();
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // On the port the listener got (the origin check needs it).
    let built = Server::with_slots(
        common::options(port),
        Arc::new(|_| {}),
        slots(dir.path(), USER),
    );
    tokio::spawn(hae_serve::serve(listener, built.clone()));
    let running = common::Running {
        server: built,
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
    let init = ask(&mut socket, &initialize(Some(&token))).await;
    assert_eq!(init["result"]["paired"], true, "{init}");
    let all = requests();
    let add = ask(&mut socket, &all[2]).await;
    let remove = ask(&mut socket, &all[3]).await;
    assert_eq!(
        reasons(&all[2..], &[add, remove]),
        ["get_required", "bad_name"]
    );
    let bad = ask(
        &mut socket,
        &json!({"jsonrpc": "2.0", "id": 9, "method": "catalog/add", "params": {"name": 1}}),
    )
    .await;
    assert_eq!(bad["error"]["code"], json!(codes::INVALID_PARAMS), "{bad}");
    assert!(!dir.path().join("global/mcp.json").exists());
}
