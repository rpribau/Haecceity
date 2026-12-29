//! Anthropic Messages dialect (PV5a): `ChatRequest` → `POST {base_url}/messages` body, and the
//! Messages SSE stream → [`ProviderEvent`]s. Standalone: PV1 wires it in through its dialect
//! switch (see `docs/design/notes/PV5a.md` for the list). Wire format from the official docs
//! cited there, API version [`ANTHROPIC_VERSION`].
//!
//! Thinking blocks must go back unmodified, with their signatures, while a tool loop is in
//! progress. [`Message::Assistant`] has no field for them, so the provider keeps the blocks of
//! each response in memory, keyed by the response's tool call ids (or its text when it has no
//! calls), and puts them back when that assistant message is sent again.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use eventsource_stream::Eventsource;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use futures::{FutureExt, StreamExt};
use hae_config::ProviderConfig;
use hae_protocol::{Attached, FinishReason, Message, ToolCall, Usage};
use serde_json::{Map, Value, json};

use crate::{
    ApiKey, ChatRequest, Effort, EventStream, Provider, ProviderError, ProviderEvent,
    ReasoningKind, ToolChoice,
};

/// `anthropic-version` header. `2026-10-21` rejects `temperature`, `top_p` and `top_k` on every
/// model, so the body never carries them.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Default base URL; the request path is `{base_url}/messages`.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
/// `max_tokens` is required by the Messages API; used when the request has none.
pub const DEFAULT_MAX_TOKENS: u32 = 32_000;

/// The blocks of one streamed response that contained thinking, for replay.
#[derive(Debug, Clone)]
pub(crate) struct Turn {
    pub(crate) text: String,
    pub(crate) calls: Vec<ToolCall>,
    /// The full `content` array as the API produced it (thinking with signatures, text,
    /// tool_use with the parsed input).
    pub(crate) blocks: Vec<Value>,
}

pub(crate) type Turns = Arc<Mutex<HashMap<String, Turn>>>;

/// Replay key: the tool call ids when there are calls (stable even if core edits the text),
/// else the text.
pub(crate) fn turn_key(text: &str, calls: &[ToolCall]) -> String {
    if calls.is_empty() {
        format!("text\0{text}")
    } else {
        let ids: Vec<&str> = calls.iter().map(|c| c.id.as_str()).collect();
        format!("calls\0{}", ids.join("\0"))
    }
}

fn is_thinking(block: &Value) -> bool {
    matches!(
        block["type"].as_str(),
        Some("thinking" | "redacted_thinking")
    )
}

// ---------------------------------------------------------------------------------------------
// Request body
// ---------------------------------------------------------------------------------------------

/// The Messages request body for `req`, with the remembered thinking blocks put back.
fn request_body(req: &ChatRequest, turns: &HashMap<String, Turn>) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert(
        "max_tokens".into(),
        json!(req.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS)),
    );
    let system: Vec<&str> = req
        .messages
        .iter()
        .filter_map(|m| match m {
            Message::System { content } if !content.is_empty() => Some(content.as_str()),
            _ => None,
        })
        .collect();
    if !system.is_empty() {
        body.insert("system".into(), json!(system.join("\n\n")));
    }
    body.insert("messages".into(), json!(messages(&req.messages, turns)));
    body.insert("stream".into(), json!(true));
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters }))
            .collect();
        body.insert("tools".into(), json!(tools));
        let mut choice = match &req.tool_choice {
            ToolChoice::Auto => json!({ "type": "auto" }),
            ToolChoice::None => json!({ "type": "none" }),
            ToolChoice::Required => json!({ "type": "any" }),
            ToolChoice::Function(name) => json!({ "type": "tool", "name": name }),
        };
        if req.parallel_tool_calls == Some(false) && req.tool_choice != ToolChoice::None {
            choice["disable_parallel_tool_use"] = json!(true);
        }
        body.insert("tool_choice".into(), choice);
    }
    let always_thinks = crate::claude_code::catalog::always_thinks(&req.model);
    // Off where the model always thinks: no `thinking` field and the lowest effort (T105-001).
    let effort = match req.reasoning.on {
        Some(false) if always_thinks => Some(Effort::Low),
        _ => {
            if let Some(thinking) = thinking(req) {
                body.insert("thinking".into(), thinking);
            }
            (req.reasoning.kind == ReasoningKind::Anthropic)
                .then_some(req.reasoning.effort)
                .flatten()
        }
    };
    if let Some(effort) = effort {
        body.insert("output_config".into(), json!({ "effort": effort.as_str() }));
    }
    body.extend(req.extra.clone());
    Value::Object(body)
}

