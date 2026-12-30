//! T84 D (test-SBR; SANDBOX-CHILDREN.md `[SA15]`): a page learns, in its `initialize` answer
//! over the WebSocket, that this process's isolation is not fully on, and shows it in its header
//! for the whole session (`ui/tests/isolation.test.tsx` draws the chip from that field). The mode
//! is process-wide (`hae_config::child::set_isolation`, once), so this binary holds this one test.

mod common;

use common::start;
use futures::{SinkExt, StreamExt};
use hae_config::child::{Mode, Policy, Reason};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

#[tokio::test]
async fn a_paired_page_hears_an_isolation_that_is_off() {
    hae_config::child::set_isolation(Mode::Off(Reason::Env), Policy::default(), Policy::default());
    let s = start().await;
    let token = s.token().await;
    let mut request = format!("ws://{}/ws", s.host())
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", s.origin().parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "wire": 1, "token": token,
        "client": {"name": "test", "version": "1"},
        "capabilities": {"interactive": true, "trust_screen": true},
    }});
    socket.send(Message::text(init.to_string())).await.unwrap();
    let reply: Value = loop {
        match socket.next().await.expect("an answer").unwrap() {
            Message::Text(t) => break serde_json::from_str(t.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("{other:?}"),
        }
    };
    let warning = reply["result"]["isolation_warning"]
        .as_str()
        .unwrap_or_default();
    assert!(
        warning.starts_with("isolation: off: turned off for this process (HAE_ISOLATION=off)."),
        "{reply}"
    );
}
