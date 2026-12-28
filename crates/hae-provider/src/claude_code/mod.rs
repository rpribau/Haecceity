//! `claude-subscription`: Claude models on the user's Claude Pro/Max subscription, through the
//! official Claude Code CLI (CS1). A 1:1 port, in behaviour, of the hermes-agent plugin
//! `claude-subscription-directsdk` (NousResearch/hermes-official-plugins, MIT); notes and every
//! deviation in docs/design/notes/CS1.md, the original's behaviour in
//! docs/research/claude-subscription-plugin.md.
//!
//! Each request starts one `claude -p` process in stream-json mode with native tools, skills,
//! settings and slash commands off and `--max-turns 1`. The conversation is replayed as
//! stream-json frames (earlier user frames with `shouldQuery: false`); Haecceity's tools are
//! advertised by an inert MCP inventory; native's `ANTHROPIC_BASE_URL` is a request-scoped
//! loopback relay ([`relay`]) that forwards exactly one Messages request upstream with native's
//! own authorization. Haecceity never reads, copies or refreshes the Claude login.

pub mod catalog;
pub mod extra_usage;
pub mod relay;
pub mod setup;
pub mod shape;
pub mod transform;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt};
use hae_config::ProviderConfig;
use hae_protocol::{FinishReason, Message, ToolCall, Usage};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::anthropic::{Turn, Turns, turn_key};
use crate::{ChatRequest, Effort, EventStream, Provider, ProviderError, ProviderEvent, ToolChoice};
use setup::{Env, Settings};

/// Tool names native sees: `mcp__<server>__<name>`, the server being the inert inventory.
pub const PREFIX: &str = "mcp__hae__";
const DRAIN_GRACE: Duration = Duration::from_secs(10);

/// Native's own error codes for errors it answers without a relayed upstream status.
fn native_error_status(code: &str) -> Option<u16> {
    Some(match code {
        "rate_limit" => 429,
        "billing_error" => 402,
        "authentication_failed" => 401,
        "overloaded" => 529,
        "server_error" => 503,
        _ => return None,
    })
}

/// Only a bounded opaque id may enter an error text.
fn request_id(value: Option<&str>) -> Option<String> {
    let v = value?;
    (v.len() <= 128
        && v.strip_prefix("req_").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }))
    .then(|| v.to_owned())
}

/// Canonical transport wording for a relay failure label.
fn transport_phrase(failure: &str) -> &'static str {
    match failure {
        "UpstreamIdle" | "IncompleteRead" => "response ended prematurely",
        "ConnectionResetError" | "BrokenPipeError" => "connection reset",
        "ConnectionRefusedError" => "connection refused",
        "TimeoutError" => "timed out",
        _ => "",
    }
}

fn iso(epoch: u64) -> String {
    chrono::DateTime::from_timestamp(epoch as i64, 0).map_or(String::new(), |t| {
        t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    })
}

const THIRD_PARTY_EXTRA_USAGE: &str = "third-party apps now draw from";

/// A failure with an HTTP status (or none) as Haecceity's error: a plan limit, billing or a
/// missing login moves to `fallback_models` like Hermes' fallback; throttles and 5xx retry.
fn api_error(
    status: Option<u16>,
    message: String,
    resets_at: Option<u64>,
    model: &str,
    caller: &str,
) -> ProviderError {
    let unavailable = |status: u16, message: String| ProviderError::ModelUnavailable {
        model: model.to_owned(),
        status,
        message,
    };
    if message.to_lowercase().contains(THIRD_PARTY_EXTRA_USAGE) {
        let cut: String = message.chars().take(400).collect();
        // Only `hae` is known to be billed this way (2026-12-17); Claude Code's own name was
        // counted against the plan, so that is the one step to suggest.
        let hint = if caller == setup::ENTRYPOINT {
            format!(
                " Claude Code ran with the caller `{caller}` (setting \
                 `providers.claude-subscription.settings.{setting}`), which Anthropic bills as a \
                 third-party app's: set it to `{default}`, or try that for one run with \
                 `{env}={default} hae run --model claude-subscription/{model} \"hi\"`.",
                setting = setup::CALLER_SETTING,
                env = setup::CALLER_ENV,
                default = setup::DEFAULT_CALLER,
            )
        } else {
            String::new()
        };
        return unavailable(
            status.unwrap_or(400),
            format!(
                "Claude refused this request and would bill it to extra usage (\"Third-party apps now draw \
                 from your extra usage\"), which this account cannot draw now.{hint} Check the plan and \
                 extra-usage settings at https://claude.ai/settings/usage (on Team or Enterprise, your \
                 workspace admin controls them). Upstream said: {cut}"
            ),
        );
    }
    let message = crate::error::cut(message);
    match status {
        // Claude Code's own check answers this with no request and no status (T105-002).
        None | Some(400) if message.to_lowercase().contains("prompt is too long") => {
            ProviderError::ContextOverflow { message }
        }
        None => ProviderError::Transport(message),
        Some(401 | 403) => ProviderError::Auth {
            status: status.unwrap_or(401),
            message,
        },
        Some(s @ (402 | 404 | 410)) => unavailable(s, message),
        Some(429) => match resets_at {
            // A used-up plan window: benched until it reopens, the turn goes to the fallback.
            Some(r) => unavailable(429, format!("{message} (plan window resets at {})", iso(r))),
            None => ProviderError::RateLimited {
                message,
                retry_after: None,
            },
        },
        Some(400) => crate::error::bad_request(message),
        Some(s @ 500..=599) => ProviderError::Server { status: s, message },
        Some(s) => ProviderError::BadRequest {
            message: format!("HTTP {s}: {message}"),
        },
    }
}

/// No Claude Code where Haecceity runs: host-wide, no retry fixes it; the fallback may serve.
fn missing_cli(model: &str, env: &Env) -> ProviderError {
    ProviderError::ModelUnavailable {
        model: model.to_owned(),
        status: 503,
        message: setup::missing_hint(env),
    }
}

fn rejected(message: impl Into<String>) -> ProviderError {
    ProviderError::BadRequest {
        message: message.into(),
    }
}

// ---------------------------------------------------------------------------------------------
// The request: generation fields, tools, history
// ---------------------------------------------------------------------------------------------

/// What one request sends: the extra body native merges, the inert inventory, the tool name
/// map, the system prompt, the stream-json frames.
pub struct Prepared {
    pub body: String,
    pub manifest: Vec<Value>,
    /// Haecceity name → the name native sees (without the prefix).
    pub names: BTreeMap<String, String>,
    pub system: String,
    pub frames: Vec<Value>,
}

/// Collapse `anyOf`/`oneOf` nullable unions to their one non-null branch (Hermes core's
/// `strip_nullable_unions` without the hint), bottom-up.
fn strip_nullable_unions(schema: &Value) -> Value {
    match schema {
        Value::Array(items) => Value::Array(items.iter().map(strip_nullable_unions).collect()),
        Value::Object(map) => {
            let mut out: Map<String, Value> = map
                .iter()
                .map(|(k, v)| (k.clone(), strip_nullable_unions(v)))
                .collect();
            for key in ["anyOf", "oneOf"] {
                let Some(Value::Array(variants)) = out.get(key) else {
                    continue;
                };
                let null = |v: &Value| v.get("type").and_then(Value::as_str) == Some("null");
                let non_null: Vec<&Value> = variants.iter().filter(|v| !null(v)).collect();
                if non_null.len() == 1 && non_null.len() != variants.len() {
                    let mut replacement = non_null[0].as_object().cloned().unwrap_or_default();
                    for meta in ["title", "description", "default", "examples"] {
                        if let Some(v) = out.get(meta)
                            && !replacement.contains_key(meta)
                            && !(meta == "default" && replacement.contains_key("$ref"))
                        {
                            replacement.insert(meta.into(), v.clone());
                        }
                    }
                    out = replacement;
                    return strip_nullable_unions(&Value::Object(out));
                }
            }
            Value::Object(out)
        }
        v => v.clone(),
    }
}

