//! T44 (security round of the web UI and its server): reproductions of what a second local user
//! or process can do to `hae serve` without the token. Each is ignored with its bug id until
//! the fix lands.

mod common;

use std::time::Duration;

use common::{Running, start};
use futures::{SinkExt, StreamExt};
use hae_serve::MAX_CONNECTIONS;
use hae_serve::pair::MAX_TOKENS;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A WebSocket with the canonical `Origin`: what any local process can send (no browser needed).
async fn socket(s: &Running) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
    let mut request = format!("ws://{}/ws", s.host())
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", s.origin().parse().unwrap());
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(socket, _)| socket)
}

fn initialize(token: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "wire": 1, "token": token,
        "client": { "name": "test", "version": "1" },
        "capabilities": { "interactive": true, "trust_screen": true }
    }})
    .to_string()
}

async fn first_text(socket: &mut Socket) -> Value {
    loop {
        match socket.next().await.expect("an answer").unwrap() {
            Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

/// T44-005: 32 sockets that never send `initialize` hold every connection for as long as they
/// like; the paired browser gets 503 until they let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unauthenticated_sockets_cannot_lock_the_paired_browser_out() {
    let s = start().await;
    let token = s.token().await;
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        held.push(socket(&s).await.expect("an unauthenticated upgrade"));
    }
    // The holders answer pings (tungstenite does) and send nothing else. Within 30 s the owner's
    // browser must be able to connect and initialize.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        match socket(&s).await {
            Ok(mut browser) => {
                browser
                    .send(Message::text(initialize(&token)))
                    .await
                    .unwrap();
                let answer = first_text(&mut browser).await;
                assert_eq!(answer["result"]["paired"], true, "{answer}");
                break;
            }
            Err(e) => assert!(
                tokio::time::Instant::now() < deadline,
                "the paired browser is still refused after 30 s: {e}"
            ),
        }
        // Keep the holders' sockets read, so they stay alive the way a real client would.
        for h in held.iter_mut() {
            let _ = tokio::time::timeout(Duration::from_millis(5), h.next()).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// T44-006: a local process that sends wrong secrets keeps the owner from pairing: the
/// per-second limit is shared by every caller, and 20 failures void the link it never knew.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_process_sending_wrong_secrets_cannot_stop_the_owner_pairing() {
    let s = std::sync::Arc::new(start().await);
    let link = s.server.new_link();
    let secret = link.split("#pair=").nth(1).unwrap().to_owned();
    let attacker = {
        let s = s.clone();
        tokio::spawn(async move {
            loop {
                let _ = s
                    .pair("wrong-secret-of-the-right-length-0123456789ab")
                    .await;
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
    };
    // The owner opens the link a few seconds after it was printed.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let reply = s.pair(&secret).await;
    attacker.abort();
    assert_eq!(
        reply.status, 200,
        "the owner's own link was refused: {}",
        reply.body
    );
}

/// T44-007: after 8 pairings (private windows, cleared site data, a second browser) every new
/// link is refused for the rest of the run, with a page message that sends the person to a newer
/// link that cannot work either, and nothing on the terminal.
#[tokio::test]
async fn the_ninth_pairing_says_why_it_was_refused() {
    let s = start().await;
    for _ in 0..MAX_TOKENS {
        s.token().await;
    }
    let link = s.server.new_link();
    let secret = link.split("#pair=").nth(1).unwrap().to_owned();
    let reply = s.pair(&secret).await;
    assert_eq!(reply.status, 403);
    // The first 8 notices are the "paired a browser" lines.
    let after: Vec<String> = s.notices().into_iter().skip(MAX_TOKENS).collect();
    assert!(
        !after.is_empty(),
        "the terminal must say that the limit of paired browsers was reached; it said nothing"
    );
    assert!(
        !reply.body.contains("open the newest link"),
        "a newer link cannot help here: {}",
        reply.body
    );
}

/// T44-009 (retest of T44-005): the 10 s `initialize` deadline frees the slots, but a holder that
/// opens a new socket as soon as the server closes one takes the slot back within milliseconds;
/// the paired browser, retrying with the page's backoff (0.5 s doubling to 8 s), never gets in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reconnecting_unauthenticated_sockets_cannot_lock_the_paired_browser_out() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let s = Arc::new(start().await);
    let token = s.token().await;
    let stop = Arc::new(AtomicBool::new(false));
    let mut holders = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        let (s, stop) = (s.clone(), stop.clone());
        holders.push(tokio::spawn(async move {
            while !stop.load(Ordering::Relaxed) {
                match socket(&s).await {
                    // Held until the server closes it, then opened again at once.
                    Ok(mut held) => while let Some(Ok(_)) = held.next().await {},
                    Err(_) => tokio::time::sleep(Duration::from_millis(2)).await,
                }
            }
        }));
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let started = tokio::time::Instant::now();
    let mut paired = false;
    for attempt in 0..20u32 {
        if started.elapsed() > Duration::from_secs(40) {
            break;
        }
        if let Ok(mut browser) = socket(&s).await {
            browser
                .send(Message::text(initialize(&token)))
                .await
                .unwrap();
            let answer = first_text(&mut browser).await;
            paired = answer["result"]["paired"] == true;
            break;
        }
        let wait = (500u64 * 2u64.pow(attempt)).min(8000);
        tokio::time::sleep(Duration::from_millis(wait)).await;
    }
    stop.store(true, Ordering::Relaxed);
    for h in holders {
        h.abort();
    }
    assert!(
        paired,
        "the paired browser was refused for 40 s by sockets that never sent initialize"
    );
}

/// T44-010: a TCP connection that never sends a request is kept for ever: no header-read
/// deadline (axum::serve sets no timer) and no cap below the WebSocket upgrade, so one local
/// process can hold as many file descriptors of `hae serve` as it likes.
#[tokio::test]
async fn an_idle_tcp_connection_is_closed() {
    use tokio::io::AsyncReadExt;
    let s = start().await;
    let mut idle = tokio::net::TcpStream::connect(s.host()).await.unwrap();
    let mut buf = [0u8; 64];
    let closed = tokio::time::timeout(Duration::from_secs(40), idle.read(&mut buf)).await;
    assert!(
        matches!(closed, Ok(Ok(0)) | Ok(Err(_))),
        "an idle connection that sent nothing is still open after 40 s"
    );
}

/// T44-017 (retest of T44-010): the 5 s deadline covers a request's headers only. A local process
/// that sends `POST /pair` headers with a `Content-Length` and then no body holds that connection
/// for as long as it likes (the body is read without a deadline); `MAX_OPEN` of them hold every
/// place below the upgrade, and the next connection (the browser loading the page, or pairing)
/// waits in the kernel's queue until they let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_body_that_never_arrives_cannot_hold_the_server() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = start().await;
    let mut held = Vec::new();
    for _ in 0..hae_serve::MAX_OPEN {
        let mut c = tokio::net::TcpStream::connect(s.host()).await.unwrap();
        let head = format!(
            "POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nContent-Type: application/json\r\n\
             Content-Length: 40\r\n\r\n",
            s.host(),
            s.origin()
        );
        c.write_all(head.as_bytes()).await.unwrap();
        held.push(c);
    }
    // Well past the header deadline.
    tokio::time::sleep(Duration::from_secs(8)).await;
    let page = async {
        let mut c = tokio::net::TcpStream::connect(s.host()).await.unwrap();
        let get = format!(
            "GET / HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            s.host()
        );
        c.write_all(get.as_bytes()).await.unwrap();
        let mut buf = [0u8; 16];
        let n = c.read(&mut buf).await.unwrap_or(0);
        String::from_utf8_lossy(&buf[..n]).into_owned()
    };
    let answered = tokio::time::timeout(Duration::from_secs(20), page).await;
    assert!(
        matches!(&answered, Ok(head) if head.starts_with("HTTP/1.1 200")),
        "the page was not served within 28 s while {} connections held a request body open: {answered:?}",
        hae_serve::MAX_OPEN
    );
    drop(held);
}
