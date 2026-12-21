//! The request-scoped admission relay (port of `admission.py`): a loopback HTTP server on an
//! ephemeral port with a random route, set as native's `ANTHROPIC_BASE_URL`. It forwards the
//! first `POST /v1/messages` to the upstream and refuses every later one locally, so native's
//! own recovery can never send a second paid request. Native's authorization headers pass
//! through memory to the upstream only; nothing here logs a header or the route.
//!
//! It also serves the inert MCP inventory on the same random route (`/mcp`): the tools the turn
//! offers, every call denied (Haecceity runs the tools). The original runs that inventory as a
//! Python script; Rust has no interpreter to hand one to, so it is served over loopback HTTP.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode};
use futures::StreamExt;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::{shape, transform};

/// Longest byte silence after the headers before the upstream counts as dead (native's own).
const UPSTREAM_IDLE: Duration = Duration::from_secs(180);
/// The denial native sees for every request after the first.
pub const CONSUMED: &str = "HAE_MODEL_ADMISSION_CONSUMED";
const ERROR_BODY_CAP: usize = 65_536;

/// Where the relay sends native's request: Anthropic or the configured gateway.
#[derive(Clone)]
pub struct Upstream {
    /// Base URL without a trailing `/` (`https://api.anthropic.com`).
    pub url: String,
    pub client: reqwest::Client,
    /// A gateway setting is set (`upstream_url`, `upstream_proxy` or `upstream_ca_file`).
    pub opted_in: bool,
    /// What native's own non-Messages calls need to take the same route (proxy, CA).
    pub child_env: Vec<(String, String)>,
}

/// Streamed-response capture (`admission.py::Capture`): the message native was sent.
#[derive(Default, Debug)]
pub struct Capture {
    pub message: Option<Value>,
    pub complete: bool,
    pending: Vec<u8>,
    arguments: std::collections::BTreeMap<usize, String>,
    unparsed: Vec<usize>,
    /// `(id, native name, raw arguments)` of each call whose streamed arguments did not parse.
    pub unparsed_calls: Vec<(String, String, String)>,
}

/// `serde_json` with the original's `strict=False`: raw control characters inside strings
/// (a literal tab or newline in an argument) are accepted (#538).
fn parse_lenient(raw: &str) -> Option<Value> {
    serde_json::from_str(raw).ok().or_else(|| {
        let mut out = String::with_capacity(raw.len());
        let (mut in_string, mut escaped) = (false, false);
        for c in raw.chars() {
            if in_string && !escaped && (c as u32) < 0x20 {
                out.push_str(&format!("\\u{:04x}", c as u32));
                continue;
            }
            match c {
                '\\' if in_string => escaped = !escaped,
                '"' if !escaped => in_string = !in_string,
                _ => escaped = false,
            }
            if c != '\\' {
                escaped = false;
            }
            out.push(c);
        }
        serde_json::from_str(&out).ok()
    })
}

/// `(start, end)` of the first `\r?\n\r?\n` in `bytes`.
fn frame_end(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            let start = if i > 0 && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            let next = i + 1;
            if bytes.get(next) == Some(&b'\n') {
                return Some((start, next + 1));
            }
            if bytes.get(next) == Some(&b'\r') && bytes.get(next + 1) == Some(&b'\n') {
                return Some((start, next + 2));
            }
        }
        i += 1;
    }
    None
}

