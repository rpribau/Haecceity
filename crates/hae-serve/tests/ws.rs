//! The WebSocket transport with a real client (`tokio-tungstenite`): the §9.2 Rust rows
//! "another origin's page opens /ws" (the upgrade half), "forged, missing or stale token; a
//! request before initialize; a 9th token" and "`auto_respond` over WebSocket", and the WIRE §2
//! framing rules (text only, size limit, batches, client notifications).

mod common;

use common::{Running, start};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error, Message};

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(s: &Running, origin: Option<&str>) -> Result<Socket, Error> {
    let mut request = format!("ws://{}/ws", s.host())
        .into_client_request()
        .unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
    }
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(socket, _)| socket)
}

fn initialize(token: Option<&str>) -> String {
    let mut params = json!({
        "wire": 1,
        "client": { "name": "test", "version": "1" },
        "capabilities": { "interactive": true, "trust_screen": true }
    });
    if let Some(token) = token {
        params["token"] = json!(token);
    }
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params }).to_string()
}

async fn ask(socket: &mut Socket, text: &str) -> Value {
    socket.send(Message::text(text)).await.unwrap();
    loop {
        match socket.next().await.expect("an answer").unwrap() {
            Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

/// The close code the server sent next (after any text).
async fn closed_with(socket: &mut Socket) -> Option<CloseCode> {
    while let Some(message) = socket.next().await {
        match message {
            Ok(Message::Close(frame)) => return frame.map(|f| f.code),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

#[tokio::test]
async fn row_another_origins_page_cannot_open_the_websocket() {
    let s = start().await;
    let evil = format!("http://127.0.0.1:{}", s.port.wrapping_add(1));
    for origin in [Some(evil.as_str()), Some("null"), None] {
        match connect(&s, origin).await {
            Err(Error::Http(response)) => assert_eq!(response.status(), 403, "{origin:?}"),
            other => panic!("{origin:?}: {:?}", other.map(|_| ())),
        }
    }
}

#[tokio::test]
async fn row_forged_missing_or_stale_token_is_32003_and_close_1008() {
    let s = start().await;
    // a token from another (stopped) server run: tokens live in memory only
    let other = start().await;
    let stale = other.token().await;
    let forged = "A".repeat(43);
    for token in [Some(stale.as_str()), Some(forged.as_str()), Some(""), None] {
        let mut socket = connect(&s, Some(&s.origin())).await.unwrap();
        let reply = ask(&mut socket, &initialize(token)).await;
        assert_eq!(reply["error"]["code"], -32003, "{token:?}: {reply}");
        assert_eq!(
            closed_with(&mut socket).await,
            Some(CloseCode::Policy),
            "{token:?}"
        );
    }
    // the token is checked before the wire version
    let mut socket = connect(&s, Some(&s.origin())).await.unwrap();
    let bad_wire = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "wire": 2, "client": { "name": "t", "version": "1" } } });
    let reply = ask(&mut socket, &bad_wire.to_string()).await;
    assert_eq!(reply["error"]["code"], -32003, "{reply}");
}

#[tokio::test]
async fn row_a_request_before_initialize_is_32001() {
    let s = start().await;
    let mut socket = connect(&s, Some(&s.origin())).await.unwrap();
    let reply = ask(
        &mut socket,
        r#"{"jsonrpc":"2.0","id":7,"method":"session/list","params":{}}"#,
    )
    .await;
    assert_eq!(reply["error"]["code"], -32001, "{reply}");
    assert_eq!(reply["id"], 7);
    // still open: initialize can follow
    let token = s.token().await;
    let reply = ask(&mut socket, &initialize(Some(&token))).await;
    assert!(reply["result"].is_object(), "{reply}");
}

#[tokio::test]
async fn row_a_ninth_token_is_refused() {
    let s = start().await;
    for _ in 0..8 {
        s.token().await;
    }
    let link = s.server.new_link();
    let secret = link.split("#pair=").nth(1).unwrap();
    assert_eq!(s.pair(secret).await.status, 403);
}

#[tokio::test]
async fn row_auto_respond_over_websocket_is_32602() {
    let s = start().await;
    let token = s.token().await;
    let mut socket = connect(&s, Some(&s.origin())).await.unwrap();
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "wire": 1, "token": token, "client": { "name": "t", "version": "1" },
        "capabilities": { "auto_respond": true } } });
    let reply = ask(&mut socket, &request.to_string()).await;
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    assert_eq!(reply["error"]["data"]["field"], "capabilities.auto_respond");
}

#[tokio::test]
async fn a_paired_browser_initializes_once() {
    let s = start().await;
    let token = s.token().await;
    let mut socket = connect(&s, Some(&s.origin())).await.unwrap();
    let reply = ask(&mut socket, &initialize(Some(&token))).await;
    let result = &reply["result"];
    assert_eq!(result["wire"], 1);
    assert_eq!(result["protocol"], hae_protocol::PROTOCOL_VERSION);
    assert_eq!(result["transport"], "websocket");
    assert_eq!(result["paired"], true);
    assert_eq!(result["yolo_allowed"], false);
    assert_eq!(result["limits"]["max_message_bytes"], 4 * 1024 * 1024);
    assert_eq!(result["limits"]["max_live_sessions"], 4);
    assert!(result["connection_id"].as_str().unwrap().starts_with('c'));
    let again = ask(&mut socket, &initialize(Some(&token))).await;
    assert_eq!(again["error"]["code"], -32600, "{again}");
    // methods of UI4b are not answered by this shell
    let list = ask(
        &mut socket,
        r#"{"jsonrpc":"2.0","id":3,"method":"session/list","params":{}}"#,
    )
    .await;
    assert_eq!(list["error"]["code"], -32601, "{list}");
}

