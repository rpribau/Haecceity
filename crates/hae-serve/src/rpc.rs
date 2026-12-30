//! The JSON-RPC dispatcher of one connection (WIRE §2, §3, §7), shared by the WebSocket, stdio
//! and desktop app transports. `initialize` and every protocol error are answered inline; the WIRE §4
//! methods (UI4b, [`crate::methods`]) run each in a task of their own, at most
//! [`MAX_IN_FLIGHT`] at a time and [`MAX_PER_SECOND`] per second, and write their answer and the
//! slots' notifications into the connection's one outgoing queue. Unreadable input fails closed
//! with the JSON-RPC error for it; nothing but `initialize` is answered before `initialize`
//! succeeded. A server without slots (the shell's tests) answers every method -32601.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use hae_host::ConnectionInfo;
use hae_protocol::wire::{
    Capabilities, InitializeParams, InitializeResult, JsonRpc, Limits, PeerInfo, RequestId,
    Response, RpcError, Transport, WIRE_VERSION, codes,
};
use hae_protocol::{PROTOCOL_VERSION, visible};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant};

use crate::{MAX_MESSAGE_BYTES, RING_BYTES, Server, lock};

/// WebSocket close code for a refused token (policy violation, WIRE §3).
pub const CLOSE_POLICY: u16 = 1008;
/// Requests answered at the same time per connection (WIRE §2; more: -32010).
pub const MAX_IN_FLIGHT: usize = 64;
/// Requests per second per connection (more: -32010).
pub const MAX_PER_SECOND: u32 = 200;
/// Lines waiting for the transport's writer; a full queue makes the slots' own queues fill and
/// resync instead of growing here.
pub const OUT_QUEUE: usize = 256;

/// What the transport does with one incoming message, when it answers inline.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Send this line.
    Reply(String),
    /// Send this line, then close with this code (WebSocket only).
    ReplyAndClose(String, u16),
}

#[derive(Default)]
struct State {
    initialized: bool,
    paired: bool,
    capabilities: Capabilities,
    /// The window of the per-second limit: its start and the requests in it.
    window: Option<(Instant, u32)>,
}

/// The parts a method task needs.
pub(crate) struct Shared {
    pub(crate) server: Arc<Server>,
    pub(crate) transport: Transport,
    pub(crate) id: std::sync::Mutex<String>,
    pub(crate) out: mpsc::Sender<String>,
    /// One task per subscribed slot, forwarding its notices.
    pub(crate) forwarders: std::sync::Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    control: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    in_flight: AtomicUsize,
    /// Set at `initialize`.
    pub(crate) person: std::sync::Mutex<Person>,
}

/// Who a connection is, for what belongs to a person's page and not to a chat (its terminals).
#[derive(Default)]
pub(crate) struct Person {
    pub(crate) info: ConnectionInfo,
    /// The pairing, by its place ([`crate::Pairing`]).
    pairing: usize,
}

impl Shared {
    pub(crate) fn connection_id(&self) -> String {
        lock(&self.id).clone()
    }

    pub(crate) fn owner(&self) -> usize {
        lock(&self.person).pairing
    }
}

/// One connection after the transport accepted it.
pub struct Connection {
    shared: Arc<Shared>,
    state: std::sync::Mutex<State>,
}

impl Connection {
    /// The connection and the receiver of its outgoing lines (answers of methods and the slots'
    /// notifications), which the transport writes in order.
    pub fn new(server: Arc<Server>, transport: Transport) -> (Self, mpsc::Receiver<String>) {
        let id = server.connection_id();
        let (out, rx) = mpsc::channel(OUT_QUEUE);
        let shared = Arc::new(Shared {
            server,
            transport,
            id: std::sync::Mutex::new(id),
            out,
            forwarders: Default::default(),
            control: Default::default(),
            in_flight: AtomicUsize::new(0),
            person: Default::default(),
        });
        (
            Self {
                shared,
                state: Default::default(),
            },
            rx,
        )
    }

    pub fn id(&self) -> String {
        self.shared.connection_id()
    }

    /// [S113] The pairing its parent named, for a connection [`Transport::Behind`] one.
    pub(crate) fn of_pairing(&self, pairing: usize) {
        lock(&self.shared.person).pairing = pairing;
    }

    pub(crate) fn pairing(&self) -> usize {
        self.shared.owner()
    }

