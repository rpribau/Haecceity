//! `hae serve` (UI4a, `docs/design/UI.md` §3, `docs/design/WIRE-V1.md`): the server shell.
//! HTTP on `127.0.0.1` only, one canonical origin `http://127.0.0.1:PORT` with `Host`, `Origin`
//! and `Sec-Fetch-Site` checks on every request, pairing by a one-time secret for a bearer token
//! (no cookie), the embedded web app under a strict CSP, the wire over WebSocket and stdio, and
//! the JSON-RPC dispatcher with `initialize`. Everything else fails closed. UI4b wires the WIRE §4
//! methods onto the host's slots (`methods.rs`) and runs the command (`run.rs`).

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use hae_protocol::wire::ProjectInfo;

pub mod app;
pub mod http;
mod hub;
mod methods;
mod mux;
pub mod pair;
pub mod rpc;
pub mod run;
pub mod stdio;
pub mod term;
mod update;
mod web_commands;
pub mod ws;

pub use pair::{PairError, Pairing};
pub use web_commands::web_commands;

/// Initialized WebSocket connections at most (more: closed at `initialize`). Only a socket that
/// initialized (a paired browser) takes one, so sockets that never do cannot (T44-009).
pub const MAX_CONNECTIONS: usize = 32;
/// WebSocket connections not initialized yet at most; more wait their turn, oldest first, for
/// [`WAIT_FOR_SLOT`] (then 503). Each holds its place for `ws::INITIALIZE_WITHIN` at most, so a
/// browser behind any number of sockets that never initialize gets in (T44-009).
pub const MAX_PENDING: usize = 32;
/// How long an upgrade waits for a place among the pending sockets.
pub const WAIT_FOR_SLOT: std::time::Duration = std::time::Duration::from_secs(30);
/// TCP connections below the WebSocket upgrade at most (T44-010), well under a login session's
/// 256 descriptors; more wait in the kernel's queue, oldest first. A WebSocket leaves this count
/// at the upgrade (it is counted by [`MAX_PENDING`] and [`MAX_CONNECTIONS`]).
pub const MAX_OPEN: usize = 64;
/// A request's headers arrive within this, on a new connection and between requests, or the
/// connection is closed (T44-010: hyper's header-read deadline, which `axum::serve` leaves off).
pub const HEADERS_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);
/// T44-017: a request's body must arrive within this, or the request is answered 408 and the
/// connection closed (bodies are at most [`MAX_PAIR_BODY`]).
pub const BODY_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);
/// Client → server message size at most (WIRE §2).
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
/// A `POST /pair` body at most: `{"secret": "<43 characters>"}`.
pub const MAX_PAIR_BODY: usize = 1024;
/// Per-slot replay ring (WIRE §6), reported in `initialize`.
pub const RING_BYTES: u64 = 32 * 1024 * 1024;

/// What `hae serve` was started with.
#[derive(Debug, Clone)]
pub struct Options {
    /// The bound port (from [`bind`]); the canonical origin is built from it.
    pub port: u16,
    pub project: ProjectInfo,
    /// `--yolo` passed its checks.
    pub yolo_allowed: bool,
    /// `--max-sessions` (1-16).
    pub max_sessions: u32,
    /// The binary's version.
    pub version: String,
}

/// One line for the terminal (`paired a browser (…)`, the voided link warning). Never carries a
/// secret or a token.
pub type Notice = Arc<dyn Fn(String) + Send + Sync>;

/// State shared by every request and connection of one server run.
pub struct Server {
    pub options: Options,
    pub pairing: Mutex<Pairing>,
    /// The host's slots (UI4b); `None` answers every method after `initialize` -32601.
    pub slots: Option<hae_host::Slots>,
    /// 0.3.2 TM2: the page's terminals; `None` where there are none (stdio, D2): the methods
    /// answer `off`.
    pub(crate) terminals: Option<Arc<term::Terminals>>,
    /// SIDEBAR.md §2.2: this server runs no chat itself and carries each page to the engine of its
    /// place; `slots` is `None` then.
    pub(crate) hub: Option<Arc<hub::Hub>>,
    notice: Notice,
    /// Places of sockets not initialized yet ([`MAX_PENDING`]) and of initialized ones
    /// ([`MAX_CONNECTIONS`]); tokio's semaphore serves waiters in order.
    pending: Arc<tokio::sync::Semaphore>,
    live: Arc<tokio::sync::Semaphore>,
    next_connection: std::sync::atomic::AtomicU64,
}

impl Server {
    pub fn new(options: Options, notice: Notice) -> Arc<Self> {
        Self::build(options, notice, None, None, None)
    }

    /// A server that is the parent of its engines.
    pub(crate) fn with_hub(options: Options, notice: Notice, hub: Arc<hub::Hub>) -> Arc<Self> {
        Self::build(options, notice, None, None, Some(hub))
    }

    /// A server whose methods run on `slots`.
    pub fn with_slots(options: Options, notice: Notice, slots: hae_host::Slots) -> Arc<Self> {
        Self::build(options, notice, Some(slots), None, None)
    }

    /// [`Self::with_slots`], with terminals for the pages a person drives.
    pub fn with_terminals(
        options: Options,
        notice: Notice,
        slots: hae_host::Slots,
        terminals: Option<Arc<term::Terminals>>,
    ) -> Arc<Self> {
        Self::build(options, notice, Some(slots), terminals, None)
    }

