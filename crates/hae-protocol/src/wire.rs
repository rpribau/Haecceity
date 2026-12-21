//! The wire, version 1 (UI2; `docs/design/WIRE-V1.md`): JSON-RPC 2.0 between a client (the web
//! app, a script, a test) and the host's server. Data only; the server is `hae-serve`
//! (UI4a) and the slots `hae-host` (UI3).
//!
//! The envelope keeps `params` and `result` as JSON values: a response does not say its method,
//! so [`METHODS`] maps each method to its typed params and result, and [`NOTIFICATIONS`] each
//! notification to its params. The contract test (`tests/wire_contract.rs`) checks every golden
//! transcript line against those types and generates the JSON Schema and the TypeScript of all
//! of them, with the method maps.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::catalog::{AgentInfo, CommandInfo, ModelChoice, SessionSummary};
use crate::{
    AgentEvent, McpStatus, Message, Op, PermissionMode, PermissionRequest, Todo, TrustEntry, Usage,
    Verdict,
};

/// The wire version `initialize` negotiates.
pub const WIRE_VERSION: u32 = 1;

/// `"2.0"`, required in every message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum JsonRpc {
    #[default]
    #[serde(rename = "2.0")]
    V2,
}

/// A request id: a number or a string chosen by the client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum RequestId {
    Number(i64),
    String(String),
}

/// Client → server. `params` has the type [`METHODS`] names for `method`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Request {
    pub jsonrpc: JsonRpc,
    pub id: RequestId,
    pub method: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
}

/// Server → client answer to a [`Request`]: exactly one of `result` and `error`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Response {
    pub jsonrpc: JsonRpc,
    /// `null` when the request could not be read (parse error, batch, no id): JSON-RPC 2.0 §5.
    pub id: Option<RequestId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

/// Server → client message without an id. `params` has the type [`NOTIFICATIONS`] names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Notification {
    pub jsonrpc: JsonRpc,
    pub method: String,
    pub params: serde_json::Value,
}

/// A JSON-RPC error: one line of plain English, a code of [`codes`], optional `data`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

/// Error codes (WIRE §7). The standard ones keep their JSON-RPC meaning.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    pub const NOT_INITIALIZED: i64 = -32001;
    pub const INCOMPATIBLE_WIRE: i64 = -32002;
    pub const UNAUTHORIZED: i64 = -32003;
    pub const UNKNOWN_SLOT_OR_SESSION: i64 = -32004;
    pub const BUSY: i64 = -32005;
    pub const SESSION_LIVE_ELSEWHERE: i64 = -32006;
    pub const SLOT_LIMIT: i64 = -32007;
    pub const YOLO_NOT_ALLOWED: i64 = -32008;
    pub const OP_NOT_ALLOWED: i64 = -32009;
    pub const TOO_MANY_REQUESTS: i64 = -32010;
    pub const ALREADY_ANSWERED: i64 = -32014;
    pub const TRUST_DECISION_REFUSED: i64 = -32020;
}

/// `data.reason` of a -32020 error (WIRE §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TrustRefusal {
    NotPaired,
    NoTrustCapability,
    TrustListRequired,
    TooSoon,
    StaleHash,
}

/// The methods: `(method, params type, result type)`, the names the schema's `$defs` and the
/// TypeScript use.
pub const METHODS: &[(&str, &str, &str)] = &[
    ("initialize", "InitializeParams", "InitializeResult"),
    ("session/list", "SessionListParams", "SessionListResult"),
    ("session/open", "SessionOpenParams", "SessionOpenResult"),
    ("session/attach", "SessionAttachParams", "AttachResult"),
    ("session/detach", "SlotParams", "Empty"),
    ("session/close", "SlotParams", "Empty"),
    ("session/op", "SessionOpParams", "Accepted"),
    ("commands/list", "Empty", "CommandsListResult"),
    ("models/list", "Empty", "ModelsListResult"),
    ("agents/list", "Empty", "AgentsListResult"),
    ("trust/list", "SlotParams", "TrustListResult"),
];

/// The server's notifications: `(method, params type)`.
pub const NOTIFICATIONS: &[(&str, &str)] = &[
    ("session/event", "SessionEventParams"),
    ("session/resync", "ResyncParams"),
    ("session/closed", "ClosedParams"),
    ("host/sessions_changed", "Empty"),
    ("session/prompt", "SessionPromptParams"),
];

fn is_false(b: &bool) -> bool {
    !*b
}

/// `{}`: the params of the list methods, the result of detach and close.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Empty {}

/// A name and a version (`client`, `server`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PeerInfo {
    pub name: String,
    pub version: String,
}