/// `thinking` from the request's reasoning (PV3; any kind, this dialect has one way): a budget
/// → manual `enabled` (models before 4.7 only; later ones answer 400), on without a budget →
/// `adaptive`, off → `disabled` (but see [`request_body`] for a model that always thinks), unset
/// → omitted (model default). `display: "summarized"`
/// because the TUI shows reasoning and newer models default to `"omitted"`.
fn thinking(req: &ChatRequest) -> Option<Value> {
    match (req.reasoning.on, req.reasoning.budget) {
        (Some(false), _) => Some(json!({ "type": "disabled" })),
        (_, Some(budget)) => Some(json!({
            "type": "enabled", "budget_tokens": budget, "display": "summarized" })),
        (Some(true), None) => Some(json!({ "type": "adaptive", "display": "summarized" })),
        (None, None) => None,
    }
}

/// Pictures sent with one request: above 20 the API lowers the size it takes, and a request
/// has a size limit, so the newest stay.
const MAX_IMAGES: usize = 20;
const MAX_IMAGE_DATA: usize = 20_000_000;

/// The history indices of the tool results whose picture is sent.
fn sent_images(history: &[Message]) -> HashSet<usize> {
    let mut total = 0;
    history
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(i, m)| match m {
            Message::Tool { metadata, .. } => Some((i, metadata["image"]["data"].as_str()?.len())),
            _ => None,
        })
        .take(MAX_IMAGES)
        .take_while(|(_, len)| {
            total += len;
            total <= MAX_IMAGE_DATA
        })
        .map(|(i, _)| i)
        .collect()
}

/// A tool result's content: its text, followed by its picture when one is sent (T76-001).
fn result_content(content: &str, metadata: &Value, send: bool) -> Value {
    let image = &metadata["image"];
    if !image.is_object() {
        return json!(content);
    }
    if !send {
        return json!(no_longer_sent(content));
    }
    json!([
        { "type": "text", "text": content },
        image_block(&image["media_type"], &image["data"]),
    ])
}

fn no_longer_sent(content: &str) -> String {
    format!("{content}\n(The picture is no longer sent; read the file again to see it.)")
}

/// A tool result's text for a dialect that sends its picture apart: it says so when the picture
/// is not in this request.
pub(crate) fn result_text<'a>(content: &'a str, metadata: &Value) -> std::borrow::Cow<'a, str> {
    let image = &metadata["image"];
    if image.is_object() && !image["data"].is_string() {
        no_longer_sent(content).into()
    } else {
        content.into()
    }
}

fn image_block(media_type: &Value, data: &Value) -> Value {
    json!({ "type": "image", "source": {
        "type": "base64", "media_type": media_type, "data": data } })
}

/// The pictures a person attached, after their text, each tied to its `[picture <n>: …]` line by
/// its place. Only a picture the engine gave bytes for this request (`Blobs::fill`, which holds
/// the limits) is sent. The one place where they enter a request: the fallback of
/// ATTACH-STEER-IMAGES.md A23 (a picture as the result of a `read` call) is a change here.
fn attached_pictures(attachments: &[Attached]) -> impl Iterator<Item = Value> {
    (attachments.iter())
        .filter_map(|a| a.picture.as_ref())
        .filter_map(|p| Some(image_block(&json!(p.media_type), &json!(p.data.as_ref()?))))
}