    fn build(
        options: Options,
        notice: Notice,
        slots: Option<hae_host::Slots>,
        terminals: Option<Arc<term::Terminals>>,
        hub: Option<Arc<hub::Hub>>,
    ) -> Arc<Self> {
        // 0.3.2 ST2: a confirmed settings change is said in this terminal (§6.5).
        if let Some(slots) = &slots {
            slots.host().settings().set_terminal(notice.clone());
        }
        Arc::new(Self {
            options,
            pairing: Mutex::default(),
            slots,
            terminals,
            hub,
            notice,
            pending: Arc::new(tokio::sync::Semaphore::new(MAX_PENDING)),
            live: Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS)),
            next_connection: Default::default(),
        })
    }

    /// `127.0.0.1:PORT`: the only `Host` accepted.
    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.options.port)
    }

    /// `http://127.0.0.1:PORT`: the only origin.
    pub fn origin(&self) -> String {
        format!("http://{}", self.host())
    }

    /// A new pairing link (the old one is void): print it once, never log it.
    pub fn new_link(&self) -> String {
        let secret = lock(&self.pairing).new_secret();
        format!("{}/#pair={secret}", self.origin())
    }

    pub(crate) fn notice(&self, line: String) {
        (self.notice)(line);
    }

    /// `c1`, `c2`, … per connection.
    pub(crate) fn connection_id(&self) -> String {
        let n = (self.next_connection).fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        format!("c{n}")
    }

    /// A place among the sockets not initialized yet, waiting in order up to [`WAIT_FOR_SLOT`];
    /// `None` after that.
    pub(crate) async fn enter(&self) -> Option<ConnectionGuard> {
        let wait = self.pending.clone().acquire_owned();
        let permit = tokio::time::timeout(WAIT_FOR_SLOT, wait).await.ok()?.ok()?;
        Some(ConnectionGuard {
            permit,
            live: self.live.clone(),
            initialized: false,
        })
    }
}

/// A WebSocket's place: among the pending sockets until it initializes, then among the live ones.
/// Given back when dropped.
pub(crate) struct ConnectionGuard {
    permit: tokio::sync::OwnedSemaphorePermit,
    live: Arc<tokio::sync::Semaphore>,
    initialized: bool,
}

impl ConnectionGuard {
    /// The socket initialized: it leaves the pending places for a live one. False when every live
    /// place is taken (the caller closes it).
    pub(crate) fn initialized(&mut self) -> bool {
        if self.initialized {
            return true;
        }
        match self.live.clone().try_acquire_owned() {
            Ok(live) => {
                self.permit = live;
                self.initialized = true;
                true
            }
            Err(_) => false,
        }
    }
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Binds `127.0.0.1:port` (0 = a free port). There is no other address (UI.md §3.1).
pub async fn bind(port: u16) -> std::io::Result<tokio::net::TcpListener> {
    tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await
}

/// Binds the first free of `ports` on `127.0.0.1`: by default those no command of an agent may
/// connect to ([`hae_config::child::SERVE_PORTS`], rule N). All taken is an error, never another
/// port: a command could take them itself to get one it can reach.
pub async fn bind_first(
    ports: impl IntoIterator<Item = u16>,
) -> std::io::Result<tokio::net::TcpListener> {
    let mut taken = std::io::ErrorKind::AddrInUse.into();
    for port in ports {
        match bind(port).await {
            Err(e) => taken = e,
            bound => return bound,
        }
    }
    Err(taken)
}

/// Serves HTTP and the WebSocket on `listener` until the future is dropped: at most [`MAX_OPEN`]
/// connections below the upgrade, each closed when a request's headers do not arrive within
/// [`HEADERS_WITHIN`] (T44-010).
pub async fn serve(listener: tokio::net::TcpListener, server: Arc<Server>) -> std::io::Result<()> {
    let app = http::router(server);
    let open = Arc::new(tokio::sync::Semaphore::new(MAX_OPEN));
    loop {
        let Ok(place) = open.clone().acquire_owned().await else {
            return Ok(());
        };
        let (stream, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            // Out of descriptors or a connection reset before accept: try again shortly.
            Err(e) => {
                tracing::warn!(target: "hae::serve", error = %e, "accept failed");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };
        let app = app
            .clone()
            .layer(axum::Extension(axum::extract::ConnectInfo(peer)));
        tokio::spawn(async move {
            let service = hyper_util::service::TowerToHyperService::new(app);
            let mut builder = hyper::server::conn::http1::Builder::new();
            builder
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(HEADERS_WITHIN);
            let io = hyper_util::rt::TokioIo::new(stream);
            // Ends at the upgrade too: a WebSocket's place is its own (`Server::enter`).
            let _ = builder.serve_connection(io, service).with_upgrades().await;
            drop(place);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_first_free_port_is_bound_and_none_free_is_an_error() {
        let held = [bind(0).await.unwrap(), bind(0).await.unwrap()];
        let [a, b] = held.each_ref().map(|l| l.local_addr().unwrap().port());
        let free = bind(0).await.unwrap().local_addr().unwrap().port();
        let bound = bind_first([a, b, free]).await.unwrap();
        assert_eq!(bound.local_addr().unwrap().port(), free);
        let error = bind_first([a, b]).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    }
}