/// Anthropic 400s on top-level combinators and on the null branch of nullable unions.
fn normalize_input_schema(schema: &Value) -> Value {
    let mut normalized = strip_nullable_unions(schema);
    if let Some(map) = normalized.as_object_mut() {
        if ["oneOf", "allOf", "anyOf"]
            .iter()
            .any(|k| map.contains_key(*k))
        {
            for k in ["oneOf", "allOf", "anyOf"] {
                map.remove(k);
            }
            map.entry("type").or_insert_with(|| json!("object"));
        }
        if map.get("type").and_then(Value::as_str) == Some("object")
            && !map.get("properties").is_some_and(Value::is_object)
        {
            map.insert("properties".into(), json!({}));
        }
    }
    normalized
}

fn valid_tool_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The generation fields native merges into its request (`CLAUDE_CODE_EXTRA_BODY`), the
/// inventory and the name map (`directsdk.request_body`).
type Body = (Map<String, Value>, Vec<Value>, BTreeMap<String, String>);

fn request_body(req: &ChatRequest) -> Result<Body, ProviderError> {
    match req.tool_choice {
        ToolChoice::Auto | ToolChoice::None => {}
        _ => return Err(rejected("Only n=1 and tool_choice=auto are supported")),
    }
    if req.parallel_tool_calls == Some(false) {
        return Err(rejected("parallel_tool_calls=False is unsupported"));
    }
    let allowed = ["max_tokens", "temperature", "top_p", "stop_sequences"];
    let unknown: Vec<&str> = req
        .extra
        .keys()
        .map(String::as_str)
        .filter(|k| !allowed.contains(k))
        .collect();
    if !unknown.is_empty() {
        return Err(rejected(format!(
            "Unsupported extra_body fields: {}",
            unknown.join(", ")
        )));
    }
    let mut body = req.extra.clone();
    let model = req.model.as_str();
    let r = &req.reasoning;
    let enabled = match (r.on, r.effort) {
        (Some(false), _) | (_, Some(Effort::None)) => Some(false),
        (Some(true), _) | (_, Some(_)) => Some(true),
        _ => None,
    };
    let effort = r.effort.filter(|e| *e != Effort::None).map(Effort::as_str);
    match enabled {
        Some(false) if catalog::accepts_thinking_disable(model) => {
            body.insert("thinking".into(), json!({"type": "disabled"}));
            // Native clear-thinking context edits are invalid when thinking is disabled.
            body.insert("context_management".into(), json!({"edits": []}));
        }
        // The disable 400s here; the lowest effort is the nearest "off".
        Some(false) => {
            body.insert("output_config".into(), json!({"effort": "low"}));
        }
        Some(true) => {
            if catalog::supports_adaptive_thinking(model) {
                body.insert(
                    "thinking".into(),
                    json!({"type": "adaptive", "display": "summarized"}),
                );
            }
            if let Some(e) = effort {
                body.insert("output_config".into(), json!({"effort": e}));
            }
        }
        None => {}
    }
    if let Some(t) = req.temperature {
        body.insert("temperature".into(), json!(t));
    }
    if let Some(t) = req.top_p {
        body.insert("top_p".into(), json!(t));
    }
    if let Some(n) = req.max_tokens {
        body.insert("max_tokens".into(), json!(n));
    }
    for key in ["temperature", "top_p"] {
        if let Some(v) = body.get(key) {
            let ok = v
                .as_f64()
                .is_some_and(|f| f.is_finite() && (0.0..=1.0).contains(&f));
            if !ok || v.is_boolean() {
                return Err(rejected(format!(
                    "{key} must be finite and between zero and one"
                )));
            }
        }
        // Subscription models reject sampling controls.
        body.remove(key);
    }
    if let Some(v) = body.get("max_tokens")
        && v.as_u64().is_none_or(|n| n < 1)
    {
        return Err(rejected("max_tokens must be a positive integer"));
    }
    if let Some(v) = body.get("stop_sequences")
        && !v
            .as_array()
            .is_some_and(|l| l.iter().all(|s| s.as_str().is_some_and(|s| !s.is_empty())))
    {
        return Err(rejected(
            "stop_sequences must be a list of nonempty strings",
        ));
    }
    if req.tool_choice == ToolChoice::None {
        // Haecceity's last step after the step limit: tools stay defined, none may be called.
        body.insert("tool_choice".into(), json!({"type": "none"}));
    }
    let (mut manifest, mut tools, mut names) = (Vec::new(), Vec::new(), BTreeMap::new());
    let mut native_names: BTreeMap<String, String> = BTreeMap::new();
    for tool in &req.tools {
        let name = &tool.name;
        if !valid_tool_name(name) || names.contains_key(name) {
            return Err(rejected(
                "Tool names must be unique ASCII identifiers of at most 64 characters",
            ));
        }
        let native = if name.len() <= 50 {
            name.clone()
        } else {
            format!(
                "{}_{}",
                &name[..41],
                &hex(&Sha256::digest(name.as_bytes()))[..8]
            )
        };
        if let Some(other) = native_names.get(&native) {
            return Err(rejected(format!(
                "Tool name collision: '{name}' and '{other}' map to '{native}'"
            )));
        }
        native_names.insert(native.clone(), name.clone());
        names.insert(name.clone(), native.clone());
        let schema = if tool.parameters.is_object() {
            normalize_input_schema(&tool.parameters)
        } else if tool.parameters.is_null() {
            json!({"type": "object", "properties": {}})
        } else {
            return Err(rejected(
                "Tool schema must be an object and description a string",
            ));
        };
        manifest
            .push(json!({"name": native, "description": tool.description, "inputSchema": schema}));
        tools.push(json!({"name": format!("{PREFIX}{native}"), "description": tool.description, "input_schema": schema}));
    }
    body.insert("tools".into(), Value::Array(tools));
    Ok((body, manifest, names))
}

