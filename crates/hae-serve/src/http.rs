//! HTTP (UI.md §3.2-3.3): one guard in front of every route and the fallback checks the peer,
//! `Host`, the method, `Origin` and `Sec-Fetch-Site`; the security headers go on every response,
//! refusals included. Routes: `GET /` and `GET /assets/*` (the embedded web app), `GET /licenses.txt`
//! (the bundle's licence notices, UI.md §8), `GET /terminal-frame` (the terminal emulator's own
//! document, the only response that lets itself be framed, and by this origin alone), `POST /pair`,
//! `GET /ws` (the WebSocket upgrade). No CORS header is ever sent.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, RawQuery, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hae_config::places::HOME;
use hae_protocol::visible;
use serde_json::json;
use tokio::time::Instant;

use crate::pair::{MAX_TOKENS, PairError};
use crate::{MAX_MESSAGE_BYTES, MAX_PAIR_BODY, Server, lock};

mod web {
    include!(concat!(env!("OUT_DIR"), "/web_files.rs"));
}

/// `path` (`index.html`, `assets/…`) is in the embedded web bundle (`hae doctor`).
pub fn embedded(path: &str) -> bool {
    web::FILES.iter().any(|(p, _, _)| *p == path)
}

/// The first 12 of the embedded bundle's `sources_sha256` (`BUILD.json`), which name its build in
/// `hae --version` and in Settings › About.
pub fn web_ui() -> String {
    let build: serde_json::Value =
        serde_json::from_str(include_str!("../web/BUILD.json")).unwrap_or_default();
    let sources = build["sources_sha256"].as_str().unwrap_or("unknown");
    sources.get(..12).unwrap_or(sources).to_owned()
}

/// Failed `POST /pair` requests per second at most (more: 429). A right secret is never limited
/// (T44-006).
pub const PAIR_PER_SECOND: u32 = 10;

struct App {
    server: Arc<Server>,
    /// `(window start, failures in it)` for [`PAIR_PER_SECOND`].
    pair_window: Mutex<(Instant, u32)>,
}