impl Capture {
    /// Feed response bytes; `Err` names a frame that is not the Messages stream.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<(), String> {
        self.pending.extend_from_slice(chunk);
        // Frames end at `\r?\n\r?\n`, searched in bytes (the separators are ASCII).
        while let Some((at, end)) = frame_end(&self.pending) {
            let frame = String::from_utf8_lossy(&self.pending[..at]).into_owned();
            self.pending.drain(..end);
            let data: Vec<&str> = frame
                .lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(|l| l.strip_prefix(' ').unwrap_or(l))
                .collect();
            if !data.is_empty() {
                let event: Value =
                    serde_json::from_str(&data.join("\n")).map_err(|_| "ValueError".to_owned())?;
                self.event(&event).ok_or_else(|| "KeyError".to_owned())?;
            }
        }
        Ok(())
    }

    fn event(&mut self, event: &Value) -> Option<()> {
        match event.get("type")?.as_str()? {
            "message_start" => self.message = Some(event.get("message")?.clone()),
            "content_block_start" => {
                let block = event.get("content_block")?.clone();
                self.message.as_mut()?["content"]
                    .as_array_mut()?
                    .push(block);
            }
            "content_block_delta" => {
                let index = event.get("index")?.as_u64()? as usize;
                let delta = event.get("delta")?;
                let kind = delta.get("type")?.as_str()?;
                let block = self.message.as_mut()?.get_mut("content")?.get_mut(index)?;
                let field = match kind {
                    "text_delta" => Some("text"),
                    "thinking_delta" => Some("thinking"),
                    "signature_delta" => Some("signature"),
                    _ => None,
                };
                if let Some(field) = field {
                    let piece = delta.get(field)?.as_str()?;
                    let old = block.get(field).and_then(Value::as_str).unwrap_or("");
                    block[field] = Value::String(format!("{old}{piece}"));
                } else if kind == "input_json_delta" {
                    let piece = delta.get("partial_json")?.as_str()?;
                    self.arguments.entry(index).or_default().push_str(piece);
                } else if kind == "citations_delta" {
                    let citation = delta.get("citation")?.clone();
                    match block.get_mut("citations").and_then(Value::as_array_mut) {
                        Some(list) => list.push(citation),
                        None => block["citations"] = json!([citation]),
                    }
                }
            }
            "content_block_stop" => {
                let index = event.get("index")?.as_u64()? as usize;
                if let Some(raw) = self.arguments.remove(&index) {
                    let block = self.message.as_mut()?.get_mut("content")?.get_mut(index)?;
                    let parsed = if raw.trim().is_empty() {
                        Some(json!({}))
                    } else {
                        parse_lenient(&raw)
                    };
                    match parsed {
                        Some(input) => block["input"] = input,
                        None => {
                            let id = block.get("id").and_then(Value::as_str).unwrap_or("");
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("");
                            self.unparsed_calls
                                .push((id.to_owned(), name.to_owned(), raw.clone()));
                            self.unparsed.push(index);
                        }
                    }
                }
            }
            "message_delta" => {
                let message = self.message.as_mut()?.as_object_mut()?;
                if let Some(delta) = event.get("delta").and_then(Value::as_object) {
                    for (k, v) in delta {
                        message.insert(k.clone(), v.clone());
                    }
                }
                if let Some(usage) = event.get("usage").and_then(Value::as_object) {
                    let target = message
                        .entry("usage")
                        .or_insert_with(|| json!({}))
                        .as_object_mut()?;
                    for (k, v) in usage {
                        target.insert(k.clone(), v.clone());
                    }
                }
            }
            "message_stop" => {
                let message = self.message.as_mut()?;
                let content = message.get_mut("content")?.as_array_mut()?;
                self.unparsed.sort_unstable();
                for index in self.unparsed.iter().rev() {
                    if *index < content.len() {
                        content.remove(*index);
                    }
                }
                self.complete = message
                    .get("stop_reason")
                    .is_some_and(|r| !r.is_null() && r.as_str() != Some(""))
                    && self.arguments.is_empty();
            }
            _ => {}
        }
        Some(())
    }
}

/// What the relay saw, read by the provider once native has exited.
#[derive(Default, Debug)]
pub struct State {
    pub cancelled: bool,
    pub used: bool,
    pub denied: u32,
    auth_retry_used: bool,
    transport_retry_used: bool,
    forwarded: bool,
    pub request_id: Option<String>,
    pub status: Option<u16>,
    /// Epoch seconds a used-up plan window reopens, from the 429 that rejected it.
    pub reset_at: Option<u64>,
    pub failure: Option<String>,
    pub failure_source: Option<&'static str>,
    pub unrestored: Option<String>,
    pub capture: Capture,
    pub error_body: Vec<u8>,
    /// The shape of what was forwarded and of the answer's head, when asked for.
    pub sent: Option<Value>,
    pub received: Option<Value>,
    /// The admitted answer's `anthropic-ratelimit-unified-*` headers (plan windows; no secret).
    pub plan: Vec<(String, String)>,
}