#[tokio::test]
async fn framing_binary_closes_1003_and_batches_and_client_notifications_are_32600() {
    let s = start().await;
    let mut socket = connect(&s, Some(&s.origin())).await.unwrap();
    let batch = ask(&mut socket, "[]").await;
    assert_eq!(batch["error"]["code"], -32600);
    assert!(batch["id"].is_null());
    let note = ask(&mut socket, r#"{"jsonrpc":"2.0","method":"initialize"}"#).await;
    assert_eq!(note["error"]["code"], -32600);
    let parse = ask(&mut socket, "{not json").await;
    assert_eq!(parse["error"]["code"], -32700);
    let old = ask(&mut socket, r#"{"jsonrpc":"1.0","id":1,"method":"x"}"#).await;
    assert_eq!(old["error"]["code"], -32600);
    socket.send(Message::binary(vec![1, 2, 3])).await.unwrap();
    assert_eq!(closed_with(&mut socket).await, Some(CloseCode::Unsupported));
}

#[tokio::test]
async fn a_message_over_4_mib_closes_the_socket() {
    let s = start().await;
    let mut socket = connect(&s, Some(&s.origin())).await.unwrap();
    let big = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"x","params":"{}"}}"#,
        "a".repeat(4 * 1024 * 1024 + 10)
    );
    let _ = socket.send(Message::text(big)).await;
    let code = closed_with(&mut socket).await;
    assert!(code.is_none() || code == Some(CloseCode::Size), "{code:?}");
    // the server is still up for others
    assert_eq!(s.get("/", "").await.status, 200);
}

/// T44-009: initialized sockets have their own places: the 33rd paired socket is closed 1013 at
/// `initialize`, and a pending place is back for the next browser at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn initialized_sockets_have_their_own_places() {
    let s = start().await;
    let token = s.token().await;
    let origin = s.origin();
    let mut live = Vec::new();
    for _ in 0..hae_serve::MAX_CONNECTIONS {
        let mut socket = connect(&s, Some(&origin)).await.unwrap();
        let answer = ask(&mut socket, &initialize(Some(&token))).await;
        assert_eq!(answer["result"]["paired"], true, "{answer}");
        live.push(socket);
    }
    let mut extra = connect(&s, Some(&origin)).await.unwrap();
    extra
        .send(Message::text(initialize(Some(&token))))
        .await
        .unwrap();
    assert_eq!(closed_with(&mut extra).await, Some(CloseCode::Again));
    // A live one goes: its place is free for the next.
    drop(live.pop());
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let mut next = connect(&s, Some(&origin)).await.unwrap();
    let answer = ask(&mut next, &initialize(Some(&token))).await;
    assert_eq!(answer["result"]["paired"], true, "{answer}");
}

/// T44-010: headers sent a byte at a time are cut off at the deadline too (not only silence).
#[tokio::test]
async fn a_request_dripped_byte_by_byte_is_closed() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = start().await;
    let mut drip = tokio::net::TcpStream::connect(s.host()).await.unwrap();
    let started = tokio::time::Instant::now();
    let request = b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Slow: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    for byte in request {
        if drip.write_all(&[*byte]).await.is_err() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        if started.elapsed() > hae_serve::HEADERS_WITHIN * 2 {
            break;
        }
    }
    let mut buf = [0u8; 256];
    let read = tokio::time::timeout(std::time::Duration::from_secs(2), drip.read(&mut buf)).await;
    assert!(
        matches!(read, Ok(Ok(0)) | Ok(Err(_))),
        "a dripped request still open after {:?}",
        started.elapsed()
    );
    assert!(started.elapsed() < hae_serve::HEADERS_WITHIN * 2 + std::time::Duration::from_secs(2));
}

/// T44-010: at most `MAX_OPEN` connections below the upgrade; one more waits (not refused, not
/// dropped) and is served as soon as a place is free.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connections_below_the_upgrade_are_capped_and_wait_their_turn() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = start().await;
    let mut idle = Vec::new();
    for _ in 0..hae_serve::MAX_OPEN {
        idle.push(tokio::net::TcpStream::connect(s.host()).await.unwrap());
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let mut late = tokio::net::TcpStream::connect(s.host()).await.unwrap();
    late.write_all(
        format!(
            "GET /licenses.txt HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            s.host()
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let mut buf = [0u8; 64];
    let early =
        tokio::time::timeout(std::time::Duration::from_millis(500), late.read(&mut buf)).await;
    assert!(early.is_err(), "served past the cap: {early:?}");
    idle.truncate(hae_serve::MAX_OPEN - 1);
    let answer = tokio::time::timeout(std::time::Duration::from_secs(3), late.read(&mut buf)).await;
    assert!(matches!(answer, Ok(Ok(n)) if n > 0), "{answer:?}");
    assert!(
        buf.starts_with(b"HTTP/1.1 "),
        "{:?}",
        String::from_utf8_lossy(&buf)
    );
}
