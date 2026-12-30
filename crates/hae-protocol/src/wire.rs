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

use crate::catalog::{AgentInfo, CommandInfo, ModelChoice, SessionSummary, SubagentInfo};
use crate::{
    AgentEvent, Attached, McpPrompt, McpStatus, Message, Op, PermissionMode, PermissionRequest,
    QueueChange, Todo, TrustEntry, Usage, Verdict,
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
    /// A `settings/*`, `secrets/*`, `signin/*` or `skills/install` call refused; `data.reason` is
    /// a [`SettingsRefusal`](super::SettingsRefusal) (SETTINGS-UI.md §8.1).
    pub const SETTINGS_REFUSED: i64 = -32023;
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
    // 0.3.2 ST0 (SETTINGS-UI.md §8): the whole settings wire, so later packages add no contract.
    ("settings/get", "SettingsGetParams", "SettingsGetResult"),
    ("settings/set", "SettingsSetParams", "SettingsSetResult"),
    (
        "settings/confirm",
        "SettingsConfirmParams",
        "SettingsSetResult",
    ),
    ("settings/undo", "SettingsUndoParams", "SettingsSetResult"),
    ("settings/seen", "SettingsSeenParams", "Empty"),
    ("settings/file", "SettingsFileParams", "SettingsSetResult"),
    ("secrets/set", "SecretSetParams", "SecretSetResult"),
    ("secrets/remove", "SecretRemoveParams", "SecretSetResult"),
    ("signin/start", "SignInStartParams", "SignInStartResult"),
    ("signin/status", "SignInStatusParams", "SignInStatusResult"),
    ("signin/cancel", "SignInStatusParams", "Empty"),
    ("signin/out", "SignInStartParams", "Empty"),
    ("skills/install", "SkillInstallParams", "SkillInstallResult"),
    // 0.3.2 AT1 (ATTACH-STEER-IMAGES.md §12.3).
    ("attach/put", "AttachPutParams", "AttachPutResult"),
    ("attach/drop", "AttachDropParams", "Empty"),
    ("blob/get", "BlobGetParams", "BlobGetResult"),
    // 0.3.2 TM1 (TERMINAL-PANE.md §10.2).
    ("terminal/list", "Empty", "TerminalListResult"),
    ("terminal/open", "TerminalOpenParams", "TerminalResult"),
    (
        "terminal/attach",
        "TerminalAttachParams",
        "TerminalAttachResult",
    ),
    ("terminal/write", "TerminalWriteParams", "Empty"),
    ("terminal/resize", "TerminalResizeParams", "Empty"),
    ("terminal/ack", "TerminalAckParams", "Empty"),
    ("terminal/rename", "TerminalRenameParams", "TerminalResult"),
    ("terminal/close", "TerminalIdParams", "Empty"),
    // 0.3.2 B0 (V0.3.2-PART-B.md §2.3, §4): each behind its gate in `hae-host/src/gate.rs`.
    ("session/rename", "SessionRenameParams", "Empty"),
    ("session/queue_edit", "SessionQueueEditParams", "Empty"),
    ("team/export", "TeamExportParams", "TeamExportResult"),
    // 0.3.2 UP2 (UPDATE.md §7.1): the desktop app's connection only.
    ("update/start", "Empty", "UpdateStartResult"),
    // 0.3.2 SB0 (SIDEBAR.md §7.1): the engine with no project only.
    ("places/list", "Empty", "PlacesListResult"),
    ("places/edit", "PlacesEditParams", "Empty"),
    ("places/open", "PlacesOpenParams", "PlacesOpenResult"),
    ("places/found", "PlacesFoundParams", "Empty"),
    ("folders/list", "FoldersListParams", "FoldersListResult"),
    ("session/move", "SessionMoveParams", "Empty"),
];