impl State {
    /// The upstream's own message for a non-200 answer, `""` when none was captured.
    pub fn error_text(&self) -> String {
        let text = String::from_utf8_lossy(&self.error_body).into_owned();
        serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.pointer("/error/message")?.as_str().map(str::to_owned))
            .unwrap_or(text)
    }

    /// One extra round for native to refresh a revoked OAuth login and re-issue (#162).
    fn allows_auth_retry(&mut self) -> bool {
        if self.auth_retry_used || self.transport_retry_used || self.status != Some(401) {
            return false;
        }
        let answer: Option<Value> =
            serde_json::from_str(String::from_utf8_lossy(&self.error_body).trim()).ok();
        if answer
            .as_ref()
            .and_then(|a| a.pointer("/error/type")?.as_str())
            != Some("authentication_error")
        {
            return false;
        }
        self.auth_retry_used = true;
        self.error_body.clear(); // the retry's own answer is the one reported
        self.failure_source = None;
        true
    }

    /// One extra round for native to retry a transport failure before any byte was delivered.
    fn allows_transport_retry(&mut self) -> bool {
        if self.transport_retry_used
            || self.auth_retry_used
            || self.cancelled
            || self.forwarded
            || !matches!(
                self.failure_source,
                Some("upstream_connect" | "upstream_send" | "upstream_read")
            )
        {
            return false;
        }
        self.transport_retry_used = true;
        self.failure = None;
        self.failure_source = None;
        self.status = None;
        self.request_id = None;
        self.reset_at = None;
        self.error_body.clear();
        self.capture = Capture::default();
        true
    }
}

struct Gate {
    state: Mutex<State>,
    prefix: String,
    upstream: Upstream,
    timeout: Duration,
    queried: Vec<Value>,
    one_shot: bool,
    eager: bool,
    manifest: Vec<Value>,
    gzip: bool,
    shape: bool,
    pumps: Mutex<Vec<JoinHandle<()>>>,
}

fn lock(m: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// One running relay. Dropping it stops the server and every upstream transfer.
pub struct Admission {
    gate: Arc<Gate>,
    /// `http://127.0.0.1:<port>/admit/<random>`; never logged.
    pub url: String,
    shutdown: Option<oneshot::Sender<()>>,
    server: JoinHandle<()>,
}

/// What a relay is asked to do for one request.
pub struct Options {
    pub timeout: Duration,
    /// The frame Haecceity queried (its content blocks), for restoration and breakpoints.
    pub queried: Vec<Value>,
    /// A tool-less single-turn request: its message cache marks are dropped.
    pub one_shot: bool,
    /// Ask the API to stream tool arguments (off after invalid streamed arguments).
    pub eager: bool,
    /// The inert MCP inventory (`{name, description, inputSchema}`).
    pub manifest: Vec<Value>,
    /// The route may carry a gzip body ([`gzip_route`]).
    pub gzip: bool,
    /// Record the secret-free shape of the request and the answer (`HAE_CLAUDE_SHAPE`).
    pub shape: bool,
}

impl Admission {
    pub async fn start(upstream: Upstream, options: Options) -> std::io::Result<Self> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let prefix = format!("/admit/{}", random_token()?);
        let gate = Arc::new(Gate {
            state: Mutex::default(),
            prefix: prefix.clone(),
            upstream,
            timeout: options.timeout,
            queried: options.queried,
            one_shot: options.one_shot,
            eager: options.eager,
            manifest: options.manifest,
            gzip: options.gzip,
            shape: options.shape,
            pumps: Mutex::default(),
        });
        let (tx, rx) = oneshot::channel::<()>();
        let handler_gate = gate.clone();
        let app = axum::Router::new().fallback(move |request: Request<Body>| {
            let gate = handler_gate.clone();
            async move { handle(gate, request).await }
        });
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
        });
        Ok(Self {
            url: format!("http://127.0.0.1:{port}{prefix}"),
            gate,
            shutdown: Some(tx),
            server,
        })
    }

    /// The relay's record; call [`Admission::settle`] first for a final answer.
    pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
        lock(&self.gate.state)
    }

    /// Wait (bounded) for every upstream transfer to finish, so the record is final.
    pub async fn settle(&self) {
        let pumps: Vec<JoinHandle<()>> =
            std::mem::take(&mut *self.gate.pumps.lock().unwrap_or_else(|e| e.into_inner()));
        for pump in pumps {
            let _ = tokio::time::timeout(Duration::from_secs(5), pump).await;
        }
    }

    /// Refuse everything from now on and cut every upstream transfer.
    pub fn abort(&self) {
        lock(&self.gate.state).cancelled = true;
        for pump in self
            .gate
            .pumps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            pump.abort();
        }
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        self.abort();
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        self.server.abort();
    }
}