pub fn router(server: Arc<Server>) -> Router {
    let app = Arc::new(App {
        server,
        pair_window: Mutex::new((Instant::now(), 0)),
    });
    Router::new()
        .route("/", get(index))
        .route("/assets/{*path}", get(asset))
        .route("/licenses.txt", get(licenses))
        .route("/terminal-frame", get(terminal_frame))
        .route(
            "/pair",
            post(pair).layer(DefaultBodyLimit::max(MAX_PAIR_BODY)),
        )
        .route("/ws", get(upgrade))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

fn plain(status: StatusCode, body: impl Into<String>) -> Response {
    let mut response = (status, body.into()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .map(|v| v.to_str().unwrap_or("\u{0}invalid"))
}

/// Every check of UI.md §3.3 that does not need the route's own data, then the headers.
async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let port = app.server.options.port;
    let mut response = match check(&app.server, &request) {
        Some(refusal) => refusal,
        None => match whole(request).await {
            Ok(request) => next.run(request).await,
            Err((status, why)) => plain(status, why),
        },
    };
    secure(&mut response, port);
    response
}

/// `request` with its body read within [`crate::BODY_WITHIN`] (T44-017): a body that does not
/// come holds no connection place; one larger than any route takes is refused here.
async fn whole(request: Request) -> Result<Request, (StatusCode, &'static str)> {
    let (parts, body) = request.into_parts();
    match tokio::time::timeout(
        crate::BODY_WITHIN,
        axum::body::to_bytes(body, MAX_PAIR_BODY),
    )
    .await
    {
        Ok(Ok(bytes)) => Ok(Request::from_parts(parts, axum::body::Body::from(bytes))),
        Ok(Err(_)) => Err((StatusCode::PAYLOAD_TOO_LARGE, "body too large\n")),
        Err(_) => Err((StatusCode::REQUEST_TIMEOUT, "the body did not arrive\n")),
    }
}

/// `Some(refusal)` when the request may not reach a route.
fn check(server: &Server, request: &Request) -> Option<Response> {
    // Bound to 127.0.0.1, so this cannot fail today; it fails closed if that ever changes.
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>();
    if !peer.is_some_and(|ConnectInfo(addr)| addr.ip().is_loopback()) {
        return Some(plain(
            StatusCode::FORBIDDEN,
            "only this machine may connect\n",
        ));
    }
    let headers = request.headers();
    let host = server.host();
    // One canonical origin (audit A2); also the DNS-rebinding defence.
    if header_str(headers, "host") != Some(host.as_str())
        || headers.get_all("host").iter().count() != 1
    {
        let body = format!("open {}\n", server.origin());
        return Some(plain(StatusCode::MISDIRECTED_REQUEST, body));
    }
    if request.method() == Method::OPTIONS {
        return Some(plain(StatusCode::METHOD_NOT_ALLOWED, "no OPTIONS here\n"));
    }
    let path = request.uri().path();
    let guarded = path == "/pair" || path == "/ws";
    let origin = server.origin();
    match header_str(headers, "origin") {
        // Exact match: scheme, host and port; no prefix, no `null`.
        Some(o) if o != origin => return Some(plain(StatusCode::FORBIDDEN, "wrong origin\n")),
        None if guarded => return Some(plain(StatusCode::FORBIDDEN, "origin required\n")),
        _ => {}
    }
    if let Some(site) = header_str(headers, "sec-fetch-site") {
        // T113-002: the page `--open` hands to the browser is a local file, whose way here is
        // cross-site. A person's tab going to the bare page is all that passes: it gets the
        // static page, and what follows `#` is not sent.
        let to_the_page = site == "cross-site"
            && header_str(headers, "sec-fetch-mode") == Some("navigate")
            && header_str(headers, "sec-fetch-dest") == Some("document")
            && request.method() == Method::GET
            && path == "/"
            && (request.uri().query()).is_none_or(|q| first_query(server).as_deref() == Some(q));
        let allowed = site == "same-origin" || (!guarded && site == "none") || to_the_page;
        if !allowed {
            return Some(plain(StatusCode::FORBIDDEN, "cross-site request refused\n"));
        }
    }
    None
}

/// Where this server's bare address leads, when it was started in a project (SIDEBAR.md D10).
fn first_query(server: &Server) -> Option<String> {
    server.hub.as_ref()?.first_query()
}

/// Marks the response of [`terminal_frame`]. No other handler may: one that serves text a model or
/// a teammate chose must stay unframeable (TERMINAL-PANE.md R4).
#[derive(Clone, Copy)]
struct Frame;

/// The headers of every response (UI.md §3.3).
fn secure(response: &mut Response, port: u16) {
    let framed = response.extensions().get::<Frame>().is_some();
    let headers = response.headers_mut();
    let set = |headers: &mut HeaderMap, name: &'static str, value: &str| {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name, value);
        }
    };
    set(
        headers,
        "content-security-policy",
        &hae_protocol::page::policy(Some(port)),
    );
    for (name, value) in hae_protocol::page::HEADERS {
        set(headers, name, value);
    }
    if framed {
        use hae_protocol::page::{FRAME_OPTIONS, FRAME_POLICY};
        set(headers, "content-security-policy", FRAME_POLICY);
        set(headers, "x-frame-options", FRAME_OPTIONS);
    }
    // Defence in depth: nothing this server sends grants another origin anything.
    let cors: Vec<_> = (headers.keys())
        .filter(|k| k.as_str().starts_with("access-control-"))
        .cloned()
        .collect();
    for name in cors {
        headers.remove(name);
    }
}