/// What a client declares (WIRE §3); each is accepted only where the table there allows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Capabilities {
    #[serde(default, skip_serializing_if = "is_false")]
    pub interactive: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub trust_screen: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_respond: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InitializeParams {
    pub wire: u32,
    /// WebSocket only: the paired browser's bearer token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    pub client: PeerInfo,
    #[serde(default)]
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Websocket,
    Stdio,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ProjectInfo {
    pub root: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Limits {
    pub max_message_bytes: u64,
    pub max_live_sessions: u32,
    pub ring_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InitializeResult {
    pub wire: u32,
    /// `PROTOCOL_VERSION` of the events.
    pub protocol: u32,
    pub server: PeerInfo,
    pub connection_id: String,
    pub transport: Transport,
    /// The token was accepted; always false on stdio.
    pub paired: bool,
    pub project: ProjectInfo,
    pub yolo_allowed: bool,
    pub limits: Limits,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// 1-200, default 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Filters by title and first prompt, any case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionListResult {
    pub sessions: Vec<SessionSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionOpenParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PermissionMode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionOpenResult {
    pub slot: String,
    /// The session was live in this slot already.
    pub attached: bool,
    pub snapshot: Snapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionAttachParams {
    pub slot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_seq: Option<u64>,
}

/// `session/attach`: the events `from_seq..=to_seq` follow as notifications, or a snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AttachResult {
    Replay { from_seq: u64, to_seq: u64 },
    Snapshot { snapshot: Box<Snapshot> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SlotParams {
    pub slot: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionOpParams {
    pub slot: String,
    pub op: Op,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Accepted {
    pub accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CommandsListResult {
    pub commands: Vec<CommandInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ModelsListResult {
    pub models: Vec<ModelChoice>,
    /// The person's starred model ids (`ui.favorite_models` of their config), in starred order;
    /// the pickers list them first (UIB1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AgentsListResult {
    pub agents: Vec<AgentInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TrustListResult {
    pub items: Vec<TrustEntry>,
    pub listed_at_ms: u64,
}

/// The agent, model and thinking level of the last `SessionStarted`/`SettingsChanged`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Settings {
    pub agent: String,
    pub model: String,
    pub thinking: bool,
    #[serde(default)]
    pub reasoning_budget: Option<u32>,
}

/// The last `UsageUpdated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct UsageSnapshot {
    pub usage: Usage,
    pub context_window: u64,
}

/// One event with its slot number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SeqEvent {
    pub seq: u64,
    pub event: AgentEvent,
}

/// Everything a client needs to draw a slot without replay (WIRE §5, §5.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Snapshot {
    /// Last `seq` included (0 = none yet).
    pub seq: u64,
    pub slot: String,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub protocol: u32,
    pub settings: Settings,
    pub mode: PermissionMode,
    /// A turn is running.
    pub busy: bool,
    /// Opened by an `auto_respond` connection.
    pub auto: bool,
    /// The session file as of the last idle point.
    pub history: Vec<Message>,
    /// Events after that idle point, adjacent deltas merged.
    pub turn: Vec<SeqEvent>,
    /// Open asks, oldest first.
    pub pending: Vec<PermissionRequest>,
    pub trust: Vec<TrustEntry>,
    pub mcp: BTreeMap<String, McpStatus>,
    pub todos: Vec<Todo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// Prompts accepted since the last idle point, by `seq`: the running turn's, then the queued
    /// (UI3). Fold them with `turn` in `seq` order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompts: Vec<PromptEcho>,
}

/// A prompt a slot accepted (UI3): the user's own text, drawn by every client as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PromptEcho {
    pub seq: u64,
    pub text: String,
}

/// `session/prompt`: a prompt a slot accepted from one of its clients, numbered in the slot's
/// `seq` like its events, so every subscriber sees what started a turn (UI3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionPromptParams {
    pub slot: String,
    pub seq: u64,
    pub text: String,
    /// A turn was running: the prompt waits for it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub queued: bool,
}

/// `session/event`: one protocol-5 event, unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionEventParams {
    pub slot: String,
    pub seq: u64,
    pub event: AgentEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ResyncReason {
    SlowClient,
}

/// `session/resync`: the client re-attaches with its last `seq`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ResyncParams {
    pub slot: String,
    pub reason: ResyncReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CloseReason {
    Closed,
    Idle,
    EngineExit,
    ServerStopping,
}

/// `session/closed`: the slot is gone; reopen with `session/open { resume: session_id }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ClosedParams {
    pub slot: String,
    pub session_id: String,
    pub reason: CloseReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