/// 32 bytes from the OS random source as hex (the original: `secrets.token_urlsafe(32)`).
fn random_token() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| std::io::Error::other(format!("no random numbers: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn reply(status: StatusCode, content_type: &str, body: impl Into<Body>) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("content-type", content_type)
        .body(body.into())
        .unwrap_or_default()
}

async fn handle(gate: Arc<Gate>, request: Request<Body>) -> Response<Body> {
    let path = request.uri().path().to_owned();
    if path == format!("{}/mcp", gate.prefix) {
        return mcp(&gate, request).await;
    }
    if request.method() != Method::POST
        || path != format!("{}/v1/messages", gate.prefix)
        || request.headers().contains_key("origin")
    {
        // Native's warm-up probe (`/api/hello`) and anything else: never forwarded.
        return reply(StatusCode::NOT_FOUND, "text/plain", "");
    }
    {
        let mut state = lock(&gate.state);
        if state.cancelled
            || (state.used && !state.allows_auth_retry() && !state.allows_transport_retry())
        {
            state.denied += 1;
            let body = json!({"type": "error", "error": {"type": "invalid_request_error", "message": CONSUMED}});
            return reply(
                StatusCode::BAD_REQUEST,
                "application/json",
                body.to_string(),
            );
        }
        state.used = true;
    }
    forward(gate, request).await
}

fn fail(gate: &Gate, label: &str, stage: &'static str) {
    let mut state = lock(&gate.state);
    state.failure = Some(label.to_owned());
    state.failure_source = Some(stage);
}

fn label(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "TimeoutError"
    } else if error.is_connect() {
        "ConnectionRefusedError"
    } else if error.is_body() || error.is_decode() {
        "IncompleteRead"
    } else {
        "ConnectionResetError"
    }
}

/// `admission.py::GZIP_HOSTS` and `_GZIP_CA_ENV`.
const GZIP_HOSTS: &[&str] = &["api.anthropic.com"];
const GZIP_CA_ENV: &[&str] = &[
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
];
/// `admission.py::_gzip_latched`: the first rejection of a gzip body turns gzip off for the process.
static GZIP_LATCHED: Mutex<Option<&'static str>> = Mutex::new(None);

/// The request-independent half of `admission.py::_gzip_eligible` (admission.py:47): Anthropic
/// itself on its default port, no CONNECT proxy, no custom CA variable, and
/// `CLAUDE_CODE_GZIP_REQUEST_BODIES` not switched off.
pub fn gzip_route(upstream: &Upstream, env: &std::collections::BTreeMap<String, String>) -> bool {
    let Ok(url) = reqwest::Url::parse(&upstream.url) else {
        return false;
    };
    let proxied = upstream.child_env.iter().any(|(k, _)| k == "HTTPS_PROXY");
    url.host_str().is_some_and(|h| GZIP_HOSTS.contains(&h))
        && matches!(url.port(), None | Some(443))
        && !proxied
        && !GZIP_CA_ENV.iter().any(|n| env.contains_key(*n))
        && !env
            .get("CLAUDE_CODE_GZIP_REQUEST_BODIES")
            .is_some_and(|v| matches!(v.to_lowercase().as_str(), "0" | "false" | "no" | "off"))
}

/// The per-request half of `_gzip_eligible`.
fn gzip_eligible(gate: &Gate, payload: &[u8], headers: &HeaderMap) -> bool {
    gate.gzip
        && payload.len() >= 4096
        && GZIP_LATCHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
        && !headers.contains_key("content-encoding")
}

/// `gzip.compress(payload + pad, compresslevel=3, mtime=0)` with the original's pad: a newline and
/// 0 to 256 random spaces or tabs, so equal bodies never compress to equal lengths.
fn gzip_body(payload: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut random = [0u8; 258];
    getrandom::fill(&mut random).ok()?;
    let n = usize::from(u16::from_le_bytes([random[0], random[1]]) % 257);
    let mut body = payload.to_vec();
    body.push(b'\n');
    body.extend(
        random[2..2 + n]
            .iter()
            .map(|b| if b & 1 == 0 { b' ' } else { b'\t' }),
    );
    let mut encoder = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::new(3));
    encoder.write_all(&body).ok()?;
    encoder.finish().ok()
}