fn file(path: &str, cache: &'static str) -> Response {
    let Some((_, kind, bytes)) = web::FILES.iter().find(|(p, _, _)| *p == path) else {
        return plain(StatusCode::NOT_FOUND, "not found\n");
    };
    let mut response = Response::new(Body::from(Bytes::from_static(bytes)));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

async fn index(State(app): State<Arc<App>>, RawQuery(query): RawQuery) -> Response {
    // D10: a new chat in the project it was started in. What follows `#` in the address stays there.
    if query.is_none()
        && let Some(first) = first_query(&app.server)
        && let Ok(location) = HeaderValue::from_str(&format!("/?{first}"))
    {
        let mut response = plain(StatusCode::TEMPORARY_REDIRECT, "");
        let headers = response.headers_mut();
        headers.insert(header::LOCATION, location);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return response;
    }
    file("index.html", "no-store")
}

async fn asset(Path(path): Path<String>) -> Response {
    // The table holds only what build.rs embedded; no file system path is ever opened.
    file(
        &format!("assets/{path}"),
        "public, max-age=31536000, immutable",
    )
}

/// The full licence text of everything the page bundles, as the web build wrote it. Not
/// content-hashed like `assets/*`, so revalidated rather than immutable: a new binary may change it.
async fn licenses() -> Response {
    file("THIRD-PARTY-NOTICES.txt", "no-cache")
}

/// The terminal emulator in a document of its own (TERMINAL-PANE.md D10, §12.2).
async fn terminal_frame() -> Response {
    let mut response = file("terminal.html", "no-cache");
    if response.status().is_success() {
        response.extensions_mut().insert(Frame);
    }
    response
}

async fn not_found() -> Response {
    plain(StatusCode::NOT_FOUND, "not found\n")
}

impl App {
    /// Counts one failed `/pair`; false over [`PAIR_PER_SECOND`].
    fn failure_allowed(&self) -> bool {
        let mut window = lock(&self.pair_window);
        if window.0.elapsed() >= Duration::from_secs(1) {
            *window = (Instant::now(), 0);
        }
        window.1 += 1;
        window.1 <= PAIR_PER_SECOND
    }
}

async fn pair(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let json_body = header_str(&headers, "content-type").is_some_and(|t| {
        t.split(';')
            .next()
            .is_some_and(|m| m.trim() == "application/json")
    });
    if !json_body {
        return plain(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "send application/json\n",
        );
    }
    let secret = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("secret").and_then(|s| s.as_str()).map(str::to_owned))
        .unwrap_or_default();
    let outcome = lock(&app.server.pairing).pair(&secret);
    match outcome {
        Ok(token) => {
            let agent = header_str(&headers, "user-agent").unwrap_or("unknown browser");
            let agent: String = visible(agent).chars().take(120).collect();
            app.server.notice(format!(
                "paired a browser ({agent}). If that was not you, stop the server."
            ));
            let mut response = axum::Json(json!({ "token": token })).into_response();
            (response.headers_mut())
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(e) => {
            if e == PairError::TooManyTokens {
                // Only the holder of the live secret gets here, so naming the reason is no oracle (T44-007).
                let line = format!(
                    "{MAX_TOKENS} browsers are paired already; restart hae serve to pair another"
                );
                app.server.notice(line.clone());
                return plain(StatusCode::FORBIDDEN, format!("pairing refused: {line}\n"));
            }
            // T44-006: the secret is compared first, so a caller sending wrong ones cannot hold
            // the owner's right one back; only failures count against the window.
            if !app.failure_allowed() {
                return plain(StatusCode::TOO_MANY_REQUESTS, "too many pairing attempts\n");
            }
            // One answer for every other reason: the page learns nothing about the secret.
            plain(
                StatusCode::FORBIDDEN,
                "pairing refused: open the newest link the terminal printed\n",
            )
        }
    }
}

async fn upgrade(
    State(app): State<Arc<App>>,
    RawQuery(query): RawQuery,
    ws: WebSocketUpgrade,
) -> Response {
    let place = match crate::hub::place_of(query.as_deref()) {
        // R27: with one place, no other is there to name.
        Some(place) if app.server.hub.is_some() || place == HOME => place,
        _ => return plain(StatusCode::NOT_FOUND, "no such place\n"),
    };
    let Some(guard) = app.server.enter().await else {
        return plain(StatusCode::SERVICE_UNAVAILABLE, "too many connections\n");
    };
    let server = app.server.clone();
    ws.max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| crate::ws::run(socket, server, guard, place))
}