/// The server's notifications: `(method, params type)`.
pub const NOTIFICATIONS: &[(&str, &str)] = &[
    ("session/event", "SessionEventParams"),
    ("session/resync", "ResyncParams"),
    ("session/closed", "ClosedParams"),
    ("host/sessions_changed", "Empty"),
    ("session/prompt", "SessionPromptParams"),
    ("session/queue_changed", "SessionQueueChangedParams"),
    ("settings/changed", "SettingsChangedParams"),
    // To the connection the terminal is attached to, no other.
    ("terminal/output", "TerminalOutputParams"),
    ("terminal/exit", "TerminalExitParams"),
    ("terminal/detached", "TerminalIdParams"),
    // To the connection that started the update.
    ("update/ended", "UpdateEndedParams"),
];

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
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
    /// 0.3.2: the desktop app's window, over the socket pair it made (`hae serve --app`): a
    /// person's front end, without a token.
    App,
    /// 0.3.2 (SIDEBAR.md §2.3): an engine behind `hae serve`, which checked the page's token and
    /// names its pairing; a person's front end, never the app's.
    Behind,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct InitializeResult {
    pub wire: u32,
    /// `PROTOCOL_VERSION` of the events.
    pub protocol: u32,
    pub server: PeerInfo,
    pub connection_id: String,
    pub transport: Transport,
    /// The token was accepted, or this is the desktop app; always false on stdio.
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
    /// 0.3.2 (SETTINGS-UI.md §8.1): the host answers `settings/*`. Absent or false: the page
    /// keeps the `/config set` path (an older host, or one whose verbs are still stubs).
    #[serde(default, skip_serializing_if = "is_false")]
    pub settings: bool,
    /// 0.3.2 ST3a (SETTINGS-UI.md §6.5, Q6): the weakenings logged since this page last kept
    /// them (`settings/seen`), oldest first, said once at the start. Absent: none, or stdio.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weakenings: Vec<SettingsLogEntry>,
    /// 0.3.2: the host takes attachments. Absent: an older host, or one whose methods are still
    /// stubs; the page hides the + button.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<AttachLimits>,
    /// 0.3.2: this connection may open terminals. Absent: an older host, `terminal.enabled: false`,
    /// a connection that is not a page a person drives, or a host that cannot keep the agent's
    /// commands away from a terminal. The page then shows no terminal anywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalInfo>,
    /// 0.3.2: the build of the web UI inside this `hae`, as `hae --version` prints it (12 hex).
    /// Settings › About compares the page's own with it. Absent: an older host, or stdio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_ui: Option<String>,
    /// 0.3.2 (UPDATE.md §7.1): what is known of a newer version. Absent: an older host, a program
    /// that is no release, a connection that is not a person's, or the check is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<UpdateInfo>,
    /// 0.3.2 (SIDEBAR.md §3): the home engine, whose chats have no folder; `project` is then an
    /// empty folder of Haecceity's own and is not shown. It alone answers `places/*`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_project: bool,
    /// 0.3.2 (SIDEBAR.md §6.3): the folder chooser of a page in a browser. Absent: the desktop app,
    /// stdio, an engine with a project, or an older host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<FoldersInfo>,
}

/// What the home engine tells a page in a browser about its folder chooser (SIDEBAR.md §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FoldersInfo {
    /// The name of the machine Haecceity runs on, through `visible()`.
    pub machine: String,
    /// False: `folders/list` answers `off`, and only a folder that has chats can be opened.
    pub browse: bool,
}

/// `places/list`: the projects of the sidebar and every chat of them (SIDEBAR.md §5.2, R27).
///
/// In this and the other `places/*` and `folders/list` types, a name or a path of the disk has the
/// disk's own characters, the home written `~`: the page sends it back as it came and shows it
/// through `visible()` (R22). A name that is not UTF-8 is not sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlacesListResult {
    /// The machine's name, through `visible()`.
    pub machine: String,
    /// The home folder as shown: `~`.
    pub home: String,
    /// In the order of the sidebar. A project taken off the list is not here, nor are its chats.
    pub projects: Vec<PlaceProject>,
    /// Newest first.
    pub chats: Vec<PlaceChat>,
    /// Folders with chats already that are not on the list, for the chooser.
    pub folders: Vec<PlaceFolder>,
}

/// One project of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlaceProject {
    /// Eight lowercase hex digits, given once.
    pub id: String,
    /// The folder's own name.
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub folded: bool,
    /// The folder is not there: its chats can be read, and none can be started.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
    /// What its map holds, when that is known without starting its engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<PlaceKnown>,
}