/// History as alternating `user`/`assistant` messages of content blocks. Tool results join the
/// next user message (all results of one step in one message, results first); same-role
/// neighbours are merged, as the API would do anyway; empty text blocks are dropped (the API
/// requires non-empty text).
pub(crate) fn messages(history: &[Message], turns: &HashMap<String, Turn>) -> Vec<Value> {
    let mut out: Vec<(&str, Vec<Value>)> = Vec::new();
    let mut push = |role: &'static str, blocks: Vec<Value>| {
        if blocks.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((r, existing)) if *r == role => existing.extend(blocks),
            _ => out.push((role, blocks)),
        }
    };
    let images = sent_images(history);
    for (i, m) in history.iter().enumerate() {
        match m {
            Message::System { .. } => {}
            Message::User {
                content,
                attachments,
                ..
            } => push(
                "user",
                (text_block(content).into_iter())
                    .chain(attached_pictures(attachments))
                    .collect(),
            ),
            Message::Tool {
                tool_call_id,
                content,
                metadata,
                ..
            } => push(
                "user",
                vec![json!({
                    "type": "tool_result",
                    "tool_use_id": tool_call_id,
                    "content": result_content(content, metadata, images.contains(&i)),
                })],
            ),
            Message::Assistant {
                content,
                tool_calls,
                ..
            } => {
                let text = content.as_deref().unwrap_or("");
                push("assistant", assistant_blocks(text, tool_calls, turns));
            }
        }
    }
    out.into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect()
}

fn text_block(text: &str) -> Option<Value> {
    (!text.is_empty()).then(|| json!({ "type": "text", "text": text }))
}