    pub fn initialized(&self) -> bool {
        lock(&self.state).initialized
    }

    /// The capabilities accepted at `initialize` (`trust_screen` only on a paired WebSocket or in
    /// the desktop app).
    pub fn capabilities(&self) -> Capabilities {
        lock(&self.state).capabilities
    }

    pub fn paired(&self) -> bool {
        lock(&self.state).paired
    }

    /// Waits until the running methods have queued their answers, at most `limit` (a hung method
    /// must not keep the process alive).
    pub async fn drain(&self, limit: Duration) {
        let end = Instant::now() + limit;
        while self.shared.in_flight.load(Ordering::Acquire) > 0 && Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The connection ended: its subscriptions and tasks go.
    pub fn close(&self) {
        if let Some(slots) = &self.shared.server.slots {
            slots.disconnect(&self.shared.connection_id());
            // ST0 (`[A7]`): what the settings verbs remembered for it goes too.
            slots.host().settings().forget(&self.shared.connection_id());
        }
        if let Some(terminals) = &self.shared.server.terminals {
            terminals.disconnect(&self.shared.connection_id());
        }
        for (_, task) in lock(&self.shared.forwarders).drain() {
            task.abort();
        }
        if let Some(task) = lock(&self.shared.control).take() {
            task.abort();
        }
    }

    /// One message in. `Some` is answered inline; `None`: a method task answers through the
    /// outgoing queue.
    pub fn handle(&self, text: &str) -> Option<Outcome> {
        let reply = |line| Some(Outcome::Reply(line));
        if text.len() > MAX_MESSAGE_BYTES {
            return reply(error(
                None,
                codes::INVALID_REQUEST,
                "message too large",
                None,
            ));
        }
        let value: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(_) => return reply(error(None, codes::PARSE_ERROR, "not JSON", None)),
        };
        let Some(object) = value.as_object() else {
            let what = if value.is_array() {
                "batches are not accepted"
            } else {
                "not a JSON-RPC request"
            };
            return reply(error(None, codes::INVALID_REQUEST, what, None));
        };
        if object.get("jsonrpc") != Some(&json!("2.0")) {
            return reply(error(
                None,
                codes::INVALID_REQUEST,
                "jsonrpc must be \"2.0\"",
                None,
            ));
        }
        let id = match object.get("id") {
            None => {
                let what = "notifications from the client are not accepted";
                return reply(error(None, codes::INVALID_REQUEST, what, None));
            }
            Some(id) => match serde_json::from_value::<RequestId>(id.clone()) {
                Ok(id) => id,
                Err(_) => {
                    let what = "id must be a number or a string";
                    return reply(error(None, codes::INVALID_REQUEST, what, None));
                }
            },
        };
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return reply(error(
                Some(id),
                codes::INVALID_REQUEST,
                "method missing",
                None,
            ));
        };
        if let Some(limited) = self.rate_limited(&id) {
            return reply(limited);
        }
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        if method == "initialize" {
            return Some(self.initialize(id, params));
        }
        if !self.initialized() {
            let what = "send initialize first";
            return reply(error(Some(id), codes::NOT_INITIALIZED, what, None));
        }
        let Some(slots) = self.shared.server.slots.clone() else {
            let what = format!("unknown method {}", visible(&clip(method, 80)));
            return reply(error(Some(id), codes::METHOD_NOT_FOUND, &what, None));
        };
        if !crate::methods::known(method) {
            let what = format!("unknown method {}", visible(&clip(method, 80)));
            return reply(error(Some(id), codes::METHOD_NOT_FOUND, &what, None));
        }
        // What is typed in a terminal is applied in the order it came (TERMINAL-PANE.md §10.3).
        if let Some(line) = crate::term::inline(&self.shared, &id, method, &params) {
            return reply(line);
        }
        // Counted before the task starts, so a burst cannot pass the limit.
        let shared = self.shared.clone();
        if shared.in_flight.fetch_add(1, Ordering::AcqRel) >= MAX_IN_FLIGHT {
            shared.in_flight.fetch_sub(1, Ordering::AcqRel);
            let data = json!({ "limit": MAX_IN_FLIGHT });
            return reply(error(
                Some(id),
                codes::TOO_MANY_REQUESTS,
                "too many requests in flight",
                Some(data),
            ));
        }
        let method = method.to_owned();
        let work = slots.work();
        tokio::spawn(async move {
            crate::methods::call(&shared, &slots, id, &method, params).await;
            drop(work);
            shared.in_flight.fetch_sub(1, Ordering::AcqRel);
        });
        None
    }

    /// -32010 past [`MAX_PER_SECOND`] requests in the current second.
    fn rate_limited(&self, id: &RequestId) -> Option<String> {
        let mut state = lock(&self.state);
        let now = Instant::now();
        let (start, count) = match state.window {
            Some((start, count)) if now.duration_since(start) < Duration::from_secs(1) => {
                (start, count + 1)
            }
            _ => (now, 1),
        };
        state.window = Some((start, count));
        (count > MAX_PER_SECOND).then(|| {
            error(
                Some(id.clone()),
                codes::TOO_MANY_REQUESTS,
                "too many requests per second",
                Some(json!({ "per_second": MAX_PER_SECOND })),
            )
        })
    }

    fn initialize(&self, id: RequestId, params: Value) -> Outcome {
        if self.initialized() {
            let what = "initialize was sent already";
            return Outcome::Reply(error(Some(id), codes::INVALID_REQUEST, what, None));
        }
        // A person's front end: a browser with the token, or the desktop app, which is trusted
        // because of how the engine was started (DESKTOP-APP.md S2), or a browser whose token this
        // engine's parent checked (SIDEBAR.md [S113]). Never stdio.
        let person = self.shared.transport != Transport::Stdio;
        // The token is checked before anything else, the wire version included (WIRE §3).
        if self.shared.transport == Transport::Websocket {
            let token = params
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let pairing = lock(&self.shared.server.pairing).pairing_of(token);
            if let Some(pairing) = pairing {
                lock(&self.shared.person).pairing = pairing;
            } else {
                let reply = error(
                    Some(id),
                    codes::UNAUTHORIZED,
                    "this browser is not paired: open the link the terminal printed",
                    None,
                );
                return Outcome::ReplyAndClose(reply, CLOSE_POLICY);
            }
        }
        let params: InitializeParams = match serde_json::from_value(params) {
            Ok(p) => p,
            Err(_) => {
                let data = json!({ "field": "params" });
                let what = "initialize needs wire, client and capabilities";
                return Outcome::Reply(error(Some(id), codes::INVALID_PARAMS, what, Some(data)));
            }
        };
        if params.wire != WIRE_VERSION {
            let data = json!({ "server_wire": WIRE_VERSION });
            let what = format!("this server speaks wire {WIRE_VERSION}");
            return Outcome::Reply(error(Some(id), codes::INCOMPATIBLE_WIRE, &what, Some(data)));
        }
        if person && params.capabilities.auto_respond {
            let data = json!({ "field": "capabilities.auto_respond" });
            let what = "auto_respond is for stdio only";
            return Outcome::Reply(error(Some(id), codes::INVALID_PARAMS, what, Some(data)));
        }
        let capabilities = Capabilities {
            interactive: params.capabilities.interactive,
            // The trust screen needs a person's front end (WIRE §3); stdio never decides trust.
            trust_screen: person && params.capabilities.trust_screen,
            auto_respond: !person && params.capabilities.auto_respond,
        };
        {
            let mut state = lock(&self.state);
            state.initialized = true;
            state.paired = person;
            state.capabilities = capabilities;
        }
        // The host's connection: its id is the wire's `connection_id` (the trust log's too).
        if let Some(slots) = &self.shared.server.slots {
            let info = ConnectionInfo {
                paired: person,
                interactive: capabilities.interactive,
                trust_screen: capabilities.trust_screen,
                auto_respond: capabilities.auto_respond,
            };
            lock(&self.shared.person).info = info.clone();
            let (host_id, mut control) = slots.connect(info);
            *lock(&self.shared.id) = host_id;
            let shared = self.shared.clone();
            let task = tokio::spawn(async move {
                while let Some(control) = control.recv().await {
                    crate::methods::control(&shared, control).await;
                }
            });
            *lock(&self.shared.control) = Some(task);
        }
        let options = &self.shared.server.options;
        let result = InitializeResult {
            wire: WIRE_VERSION,
            protocol: PROTOCOL_VERSION,
            server: PeerInfo {
                name: "hae".into(),
                version: options.version.clone(),
            },
            connection_id: self.shared.connection_id(),
            transport: self.shared.transport,
            paired: person,
            project: options.project.clone(),
            yolo_allowed: options.yolo_allowed,
            limits: Limits {
                max_message_bytes: MAX_MESSAGE_BYTES as u64,
                max_live_sessions: options.max_sessions,
                ring_bytes: RING_BYTES,
            },
            // 0.3.2 AT5a: what a paired page may attach; stdio is refused uploads (R4).
            attach: (person && self.shared.server.slots.is_some()).then(hae_host::attach::limits),
            // 0.3.1 FR4: a page learns whether to open on the set-up (read now, so a key saved
            // since the server started counts); stdio has no page and says nothing.
            setup_needed: person
                .then(|| {
                    self.shared
                        .server
                        .slots
                        .as_ref()
                        .map(|s| hae_host::setup::needed(s.host()))
                })
                .flatten(),
            // SB1 `[SA15]`: a page shows a mode that is not fully on for its whole length;
            // stdio has no page.
            isolation_warning: person
                .then(|| {
                    hae_config::child::isolation().and_then(hae_config::child::Mode::start_line)
                })
                .flatten(),
            // 0.3.2 ST2: the settings verbs answer a paired page; stdio is refused them (R1).
            settings: person && self.shared.server.slots.is_some(),
            // ST3a (§6.5): the page's copy of the start notice; its "Keep it" marks it seen.
            weakenings: if person {
                (self.shared.server.slots.as_ref())
                    .and_then(|s| s.host().state_dir().map(hae_host::start_notice::for_page))
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
            terminal: crate::term::offer(&self.shared),
            web_ui: person.then(crate::http::web_ui),
            update: crate::update::offer(&self.shared),
            no_project: (self.shared.server.slots.as_ref()).is_some_and(|s| s.host().is_home()),
            folders: crate::methods::folders(&self.shared, person),
        };
        Outcome::Reply(response(
            id,
            serde_json::to_value(result).unwrap_or_default(),
        ))
    }
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// A result line.
pub fn response(id: RequestId, result: Value) -> String {
    let response = Response {
        jsonrpc: JsonRpc::V2,
        id: Some(id),
        result: Some(result),
        error: None,
    };
    serde_json::to_string(&response).unwrap_or_default()
}

/// An error line (`id: null` when the request could not be read).
pub fn error(id: Option<RequestId>, code: i64, message: &str, data: Option<Value>) -> String {
    let response = Response {
        jsonrpc: JsonRpc::V2,
        id,
        result: None,
        error: Some(RpcError {
            code,
            message: message.to_owned(),
            data,
        }),
    };
    serde_json::to_string(&response).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Options;
    use hae_protocol::wire::ProjectInfo;

    fn server() -> Arc<Server> {
        let options = Options {
            port: 1,
            project: ProjectInfo {
                root: "/p".into(),
                name: "p".into(),
            },
            yolo_allowed: false,
            max_sessions: 4,
            version: "0".into(),
        };
        Server::new(options, Arc::new(|_| {}))
    }

    const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"wire":1,"client":{"name":"t","version":"1"},"capabilities":{"interactive":true,"trust_screen":true,"auto_respond":true}}}"#;

    #[test]
    fn stdio_never_gets_the_trust_screen_and_keeps_auto_respond() {
        let (c, _out) = Connection::new(server(), Transport::Stdio);
        assert!(matches!(c.handle(INIT), Some(Outcome::Reply(r)) if r.contains("\"result\"")));
        let caps = c.capabilities();
        assert!(caps.interactive && !caps.trust_screen && caps.auto_respond);
        assert!(!c.paired() && c.initialized());
    }

    #[test]
    fn a_paired_websocket_keeps_the_trust_screen() {
        let s = server();
        let token = {
            let mut p = lock(&s.pairing);
            let secret = p.new_secret();
            p.pair(&secret).unwrap()
        };
        let (c, _out) = Connection::new(s, Transport::Websocket);
        let init = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"wire":1,"token":"{token}","client":{{"name":"t","version":"1"}},"capabilities":{{"interactive":true,"trust_screen":true}}}}}}"#
        );
        assert!(
            matches!(c.handle(&init), Some(Outcome::Reply(r)) if r.contains("\"paired\":true"))
        );
        assert!(c.capabilities().trust_screen && !c.capabilities().auto_respond);
    }
}