/// "9,412 things in this project: 812 files and 38 past sessions".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlaceKnown {
    pub nodes: u64,
    pub files: u64,
    pub sessions: u64,
}

/// All `places/list` says of a chat (R27): never a word of an answer, a tool or an attachment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlaceChat {
    pub id: String,
    /// The one the person set, else what they typed first; through `visible()` and cut as
    /// `session/list` cuts it. Absent: neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_ms: u64,
    pub created_ms: u64,
    /// The id of its project. Absent: a chat with no folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
}

/// A folder with chats already that is no project of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlaceFolder {
    pub name: String,
    pub path: String,
    pub chats: u32,
}

/// `places/edit`: it names no folder (R11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlacesEditParams {
    pub id: String,
    pub op: PlaceEdit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PlaceEdit {
    Up,
    Down,
    Fold,
    Unfold,
    /// Off the list; the entry, its folder and its chats are kept.
    Off,
    /// The undo of `Off`: where it was.
    Back,
}

/// `places/open`, a page in a browser only: the folder becomes a project of the list, on top.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlacesOpenParams {
    /// A `path` the host gave ([`FolderRow`], [`PlaceFolder`]); judged again whatever it is (R2).
    pub path: String,
    /// Kept off the list: the folder is for a chat that moves, and `session/move` puts it on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub off: bool,
}

/// The project's id; for a folder that is on the list already, the one it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlacesOpenResult {
    pub id: String,
}

/// `places/found`, a page in a browser only: where the folder of a gone project is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PlacesFoundParams {
    pub id: String,
    pub path: String,
}

/// `folders/list`: the folders of one folder, never a walk.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FoldersListParams {
    /// A `path` the host gave. Absent: the home. `/`: the machine, which is the home and its disks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Only the names that hold every word of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Names of folders and nothing else (R14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FoldersListResult {
    /// The machine's name, through `visible()`.
    pub machine: String,
    /// The folder shown.
    pub at: String,
    /// The home or the disk `at` lies in, where the crumbs start (`/` is one step above it); `/`
    /// when `at` is `/`.
    pub root: String,
    /// At most 200, sorted.
    pub names: Vec<FolderRow>,
    /// How many more fit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    /// The folder holds more entries than are read: `more` is then "many".
    #[serde(default, skip_serializing_if = "is_false")]
    pub many: bool,
    /// Why there is no list; `names` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<FoldersWhy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FolderRow {
    pub name: String,
    pub path: String,
    /// The id of the project of the list that it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FoldersWhy {
    /// The system does not allow a look into it.
    Refused,
    /// The time is over.
    Slow,
    Gone,
    /// `folders.browse: false`, or this server offers no terminal (R13).
    Off,
}

/// `session/move`: a chat with no folder goes to a project, once (SIDEBAR.md §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionMoveParams {
    pub session: String,
    /// The id of a project.
    pub to: String,
}

/// Where a chat went ([`Snapshot::moved`]); the session file keeps the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Moved {
    /// How many messages the chat had: the line "Moved to …" stands after them.
    pub after: u32,
    /// The project's name.
    pub name: String,
    /// The project's folder, the home written `~`; shown through `visible()`.
    pub path: String,
}

/// `data.reason` of the -32009 error a `places/*`, `folders/list` or `session/move` call, or the
/// `session/open` of a chat of another place, is refused with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PlacesRefusal {
    /// Not a page a person drives.
    NotAPerson,
    /// The desktop app's engine, a server that offers no terminal, or `folders.browse: false`.
    Off,
    /// The home folder or a folder above it.
    Home,
    /// A folder of keys, or one inside it.
    Keys,
    /// Haecceity's own folders, or a browser's.
    Protected,
    /// A path with a hidden part.
    Hidden,
    /// Not in the home or on a disk.
    Outside,
    /// Not there, said only of a folder that would have been allowed.
    Gone,
    /// A project of the list already.
    Listed,
    /// A chat runs or waits.
    Running,
    /// The chat is one of a project.
    NotLoose,
    TooMany,
    /// `session/open`: the chat is another place's (R26); `places/list` says whose.
    NotHere,
}