/// The remembered blocks verbatim when the message is unchanged; else the remembered thinking
/// blocks followed by blocks rebuilt from the message; else just the rebuilt blocks.
fn assistant_blocks(text: &str, calls: &[ToolCall], turns: &HashMap<String, Turn>) -> Vec<Value> {
    let turn = turns.get(&turn_key(text, calls));
    if let Some(t) = turn.filter(|t| t.text == text && t.calls == calls) {
        return t.blocks.clone();
    }
    let mut blocks: Vec<Value> = turn
        .map(|t| {
            t.blocks
                .iter()
                .filter(|b| is_thinking(b))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    blocks.extend(text_block(text));
    blocks.extend(calls.iter().map(tool_use_block));
    blocks
}

/// `input` must be an object; arguments that are not a JSON object (the model sent broken
/// JSON, already reported to it as a tool error) go back as `{}`.
fn tool_use_block(call: &ToolCall) -> Value {
    let input = serde_json::from_str::<Value>(&call.arguments)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    json!({ "type": "tool_use", "id": call.id, "name": call.name, "input": input })
}

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// The HTTP status an error `type` stands for (docs: api/errors), for in-stream `error` events.
fn status_of_type(kind: &str) -> u16 {
    match kind {
        "invalid_request_error" => 400,
        "authentication_error" => 401,
        "billing_error" => 402,
        "permission_error" => 403,
        "not_found_error" => 404,
        "request_too_large" => 413,
        "rate_limit_error" => 429,
        "timeout_error" => 504,
        "overloaded_error" => 529,
        // `api_error` and any type added later.
        _ => 500,
    }
}

/// Map an error status and body (`{"type":"error","error":{"type","message"}}`) to a
/// [`ProviderError`]. 529 (`overloaded_error`) and other 5xx are `Server` (retryable).
fn error_for(status: u16, body: &str, model: &str, retry_after: Option<Duration>) -> ProviderError {
    let json: Option<Value> = serde_json::from_str(body).ok();
    let message = json
        .as_ref()
        .and_then(|v| v.pointer("/error/message")?.as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| body.trim().to_owned());
    let message = crate::error::cut(message);
    match status {
        401 | 403 => ProviderError::Auth { status, message },
        404 => ProviderError::ModelUnavailable {
            model: model.to_owned(),
            status,
            message,
        },
        429 => ProviderError::RateLimited {
            message,
            retry_after,
        },
        500..=599 => ProviderError::Server { status, message },
        // docs (context-windows): input over the window is a 400 "prompt is too long".
        400 if message.to_lowercase().contains("prompt is too long") => {
            ProviderError::ContextOverflow { message }
        }
        400 => crate::error::bad_request(message),
        402 | 407 => ProviderError::Refused { status, message },
        _ => ProviderError::BadRequest {
            message: format!("HTTP {status}: {message}"),
        },
    }
}

/// A `retry-after` value: delta-seconds or an HTTP date. Copied from `client.rs` (private there,
/// and PV0 owns that file); PV1 can merge the two.
fn retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    match value.parse::<u64>() {
        Ok(secs) => Some(Duration::from_secs(secs)),
        Err(_) => httpdate::parse_http_date(value)
            .ok()
            .map(|at| at.duration_since(now).unwrap_or_default()),
    }
}

// ---------------------------------------------------------------------------------------------
// Stream decoding
// ---------------------------------------------------------------------------------------------

/// One content block being streamed: the JSON block as it will be replayed, plus the raw
/// `partial_json` of a `tool_use`.
struct Block {
    value: Value,
    partial_json: String,
}

/// Turns Messages SSE events into [`ProviderEvent`]s, following the same ordering contract as
/// the chat-completions decoder: deltas as they come, tool calls (index order), usage and the
/// finish reason at the end.
#[derive(Default)]
struct Accumulator {
    blocks: BTreeMap<usize, Block>,
    input_tokens: u64,
    /// The part of `input_tokens` read from the prompt cache.
    cached_tokens: u64,
    output_tokens: u64,
    thinking_tokens: u64,
    saw_usage: bool,
    finish: Option<FinishReason>,
    stopped: bool,
}

fn u64_at(v: &Value, pointer: &str) -> Option<u64> {
    v.pointer(pointer).and_then(Value::as_u64)
}

impl Accumulator {
    /// Usage objects are cumulative (docs: streaming); keep the latest value of each field.
    fn usage(&mut self, u: &Value) {
        if u.is_null() {
            return;
        }
        self.saw_usage = true;
        let input: Option<u64> = [
            "/input_tokens",
            "/cache_creation_input_tokens",
            "/cache_read_input_tokens",
        ]
        .iter()
        .filter_map(|p| u64_at(u, p))
        .reduce(|a, b| a + b);
        if let Some(n) = input {
            self.input_tokens = n;
            self.cached_tokens = u64_at(u, "/cache_read_input_tokens").unwrap_or(0);
        }
        if let Some(n) = u64_at(u, "/output_tokens") {
            self.output_tokens = n;
        }
        if let Some(n) = u64_at(u, "/output_tokens_details/thinking_tokens") {
            self.thinking_tokens = n;
        }
    }

    fn feed(&mut self, data: &str, out: &mut VecDeque<ProviderEvent>) -> Result<(), ProviderError> {
        let ev: Value =
            serde_json::from_str(data).map_err(|e| ProviderError::Decode(e.to_string()))?;
        let index = u64_at(&ev, "/index").unwrap_or(0) as usize;
        match ev["type"].as_str().unwrap_or("") {
            "message_start" => self.usage(&ev["message"]["usage"]),
            "content_block_start" => {
                let value = ev["content_block"].clone();
                match value["type"].as_str() {
                    Some("text") => {
                        if let Some(t) = value["text"].as_str().filter(|t| !t.is_empty()) {
                            out.push_back(ProviderEvent::TextDelta(t.to_owned()));
                        }
                    }
                    Some("thinking") => {
                        if let Some(t) = value["thinking"].as_str().filter(|t| !t.is_empty()) {
                            out.push_back(ProviderEvent::ReasoningDelta(t.to_owned()));
                        }
                    }
                    _ => {}
                }
                self.blocks.insert(
                    index,
                    Block {
                        value,
                        partial_json: String::new(),
                    },
                );
            }
            "content_block_delta" => {
                let delta = &ev["delta"];
                let Some(block) = self.blocks.get_mut(&index) else {
                    return Err(ProviderError::Decode(format!(
                        "content_block_delta for unknown block {index}"
                    )));
                };
                let append = |field: &str, block: &mut Block, piece: &str| {
                    let old = block.value[field].as_str().unwrap_or("").to_owned();
                    block.value[field] = json!(old + piece);
                };
                match delta["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let t = delta["text"].as_str().unwrap_or("");
                        append("text", block, t);
                        if !t.is_empty() {
                            out.push_back(ProviderEvent::TextDelta(t.to_owned()));
                        }
                    }
                    "thinking_delta" => {
                        let t = delta["thinking"].as_str().unwrap_or("");
                        append("thinking", block, t);
                        if !t.is_empty() {
                            out.push_back(ProviderEvent::ReasoningDelta(t.to_owned()));
                        }
                    }
                    "signature_delta" => {
                        append(
                            "signature",
                            block,
                            delta["signature"].as_str().unwrap_or(""),
                        );
                    }
                    "input_json_delta" => {
                        block
                            .partial_json
                            .push_str(delta["partial_json"].as_str().unwrap_or(""));
                    }
                    // citations_delta and delta types added later: nothing we show.
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(reason) = ev["delta"]["stop_reason"].as_str() {
                    self.finish = Some(match reason {
                        "end_turn" | "stop_sequence" => FinishReason::Stop,
                        "tool_use" => FinishReason::ToolCalls,
                        "max_tokens" | "model_context_window_exceeded" => FinishReason::Length,
                        "refusal" => FinishReason::ContentFilter,
                        // pause_turn (server tools only) and values added later.
                        _ => FinishReason::Unknown,
                    });
                }
                self.usage(&ev["usage"]);
            }
            "message_stop" => self.stopped = true,
            "error" => {
                let kind = ev["error"]["type"].as_str().unwrap_or("api_error");
                return Err(error_for(status_of_type(kind), data, "", None));
            }
            // ping, content_block_stop, and event types added later (docs: handle gracefully).
            _ => {}
        }
        Ok(())
    }

    /// Emit the tool calls, usage and finish; return the turn to remember if it had thinking.
    fn finish(&mut self, out: &mut VecDeque<ProviderEvent>) -> Option<(String, Turn)> {
        let mut text = String::new();
        let mut calls = Vec::new();
        let mut blocks = Vec::new();
        for (_, mut b) in std::mem::take(&mut self.blocks) {
            match b.value["type"].as_str() {
                Some("text") => text.push_str(b.value["text"].as_str().unwrap_or("")),
                Some("tool_use") => {
                    // A tool without arguments streams no JSON; the API's input was `{}`.
                    let arguments = if b.partial_json.trim().is_empty() {
                        "{}".to_owned()
                    } else {
                        b.partial_json
                    };
                    let call = ToolCall {
                        id: b.value["id"].as_str().unwrap_or("").to_owned(),
                        name: b.value["name"].as_str().unwrap_or("").to_owned(),
                        arguments,
                    };
                    b.value = tool_use_block(&call);
                    calls.push(call);
                }
                _ => {}
            }
            blocks.push(b.value);
        }
        let remember = blocks.iter().any(is_thinking).then(|| {
            let key = turn_key(&text, &calls);
            (
                key,
                Turn {
                    text,
                    calls: calls.clone(),
                    blocks,
                },
            )
        });
        out.extend(calls.into_iter().map(ProviderEvent::ToolCall));
        if self.saw_usage {
            out.push_back(ProviderEvent::Usage(Usage {
                prompt_tokens: self.input_tokens,
                completion_tokens: self.output_tokens,
                reasoning_tokens: self.thinking_tokens,
                total_tokens: self.input_tokens + self.output_tokens,
                cached_tokens: self.cached_tokens,
            }));
        }
        out.push_back(ProviderEvent::Finish(
            self.finish.take().unwrap_or(FinishReason::Unknown),
        ));
        remember
    }
}

struct State {
    sse: BoxStream<'static, Result<eventsource_stream::Event, String>>,
    idle: Duration,
    acc: Accumulator,
    pending: VecDeque<ProviderEvent>,
    done: bool,
    turns: Turns,
}

impl State {
    fn end(&mut self) {
        self.done = true;
        if let Some((key, turn)) = self.acc.finish(&mut self.pending) {
            self.turns.lock().unwrap().insert(key, turn);
        }
    }
}

/// Normalised event stream over a successful streaming response. Same idle watchdog and error
/// rules as the chat-completions stream (`sse.rs`, owned by PV0, so not shared yet).
fn event_stream(response: reqwest::Response, idle: Duration, turns: Turns) -> EventStream {
    let sse = response
        .bytes_stream()
        .eventsource()
        .map(|r| r.map_err(|e| e.to_string()))
        .boxed();
    let state = State {
        sse,
        idle,
        acc: Accumulator::default(),
        pending: VecDeque::new(),
        done: false,
        turns,
    };
    futures::stream::unfold(state, |mut st| async move {
        loop {
            if let Some(ev) = st.pending.pop_front() {
                return Some((Ok(ev), st));
            }
            if st.done {
                return None;
            }
            let err = match tokio::time::timeout(st.idle, st.sse.next()).await {
                Err(_) => ProviderError::StreamIdle {
                    ms: st.idle.as_millis() as u64,
                },
                Ok(Some(Err(e))) => ProviderError::Transport(e),
                Ok(None) => {
                    st.end();
                    continue;
                }
                Ok(Some(Ok(event))) => match st.acc.feed(&event.data, &mut st.pending) {
                    Ok(()) if st.acc.stopped => {
                        st.end();
                        continue;
                    }
                    Ok(()) => continue,
                    Err(e) => e,
                },
            };
            // Errors end the stream; already-decoded deltas are dropped with it.
            st.done = true;
            st.pending.clear();
            return Some((Err(err), st));
        }
    })
    .boxed()
}

// ---------------------------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------------------------

/// Streaming client for `POST {base_url}/messages` (Anthropic Messages API).
pub struct AnthropicProvider {
    http: reqwest::Client,
    base_url: String,
    first_byte: Duration,
    idle: Duration,
    turns: Turns,
    /// For `ProviderError::without_key` only.
    key: ApiKey,
}

impl AnthropicProvider {
    /// Build the HTTP client with `x-api-key`, `anthropic-version` and the configured extra
    /// headers (a configured `anthropic-version` or `anthropic-beta` wins). An empty
    /// `base_url` means [`DEFAULT_BASE_URL`].
    pub fn new(config: &ProviderConfig, api_key: ApiKey) -> Result<Self, ProviderError> {
        use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
        let invalid = |k: &str, e: &dyn std::fmt::Display| {
            ProviderError::Transport(format!("invalid header {k}: {e}"))
        };
        let mut headers = HeaderMap::new();
        headers.insert(
            "anthropic-version",
            HeaderValue::from_static(ANTHROPIC_VERSION),
        );
        // An empty key (a provider with `api_key_env: []`, e.g. a local gateway) sends none.
        if !api_key.expose().is_empty() {
            let mut key =
                HeaderValue::from_str(api_key.expose()).map_err(|e| invalid("x-api-key", &e))?;
            key.set_sensitive(true);
            headers.insert("x-api-key", key);
        }
        for (k, v) in &config.headers {
            let name = HeaderName::from_bytes(k.as_bytes()).map_err(|e| invalid(k, &e))?;
            let value = HeaderValue::from_str(v).map_err(|e| invalid(k, &e))?;
            headers.insert(name, value);
        }
        let http = crate::build_client(crate::direct_if_local(
            reqwest::Client::builder()
                .connect_timeout(Duration::from_millis(config.connect_timeout_ms))
                // No redirect is followed: the next hop would get the key headers (T43-002).
                .redirect(reqwest::redirect::Policy::none())
                .default_headers(headers),
            &config.base_url,
        ))
        .map_err(|e| ProviderError::Transport(format!("cannot build the HTTP client: {e}")))?;
        let base_url = match config.base_url.trim_end_matches('/') {
            "" => DEFAULT_BASE_URL.to_owned(),
            url => url.to_owned(),
        };
        Ok(Self {
            http,
            base_url,
            first_byte: Duration::from_millis(config.first_byte_timeout_ms),
            idle: Duration::from_millis(config.stream_idle_timeout_ms),
            turns: Turns::default(),
            key: api_key,
        })
    }

    /// The request body that [`Provider::stream_chat`] would send now (for tests and traces).
    pub fn request_body(&self, request: &ChatRequest) -> Value {
        request_body(request, &self.turns.lock().unwrap())
    }

    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        model: &str,
        first_byte: Option<Duration>,
    ) -> Result<reqwest::Response, ProviderError> {
        let first_byte = first_byte.unwrap_or(self.first_byte);
        tracing::debug!(model, "sending request");
        let response = tokio::time::timeout(first_byte, request.send())
            .await
            .map_err(|_| ProviderError::FirstByteTimeout {
                ms: first_byte.as_millis() as u64,
            })?
            .map_err(crate::error::transport)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        tracing::warn!(
            model,
            status = status.as_u16(),
            "provider returned an error status"
        );
        let wait = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| retry_after(v, SystemTime::now()));
        if let Some(error) = crate::error::redirected(&response) {
            return Err(error);
        }
        let body = crate::error::error_body(response, self.idle).await;
        Err(error_for(status.as_u16(), &body, model, wait))
    }
}

