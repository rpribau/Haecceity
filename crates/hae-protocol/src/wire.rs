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
    /// `catalog/add` (and the other catalog verbs) refused; `data.reason` is a
    /// [`CatalogRefusal`](super::CatalogRefusal) (0.3.1 §2.1).
    pub const CATALOG_REFUSED: i64 = -32021;
    /// `setup/key_set` or `setup/key_remove` refused; `data.reason` is a
    /// [`SetupRefusal`](super::SetupRefusal) (0.3.1 §2.2).
    pub const SETUP_REFUSED: i64 = -32022;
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

/// `data.reason` of a -32021 error (0.3.1 §2.1, §4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CatalogRefusal {
    Disabled,
    NotPaired,
    GetRequired,
    TooSoon,
    StaleRecipe,
    NotAddable,
    BadName,
    NameTaken,
    BadVariable,
    FileRefused,
    /// The registry did not answer or answered something unreadable; `message` says which.
    Registry,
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
    (
        "catalog/search",
        "CatalogSearchParams",
        "CatalogSearchResult",
    ),
    ("catalog/get", "CatalogGetParams", "CatalogGetResult"),
    ("catalog/add", "CatalogAddParams", "CatalogAddResult"),
    (
        "catalog/remove",
        "CatalogRemoveParams",
        "CatalogRemoveResult",
    ),
    ("setup/status", "Empty", "SetupStatusResult"),
    ("setup/local", "Empty", "SetupLocalResult"),
    ("setup/models", "SetupModelsParams", "SetupModelsResult"),
    ("setup/key_set", "SetupKeySetParams", "SetupKeySetResult"),
    (
        "setup/key_remove",
        "SetupKeyRemoveParams",
        "SetupKeyRemoveResult",
    ),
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
    /// 0.3.1: no provider is usable yet; the page opens the guided set-up (`setup/status`).
    /// Absent: not known (a 0.3.0 server, or a host that does not say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_needed: Option<bool>,
    /// 0.3.1 SB1: the isolation of the agent's commands is not fully on; the line the server
    /// printed at start (`isolation: off: …`), which the page shows for the whole session.
    /// Absent: fully on, or not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation_warning: Option<String>,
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

// 0.3.1 (`docs/design/V0.3.1.md` §2.1): the catalog verbs and the set-up state. Every string that
// came from a registry or a provider is capped by the host and shown through `visible()`.