/// What this `hae` knows of a newer version, asked once a day and kept (UPDATE.md §7.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct UpdateInfo {
    /// A newer published version, three numbers. `None`: none is known, which is not "this is the
    /// newest one"; never an error.
    pub latest: Option<String>,
    /// `update/start` works here: the desktop app's connection. A browser's page says `hae update`.
    pub install: bool,
    /// The sentence of the first start was not said to this person yet; it counts as said now.
    pub tell: bool,
}

/// `update/start` (no params): the installer of this version runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct UpdateStartResult {
    pub version: String,
}

/// `update/ended`: how the update ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct UpdateEndedParams {
    /// The new program is in its place and answers its version.
    pub ok: bool,
    pub version: String,
    /// The installer's last lines, at most 20, through `visible()`.
    pub lines: Vec<String>,
}

/// `data.reason` of the -32009 error `update/start` is refused with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum UpdateRefusal {
    /// Not the desktop app's window: a browser, stdio, or a connection that is not a person's.
    NotAPerson,
    NotARelease,
    /// The program was already replaced under this engine.
    Restart,
    UpToDate,
    CouldNotCheck,
    /// Another program checks or installs.
    Running,
}

/// What the page needs to draw terminals (TERMINAL-PANE.md §10.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalInfo {
    pub scope: TerminalScope,
    /// Terminals open at once in this server.
    pub max: u32,
    /// The longest `terminal/write`, in bytes.
    pub max_write_bytes: u32,
    /// Output sent and not yet acknowledged (`terminal/ack`) before the host waits.
    pub window_bytes: u32,
    /// How long a terminal lives with no page showing it.
    pub keep_secs: u32,
    /// The start folder as shown to the person, through `visible()`.
    pub folder: String,
}

/// Whose shell it is: the person's, on this computer, or one inside the sandbox (0.4.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TerminalScope {
    Host,
    Sandbox,
}

/// One terminal of this pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalRow {
    /// Random, and not a credential: every call is gated.
    pub id: String,
    /// "Terminal 1", or the person's own name for it.
    pub name: String,
    /// The shell's file name: "zsh".
    pub shell: String,
    pub cols: u16,
    pub rows: u16,
    pub created_ms: u64,
    /// Showing in another connection of this pairing.
    #[serde(default, skip_serializing_if = "is_false")]
    pub elsewhere: bool,
    /// A program other than the shell is in the foreground.
    #[serde(default, skip_serializing_if = "is_false")]
    pub busy: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<TerminalExit>,
}

/// How a terminal ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalExit {
    pub reason: TerminalEnd,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TerminalEnd {
    /// The shell ended by itself or by a signal.
    Exited,
    /// The person closed it.
    Closed,
    /// No page showed it for `keep_secs`.
    Expired,
    /// The server is stopping.
    Stopping,
}

/// `data.reason` of the -32009 error a `terminal/*` call is refused with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TerminalRefusal {
    /// `terminal.enabled: false`, or the agent's commands cannot be kept away from a terminal.
    Off,
    /// The project's git settings would run a program: `data.names` (strings) says which. Ask the
    /// person, then `terminal/open` again with `folder`.
    AskFolder,
    /// Not a page a person drives.
    NotAPerson,
    Limit,
    /// No such terminal in this pairing (the same answer for another pairing's).
    Gone,
    TooBig,
    /// The terminal's input queue is full.
    Busy,
    /// The shell did not start; `message` is one of the host's fixed sentences.
    NotStarted,
}

/// `terminal/list`: this pairing's terminals, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalListResult {
    pub terminals: Vec<TerminalRow>,
}

/// `terminal/open`: starts the person's login shell and attaches the caller to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalOpenParams {
    pub cols: u16,
    pub rows: u16,
    /// The person's answer to `ask_folder`; absent: the project's folder, or that refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<TerminalFolder>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TerminalFolder {
    Project,
    Home,
}

/// The answer of `terminal/open` and `terminal/rename`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalResult {
    pub terminal: TerminalRow,
}

/// `terminal/attach`: the terminal shows here; another connection showing it gets
/// `terminal/detached`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalAttachParams {
    pub id: String,
    pub cols: u16,
    pub rows: u16,
}