impl Provider for AnthropicProvider {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        async move {
            let url = format!("{}/messages", self.base_url);
            let body = self.request_body(&request);
            let response = self
                .send(
                    self.http.post(url).json(&body),
                    &request.model,
                    request.first_byte_timeout_ms.map(Duration::from_millis),
                )
                .await
                .map_err(|e| e.without_key(self.key.expose()))?;
            let key = self.key.clone();
            Ok(event_stream(response, self.idle, self.turns.clone())
                .map(move |r| match r {
                    Ok(event) => Ok(event.without_key(key.expose())),
                    Err(e) => Err(e.without_key(key.expose())),
                })
                .boxed())
        }
        .boxed()
    }

    /// `GET {base_url}/models?limit=1000`.
    // shortcut: first page only (1000 ids, far more than exist); follow `has_more`/`last_id`
    // if the catalogue ever grows past it.
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        async move {
            let url = format!("{}/models?limit=1000", self.base_url);
            let response = self
                .send(self.http.get(url), "", None)
                .await
                .map_err(|e| e.without_key(self.key.expose()))?;
            let body = crate::error::capped_body(response, crate::error::MODEL_LIST_CAP).await?;
            let page: Value =
                serde_json::from_slice(&body).map_err(|e| ProviderError::Decode(e.to_string()))?;
            Ok(page["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect())
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(events: &[&str]) -> (Vec<ProviderEvent>, Option<(String, Turn)>) {
        let mut acc = Accumulator::default();
        let mut out = VecDeque::new();
        for e in events {
            acc.feed(e, &mut out).unwrap();
        }
        let turn = acc.finish(&mut out);
        (out.into(), turn)
    }

    /// T76-001: a tool result's picture is an image block; only the newest 20 are sent.
    #[test]
    fn tool_result_pictures_become_image_blocks() {
        let result = |i: usize| Message::Tool {
            tool_call_id: format!("t{i}"),
            content: "read".into(),
            is_error: false,
            metadata: json!({ "image": { "media_type": "image/png", "data": "AAAA" } }),
        };
        let history: Vec<Message> = (0..MAX_IMAGES + 1).map(result).collect();
        let sent = messages(&history, &HashMap::new());
        let blocks = sent[0]["content"].as_array().unwrap();
        let dropped = blocks[0]["content"].as_str().unwrap();
        assert!(dropped.contains("no longer sent"), "{dropped}");
        assert_eq!(
            blocks[MAX_IMAGES]["content"][1],
            json!({ "type": "image", "source": {
                "type": "base64", "media_type": "image/png", "data": "AAAA" } })
        );
    }

    #[test]
    fn tool_without_arguments_gets_an_empty_object() {
        let (events, _) = run(&[
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"list","input":{}}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":""}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
        ]);
        assert_eq!(
            events,
            vec![
                ProviderEvent::ToolCall(ToolCall {
                    id: "toolu_1".into(),
                    name: "list".into(),
                    arguments: "{}".into(),
                }),
                ProviderEvent::Finish(FinishReason::ToolCalls),
            ]
        );
    }

    #[test]
    fn usage_adds_cache_tokens_and_keeps_the_latest_output() {
        let (events, _) = run(&[
            r#"{"type":"message_start","message":{"usage":{"input_tokens":10,"cache_creation_input_tokens":5,"cache_read_input_tokens":100,"output_tokens":1}}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":40,"output_tokens_details":{"thinking_tokens":30}}}"#,
        ]);
        assert_eq!(
            events,
            vec![
                ProviderEvent::Usage(Usage {
                    prompt_tokens: 115,
                    completion_tokens: 40,
                    reasoning_tokens: 30,
                    total_tokens: 155,
                    cached_tokens: 100,
                }),
                ProviderEvent::Finish(FinishReason::Stop),
            ]
        );
    }

    #[test]
    fn stop_reasons() {
        for (wire, ours) in [
            ("end_turn", FinishReason::Stop),
            ("stop_sequence", FinishReason::Stop),
            ("tool_use", FinishReason::ToolCalls),
            ("max_tokens", FinishReason::Length),
            ("model_context_window_exceeded", FinishReason::Length),
            ("refusal", FinishReason::ContentFilter),
            ("pause_turn", FinishReason::Unknown),
        ] {
            let ev = format!(r#"{{"type":"message_delta","delta":{{"stop_reason":"{wire}"}}}}"#);
            let (events, _) = run(&[&ev]);
            assert_eq!(events, vec![ProviderEvent::Finish(ours)], "{wire}");
        }
    }

    #[test]
    fn unknown_events_and_deltas_are_ignored() {
        let (events, turn) = run(&[
            r#"{"type":"ping"}"#,
            r#"{"type":"some_future_event","x":1}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"citations_delta","citation":{}}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#,
        ]);
        assert_eq!(
            events,
            vec![
                ProviderEvent::TextDelta("hi".into()),
                ProviderEvent::Finish(FinishReason::Unknown),
            ]
        );
        assert!(turn.is_none(), "no thinking, nothing to remember");
    }

    #[test]
    fn in_stream_error_types_map_like_their_status() {
        let err = |kind: &str| {
            let mut acc = Accumulator::default();
            let data = format!(r#"{{"type":"error","error":{{"type":"{kind}","message":"m"}}}}"#);
            acc.feed(&data, &mut VecDeque::new()).unwrap_err()
        };
        assert!(matches!(
            err("overloaded_error"),
            ProviderError::Server { status: 529, .. }
        ));
        assert!(matches!(
            err("api_error"),
            ProviderError::Server { status: 500, .. }
        ));
        assert!(matches!(
            err("rate_limit_error"),
            ProviderError::RateLimited { .. }
        ));
        assert!(matches!(
            err("invalid_request_error"),
            ProviderError::BadRequest { .. }
        ));
        assert!(matches!(
            err("authentication_error"),
            ProviderError::Auth { status: 401, .. }
        ));
        assert!(err("overloaded_error").is_retryable());
        assert_eq!(err("api_error").to_string(), "server error (500): m");
    }

    #[test]
    fn http_errors() {
        let body = |kind: &str, msg: &str| {
            format!(
                r#"{{"type":"error","error":{{"type":"{kind}","message":"{msg}"}},"request_id":"req_1"}}"#
            )
        };
        assert!(matches!(
            error_for(
                400,
                &body(
                    "invalid_request_error",
                    "prompt is too long: 1000001 tokens > 1000000 maximum"
                ),
                "m",
                None
            ),
            ProviderError::ContextOverflow { .. }
        ));
        assert_eq!(
            error_for(413, &body("request_too_large", "too big"), "m", None),
            ProviderError::BadRequest {
                message: "HTTP 413: too big".into()
            }
        );
        assert_eq!(
            error_for(404, &body("not_found_error", "model: nope"), "nope", None),
            ProviderError::ModelUnavailable {
                model: "nope".into(),
                status: 404,
                message: "model: nope".into()
            }
        );
        assert_eq!(
            error_for(502, "<html>bad gateway</html>", "m", None),
            ProviderError::Server {
                status: 502,
                message: "<html>bad gateway</html>".into()
            }
        );
    }

    #[test]
    fn thinking_from_request_fields() {
        let req = |on: Option<bool>, budget: Option<u32>| ChatRequest {
            reasoning: crate::ReasoningRequest {
                kind: crate::ReasoningKind::Anthropic,
                on,
                budget,
                ..Default::default()
            },
            ..ChatRequest::default()
        };
        assert_eq!(thinking(&req(None, None)), None);
        assert_eq!(
            thinking(&req(Some(false), Some(2048))),
            Some(json!({ "type": "disabled" }))
        );
        assert_eq!(
            thinking(&req(Some(true), None)),
            Some(json!({ "type": "adaptive", "display": "summarized" }))
        );
        assert_eq!(
            thinking(&req(None, Some(2048))),
            Some(json!({ "type": "enabled", "budget_tokens": 2048, "display": "summarized" }))
        );
    }

    #[test]
    fn edited_assistant_text_keeps_the_thinking_blocks() {
        let call = ToolCall {
            id: "toolu_1".into(),
            name: "read".into(),
            arguments: r#"{"path":"a"}"#.into(),
        };
        let thinking = json!({ "type": "thinking", "thinking": "t", "signature": "sig" });
        let mut turns = HashMap::new();
        turns.insert(
            turn_key("orig", std::slice::from_ref(&call)),
            Turn {
                text: "orig".into(),
                calls: vec![call.clone()],
                blocks: vec![
                    thinking.clone(),
                    json!({"type":"text","text":"orig"}),
                    tool_use_block(&call),
                ],
            },
        );
        let blocks = assistant_blocks("edited", std::slice::from_ref(&call), &turns);
        assert_eq!(
            blocks,
            vec![
                thinking,
                json!({"type":"text","text":"edited"}),
                tool_use_block(&call)
            ]
        );
    }
}