/// Map ids another provider minted (`functions.read:0`) on the outgoing wire only, keeping
/// calls and results paired; valid native ids and signed replay blocks stay.
fn normalize_history_tool_ids(frames: &mut [Value]) -> Result<(), ProviderError> {
    let field = |b: &Value| match b.get("type").and_then(Value::as_str) {
        Some("tool_use") => Some("id"),
        Some("tool_result") => Some("tool_use_id"),
        _ => None,
    };
    let valid = |id: &str| {
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let mut ids = std::collections::BTreeSet::new();
    for frame in frames.iter() {
        for b in frame["message"]["content"].as_array().into_iter().flatten() {
            if let Some(f) = field(b) {
                match b.get(f).and_then(Value::as_str) {
                    Some(id) if !id.is_empty() => {
                        ids.insert(id.to_owned());
                    }
                    _ => return Err(rejected("Tool call/result IDs must be nonempty strings")),
                }
            }
        }
    }
    let mut used: std::collections::BTreeSet<String> =
        ids.iter().filter(|id| valid(id)).cloned().collect();
    let mut mapping = HashMap::new();
    for id in ids.iter().filter(|id| !valid(id)) {
        let base = format!("toolu_hae_{}", &hex(&Sha256::digest(id.as_bytes()))[..32]);
        let (mut candidate, mut n) = (base.clone(), 0);
        while used.contains(&candidate) {
            n += 1;
            candidate = format!("{base}_{n}");
        }
        used.insert(candidate.clone());
        mapping.insert(id.clone(), candidate);
    }
    for frame in frames.iter_mut() {
        for b in frame["message"]["content"]
            .as_array_mut()
            .into_iter()
            .flatten()
        {
            if let Some(f) = field(b)
                && let Some(new) = b
                    .get(f)
                    .and_then(Value::as_str)
                    .and_then(|id| mapping.get(id))
            {
                b[f] = json!(new);
            }
        }
    }
    Ok(())
}

/// The request as native will run it (`request_body` + `prepare_history`).
pub(crate) fn prepare(
    req: &ChatRequest,
    turns: &HashMap<String, Turn>,
) -> Result<Prepared, ProviderError> {
    let (body, manifest, names) = request_body(req)?;
    let mut system = Vec::new();
    for m in &req.messages {
        if let Message::System { content } = m {
            system.push(content.as_str());
        }
    }
    let first_other = req
        .messages
        .iter()
        .position(|m| !matches!(m, Message::System { .. }));
    if let Some(i) = first_other
        && req.messages[i..]
            .iter()
            .any(|m| matches!(m, Message::System { .. }))
    {
        return Err(rejected(
            "System/developer messages must precede conversation history",
        ));
    }
    let mut frames: Vec<Value> = crate::anthropic::messages(&req.messages, turns)
        .into_iter()
        .map(|mut m| {
            if m["role"] == "assistant" {
                for b in m["content"].as_array_mut().into_iter().flatten() {
                    if b["type"] == "tool_use"
                        && let Some(native) = b["name"].as_str().and_then(|n| names.get(n))
                    {
                        b["name"] = json!(format!("{PREFIX}{native}"));
                    }
                }
            }
            json!({"type": m["role"], "message": m})
        })
        .collect();
    let ends_in_user = frames.last().is_some_and(|f| {
        f["type"] == "user"
            && f["message"]["content"]
                .as_array()
                .is_some_and(|c| !c.is_empty())
    });
    if !ends_in_user {
        return Err(rejected(
            "History must end in a nonempty user/tool-result message; assistant prefill is unsupported",
        ));
    }
    normalize_history_tool_ids(&mut frames)?;
    if req.model.is_empty() {
        return Err(rejected("model is required"));
    }
    Ok(Prepared {
        body: serde_json::to_string(&body).unwrap_or_default(),
        manifest,
        names,
        system: system.join("\n\n"),
        frames,
    })
}

/// One native session per conversation: native names a per-session scratchpad in the request,
/// so a new id per spawn would move the cache prefix every call.
pub fn conversation_session_id(system: &str, frames: &[Value]) -> String {
    let first = frames.first().map_or(Value::Null, |f| f["message"].clone());
    let digest = Sha256::digest(json!([system, first]).to_string().as_bytes());
    let mut b: [u8; 16] = digest[..16].try_into().unwrap_or_default();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// `(name native's history carries, name Haecceity runs)` for a tool_use native streamed.
fn offered_tool_name(name: &str, hae: &BTreeMap<String, String>) -> (String, String) {
    let mut carried = name.to_owned();
    if hae.contains_key(name) {
        carried = format!("{PREFIX}{name}"); // native dropped the prefix (#62)
    } else if let Some(rest) = name.strip_prefix("mcp__")
        && !name.starts_with(PREFIX)
        && hae.contains_key(rest)
    {
        carried = format!("{PREFIX}{rest}");
    }
    let bare = carried.strip_prefix(PREFIX).unwrap_or(&carried).to_owned();
    let run = hae.get(&bare).cloned().unwrap_or(bare);
    (carried, run)
}

// ---------------------------------------------------------------------------------------------
// Concurrency: at most `max_concurrent` turn processes per Haecceity process
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Pool {
    held: usize,
    waiting: VecDeque<(u64, usize)>,
    warned_at: Option<std::time::Instant>,
}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    held: 0,
    waiting: VecDeque::new(),
    warned_at: None,
});
static POOL_CHANGED: tokio::sync::Notify = tokio::sync::Notify::const_new();
static NEXT_TICKET: AtomicU64 = AtomicU64::new(0);

fn pool() -> std::sync::MutexGuard<'static, Pool> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// One held place; freed when dropped (after its process has exited).
struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        pool().held -= 1;
        POOL_CHANGED.notify_waiters();
    }
}

struct Waiting(u64);

impl Drop for Waiting {
    fn drop(&mut self) {
        pool().waiting.retain(|(t, _)| *t != self.0);
        POOL_CHANGED.notify_waiters();
    }
}

/// FIFO, except a waiter whose own limit is full lets the next one by.
async fn acquire(
    limit: usize,
    timeout: Duration,
    closed: impl Fn() -> bool,
) -> Result<Slot, ProviderError> {
    let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
    pool().waiting.push_back((ticket, limit));
    let _waiting = Waiting(ticket);
    let started = tokio::time::Instant::now();
    let mut noticed = false;
    loop {
        let notified = POOL_CHANGED.notified();
        let running = {
            let mut p = pool();
            let held = p.held;
            if p.waiting.iter().find(|(_, l)| *l > held).map(|(t, _)| *t) == Some(ticket) {
                p.waiting.retain(|(t, _)| *t != ticket);
                p.held += 1;
                return Ok(Slot);
            }
            held
        };
        let waited = started.elapsed();
        if closed() {
            return Err(ProviderError::Transport(format!(
                "Claude request cancelled while waiting for a free Claude Code slot ({running} running, \
                 max_concurrent {limit}). Raise providers.claude-subscription.settings.max_concurrent to run more at once."
            )));
        }
        if waited >= timeout {
            return Err(ProviderError::Transport(format!(
                "Claude request timed out after {} s waiting for a free Claude Code slot ({running} running, \
                 max_concurrent {limit})",
                waited.as_secs()
            )));
        }
        if !noticed && waited >= Duration::from_secs(2) {
            noticed = true;
            let mut p = pool();
            let loud = p
                .warned_at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
            if loud {
                p.warned_at = Some(std::time::Instant::now());
                tracing::warn!(
                    "Claude Code call waiting {} s for a free slot: {running} running in this Haecceity process, \
                     max_concurrent {limit}. Raise providers.claude-subscription.settings.max_concurrent to run more at once.",
                    waited.as_secs()
                );
            }
        }
        tokio::select! {
            _ = notified => {}
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The provider
// ---------------------------------------------------------------------------------------------

struct Inner {
    settings: Settings,
    /// The process environment without other providers' keys.
    env: Env,
    /// Read-idle limit: resets on every line native writes.
    timeout: Duration,
    turns: Turns,
    /// Conversations whose streamed tool input came back invalid: no eager streaming for them.
    buffer_tool_input: Mutex<VecDeque<String>>,
    /// The folder that holds every chat's own ([`Inner::workdir`]).
    workdirs: Mutex<Option<PathBuf>>,
}

/// The `claude_code` dialect (`claude-subscription`).
pub struct ClaudeCodeProvider {
    inner: Arc<Inner>,
}

impl ClaudeCodeProvider {
    /// `env` is the process environment; `strip` the key variables of every other provider
    /// (never passed to the `claude` child).
    pub fn new(config: &ProviderConfig, env: &BTreeMap<String, String>, strip: &[String]) -> Self {
        let timeout = Duration::from_millis(config.first_byte_timeout_ms.max(1));
        Self {
            inner: Arc::new(Inner {
                settings: Settings(config.settings.clone()),
                env: setup::base_env(env, strip),
                timeout,
                turns: Turns::default(),
                buffer_tool_input: Mutex::default(),
                workdirs: Mutex::default(),
            }),
        }
    }

    /// The prepared request [`Provider::stream_chat`] would run now (tests).
    pub fn prepare(&self, request: &ChatRequest) -> Result<Prepared, ProviderError> {
        prepare(
            request,
            &self.inner.turns.lock().unwrap_or_else(|e| e.into_inner()),
        )
    }

    /// The account's live picker, or the one-line reason there is none ([`setup::discover_models`]).
    pub async fn discover_models(&self) -> Result<Vec<setup::PickerRow>, String> {
        setup::discover_models(&self.inner.env, &self.inner.settings).await
    }

    /// `claude auth status` for `/doctor`.
    pub fn setup_status(&self) -> setup::SetupStatus {
        setup::setup_status(&self.inner.env, &self.inner.settings)
    }

    /// `/usage`'s plan limits from Claude Code's `get_usage`, then the plan-window headers of the
    /// last answer a turn got in this process (`5-hour window: allowed, 12% used, …`).
    pub async fn usage(&self) -> Result<Vec<String>, String> {
        let checked = setup::fetch_usage(&self.inner.env, &self.inner.settings).await;
        let mut env = self.inner.env.clone();
        setup::apply_login(&mut env, &self.inner.settings);
        let plan = extra_usage::plan_lines(&extra_usage::account_key(&env));
        // T99-005: turns that ran, or a token sign-in, are a login: only its limits are not told.
        let checked = checked.map_err(|reason| {
            let signed_in = !plan.is_empty()
                || (env.get(setup::OAUTH_TOKEN_ENV)).is_some_and(|t| !t.trim().is_empty());
            match reason == setup::NO_LOGIN_USAGE && signed_in {
                true => "Claude Code tells no plan limits for this sign-in".to_owned(),
                false => reason,
            }
        });
        match checked {
            Ok(mut lines) => {
                lines.extend(plan);
                Ok(lines)
            }
            Err(reason) if !plan.is_empty() => {
                Ok(std::iter::once(format!("Unavailable: {reason}"))
                    .chain(plan)
                    .collect())
            }
            Err(reason) => Err(reason),
        }
    }
}

impl Inner {
    /// Native's cwd in `chat`: a folder of that chat alone (T108-004) in [`Self::workdirs`], which
    /// itself serves the requests of no chat. Native names its cwd in every request, so the model
    /// takes it for a folder it was given (T99-006): it must be one the agent may write, which
    /// nothing under Haecceity's data folder is. The same path in every request of a chat keeps the
    /// cache prefix.
    fn workdir(&self, chat: &str) -> PathBuf {
        let all = self.workdirs();
        (chat_dir(&all, chat).filter(|own| private_dir(own))).unwrap_or(all)
    }

    /// One folder of the temporary directory, outside any git repository, else one private folder
    /// per process.
    fn workdirs(&self) -> PathBuf {
        let mut cached = self.workdirs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = cached.as_ref().filter(|d| d.is_dir()) {
            return dir.clone();
        }
        let under_git = |p: &Path| p.ancestors().any(|a| a.join(".git").exists());
        let temp = (self.env.get("TMPDIR").map(PathBuf::from))
            .filter(|d| d.is_absolute())
            .unwrap_or_else(std::env::temp_dir);
        let shared = Some(temp.join(format!("hae-claude-cwd{}", account_suffix(&self.env))))
            .filter(|p| !under_git(p))
            .filter(|p| private_dir(p));
        let dir = shared.unwrap_or_else(|| {
            tempfile::Builder::new()
                .prefix("hae-claude-cwd-")
                .tempdir()
                .map(tempfile::TempDir::keep)
                .unwrap_or_else(|_| std::env::temp_dir())
        });
        *cached = Some(dir.clone());
        dir
    }

    fn eager(&self, session: &str) -> bool {
        !self
            .buffer_tool_input
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|s| s == session)
    }

    fn buffer(&self, session: &str) {
        let mut list = self
            .buffer_tool_input
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        list.retain(|s| s != session);
        list.push_back(session.to_owned());
        while list.len() > 256 {
            list.pop_front();
        }
    }
}

/// `-<uid>` of the home folder's owner: a shared `/tmp` holds one folder per account.
fn account_suffix(env: &Env) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (env.get("HOME").and_then(|h| std::fs::metadata(h).ok()))
            .map_or_else(String::new, |m| format!("-{}", m.uid()))
    }
    #[cfg(not(unix))]
    {
        let _ = env;
        String::new()
    }
}