/// A terminal's bytes are never logged (R10): the `Debug` of the three types that carry them says
/// their length only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalAttachResult {
    pub terminal: TerminalRow,
    /// Base64 of the output kept.
    pub replay: String,
    /// Older output was dropped.
    pub cut: bool,
}

impl std::fmt::Debug for TerminalAttachResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalAttachResult")
            .field("terminal", &self.terminal)
            .field("replay_len", &self.replay.len())
            .field("cut", &self.cut)
            .finish()
    }
}

/// `terminal/write`: what the person typed or pasted, at most `max_write_bytes`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalWriteParams {
    pub id: String,
    pub data: String,
}

impl std::fmt::Debug for TerminalWriteParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalWriteParams")
            .field("id", &self.id)
            .field("data_len", &self.data.len())
            .finish()
    }
}

/// `terminal/resize`: the host clamps to 2..=500 columns and 2..=300 rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalResizeParams {
    pub id: String,
    pub cols: u16,
    pub rows: u16,
}

/// `terminal/ack`: the page has drawn this many more bytes of output (before base64).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalAckParams {
    pub id: String,
    pub bytes: u64,
}

/// `terminal/rename`: the host cleans the name and cuts it at 40 characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalRenameParams {
    pub id: String,
    pub name: String,
}

/// `terminal/close` (closing one that is gone succeeds) and the notification `terminal/detached`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalIdParams {
    pub id: String,
}

/// `terminal/output`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalOutputParams {
    pub id: String,
    /// Base64 of at most 32,768 bytes.
    pub data: String,
}

impl std::fmt::Debug for TerminalOutputParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalOutputParams")
            .field("id", &self.id)
            .field("data_len", &self.data.len())
            .finish()
    }
}

/// `terminal/exit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TerminalExitParams {
    pub id: String,
    pub exit: TerminalExit,
}

/// What one message may carry (ATTACH-STEER-IMAGES.md §4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AttachLimits {
    pub max_attachments: u32,
    /// One upload's bytes, before base64.
    pub max_upload_bytes: u64,
    /// An uploaded text file's bytes; a longer one is attached by its path.
    pub max_text_bytes: u64,
    /// The long side, in pixels, the page scales a larger picture to.
    pub picture_side: u32,
    /// The picture kinds taken, as sniffed from the content.
    pub media_types: Vec<String>,
}

/// `attach/put`: a file or picture from the person's computer, as bytes. `name` is display text:
/// it opens nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AttachPutParams {
    pub slot: String,
    pub name: String,
    /// Base64.
    pub data: String,
}

/// `id` is what `AttachRef::Upload` names; absent when refused (`attached.refused` says why).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AttachPutResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub attached: Attached,
}

/// `attach/drop`: the person removed an upload not sent yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AttachDropParams {
    pub slot: String,
    pub id: String,
}

/// `blob/get`: a picture of the slot's own session, by its hash (64 lowercase hex).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct BlobGetParams {
    pub slot: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct BlobGetResult {
    /// Sniffed from the bytes when served, never taken from the stored reference.
    pub media_type: String,
    /// Base64.
    pub data: String,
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
    /// SA7c: the subagents the person can name (`/task @name`, `@name`); none on older hosts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<SubagentInfo>,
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
    /// 0.3.2: the last `McpOffers` of each server that offers something, by its name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub offers: BTreeMap<String, McpOffer>,
    /// 0.3.2: a chat that began with no folder and went to this project. Absent: it never moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<Moved>,
}

/// What one MCP server offers a person besides its tools (`AgentEvent::McpOffers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct McpOffer {
    #[serde(default)]
    pub prompts: Vec<McpPrompt>,
    #[serde(default)]
    pub resources: u32,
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
    /// 0.3.2: what the person attached, kind and name only at this point.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attached>,
    /// 0.3.2: sent as a steer. The intent: the engine's `Steered` event says it steered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub steer: bool,
}

/// `session/rename`: the title of any chat of this project, open or not; an empty one clears it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionRenameParams {
    pub id: String,
    pub title: String,
}