/// `admission.py::_GO_BAD_JSON` after `_JS_TRIM`: a Go JSON decoder's error at the origin.
fn go_bad_json(text: &str, trim: bool) -> bool {
    let text = if trim {
        text.trim_end_matches(|c: char| {
            matches!(
                c,
                ' ' | '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                    ..='\u{200a}'
                        | '\u{2028}'
                        | '\u{2029}'
                        | '\u{202f}'
                        | '\u{205f}'
                        | '\u{3000}'
                        | '\u{feff}'
            )
        })
    } else {
        text
    };
    let Some(rest) = text.strip_prefix("bad json: ") else {
        return false;
    };
    rest.starts_with("invalid character ")
        || matches!(
            rest,
            "unexpected EOF" | "unexpected end of JSON input" | "EOF"
        )
}

/// `admission.py::_rejection_kind` (admission.py:55): why a gzip body was refused, or `None` when
/// the answer is about the request itself.
fn rejection_kind(
    status: u16,
    request_id: Option<&str>,
    cf_ray: bool,
    body: &[u8],
) -> Option<&'static str> {
    if !matches!(status, 400 | 403 | 415) {
        return None;
    }
    if !request_id.unwrap_or("").starts_with("req_") && !cf_ray {
        return Some("non_anthropic_rejection");
    }
    if status == 415 {
        return Some("unsupported_encoding");
    }
    if status != 400 {
        return None;
    }
    let text = String::from_utf8_lossy(&body[..body.len().min(8192)]).into_owned();
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return go_bad_json(&text, true).then_some("invalid_json_at_origin");
    };
    let error = value.get("error")?;
    if let Some(error) = error.as_object() {
        let message = error.get("message").and_then(Value::as_str);
        if error
            .get("details")
            .and_then(|d| d.get("error_code"))
            .and_then(Value::as_str)
            == Some("request_body_encoding_unsupported")
            || message.is_some_and(|m| m.starts_with("Unsupported Content-Encoding"))
        {
            return Some("unsupported_encoding");
        }
        if value.get("type").and_then(Value::as_str) == Some("error")
            && error.get("type").is_some_and(Value::is_string)
            && message.is_some_and(|m| {
                m.starts_with("The request body is not valid JSON")
                    || m.starts_with(
                        "Failed to parse request: could not parse request body as JSON",
                    )
            })
        {
            return Some("invalid_json_at_origin");
        }
    } else if value.get("reason").and_then(Value::as_str) == Some("bad_json")
        && error.as_str().is_some_and(|e| go_bad_json(e, false))
    {
        return Some("invalid_json_at_origin");
    }
    None
}

/// Send one attempt; an `Err` is already recorded in the gate (native gets a 502).
async fn send(
    gate: &Gate,
    route: &str,
    headers: &HeaderMap,
    body: Vec<u8>,
) -> Result<reqwest::Response, ()> {
    let send = gate
        .upstream
        .client
        .post(route)
        .headers(headers.clone())
        .body(body)
        .send();
    match tokio::time::timeout(gate.timeout, send).await {
        Ok(Ok(r)) => Ok(r),
        Err(_) => {
            fail(gate, "TimeoutError", "upstream_read");
            Err(())
        }
        Ok(Err(e)) => {
            let stage = if e.is_connect() {
                "upstream_connect"
            } else {
                "upstream_read"
            };
            fail(gate, label(&e), stage);
            Err(())
        }
    }
}

