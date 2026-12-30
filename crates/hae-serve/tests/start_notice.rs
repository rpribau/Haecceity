//! ST3a (SETTINGS-UI.md §6.5, Q6): a weakening logged since the page last kept it is in a paired
//! page's `InitializeResult.weakenings`, and stays there until `settings/seen`; a stdio client
//! is never told. No model is called; temporary folders only.

mod common;

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use hae_config::settings_log::{self, Class, NewEntry, Surface, Viewer, Written};
use hae_host::{Host, Slots, SlotsConfig};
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

const USER: &str = r#"{"learn": {"ledger": false}}"#;

fn weaken(dir: &std::path::Path) {
    settings_log::append(
        &dir.join("state"),
        NewEntry {
            surface: Surface::Web,
            class: Class::Confirmed,
            weakening: true,
            changes: vec![Written {
                path: vec!["isolation".into(), "children".into()],
                old: Some(json!("on")),
                new: Some(json!("off")),
            }],
            undoes: None,
        },
        &[],
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_weakening_is_in_the_paired_pages_initialize_until_seen() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let dir = tempfile::tempdir().unwrap();
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let built = Server::with_slots(
        common::options(port),
        Arc::new(|_| {}),
        slots(dir.path(), USER),
    );
    weaken(dir.path());
    tokio::spawn(hae_serve::serve(listener, built.clone()));
    let running = common::Running {
        server: built.clone(),
        port,
        notices: Arc::default(),
    };

    // stdio: a program, never told.
    let got = answers(&built, &[initialize(None)]).await;
    assert!(got[0]["result"].get("weakenings").is_none(), "{}", got[0]);

    let open = || async {
        let token = running.token().await;
        let mut request = format!("ws://{}/ws", running.host())
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("origin", running.origin().parse().unwrap());
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        ask(&mut socket, &initialize(Some(&token))).await
    };
    let init = open().await;
    assert_eq!(init["result"]["paired"], true, "{init}");
    let said = &init["result"]["weakenings"];
    assert_eq!(said.as_array().map(Vec::len), Some(1), "{init}");
    assert_eq!(
        said[0]["changes"][0]["path"],
        json!(["isolation", "children"])
    );
    assert_eq!(said[0]["weakening"], true);
    // Not marked by the page's start: a second page is told too, until "Keep it".
    assert_eq!(open().await["result"]["weakenings"], *said);
    settings_log::mark_seen(&dir.path().join("state"), &[1], Viewer::Web).unwrap();
    assert!(open().await["result"].get("weakenings").is_none());
    // The terminal's copy is its own.
    let log = settings_log::read(&dir.path().join("state")).unwrap();
    assert!(log[0].unseen_by(Viewer::Serve));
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