/// `session/queue_edit`: a person changes the text of a prompt that waits, or withdraws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionQueueEditParams {
    pub slot: String,
    /// The prompt's own `seq` (`SessionPromptParams.seq`, `PromptEcho.seq`).
    pub seq: u64,
    /// Absent: withdraw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `session/queue_changed`: a waiting prompt of the slot was changed, to every subscriber. The
/// page changes the row on this notice, never before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionQueueChangedParams {
    pub slot: String,
    /// This notice's number in the slot's `seq`, like an event's.
    pub seq: u64,
    /// The `seq` of the prompt it is about.
    pub prompt: u64,
    pub change: QueueChange,
    /// The new text of an edited prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `team/export`: the team's board as one page that loads nothing. The host writes no file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TeamExportParams {
    /// One repository's cards only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TeamExportResult {
    /// The file name the browser offers.
    pub name: String,
    pub html: String,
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

// ---- 0.3.2 ST0: settings (SETTINGS-UI.md §8, with the audit's [A1], [A7], [A8]) ----------------
//
// A setting is named by its segments (`path`, [A1]): a forge host and a model id hold dots.
// `key` beside it is the text shown in Details and in the log; the host never parses it.

/// `settings/get`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsGetParams {
    /// A slot: rows then carry `this_chat` where that chat started with another value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsGetResult {
    pub file: SettingsFile,
    /// One per key the config holds or the table names, entries of maps included, in the
    /// table's order.
    pub rows: Vec<SettingRow>,
    /// The maps a person can add an entry to, with the fields of an entry.
    pub maps: Vec<SettingMap>,
    /// Newest first, at most 20.
    pub recent: Vec<SettingsLogEntry>,
    /// Weakenings not yet acknowledged on this surface (§6.5, `settings/seen`).
    pub since: Vec<SettingsLogEntry>,
    /// The loader's warnings, escaped (§10.4).
    pub notes: Vec<String>,
    /// ST7b, ST7c: what a person signs in to: each server at an address, `github.com` and each of
    /// their forges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_ins: Vec<SignInTarget>,
}

/// The person's own settings file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsFile {
    pub state: SettingsFileState,
    /// The file as shown (`~/.config/hae/hae.jsonc`): for Details only.
    pub shown: String,
    pub rev: String,
    /// Where and why it does not load: a position and a fixed reason, never the file's text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// When the last-good copy was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_ms: Option<u64>,
}

/// §7.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingsFileState {
    Ok,
    Absent,
    Invalid,
    InvalidValue,
    Loose,
    Link,
    NotAFile,
    NoHome,
}

/// One setting as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingRow {
    /// The text shown in Details (`forge."git.example.com".allow_private`).
    pub key: String,
    /// The segments ([A1]): what a change names.
    pub path: Vec<String>,
    /// The table row it matched (`hooks.*.command`).
    pub pattern: String,
    pub kind: SettingKind,
    /// The class of a change that does not tighten; the host decides each change's own (R2).
    pub class: SettingClass,
    pub applies: Applies,
    /// The value in effect, redacted as `/config` data's `settings` rows.
    pub value: serde_json::Value,
    pub default: serde_json::Value,
    /// What the person's own file holds; absent: it holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mine: Option<serde_json::Value>,
    /// The hash of `mine` a change must carry.
    pub h: String,
    pub origin: SettingOrigin,
    /// The origin's file as shown: for Details only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_shown: Option<String>,
    pub project: ProjectMay,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub this_chat: Option<serde_json::Value>,
    /// ST7a: the names of a secret map (`value`) that have no value now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unset: Option<Vec<String>>,
    /// The audit's §4.1: `false` answers `never` with "Not in this page yet." and the row keeps
    /// today's text.
    pub page: bool,
    /// The fixed sentence of a `never` row, or of a row not in the page yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingClass {
    Direct,
    Confirmed,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Applies {
    Now,
    NextChat,
    NextStart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingOrigin {
    Default,
    User,
    McpList,
    Project,
    Imported,
    Plugin,
    HaeConfig,
    HaeConfigContent,
    CommandLine,
}

/// What a project layer may do with the key (§1, corrected by `[A6]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ProjectMay {
    /// Dropped with a warning.
    No,
    /// May only make it stricter (a list extends the person's, a switch only turns off).
    Restrict,
    Yes,
    /// Yes, but it waits in Review as project code.
    Trust,
}

