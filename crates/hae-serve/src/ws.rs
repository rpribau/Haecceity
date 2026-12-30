//! The WebSocket transport (WIRE §2, §6): one JSON-RPC message per text frame. A binary frame
//! closes with 1003, an oversized message with 1009, a refused token with 1008; the server pings
//! every 20 s and closes a connection that sent no pong for 60 s; a write that stalls 30 s closes
//! the connection; one that has not initialized within 3 s is closed with 1008 (T44-005, T44-009:
//! a socket waits for a pending place in order and holds it 3 s at most, then initializes into a
//! live place no socket that never initializes can take).
//!
//! Where this server is the parent of its engines (SIDEBAR.md §2.3) the same checks come first, the
//! token's among them, and nothing of the page goes to an engine before (R18). Then the socket is
//! that place's: its `initialize` without the token, and every line after it, are carried.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures::{SinkExt, StreamExt};
use hae_protocol::wire::Transport;
use tokio::time::Instant;

use crate::hub::{self, Carried, NotOpened, Said};
use crate::rpc::{CLOSE_POLICY, Connection, Outcome};
use crate::{ConnectionGuard, Server};

pub const PING_EVERY: Duration = Duration::from_secs(20);
pub const PONG_WITHIN: Duration = Duration::from_secs(60);
pub const WRITE_STALL: Duration = Duration::from_secs(30);
/// A browser sends `initialize` as soon as the socket opens.
pub const INITIALIZE_WITHIN: Duration = Duration::from_secs(3);
/// Close code when every live place is taken at `initialize` (try again later).
pub const CLOSE_TRY_AGAIN: u16 = 1013;

pub const CLOSE_UNSUPPORTED: u16 = 1003;
pub const CLOSE_TOO_BIG: u16 = 1009;
pub const CLOSE_GOING_AWAY: u16 = 1001;

pub(crate) async fn run(
    socket: WebSocket,
    server: Arc<Server>,
    mut guard: ConnectionGuard,
    place: String,
) {
    let hub = server.hub.clone();
    let mut carried: Option<Carried> = None;
    let (connection, mut out) = Connection::new(server, Transport::Websocket);
    let (mut tx, mut rx) = socket.split();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut last_pong = Instant::now();
    let initialize_by = tokio::time::sleep(INITIALIZE_WITHIN);
    tokio::pin!(initialize_by);
    let close = |code: u16, reason: &'static str| {
        Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        }))
    };
    loop {
        let outgoing = tokio::select! {
            line = out.recv() => match line {
                Some(line) => vec![Message::Text(line.into())],
                None => break,
            },
            said = next(&mut carried) => match said {
                Said::Line(line) => vec![Message::Text(line.into())],
                Said::End(word) => vec![close(CLOSE_TRY_AGAIN, word)],
            },
            incoming = rx.next() => match incoming {
                None | Some(Ok(Message::Close(_))) => break,
                // Read errors: the size limit (the usual one) or a broken frame; both end it.
                Some(Err(_)) => vec![close(CLOSE_TOO_BIG, "message too large or malformed")],
                Some(Ok(Message::Text(text))) if carried.is_some() => {
                    let carried = carried.as_ref().expect("looked at just now");
                    match carried.line(text.as_str()).await {
                        Some(reply) => vec![Message::Text(reply.into())],
                        None => continue,
                    }
                }
                Some(Ok(Message::Text(text))) => match connection.handle(text.as_str()) {
                    _ if connection.initialized() && !guard.initialized() => {
                        vec![close(CLOSE_TRY_AGAIN, "too many connections")]
                    }
                    // Accepted: the engine answers it, not this process.
                    _ if connection.initialized() && hub.is_some() => {
                        let hub = hub.as_ref().expect("looked at just now");
                        match (hub.open(&place, connection.pairing(), text.as_str())).await {
                            Ok(opened) => {
                                carried = Some(opened);
                                continue;
                            }
                            Err(NotOpened::End(word)) => vec![close(CLOSE_TRY_AGAIN, word)],
                            Err(NotOpened::Refused(why, message)) => vec![
                                Message::Text(hub::refusal(text.as_str(), why, &message).into()),
                                close(CLOSE_TRY_AGAIN, "no such place"),
                            ],
                        }
                    }
                    None => continue,
                    Some(Outcome::Reply(line)) => vec![Message::Text(line.into())],
                    Some(Outcome::ReplyAndClose(line, code)) => {
                        vec![Message::Text(line.into()), close(code, "not paired")]
                    }
                },
                Some(Ok(Message::Binary(_))) => vec![close(CLOSE_UNSUPPORTED, "text frames only")],
                Some(Ok(Message::Pong(_))) => {
                    last_pong = Instant::now();
                    continue;
                }
                // axum answers pings itself.
                Some(Ok(Message::Ping(_))) => continue,
            },
            _ = &mut initialize_by, if !connection.initialized() => {
                vec![close(CLOSE_POLICY, "no initialize")]
            }
            _ = ping.tick() => {
                if last_pong.elapsed() > PONG_WITHIN {
                    vec![close(CLOSE_GOING_AWAY, "no pong")]
                } else {
                    vec![Message::Ping(Default::default())]
                }
            }
        };
        for message in outgoing {
            let closing = matches!(message, Message::Close(_));
            let sent = tokio::time::timeout(WRITE_STALL, tx.send(message)).await;
            if closing || !matches!(sent, Ok(Ok(()))) {
                connection.close();
                return;
            }
        }
    }
    connection.close();
}

async fn next(carried: &mut Option<Carried>) -> Said {
    match carried {
        Some(carried) => carried.next().await,
        None => std::future::pending().await,
    }
}