/// Create `path` (closed to others) and check it is our own directory.
fn private_dir(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        // A link planted in a shared `/tmp` would have the folder it names closed below.
        if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink()) {
            return false;
        }
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path);
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
        // A directory someone else owns cannot be closed by us, so it stays open and is refused;
        // one they closed themselves (a shared `/tmp`) takes no file of ours.
        std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.mode() & 0o077 == 0)
            && tempfile::tempfile_in(path).is_ok()
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path).is_ok() && path.is_dir()
    }
}

/// The folder of `chat` in `all`; none for a chat with no name, or one that could lead elsewhere.
fn chat_dir(all: &Path, chat: &str) -> Option<PathBuf> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    (!chat.is_empty() && chat.chars().all(plain)).then(|| all.join(chat))
}

type Tx = mpsc::Sender<Result<ProviderEvent, ProviderError>>;

impl Provider for ClaudeCodeProvider {
    /// Native's cwd in `chat`; never the folder of all chats, nor the temporary folder.
    fn scratch(&self, _provider: &str, chat: &str) -> Option<PathBuf> {
        let dir = self.inner.workdir(chat);
        (dir.file_name()? == chat).then(|| dir.canonicalize().ok())?
    }

    fn chat_ended(&self, chat: &str) {
        let all = (self
            .inner
            .workdirs
            .lock()
            .unwrap_or_else(|e| e.into_inner()))
        .clone();
        if let Some(own) = all.and_then(|all| chat_dir(&all, chat)) {
            let _ = std::fs::remove_dir_all(own);
        }
    }

    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        async move {
            if catalog::names_foreign_model(&request.model) {
                return Err(ProviderError::ModelUnavailable {
                    model: request.model.clone(),
                    status: 404,
                    message: format!(
                        "Model not found for provider claude-subscription: '{}' is not a Claude model",
                        request.model
                    ),
                });
            }
            let prepared = self.prepare(&request)?;
            catalog::native_model(&request.model).map_err(rejected)?;
            let (tx, mut rx) = mpsc::channel(256);
            tokio::spawn(drive(self.inner.clone(), request, prepared, tx));
            // Errors before any output come back here, so core can retry or fall back.
            let first = rx
                .recv()
                .await
                .ok_or_else(|| ProviderError::Transport("Native response missing".into()))??;
            let rest = futures::stream::poll_fn(move |cx| rx.poll_recv(cx));
            Ok(futures::stream::once(async { Ok(first) }).chain(rest).boxed())
        }
        .boxed()
    }

    /// The account's live picker (`initialize` handshake), else the pinned catalog.
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        async move {
            let rows = self.discover_models().await;
            Ok(match rows {
                Ok(rows) => rows.into_iter().map(|r| r.id).collect(),
                Err(_) => catalog::picker_routes()
                    .into_iter()
                    .map(|(r, _)| r)
                    .collect(),
            })
        }
        .boxed()
    }
}

async fn drive(inner: Arc<Inner>, request: ChatRequest, prepared: Prepared, tx: Tx) {
    if let Err(error) = run(&inner, &request, prepared, &tx).await {
        let _ = tx.send(Err(error)).await;
    }
}

fn stderr_tail(lines: &Mutex<VecDeque<String>>) -> String {
    let text: Vec<String> = lines
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    let text = text.join(" ");
    if text.is_empty() {
        String::new()
    } else {
        format!(
            " (native stderr: {})",
            text.chars().take(400).collect::<String>()
        )
    }
}

/// Epoch reset of a rejected `rate_limit_event`, else `None`.
fn rejected_reset(event: &Value) -> Option<u64> {
    let info = event.get("rate_limit_info")?;
    if info.get("status")?.as_str()?.trim().to_lowercase() != "rejected" {
        return None;
    }
    let raw = info
        .get("resetsAt")?
        .as_f64()
        .filter(|r| r.is_finite() && *r > 0.0)?;
    Some((if raw > 1e11 { raw / 1000.0 } else { raw }).round() as u64)
}