/// What a `0` means for a number ([A9]): a page that compares numbers must not read it as the
/// smallest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingZero {
    NoLimit,
    Off,
}

/// The control a setting takes (§8.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SettingKind {
    Bool,
    Choice {
        values: Vec<String>,
    },
    Int {
        min: i64,
        max: i64,
        unit: SettingUnit,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zero: Option<SettingZero>,
    },
    Float {
        min: f64,
        max: f64,
    },
    Text {
        max: u32,
    },
    LongText {
        max: u32,
    },
    /// A `provider/model` reference; `nullable`: no value means the chat's model.
    Model {
        nullable: bool,
    },
    Models {
        max: u32,
    },
    Agent,
    List {
        max: u32,
        item_max: u32,
    },
    /// Name to text, number or true/false.
    Map {
        max: u32,
    },
    /// Names are shown; values are written through `secrets/set`, never read.
    SecretMap {
        max: u32,
    },
    /// A program and its arguments.
    Words {
        max: u32,
    },
    Path,
    /// Permission rules.
    Rules,
    /// A nested value this page does not edit (§12).
    Opaque,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingUnit {
    None,
    Ms,
    Seconds,
    Minutes,
    Days,
    Bytes,
    Kib,
    Mib,
    Gb,
    Tokens,
    Chars,
    Lines,
    Files,
    Nodes,
    Pages,
    Requests,
}

/// A map a person can add an entry to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingMap {
    /// The map's segments: `["hooks"]`, `["lsp", "servers"]`, `["web", "sources"]`.
    pub path: Vec<String>,
    /// The same, dotted, for Details.
    pub key: String,
    pub ids: Vec<String>,
    /// The fields of an entry: the last segment of each pattern, its kind, class, and whether
    /// a new entry needs it.
    pub fields: Vec<SettingField>,
    /// What an id may be.
    pub id: SettingIdKind,
    /// The class of adding an entry; removing one is decided by the host from the entry.
    pub add: SettingClass,
    pub page: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingField {
    pub name: String,
    pub kind: SettingKind,
    pub class: SettingClass,
    pub required: bool,
}

/// `Name`: `[A-Za-z0-9_-]{1,32}`; `Host`: a host name; `Model`: a model reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingIdKind {
    Name,
    Host,
    Model,
}

/// One line of the settings log (§6.5), as served.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsLogEntry {
    pub id: u64,
    pub at_ms: u64,
    pub surface: SettingsSurface,
    pub class: SettingClass,
    pub weakening: bool,
    pub changes: Vec<SettingsLogChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<u64>,
    /// Still undoable: every key holds this entry's new value, and no value was hidden.
    pub can_undo: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsLogChange {
    pub key: String,
    pub path: Vec<String>,
    /// `null`: the file held none.
    pub old: serde_json::Value,
    pub new: serde_json::Value,
    /// A secret (`{"set": true}`) or a scrubbed value: not what was written.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingsSurface {
    Web,
    Tui,
    Cli,
}

/// `settings/set`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsSetParams {
    /// 1 to 16; written together or not at all.
    pub changes: Vec<SettingChange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingChange {
    pub path: Vec<String>,
    /// Absent: remove the key from the person's file (back to the default, D6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    /// The `h` of the row the page was served.
    pub h: String,
}

/// Exactly one of `saved` and `confirm`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsSetResult {
    /// Written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<SettingsSaved>,
    /// Not written: show this and call `settings/confirm`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<SettingsConfirmation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsSaved {
    /// The log entry: `settings/undo` takes it.
    pub entry: u64,
    pub rev: String,
    /// The rows as they are now.
    pub rows: Vec<SettingRow>,
}