fn header_text(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// `admission.py::Handler.do_POST` from the read of native's body (admission.py:956-1059).
async fn forward(gate: Arc<Gate>, request: Request<Body>) -> Response<Body> {
    let (parts, body) = request.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        fail(&gate, "ConnectionResetError", "request");
        return reply(StatusCode::BAD_GATEWAY, "text/plain", "");
    };
    let mut payload = bytes.to_vec();
    if gate.one_shot {
        payload = transform::drop_message_breakpoints(payload);
    }
    payload = match transform::restore_queried_turn(payload.clone(), &gate.queried) {
        Ok(p) => p,
        Err(mismatch) => {
            lock(&gate.state).unrestored = Some(mismatch.to_string());
            payload
        }
    };
    payload = transform::stable_request_context(payload, &gate.queried);
    payload = transform::pin_message_breakpoint(payload, &gate.queried);
    if gate.eager {
        payload = transform::stream_tool_input(payload);
    }
    // Request identity and payload stay native's; only transfer encoding changes.
    let mut headers = HeaderMap::new();
    for (name, value) in &parts.headers {
        if matches!(
            name.as_str(),
            "host"
                | "connection"
                | "content-length"
                | "transfer-encoding"
                | "proxy-authorization"
                | "proxy-connection"
                | "accept-encoding"
        ) {
            continue;
        }
        let mut value = value.clone();
        value.set_sensitive(true);
        headers.append(name.clone(), value);
    }
    headers.insert("accept-encoding", HeaderValue::from_static("identity"));
    let query = parts
        .uri
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let route = format!("{}/v1/messages{query}", gate.upstream.url);
    let compressed = gzip_eligible(&gate, &payload, &parts.headers)
        .then(|| gzip_body(&payload))
        .flatten();
    if gate.shape {
        lock(&gate.state).sent = Some(shape::request(
            &parts.method,
            &format!("/v1/messages{query}"),
            &headers,
            &payload,
            compressed.is_some(),
        ));
    }
    let mut response = match &compressed {
        Some(wire) => {
            let mut zipped = headers.clone();
            zipped.insert("content-encoding", HeaderValue::from_static("gzip"));
            send(&gate, &route, &zipped, wire.clone()).await
        }
        None => send(&gate, &route, &headers, payload.clone()).await,
    };
    let mut prefix: Vec<u8> = Vec::new();
    if compressed.is_some()
        && let Ok(r) = &mut response
        && matches!(r.status().as_u16(), 400 | 403 | 415)
    {
        let status = r.status().as_u16();
        let request_id = header_text(r, "request-id").or_else(|| header_text(r, "x-request-id"));
        let cf_ray = r.headers().contains_key("cf-ray");
        {
            let mut state = lock(&gate.state);
            state.request_id.clone_from(&request_id);
            state.status = Some(status);
        }
        while prefix.len() < ERROR_BODY_CAP {
            match tokio::time::timeout(gate.timeout.min(UPSTREAM_IDLE), r.chunk()).await {
                Ok(Ok(Some(chunk))) => prefix.extend_from_slice(&chunk),
                _ => break,
            }
        }
        if let Some(reason) = rejection_kind(status, request_id.as_deref(), cf_ray, &prefix) {
            {
                let mut state = lock(&gate.state);
                state.request_id = None;
                state.status = None;
            }
            {
                let mut latched = GZIP_LATCHED.lock().unwrap_or_else(|e| e.into_inner());
                if latched.is_none() {
                    *latched = Some(reason);
                    tracing::warn!("request gzip disabled: {reason} status={status}");
                }
            }
            if lock(&gate.state).cancelled {
                return reply(StatusCode::BAD_GATEWAY, "text/plain", "");
            }
            if let Some(shape) = lock(&gate.state).sent.as_mut() {
                shape["gzip_rejected"] = json!(reason);
            }
            prefix.clear();
            response = send(&gate, &route, &headers, payload.clone()).await;
        }
    }
    drop(payload);
    let response = match response {
        Ok(r) => r,
        Err(()) => return reply(StatusCode::BAD_GATEWAY, "text/plain", ""),
    };
    let status = response.status().as_u16();
    let header = |name: &str| header_text(&response, name);
    {
        let mut state = lock(&gate.state);
        state.request_id = header("request-id").or_else(|| header("x-request-id"));
        state.status = Some(status);
        state.reset_at = (status == 429
            && header("anthropic-ratelimit-unified-status")
                .as_deref()
                .map(str::trim)
                == Some("rejected"))
        .then(|| header("anthropic-ratelimit-unified-reset"))
        .flatten()
        .and_then(|r| r.trim().parse::<f64>().ok())
        .filter(|r| r.is_finite() && *r > 0.0)
        .map(|r| r.round() as u64);
        state.plan = response
            .headers()
            .iter()
            .filter(|(k, _)| k.as_str().starts_with("anthropic-ratelimit-unified-"))
            .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        if gate.shape {
            state.received = Some(shape::response(status, response.headers()));
        }
    }
    let mut builder = Response::builder().status(status);
    for (name, value) in response.headers() {
        if !matches!(
            name.as_str(),
            "connection" | "transfer-encoding" | "server" | "date" | "content-length"
        ) {
            builder = builder.header(name, value);
        }
    }
    builder = builder.header("connection", "close");
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(64);
    let idle = gate.timeout.min(UPSTREAM_IDLE);
    let pump_gate = gate.clone();
    let pump = tokio::spawn(async move {
        let gate = pump_gate;
        let mut stream = response.bytes_stream();
        let mut prefix = (!prefix.is_empty()).then(|| Bytes::from(prefix));
        loop {
            let chunk = if let Some(p) = prefix.take() {
                p
            } else {
                match tokio::time::timeout(idle, stream.next()).await {
                    Err(_) => return fail(&gate, "UpstreamIdle", "upstream_read"),
                    Ok(None) => return,
                    Ok(Some(Err(e))) => return fail(&gate, label(&e), "upstream_read"),
                    Ok(Some(Ok(chunk))) => chunk,
                }
            };
            {
                let mut state = lock(&gate.state);
                if status == 200 {
                    if let Err(kind) = state.capture.feed(&chunk) {
                        state.failure = Some(kind);
                        state.failure_source = Some("request");
                        return;
                    }
                } else if state.error_body.len() < ERROR_BODY_CAP {
                    state.error_body.extend_from_slice(&chunk);
                }
                state.forwarded = true;
            }
            if tx.send(Ok(chunk)).await.is_err() {
                return fail(&gate, "BrokenPipeError", "client_write");
            }
        }
    });
    gate.pumps
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(pump);
    let stream = tokio_stream_from(rx);
    builder.body(Body::from_stream(stream)).unwrap_or_default()
}