/// `catalog/search`: 3 to 64 characters after trimming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogSearchParams {
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogSearchResult {
    pub entries: Vec<CatalogEntry>,
    /// Entries left out because they only run on this machine (not addable from the page).
    pub hidden_local: u32,
    /// The registry asked, as a person reads it.
    pub source: String,
    /// The answer came from the cache.
    pub cached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogGetParams {
    pub name: String,
    pub version: String,
    /// The remote the person chose (`CatalogRemote::index`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<u32>,
    /// Input key → the environment variable name the person chose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vars: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogGetResult {
    pub recipe: CatalogRecipe,
    pub recipe_hash: String,
    /// Environment variable name → it is set in the host's environment (never its value).
    pub set: BTreeMap<String, bool>,
    /// The `mcp.json` entry `catalog/add` would write, as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// This server was added from the catalog already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<CatalogAdded>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogAddParams {
    pub name: String,
    pub version: String,
    pub remote: u32,
    pub recipe_hash: String,
    pub local_name: String,
    pub vars: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogAddResult {
    pub file: String,
    pub local_name: String,
    pub entry: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogRemoveParams {
    pub local_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogRemoveResult {
    pub removed: bool,
    pub file: String,
}

/// One search hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogEntry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// `GitHub account acme` or `domain example.org`, built by the host from the name.
    pub verified_by: String,
    /// The hosts of its addable remotes.
    pub hosts: Vec<String>,
    pub addable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogRecipe {
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    pub remotes: Vec<CatalogRemote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogRemote {
    pub index: u32,
    pub url: String,
    pub host: String,
    /// The host is under the domain the name was verified for.
    pub host_in_namespace: bool,
    /// The host is a known proxy or hosting service, not the publisher's own.
    pub proxy_host: bool,
    pub inputs: Vec<CatalogInput>,
    pub addable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogInput {
    /// The header's name.
    pub key: String,
    pub required: bool,
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub suggested_env: String,
}

/// Where a catalog-added server came from (`<data_dir>/mcp-catalog.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CatalogAdded {
    pub local_name: String,
    pub version: String,
    pub recipe_hash: String,
    pub added_at_ms: u64,
}

/// `setup/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupStatusResult {
    pub needed: bool,
    pub model: String,
    pub config_file: String,
    pub providers: Vec<SetupProvider>,
    pub reading: Reading,
    pub checks: Vec<SetupCheck>,
    /// §2.2: where saved keys live (`<config_dir>/keys.json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupLocalResult {
    pub servers: Vec<LocalServer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupModelsParams {
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupModelsResult {
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// §2.2: how many leading models are measured ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<u32>,
    /// §2.2: `false`: the list answers without a key, so it proves nothing about the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<SetupErrorKind>,
}

/// Why `setup/models` (or the check of `setup/key_set`) failed (§2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SetupErrorKind {
    WrongKey,
    NoCredit,
    RateLimited,
    Proxy,
    Tls,
    NoNetwork,
    Other,
}

/// `setup/key_set`: the one wire message that carries a key (R11). Its `Debug` never shows it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupKeySetParams {
    pub provider: String,
    pub key: String,
    /// Ask the provider for its models with the key before answering.
    pub check: bool,
}

impl std::fmt::Debug for SetupKeySetParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupKeySetParams")
            .field("provider", &self.provider)
            .field("key", &"<redacted>")
            .field("check", &self.check)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupKeySetResult {
    pub saved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<SetupModelsResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupKeyRemoveParams {
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupKeyRemoveResult {
    pub removed: bool,
    pub provider: SetupProvider,
}

/// `data.reason` of a -32022 error (§2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SetupRefusal {
    NotPaired,
    UnknownProvider,
    NoKeyNeeded,
    BadKey,
    FileRefused,
    /// [P3]: the provider's address is plain `http` to another machine: the key would cross a
    /// network in clear.
    InsecureAddress,
}

/// Where a provider's key was found (§2.2; the order of resolution is config, env, file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SetupKeySource {
    Config,
    Env,
    File,
}

/// `claude-subscription` only: the `claude` CLI was found on `PATH` (§2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SetupCli {
    Found,
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupProvider {
    pub id: String,
    pub label: String,
    /// The environment variables its key is read from (names only).
    pub key_vars: Vec<String>,
    pub key: SetupKeyState,
    pub local: bool,
    /// The main model's provider.
    pub main: bool,
    /// §2.2: where the key was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_source: Option<SetupKeySource>,
    /// §2.2: a key in the key file: when it was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<SetupCli>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experimental: Option<bool>,
    /// §2.2: one line: where this provider's keys are made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub where_key: Option<String>,
    /// FR2 (`[P6]`): the origin (`https://api.openai.com`) a check or a saved key's request goes
    /// to, taken from the same `base_url` the request uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// FR2 (`[P6]`): set when a built-in provider's address is not its built-in one: a fixed
    /// sentence and the layer that set it (`not OpenAI's own address; set in HAE_CONFIG_CONTENT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_note: Option<String>,
}

/// Whether a provider's key is present (never the key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SetupKeyState {
    Set,
    NotSet,
    NotNeeded,
}

/// How far the knowledge core's first reading is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Reading {
    pub phase: ReadingPhase,
    pub done: u64,
    /// 0: not known.
    pub total: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ReadingPhase {
    Off,
    Files,
    History,
    Memory,
    Sessions,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SetupCheck {
    pub level: SetupCheckLevel,
    pub what: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SetupCheckLevel {
    Ok,
    Warn,
    Fail,
}

/// A local OpenAI-compatible server found on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LocalServer {
    pub provider: String,
    pub base_url: String,
    pub models: Vec<String>,
}