/// The host-drawn confirmation (D4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsConfirmation {
    /// 128 random bits, hex.
    pub id: String,
    /// SHA-256 of the view and the changes.
    pub hash: String,
    pub title: String,
    pub lines: Vec<SettingsConfirmLine>,
    /// What it means, from the table's fixed sentences.
    pub means: Vec<String>,
    pub weakening: bool,
    pub expires_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsConfirmLine {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    pub after: String,
    /// A command, an address, a path: drawn in mono.
    pub mono: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsConfirmParams {
    pub id: String,
    pub hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsUndoParams {
    pub entry: u64,
}

/// `settings/seen` ([A8]): "Keep it" for these weakenings, on this surface only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsSeenParams {
    pub entries: Vec<u64>,
}

/// `settings/file`: a way out of a file state of §7.4 that is not a key. `private` is the
/// mock's P7 (first step); `last_good` and `empty` are `[A13]`'s (second step, confirmed and
/// weakenings always).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsFileParams {
    pub fix: SettingsFileFix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingsFileFix {
    /// Make the file 0600 (state `loose`).
    Private,
    /// Use the last version that worked (state `invalid`).
    LastGood,
    /// Start with empty settings (state `invalid`).
    Empty,
}

/// `settings/changed`, to every other paired connection after a write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingsChangedParams {
    pub rev: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<u64>,
    /// The keys changed, as shown.
    pub keys: Vec<String>,
}

/// `data.reason` of a -32023 error (§8.3, §8.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SettingsRefusal {
    NotPaired,
    GetRequired,
    UnknownKey,
    Never,
    BadValue,
    Stale,
    FileInvalid,
    FileRefused,
    TooSoon,
    Expired,
    Changed,
    TooMany,
    NothingToUndo,
    /// The method exists in this wire but this host does not do it yet (a stub, ST0).
    NotYet,
}

/// `secrets/set` (ST7a): a value a server or a provider needs, kept in Haecceity's own secret
/// folder; the settings file holds only a reference. Its `Debug` never shows the secret (R5).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SecretSetParams {
    /// The map that holds it: `["mcp", "docs", "headers"]`.
    pub path: Vec<String>,
    /// The header's or variable's name.
    pub name: String,
    pub secret: String,
}

impl std::fmt::Debug for SecretSetParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretSetParams")
            .field("path", &self.path)
            .field("name", &self.name)
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SecretRemoveParams {
    pub path: Vec<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SecretSetResult {
    pub saved: bool,
    /// The log entry of the change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<u64>,
    /// `[A16]`: a name the server did not have is confirmed first (`settings/confirm`); the host
    /// keeps the value in memory until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<SettingsConfirmation>,
}

/// What a sign-in is for (ST7b, ST7c).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SignInWhat {
    Mcp,
    Forge,
}

/// One thing a person signs in to, and whether Haecceity holds a sign-in for it (never the sign-in).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SignInTarget {
    pub what: SignInWhat,
    pub id: String,
    pub held: SignInHeld,
    /// Why it is not signed in to from the page, in the host's words; absent: `signin/start` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SignInHeld {
    None,
    SignedIn,
    /// There is one and it is of no use any more: sign in again.
    Again,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SignInStartParams {
    pub what: SignInWhat,
    /// The server's name or the forge's host.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SignInStartResult {
    /// The flow, for `signin/status` and `signin/cancel`.
    pub flow: String,
    /// The address the page opens in a new tab on the person's click. Absent: there is none, and
    /// `signin/status` says why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// `open` as shown before the click: its scheme, host and path, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The host of `open`, when it is not the server's or the forge's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<String>,
    /// The host the sign-in's code goes to and the token comes from, when it is neither that of
    /// `open` nor the server's (T92-001).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver: Option<String>,
    /// A device flow's code the person types there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub expires_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SignInStatusParams {
    pub flow: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SignInStatusResult {
    pub state: SignInState,
    /// A fixed sentence when it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SignInState {
    Waiting,
    Done,
    Failed,
    Cancelled,
}

/// `skills/install` (ST7d): without `hash`, the plan; with the plan's `hash`, the install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SkillInstallParams {
    /// A name or an address.
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SkillInstallResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<SkillInstallPlan>,
    /// Installed: the skill's name. It then waits in Review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SkillInstallPlan {
    pub hash: String,
    pub name: String,
    /// Where it comes from, as shown.
    pub from: String,
    pub files: Vec<String>,
    /// What the scan found, as fixed sentences.
    pub findings: Vec<String>,
    /// Refused as dangerous: no install takes this plan.
    pub refused: bool,
}