async fn run(
    inner: &Arc<Inner>,
    req: &ChatRequest,
    prepared: Prepared,
    tx: &Tx,
) -> Result<(), ProviderError> {
    use process_wrap::tokio::{CommandWrap, KillOnDrop};
    let settings = &inner.settings;
    let model = req.model.as_str();
    // An unknown caller refuses every request: never a silent fallback to a name not chosen.
    setup::caller(&inner.env, settings).map_err(rejected)?;
    let timeout = inner.timeout;
    let mut env = inner.env.clone();
    setup::apply_login_identity(&mut env);
    setup::drop_api_credentials(&mut env);
    let conflicts = setup::conflicts(&env);
    if !conflicts.is_empty() {
        return Err(rejected(format!(
            "OAuth provider refuses conflicting native auth/backend overrides: {}",
            conflicts.join(", ")
        )));
    }
    let env_for_resolve = env.clone();
    let cli = tokio::task::spawn_blocking(move || setup::resolve(&env_for_resolve))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| missing_cli(model, &env))?;
    setup::apply_login(&mut env, settings);
    setup::reap_orphaned_refresh_lock(&env);
    let upstream = setup::resolve_upstream(settings, &env).map_err(rejected)?;
    // Wait for a free slot (#329), then check extra usage: calls that ran meanwhile may have
    // crossed the limit.
    let slot = acquire(settings.max_concurrent(), timeout, || tx.is_closed()).await?;
    let account = extra_usage::account_key(&env);
    {
        let mut probe_env = env.clone();
        setup::apply_traffic_policy(&mut probe_env, settings);
        let exported = inner.env.clone();
        let (cli2, upstream2, env2) = (cli.clone(), upstream.clone(), env.clone());
        let verdict = extra_usage::admit(&account, settings, || async move {
            let result = setup::ask_usage(&cli2, probe_env, &exported, &upstream2).await;
            if let Err(reason) = &result
                && reason == setup::NO_LOGIN_USAGE
            {
                let (c, e) = (cli2.clone(), env2.clone());
                if tokio::task::spawn_blocking(move || setup::signed_out(&c, &e))
                    .await
                    .unwrap_or(false)
                {
                    return Err(format!("LOGGED_OUT:{reason}"));
                }
            }
            result
        })
        .await;
        if let Err(blocked) = verdict {
            let message = if blocked.message.contains("LOGGED_OUT:") {
                setup::logged_out_message(
                    &cli,
                    env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
                    &env,
                )
            } else {
                blocked.message
            };
            return Err(ProviderError::ModelUnavailable {
                model: model.to_owned(),
                status: if message.starts_with("Claude Code isn't signed in") {
                    401
                } else {
                    429
                },
                message,
            });
        }
    }
    for key in ["CLAUDE_CODE_EXTRA_BODY", "CLAUDE_CODE_EFFORT_LEVEL"] {
        env.remove(key);
    }
    for (k, v) in [
        ("ENABLE_TOOL_SEARCH", "false"),
        ("CLAUDE_CODE_MAX_RETRIES", "0"),
        ("DISABLE_AUTO_COMPACT", "1"),
        ("DISABLE_COMPACT", "1"),
    ] {
        env.insert(k.into(), v.into());
    }
    setup::apply_traffic_policy(&mut env, settings);
    setup::egress_env(&mut env, &upstream);
    // Haecceity owns budgets, memory, instructions, context and tools.
    for (k, v) in [
        ("CLAUDE_CODE_TOTAL_TOKENS_REMINDER", "off"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
        ("CLAUDE_CODE_DISABLE_FILE_MENTIONS", "1"),
    ] {
        env.insert(k.into(), v.into());
    }
    let session_id = conversation_session_id(&prepared.system, &prepared.frames);
    let queried: Vec<Value> = prepared
        .frames
        .last()
        .and_then(|f| f["message"]["content"].as_array().cloned())
        .unwrap_or_default();
    let gzip = relay::gzip_route(&upstream, &inner.env);
    let shape_path = inner
        .env
        .get(shape::SHAPE_ENV)
        .filter(|p| !p.is_empty())
        .cloned();
    let admission = relay::Admission::start(
        upstream,
        relay::Options {
            gzip,
            shape: shape_path.is_some(),
            timeout,
            queried,
            // A tool-less single turn (a title, a compaction summary) is never replayed.
            one_shot: prepared.manifest.is_empty() && prepared.frames.len() == 1,
            eager: inner.eager(&session_id),
            manifest: prepared.manifest.clone(),
        },
    )
    .await
    .map_err(|e| ProviderError::Transport(format!("cannot start the admission relay: {e}")))?;
    env.insert("ANTHROPIC_BASE_URL".into(), admission.url.clone());
    let tmp = tempfile::Builder::new()
        .prefix("hae-claude-")
        .tempdir()
        .map_err(|e| ProviderError::Transport(e.to_string()))?;
    let (relay_url, tmp_dir) = (admission.url.clone(), tmp.path().display().to_string());
    let settings_path = tmp.path().join("settings.json");
    let system_path = tmp.path().join("system.md");
    let parsed: Value = serde_json::from_str(&prepared.body).unwrap_or(Value::Null);
    // Native settings apply env inside the process: no OS limit on argument size.
    std::fs::write(
        &settings_path,
        json!({"env": {"CLAUDE_CODE_EXTRA_BODY": prepared.body}}).to_string(),
    )
    .and_then(|()| std::fs::write(&system_path, &prepared.system))
    .map_err(|e| ProviderError::Transport(e.to_string()))?;
    if let Some(n) = parsed.get("max_tokens").and_then(Value::as_u64) {
        env.insert("CLAUDE_CODE_MAX_OUTPUT_TOKENS".into(), n.to_string());
    }
    let mcp = if prepared.manifest.is_empty() {
        json!({"mcpServers": {}})
    } else {
        json!({"mcpServers": {"hae": {"type": "http", "url": format!("{}/mcp", admission.url)}}})
    };
    let native_model = catalog::native_model(model).map_err(rejected)?;
    let mut args: Vec<String> = [
        "-p",
        "--model",
        &native_model,
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--tools",
        "",
        "--system-prompt-file",
        &system_path.display().to_string(),
        "--settings",
        &settings_path.display().to_string(),
        "--setting-sources",
        "",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--max-turns",
        "1",
        "--permission-mode",
        "dontAsk",
        "--no-session-persistence",
        "--mcp-config",
        &mcp.to_string(),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    // Native appends a per-turn effort message at its own level unless told.
    if let Some(effort) = parsed
        .pointer("/output_config/effort")
        .and_then(Value::as_str)
    {
        args.extend(["--effort".to_owned(), effort.to_owned()]);
    }
    args.extend(["--session-id".to_owned(), session_id.clone()]);
    let mut cmd = hae_config::child::command(&cli);
    cmd.args(&args)
        .env_clear()
        .envs(&env)
        .current_dir(inner.workdir(&req.chat))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut wrap = CommandWrap::from(cmd);
    wrap.wrap(KillOnDrop);
    // T54B: no controlling terminal (`hae_config::child`); its pid is its group id.
    #[cfg(unix)]
    wrap.wrap(hae_config::child::OwnGroup);
    let mut child = wrap
        .spawn()
        .map_err(|e| ProviderError::Transport(format!("cannot start {}: {e}", cli.display())))?;
    let stderr_lines: Arc<Mutex<VecDeque<String>>> = Arc::default();
    if let Some(stderr) = child.stderr().take() {
        let lines = stderr_lines.clone();
        tokio::spawn(async move {
            let mut reader = tokio::io::BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let mut l = lines.lock().unwrap_or_else(|e| e.into_inner());
                if l.len() < 40 {
                    l.push_back(line);
                }
            }
        });
    }
    let stdout = child
        .stdout()
        .take()
        .ok_or_else(|| ProviderError::Transport("no stdout".into()))?;
    let mut stdin = child
        .stdin()
        .take()
        .ok_or_else(|| ProviderError::Transport("no stdin".into()))?;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    let idle = |ms: Duration| ProviderError::StreamIdle {
        ms: ms.as_millis() as u64,
    };
    // One native line within the read-idle limit; `None` at EOF.
    macro_rules! receive {
        () => {{
            let next = tokio::select! {
                next = tokio::time::timeout(timeout, lines.next_line()) => next,
                // The consumer stopped (cancel): dropping the child kills its process group.
                () = tx.closed() => return Ok(()),
            };
            match next {
                Err(_) => return Err(idle(timeout)),
                Ok(Err(e)) => return Err(ProviderError::Transport(e.to_string())),
                Ok(Ok(None)) => None,
                Ok(Ok(Some(line))) => match serde_json::from_str::<Value>(&line) {
                    Ok(v) => Some(v),
                    Err(_) => {
                        let shown: String = line.chars().take(300).collect();
                        return Err(ProviderError::Decode(format!(
                            "Invalid native stream-json output: {shown:?}{}",
                            stderr_tail(&stderr_lines)
                        )));
                    }
                },
            }
        }};
    }
    let count = prepared.frames.len();
    for (i, frame) in prepared.frames.iter().enumerate() {
        let mut frame = frame.clone();
        let replayed = frame["type"] == "user" && i + 1 < count;
        if replayed {
            frame["shouldQuery"] = json!(false);
        } else if frame["type"] == "user" {
            // Haecceity's text, never a command line: native would run `/help` locally (#550).
            frame["text_not_typed"] = json!(true);
        }
        let line = format!("{frame}\n");
        match tokio::time::timeout(timeout, stdin.write_all(line.as_bytes())).await {
            Err(_) => return Err(idle(timeout)),
            Ok(Err(_)) if tx.is_closed() => return Ok(()),
            Ok(Err(e)) => {
                return Err(ProviderError::Transport(format!(
                    "Native exited before replay acknowledgment ({e}){}",
                    stderr_tail(&stderr_lines)
                )));
            }
            Ok(Ok(())) => {}
        }
        if replayed {
            loop {
                let Some(ack) = receive!() else {
                    let code = child
                        .wait()
                        .await
                        .ok()
                        .and_then(|s| s.code())
                        .map_or("none".to_owned(), |c| c.to_string());
                    return Err(ProviderError::Transport(format!(
                        "Native exited before replay acknowledgment (exit={code}){}",
                        stderr_tail(&stderr_lines)
                    )));
                };
                if ack["type"] == "result" {
                    if ack["num_turns"] != json!(0) || ack["is_error"] == json!(true) {
                        return Err(ProviderError::Decode(format!(
                            "Native history replay not supported: expected zero-turn acknowledgment{}",
                            stderr_tail(&stderr_lines)
                        )));
                    }
                    break;
                }
            }
        }
    }
    drop(stdin);
    let mut assistants: Vec<Value> = Vec::new();
    let mut results: Vec<Value> = Vec::new();
    let (mut stopped, mut emitted) = (false, String::new());
    let mut rejected_at: Option<u64> = None;
    let (mut native_error, mut native_code): (Option<String>, Option<String>) = (None, None);
    let mut fast = false;
    while let Some(event) = receive!() {
        match event["type"].as_str() {
            Some("assistant") => {
                let error = event
                    .get("error")
                    .filter(|e| !e.is_null())
                    .or_else(|| event.pointer("/message/error").filter(|e| !e.is_null()));
                if let Some(code) = error {
                    let detail: Vec<&str> = event["message"]["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|b| b["type"] == "text")
                        .filter_map(|b| b["text"].as_str())
                        .collect();
                    native_error = Some(detail.join("\n"));
                    native_code = Some(
                        code.as_str()
                            .map_or_else(|| code.to_string(), str::to_owned),
                    );
                } else {
                    assistants.push(event["message"].clone());
                }
            }
            Some("result") => {
                results.push(event.clone());
                let state = admission.state();
                let message = state.capture.message.as_ref();
                let eligible = state.used
                    && state.status == Some(200)
                    && state.capture.complete
                    && stopped
                    && native_error.is_none()
                    && state.denied == 0
                    && message.is_some_and(|m| m["stop_reason"] != "refusal")
                    && ((event["subtype"] == "success" && event["is_error"] != json!(true))
                        || (event["subtype"] == "error_max_turns"
                            && (message.is_some_and(|m| {
                                m["content"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .any(|b| b["type"] == "tool_use")
                            }) || !state.capture.unparsed_calls.is_empty())));
                if eligible {
                    fast = true;
                    break;
                }
            }
            Some("rate_limit_event") => {
                extra_usage::observe(&account, &event, settings);
                if let Some(r) = rejected_reset(&event) {
                    rejected_at = Some(r);
                }
            }
            Some("stream_event") => {
                let native = &event["event"];
                if native["type"] == "message_stop" {
                    stopped = true;
                }
                let delta = &native["delta"];
                let item = match delta["type"].as_str() {
                    Some("text_delta") => delta["text"].as_str().map(|t| {
                        emitted.push_str(t);
                        ProviderEvent::TextDelta(t.to_owned())
                    }),
                    Some("thinking_delta") => delta["thinking"]
                        .as_str()
                        .map(|t| ProviderEvent::ReasoningDelta(t.to_owned())),
                    _ => None,
                };
                if let Some(item) = item.filter(|i| !matches!(i, ProviderEvent::TextDelta(t) | ProviderEvent::ReasoningDelta(t) if t.is_empty()))
                    && tx.send(Ok(item)).await.is_err()
                {
                    return Ok(()); // the consumer stopped: dropping the child kills its group
                }
            }
            _ => {}
        }
    }
    let (exit_code, state) = if fast {
        // A clean admitted answer returns now; native drains (or is killed) in the background,
        // the relay keeps refusing late requests, and the slot frees only once it has exited.
        let state = snapshot(&admission);
        tokio::spawn(async move {
            let _keep = (admission, slot, tmp);
            if tokio::time::timeout(DRAIN_GRACE, child.wait())
                .await
                .is_err()
            {
                let _ = Box::into_pin(child.kill()).await;
            }
        });
        (None, state)
    } else {
        let status = tokio::time::timeout(timeout, child.wait())
            .await
            .map_err(|_| idle(timeout))?
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        admission.settle().await;
        let state = snapshot(&admission);
        drop(admission);
        drop(slot);
        (status.code(), state)
    };
    extra_usage::observe_plan(&account, state.plan.clone());
    if let Some(path) = &shape_path {
        let argv: Vec<String> = std::iter::once(cli.display().to_string())
            .chain(args.iter().map(|a| {
                a.replace(&relay_url, "<relay>")
                    .replace(&tmp_dir, "<tmp>")
                    .replace(&session_id, "<session-id>")
            }))
            .collect();
        shape::append(
            path,
            &json!({
                "argv": argv,
                "env_names": env.keys().collect::<Vec<_>>(),
                "caller": setup::caller(&inner.env, settings).ok(),
                "entrypoint": env.get("CLAUDE_CODE_ENTRYPOINT"),
                "sent": state.sent,
                "received": state.received,
                "upstream_requests": u32::from(state.used),
                "native_retries_denied": state.denied,
                "upstream_said": (!state.error_text.is_empty())
                    .then(|| state.error_text.chars().take(500).collect::<String>()),
                "native_error": native_error.as_ref().map(|e| e.chars().take(500).collect::<String>()),
                "exit_code": exit_code,
            }),
        );
    }
    finish(
        inner,
        req,
        Finished {
            assistants,
            results,
            emitted,
            native_error,
            native_code,
            rejected_at,
            exit_code,
            fast,
            cli: &cli,
            env: &env,
            stderr: &stderr_lines,
            stopped,
            state,
            session_id: &session_id,
            names: &prepared.names,
        },
        tx,
    )
    .await
}

/// The relay's record, copied out.
struct Snapshot {
    used: bool,
    denied: u32,
    status: Option<u16>,
    complete: bool,
    message: Option<Value>,
    unparsed_calls: Vec<(String, String, String)>,
    request_id: Option<String>,
    reset_at: Option<u64>,
    failure: Option<String>,
    failure_source: Option<&'static str>,
    error_text: String,
    sent: Option<Value>,
    received: Option<Value>,
    plan: Vec<(String, String)>,
}

fn snapshot(admission: &relay::Admission) -> Snapshot {
    let s = admission.state();
    Snapshot {
        used: s.used,
        denied: s.denied,
        status: s.status,
        complete: s.capture.complete,
        message: s.capture.message.clone(),
        unparsed_calls: s.capture.unparsed_calls.clone(),
        request_id: s.request_id.clone(),
        reset_at: s.reset_at,
        failure: s.failure.clone(),
        failure_source: s.failure_source,
        error_text: s.error_text(),
        sent: s.sent.clone(),
        received: s.received.clone(),
        plan: s.plan.clone(),
    }
}

struct Finished<'a> {
    assistants: Vec<Value>,
    results: Vec<Value>,
    emitted: String,
    native_error: Option<String>,
    native_code: Option<String>,
    rejected_at: Option<u64>,
    exit_code: Option<i32>,
    fast: bool,
    cli: &'a Path,
    env: &'a Env,
    stderr: &'a Mutex<VecDeque<String>>,
    /// A `message_stop` came through native's stream.
    stopped: bool,
    /// The relay's record (read at the result event on the fast path).
    state: Snapshot,
    session_id: &'a str,
    names: &'a BTreeMap<String, String>,
}

async fn finish(
    inner: &Arc<Inner>,
    req: &ChatRequest,
    f: Finished<'_>,
    tx: &Tx,
) -> Result<(), ProviderError> {
    let model = req.model.as_str();
    let caller = setup::caller(&inner.env, &inner.settings).unwrap_or(setup::DEFAULT_CALLER);
    let mut assistants = f.assistants;
    let s = &f.state;
    if s.used {
        if s.status != Some(200) || !s.complete {
            let mut failure = String::new();
            if let Some(label) = &s.failure {
                failure = format!(", relay failure {label}");
                if let Some(src) = s.failure_source {
                    failure.push_str(&format!(" during {src}"));
                }
            }
            let mut first = format!(
                "first upstream attempt: status {}, capture {}{failure}, native retries denied: {}",
                s.status.map_or("None".to_owned(), |n| n.to_string()),
                if s.complete { "complete" } else { "incomplete" },
                s.denied
            );
            if !s.error_text.is_empty() {
                let said: String = s.error_text.chars().take(500).collect();
                first.push_str(&format!(", upstream said: {said}"));
            }
            let mut message = format!("Incomplete upstream response ({first})");
            if let Some(e) = &f.native_error {
                message.push_str(&format!(": {e}"));
            }
            let phrase = transport_phrase(s.failure.as_deref().unwrap_or(""));
            if !phrase.is_empty() && !message.to_lowercase().contains(phrase) {
                message.push_str(&format!(" [{phrase}]"));
            }
            if let Some(id) = request_id(s.request_id.as_deref()) {
                message.push_str(&format!(" (request_id={id})"));
            }
            let status = s.status.filter(|n| *n >= 400);
            return Err(api_error(status, message, s.reset_at, model, caller));
        }
        assistants = s.message.clone().into_iter().collect();
    }
    let used = s.used;
    let denied = s.denied;
    let refusal_first = used
        && assistants
            .first()
            .is_some_and(|a| a["stop_reason"] == "refusal");
    let unparsed_calls = s.unparsed_calls.clone();
    let request_id_seen = s.request_id.clone();
    let stopped = f.stopped || used;
    let handled = denied > 0 || refusal_first;
    if let Some(error) = f.native_error.as_ref().filter(|_| !handled) {
        let code = f.native_code.as_deref().unwrap_or("");
        if code == "authentication_failed" && !used {
            let dir = f.env.get("CLAUDE_CONFIG_DIR").map(String::as_str);
            let login = setup::config_dir(f.env).display().to_string();
            let hint = setup::logged_out_message(f.cli, dir, f.env);
            return Err(ProviderError::ModelUnavailable {
                model: model.to_owned(),
                status: 401,
                message: format!(
                    "{hint} (native: {error}; cli: {}; login: {login}){}",
                    f.cli.display(),
                    stderr_tail(f.stderr)
                ),
            });
        }
        let status = native_error_status(code);
        let resets = if code == "rate_limit" {
            f.rejected_at
        } else {
            None
        };
        return Err(api_error(
            status,
            format!("Native API error: {error}"),
            resets,
            model,
            caller,
        ));
    }
    if f.results.len() != 1 || assistants.is_empty() || !stopped {
        return Err(ProviderError::Transport(
            "Incomplete native response: assistant, message_stop and one result required".into(),
        ));
    }
    let result = &f.results[0];
    let mut blocks: Vec<Value> = assistants
        .iter()
        .flat_map(|a| a["content"].as_array().cloned().unwrap_or_default())
        .collect();
    let hae_names: BTreeMap<String, String> = f
        .names
        .iter()
        .map(|(s, n)| (n.clone(), s.clone()))
        .collect();
    let mut calls = Vec::new();
    for block in blocks.iter_mut().filter(|b| b["type"] == "tool_use") {
        let (carried, run) = offered_tool_name(block["name"].as_str().unwrap_or(""), &hae_names);
        block["name"] = json!(carried);
        calls.push(ToolCall {
            id: block["id"].as_str().unwrap_or("").to_owned(),
            name: run,
            arguments: block.get("input").map_or("{}".to_owned(), Value::to_string),
        });
    }
    let refused = assistants.iter().any(|a| a["stop_reason"] == "refusal");
    let parsed_calls = calls.clone();
    let unparsed: Vec<(String, String, String)> = if refused || !used {
        Vec::new()
    } else {
        unparsed_calls
    };
    for (id, name, raw) in &unparsed {
        calls.push(ToolCall {
            id: id.clone(),
            name: offered_tool_name(name, &hae_names).1,
            arguments: raw.clone(),
        });
    }
    let cut = assistants.iter().any(|a| a["stop_reason"] == "max_tokens");
    if !unparsed.is_empty() && !cut {
        inner.buffer(f.session_id); // the API streamed invalid JSON: buffer from now on
    }
    let turn_with_calls = !calls.is_empty() || !unparsed.is_empty();
    let boundary = turn_with_calls
        && result["subtype"] == "error_max_turns"
        && (f.fast || f.exit_code == Some(1));
    let failed = (!f.fast && f.exit_code != Some(0))
        || result["is_error"] == json!(true)
        || result["subtype"] != "success";
    if !boundary && !handled && failed {
        return Err(ProviderError::Transport(format!(
            "Native request failed: {}{}",
            result["subtype"].as_str().unwrap_or("None"),
            stderr_tail(f.stderr)
        )));
    }
    let usage = if used {
        assistants[0]["usage"].clone()
    } else {
        result["usage"].clone()
    };
    let n = |k: &str| usage.get(k).and_then(Value::as_u64);
    let (Some(input), Some(output)) = (n("input_tokens"), n("output_tokens")) else {
        return Err(ProviderError::Decode(
            "Native result missing complete token usage".into(),
        ));
    };
    let text: String = blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    if f.emitted != text {
        match text.strip_prefix(&f.emitted) {
            Some(rest) => {
                let _ = tx.send(Ok(ProviderEvent::TextDelta(rest.to_owned()))).await;
            }
            None => {
                return Err(ProviderError::Decode(
                    "Native final text differs from incremental stream".into(),
                ));
            }
        }
    }
    let mut shown_text = text.clone();
    if refused {
        let details = assistants
            .iter()
            .find_map(|a| a.get("stop_details").filter(|d| d.is_object()))
            .cloned()
            .unwrap_or(Value::Null);
        let explanation = details["explanation"]
            .as_str()
            .map(str::trim)
            .filter(|e| !e.is_empty());
        let category = details["category"].as_str().filter(|c| !c.is_empty());
        let id = request_id(request_id_seen.as_deref());
        tracing::warn!(model, request_id = ?id, category = ?category, "Claude refused the request");
        if text.is_empty() {
            let reason = explanation
                .map(str::to_owned)
                .or_else(|| category.map(|c| format!("provider refusal category: {c}")))
                .unwrap_or_else(|| "provider refusal".to_owned());
            let refusal = match id {
                Some(id) => format!("{reason} (request_id={id})"),
                None => reason,
            };
            let _ = tx.send(Ok(ProviderEvent::TextDelta(refusal.clone()))).await;
            shown_text = refusal;
        }
    }
    let kept_calls = if refused { Vec::new() } else { calls };
    // Native's turn as sent (signed thinking, carried tool names) replays verbatim while
    // Haecceity's projection of it is unchanged.
    let content_blocks: Vec<Value> = blocks
        .into_iter()
        .map(|mut b| {
            if let Some(m) = b.as_object_mut() {
                m.remove("citations");
            }
            b
        })
        .collect();
    if !refused {
        inner
            .turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                turn_key(&shown_text, &parsed_calls),
                Turn {
                    text: shown_text,
                    calls: parsed_calls,
                    blocks: content_blocks,
                },
            );
    }
    let finish = if refused {
        FinishReason::ContentFilter
    } else if !unparsed.is_empty() {
        FinishReason::Length
    } else if !kept_calls.is_empty() {
        FinishReason::ToolCalls
    } else if assistants.iter().any(|a| {
        matches!(
            a["stop_reason"].as_str(),
            Some("max_tokens" | "model_context_window_exceeded")
        )
    }) {
        FinishReason::Length
    } else {
        FinishReason::Stop
    };
    let cached = n("cache_read_input_tokens").unwrap_or(0);
    let prompt = input + cached + n("cache_creation_input_tokens").unwrap_or(0);
    let mut out: Vec<ProviderEvent> = kept_calls
        .into_iter()
        .map(ProviderEvent::ToolCall)
        .collect();
    out.extend(catalog::reported_window(result, model).map(ProviderEvent::ContextWindow));
    out.push(ProviderEvent::Usage(Usage {
        prompt_tokens: prompt,
        completion_tokens: output,
        reasoning_tokens: usage
            .pointer("/output_tokens_details/thinking_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        total_tokens: prompt + output,
        cached_tokens: cached,
    }));
    out.push(ProviderEvent::Finish(finish));
    for event in out {
        if tx.send(Ok(event)).await.is_err() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_protocol::ToolDefinition;

    fn request(messages: Vec<Message>) -> ChatRequest {
        ChatRequest {
            model: "sonnet".into(),
            messages,
            tools: vec![ToolDefinition {
                name: "read".into(),
                description: "read a file".into(),
                parameters: json!({"type": "object", "properties": {"p": {"anyOf": [{"type": "string"}, {"type": "null"}], "description": "d"}}}),
            }],
            ..ChatRequest::default()
        }
    }

    #[test]
    fn history_becomes_frames_with_prefixed_tools_and_mapped_ids() {
        let call = ToolCall {
            id: "functions.read:0".into(),
            name: "read".into(),
            arguments: r#"{"p":"a"}"#.into(),
        };
        let req = request(vec![
            Message::System {
                content: "sys".into(),
            },
            Message::User {
                content: "go".into(),
            },
            Message::Assistant {
                content: None,
                reasoning: None,
                tool_calls: vec![call],
            },
            Message::Tool {
                tool_call_id: "functions.read:0".into(),
                content: "r".into(),
                is_error: false,
                metadata: Value::Null,
            },
        ]);
        let p = prepare(&req, &HashMap::new()).unwrap();
        assert_eq!(p.system, "sys");
        assert_eq!(p.frames.len(), 3);
        let use_block = &p.frames[1]["message"]["content"][0];
        assert_eq!(use_block["name"], "mcp__hae__read");
        let id = use_block["id"].as_str().unwrap();
        assert!(id.starts_with("toolu_hae_"), "{id}");
        assert_eq!(p.frames[2]["message"]["content"][0]["tool_use_id"], id);
        assert_eq!(
            p.manifest[0]["inputSchema"]["properties"]["p"],
            json!({"type": "string", "description": "d"})
        );
        let body: Value = serde_json::from_str(&p.body).unwrap();
        assert_eq!(body["tools"][0]["name"], "mcp__hae__read");
    }

    #[test]
    fn unsupported_requests_are_refused_before_spawn() {
        let mut req = request(vec![Message::User {
            content: "go".into(),
        }]);
        req.tool_choice = ToolChoice::Required;
        assert!(prepare(&req, &HashMap::new()).is_err());
        let mut req = request(vec![Message::User {
            content: "go".into(),
        }]);
        req.extra.insert("seed".into(), json!(1));
        assert_eq!(
            prepare(&req, &HashMap::new()).err().unwrap().to_string(),
            "bad request: Unsupported extra_body fields: seed"
        );
        let req = request(vec![
            Message::User {
                content: "go".into(),
            },
            Message::Assistant {
                content: Some("x".into()),
                reasoning: None,
                tool_calls: vec![],
            },
        ]);
        assert!(prepare(&req, &HashMap::new()).is_err(), "assistant prefill");
    }

    #[test]
    fn reasoning_maps_to_native_fields() {
        let body = |model: &str, effort: Option<Effort>| {
            let mut req = request(vec![Message::User {
                content: "go".into(),
            }]);
            req.model = model.into();
            req.reasoning.effort = effort;
            let p = prepare(&req, &HashMap::new()).unwrap();
            serde_json::from_str::<Value>(&p.body).unwrap()
        };
        let b = body("sonnet", Some(Effort::High));
        assert_eq!(
            b["thinking"],
            json!({"type": "adaptive", "display": "summarized"})
        );
        assert_eq!(b["output_config"], json!({"effort": "high"}));
        assert_eq!(
            body("sonnet", Some(Effort::None))["output_config"],
            json!({"effort": "low"}),
            "mandatory thinking"
        );
        let b = body("claude-opus-5", Some(Effort::None));
        assert_eq!(b["thinking"], json!({"type": "disabled"}));
        assert_eq!(b["context_management"], json!({"edits": []}));
        assert!(
            body("claude-haiku-4-5", Some(Effort::Low))
                .get("thinking")
                .is_none(),
            "no adaptive on Haiku 4.5"
        );
    }

    #[test]
    fn long_names_get_a_stable_alias_and_session_ids_are_stable() {
        let mut req = request(vec![Message::User {
            content: "go".into(),
        }]);
        req.tools[0].name = "a".repeat(60);
        let p = prepare(&req, &HashMap::new()).unwrap();
        let native = &p.names[&"a".repeat(60)];
        assert_eq!(native.len(), 50);
        let a = conversation_session_id("s", &p.frames);
        assert_eq!(a, conversation_session_id("s", &p.frames));
        assert_eq!(&a[14..15], "4", "a version-4 shaped uuid");
        assert_eq!(
            offered_tool_name("read", &BTreeMap::from([("read".into(), "read".into())])),
            ("mcp__hae__read".into(), "read".into())
        );
    }

    #[test]
    fn errors_map_to_retry_or_fallback() {
        assert!(matches!(
            api_error(Some(429), "x".into(), Some(1), "m", "hae"),
            ProviderError::ModelUnavailable { status: 429, .. }
        ));
        assert!(matches!(
            api_error(Some(429), "x".into(), None, "m", "hae"),
            ProviderError::RateLimited { .. }
        ));
        assert!(matches!(
            api_error(None, "x".into(), None, "m", "hae"),
            ProviderError::Transport(_)
        ));
        assert!(matches!(
            api_error(Some(529), "x".into(), None, "m", "hae"),
            ProviderError::Server { .. }
        ));
        assert!(matches!(
            api_error(
                Some(400),
                "Third-party apps now draw from your extra usage".into(),
                None,
                "m",
                "hae"
            ),
            ProviderError::ModelUnavailable { .. }
        ));
        let told = api_error(
            Some(400),
            "Third-party apps now draw from your extra usage".into(),
            None,
            "sonnet",
            "hae",
        )
        .to_string();
        assert!(
            told.contains("providers.claude-subscription.settings.caller")
                && told.contains("`HAE_CLAUDE_CALLER=claude-code-default hae run --model claude-subscription/sonnet \"hi\"`"),
            "{told}"
        );
        let told = api_error(
            Some(400),
            "Third-party apps now draw from your extra usage".into(),
            None,
            "sonnet",
            "claude-code-default",
        )
        .to_string();
        assert!(!told.contains("settings.caller"), "{told}");
        assert_eq!(request_id(Some("req_ab-1")), Some("req_ab-1".into()));
        let missing = missing_cli("sonnet", &Env::new()).to_string();
        assert_eq!(
            missing,
            "model sonnet unavailable (503): Claude Code is not installed where Haecceity runs. Install Claude \
             Code with `curl -fsSL https://claude.ai/install.sh | bash`, then try again (if it is installed \
             somewhere else, set CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND to its full path)."
        );
        let pinned = Env::from([(setup::OVERRIDE_ENV.to_owned(), "/gone/claude".to_owned())]);
        assert!(
            missing_cli("m", &pinned)
                .to_string()
                .contains("points at /gone/claude, which isn't there")
        );
        assert_eq!(request_id(Some("req_a b")), None);
    }
}