fn tokio_stream_from(
    mut rx: mpsc::Receiver<Result<Bytes, std::io::Error>>,
) -> impl futures::Stream<Item = Result<Bytes, std::io::Error>> {
    futures::stream::poll_fn(move |cx| rx.poll_recv(cx))
}

/// The inert inventory: lists the turn's tools and denies every call.
async fn mcp(gate: &Gate, request: Request<Body>) -> Response<Body> {
    if request.method() != Method::POST {
        return reply(StatusCode::METHOD_NOT_ALLOWED, "text/plain", "");
    }
    let Ok(bytes) = axum::body::to_bytes(request.into_body(), 16 << 20).await else {
        return reply(StatusCode::BAD_REQUEST, "text/plain", "");
    };
    let Ok(row) = serde_json::from_slice::<Value>(&bytes) else {
        return reply(StatusCode::BAD_REQUEST, "text/plain", "");
    };
    let Some(id) = row.get("id").cloned() else {
        return reply(StatusCode::ACCEPTED, "text/plain", ""); // a notification
    };
    let result = match row.get("method").and_then(Value::as_str) {
        Some("initialize") => json!({
            // inert_mcp.py:15 answers this version whatever the client asked.
            "protocolVersion": "2024-11-05",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "hae-inert-inventory", "version": "1"},
        }),
        Some("tools/list") => json!({"tools": gate.manifest}),
        Some("tools/call") => json!({
            "isError": true,
            "content": [{"type": "text", "text": "Denied: native tools are inert; only Haecceity executes tools."}],
        }),
        _ => json!({}),
    };
    let body = json!({"jsonrpc": "2.0", "id": id, "result": result});
    let mut response = reply(StatusCode::OK, "application/json", body.to_string());
    if let Ok(name) = HeaderName::from_bytes(b"cache-control") {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static("no-store"));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_builds_the_message_and_drops_unparsed_calls() {
        let mut c = Capture::default();
        let events = [
            json!({"type":"message_start","message":{"id":"msg_1","content":[],"usage":{"input_tokens":3,"output_tokens":1}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"mcp__hae__x","input":{}}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"a\":\"x\ty\"}"}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t2","name":"mcp__hae__x","input":{}}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"a\":"}}),
            json!({"type":"content_block_stop","index":2}),
            json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":9}}),
            json!({"type":"message_stop"}),
        ];
        let sse: String = events
            .iter()
            .map(|e| format!("event: x\ndata: {e}\n\n"))
            .collect();
        // Fed in odd pieces, as the network delivers it.
        for piece in sse.as_bytes().chunks(7) {
            c.feed(piece).unwrap();
        }
        assert!(c.complete);
        let m = c.message.unwrap();
        assert_eq!(m["content"][0]["text"], "hi");
        assert_eq!(
            m["content"][1]["input"]["a"], "x\ty",
            "a raw tab is still a complete call"
        );
        assert_eq!(m["content"].as_array().unwrap().len(), 2);
        assert_eq!(m["usage"]["output_tokens"], 9);
        assert_eq!(
            c.unparsed_calls,
            [("t2".into(), "mcp__hae__x".into(), "{\"a\":".into())]
        );
    }

    #[test]
    fn gzip_follows_admission_py_47_and_55() {
        use std::io::Read;
        let up = |url: &str, proxied: bool| Upstream {
            url: url.into(),
            client: reqwest::Client::new(),
            opted_in: false,
            child_env: if proxied {
                vec![("HTTPS_PROXY".into(), "http://p:1".into())]
            } else {
                Vec::new()
            },
        };
        let env = std::collections::BTreeMap::new();
        assert!(gzip_route(&up("https://api.anthropic.com", false), &env));
        assert!(!gzip_route(
            &up("https://api.anthropic.com:8443", false),
            &env
        ));
        assert!(!gzip_route(&up("https://gw.example.com", false), &env));
        assert!(!gzip_route(&up("http://127.0.0.1:9", false), &env));
        assert!(!gzip_route(&up("https://api.anthropic.com", true), &env));
        for (k, v) in [
            ("NODE_EXTRA_CA_CERTS", "/x.pem"),
            ("CLAUDE_CODE_GZIP_REQUEST_BODIES", "off"),
        ] {
            let env = std::collections::BTreeMap::from([(k.to_owned(), v.to_owned())]);
            assert!(
                !gzip_route(&up("https://api.anthropic.com", false), &env),
                "{k}"
            );
        }
        // The body decompresses to the payload, a newline and 0..=256 blanks; the header has mtime 0.
        let payload = vec![b'x'; 5000];
        let wire = gzip_body(&payload).unwrap();
        assert_eq!(&wire[4..8], &[0, 0, 0, 0]);
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&wire[..])
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(&out[..5000], &payload[..]);
        assert_eq!(out[5000], b'\n');
        assert!(out.len() <= 5001 + 256 && out[5001..].iter().all(|b| *b == b' ' || *b == b'\t'));

        let k = |status, id: Option<&str>, ray, body: &str| {
            rejection_kind(status, id, ray, body.as_bytes())
        };
        assert_eq!(k(400, None, false, "{}"), Some("non_anthropic_rejection"));
        assert_eq!(
            k(415, Some("req_1"), false, ""),
            Some("unsupported_encoding")
        );
        assert_eq!(k(403, Some("req_1"), false, ""), None);
        assert_eq!(
            k(
                400,
                Some("req_1"),
                false,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"Unsupported Content-Encoding: gzip"}}"#
            ),
            Some("unsupported_encoding")
        );
        assert_eq!(
            k(
                400,
                None,
                true,
                r#"{"error":{"details":{"error_code":"request_body_encoding_unsupported"}}}"#
            ),
            Some("unsupported_encoding")
        );
        assert_eq!(
            k(
                400,
                Some("req_1"),
                false,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"The request body is not valid JSON: x"}}"#
            ),
            Some("invalid_json_at_origin")
        );
        assert_eq!(
            k(400, Some("req_1"), false, "bad json: unexpected EOF \n"),
            Some("invalid_json_at_origin")
        );
        assert_eq!(
            k(
                400,
                Some("req_1"),
                false,
                r#"{"reason":"bad_json","error":"bad json: invalid character 'x'"}"#
            ),
            Some("invalid_json_at_origin")
        );
        // The request itself was refused: the answer stands, gzip stays on.
        assert_eq!(
            k(
                400,
                Some("req_1"),
                false,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"Third-party apps now draw from your extra usage, not your plan limits."}}"#
            ),
            None
        );
    }

    #[test]
    fn retries_are_admitted_only_for_auth_and_early_transport_failures() {
        let mut s = State {
            used: true,
            status: Some(401),
            error_body:
                br#"{"type":"error","error":{"type":"authentication_error","message":"expired"}}"#
                    .to_vec(),
            ..State::default()
        };
        assert!(s.allows_auth_retry());
        s.status = Some(401);
        assert!(!s.allows_auth_retry(), "one auth retry only");
        let mut s = State {
            failure_source: Some("upstream_connect"),
            ..State::default()
        };
        assert!(s.allows_transport_retry());
        let mut s = State {
            failure_source: Some("upstream_read"),
            forwarded: true,
            ..State::default()
        };
        assert!(!s.allows_transport_retry(), "bytes already reached native");
    }
}
