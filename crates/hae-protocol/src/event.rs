//! The channel protocol between `hae-core` (engine) and front ends (`hae-tui`, headless run).
//!
//! Core → UI: [`AgentEvent`] on a `tokio::sync::mpsc` channel. UI → core: [`Op`].
//! Both are serde-serialisable so the headless mode can print them as JSON lines.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::ReplyFormat;
use crate::{
    Attached, PermissionMode, PermissionReply, PermissionRequest, Todo, ToolCall, TrustDecision,
    TrustItem, TrustKind, Usage, Verdict,
};

/// Version of the event protocol: the JSON form of [`AgentEvent`] (with [`ReminderKind`],
/// [`TurnEnd`], [`McpStatus`], [`Verdict`] and the types they carry) that `hae run --format json` prints.
/// Sent as `protocol_version` in [`AgentEvent::SessionStarted`], the first event of a stream.
///
/// One version per release (scope rule c): within a release, a new variant or an optional field
/// is additive under that release's version (0.3.0 is 5: CM6's session ops, MC3's `McpRestart`,
/// UI9's `ModeChanged`, KC0b's `KnowledgeUpdated` and `KnowledgeRebuild`, TK0's `TeamUpdated`,
/// `CardProposed`, `TeamSync` and `CardLink`, RETR's `KnowledgeAttached`; 0.3.2: AT1's `Attached`, `Steered` and `Op::Steer`, RW1's `SessionLoaded.went_back`,
/// B0's `QueueChanged`, `McpOffers` and `Op::ChangeQueued`), and every reader ignores an unknown `type`; a removal, a rename or a
/// new required field bumps it, at most once per release. The generated
/// `schema/wire-v1.schema.json` pins the shape (`x-protocol` is this number);
/// `tests/wire_contract.rs` and `tests/serde_contract.rs` fail until it is regenerated.
pub const PROTOCOL_VERSION: u32 = 5;

/// Everything a front end needs to render a session. Events of one turn arrive in order:
/// `TurnStarted`, then per step `StepStarted`, deltas, tool events, `UsageUpdated`, and finally
/// exactly one `TurnFinished`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    /// Engine ready (new or resumed session). Always the first event.
    SessionStarted {
        /// [`PROTOCOL_VERSION`] of the sender; 0 when read from a stream that predates it.
        #[serde(default)]
        protocol_version: u32,
        session_id: String,
        agent: String,
        model: String,
        /// The session's thinking switch (it may start off: resumed, or set by config).
        #[serde(default)]
        thinking: bool,
        /// The picker budget the next request carries: the session's, when the effective model
        /// lists it in `verified_budgets`; else `None` (`high`). A configured `models.<id>` budget is not reported.
        #[serde(default)]
        reasoning_budget: Option<u32>,
    },
    /// Active agent, model or thinking switch changed (after an `Op::Set*`).
    SettingsChanged {
        agent: String,
        model: String,
        thinking: bool,
        /// As in `SessionStarted`.
        #[serde(default)]
        reasoning_budget: Option<u32>,
    },
    /// A user input was accepted and the loop started.
    TurnStarted,
    /// One LLM request begins (1-based within the turn).
    StepStarted {
        step: u32,
    },
    /// Streaming thinking text (`reasoning_content`); render dim/collapsible.
    ReasoningDelta {
        text: String,
    },
    /// Streaming answer text (markdown).
    TextDelta {
        text: String,
    },
    /// The model requested a tool call; execution is about to start (after permission checks).
    ToolCallStarted {
        call: ToolCall,
    },
    /// Tool finished. `output` is what the model receives (already truncated).
    ToolCallFinished {
        call_id: String,
        title: String,
        output: String,
        is_error: bool,
        /// `ToolOutput.metadata` (e.g. `{"diff": ...}` from `edit`/`write`), for display only;
        /// `null` on errors.
        #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
        metadata: serde_json::Value,
    },
    /// Show the permission dialog; answer with `Op::PermissionReply`.
    PermissionRequested {
        request: PermissionRequest,
    },
    /// A pending request was resolved (by the user, by an `always` rule, or by cascade reject);
    /// close its dialog.
    PermissionResolved {
        request_id: String,
        reply: PermissionReply,
    },
    /// Provider call failed with a retryable error; next attempt after `delay_ms`.
    Retrying {
        attempt: u32,
        delay_ms: u64,
        message: String,
    },
    /// Usage of the last step and the model's context window, for the status line.
    UsageUpdated {
        usage: Usage,
        context_window: u64,
    },
    /// The session todo list changed.
    TodosUpdated {
        todos: Vec<Todo>,
    },
    CompactionStarted {
        auto: bool,
    },
    CompactionFinished,
    McpStatusChanged {
        server: String,
        status: McpStatus,
    },
    /// A trust item (project-supplied code) is pending: it does not run until the user approves
    /// this definition (docs/design/TRUST-WITHOUT-CODE.md §4.1). Sent again when its hash changes.
    TrustPending {
        /// `{env:}` values read from the environment are shown as `{env:NAME}`; header values
        /// are only in `headers_hash`.
        item: Box<TrustItem>,
        /// The definition hash the approval binds to: `Op::TrustDecide` must carry it.
        hash: String,
        /// The fields or files changed since a remembered or session approval, if one exists.
        changed: Vec<String>,
        /// The command fetches its code or names a file that was not checked: updates are not
        /// bound by the hash.
        content_not_bound: bool,
        /// The item as today's trust dialog shows it (`project_code`/`mcp_project_server`,
        /// patterns and metadata); id `trust:<kind>:<id>`. Never answered with `PermissionReply`.
        request: Box<PermissionRequest>,
    },
    /// Every trust item the session knows and where it stands, sent whenever one changes: the
    /// `/trust` screen's data (TR3). Items a rule denies are not listed.
    TrustState {
        items: Vec<crate::TrustEntry>,
    },
    /// A trust decision took effect (after `Op::TrustDecide`).
    TrustResolved {
        kind: TrustKind,
        id: String,
        decision: TrustDecision,
    },
    /// Non-fatal problem worth showing (toast).
    Error {
        message: String,
    },
    /// The engine sent the model a reminder, or appended a note to a tool result.
    Reminder {
        kind: ReminderKind,
    },
    /// The turn's evidence verdict, right before `TurnFinished { Completed | MaxSteps }`; a
    /// child's is wrapped in `Subagent`.
    TurnVerdict {
        verdict: Verdict,
    },
    /// The turn is over; the engine waits for the next `Op`.
    TurnFinished {
        reason: TurnEnd,
    },
    /// An event of a subagent session started by the `task` call `parent_call_id`. Permission
    /// events of subagents are not wrapped (they carry their own `session_id`).
    Subagent {
        parent_call_id: String,
        session_id: String,
        agent: String,
        /// Only on the child's first event (its `TurnStarted`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<crate::ChildStart>,
        event: Box<AgentEvent>,
    },
    /// A configured hook ran (also when it exited 0).
    HookFinished {
        /// The hook's id (`hooks.<id>`).
        id: String,
        /// `session_start`, `pre_tool`, `post_tool` or `turn_end`.
        event: String,
        /// The call a `pre_tool`/`post_tool` hook ran for.
        tool_call_id: Option<String>,
        /// `None` when it timed out, was killed or could not be spawned.
        exit_code: Option<i32>,
        duration_ms: u64,
        /// `proceed`, `block`, `continue`, `failed` or `timeout`.
        outcome: String,
    },
    /// The answer to one `Op::Command` (protocol 5): exactly one per op, also for an unknown name
    /// (`is_error`). Not part of a turn.
    CommandReply {
        /// The command's name as the registry knows it (an alias is reported by its command).
        name: String,
        #[serde(default)]
        format: ReplyFormat,
        text: String,
        #[serde(default)]
        is_error: bool,
        /// Structured form of `text` for a UI to render its own way; `null` when there is none.
        #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
        data: serde_json::Value,
    },
    /// The engine switched to another session (`Op::NewSession`, `Op::LoadSession`; CM6): a front
    /// end drops the transcript it shows and shows `messages` (empty for a new session). A
    /// `SessionStarted` with the session's settings follows.
    SessionLoaded {
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default)]
        messages: Vec<crate::Message>,
        /// The same chat after the person went back, or brought turns back (0.3.2). A front end
        /// replaces the transcript as for any `SessionLoaded` and says what happened.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        went_back: Option<crate::WentBack>,
    },
    /// The engine's permission mode changed (UI9, additive under protocol 5): `Op::SetMode`,
    /// `/mode`, `/plan`, a plan approval, `/agent plan`. Not sent for the start mode, which the
    /// front end chose. Not part of a turn.
    ModeChanged {
        mode: PermissionMode,
    },
    /// The knowledge core changed (docs/design/KNOWLEDGE-CORE.md §5.6, additive under protocol 5):
    /// after a build, a batch or a model pass. Not part of a turn.
    KnowledgeUpdated {
        nodes: u64,
        edges: u64,
        model_nodes: u64,
        building: bool,
        rejected_items: u64,
        /// The nodes a session's re-extraction or model pass just added (UID-W4, additive under
        /// protocol 5; at most 50, absent after a build): what the page marks as new.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        added: Option<Vec<KnowledgeRef>>,
        /// `knowledge.max_nodes` is reached: later nodes of a build are not stored (additive under
        /// protocol 5; absent when false).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        capped: bool,
    },
    /// RETR (additive under protocol 5): the engine attached `hits` entries of the project's
    /// knowledge map to the user message that starts this turn, right after `TurnStarted`;
    /// `paths` are the files they name (cleaned, at most 5). Front ends may show one quiet line or
    /// ignore it.
    KnowledgeAttached {
        hits: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
    },
    /// What became of each attachment of the message that started this turn or steered it, in
    /// order; right after `TurnStarted` or `Steered` (0.3.2, additive under protocol 5). No
    /// picture data.
    Attached {
        attachments: Vec<Attached>,
    },
    /// The person redirected the running turn; `cancelled` calls were cut (0.3.2, additive under
    /// protocol 5). The turn goes on.
    Steered {
        text: String,
        cancelled: u32,
    },
    /// The answer to one `Op::ChangeQueued` (0.3.2, additive under protocol 5): what became of the
    /// waiting prompt `nth`. `text` is the new text of an edited one. Sent before the prompt's own
    /// `TurnStarted`. Not part of a turn.
    QueueChanged {
        nth: u64,
        change: QueueChange,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// What a connected MCP server offers a person besides its tools (0.3.2, additive under protocol
    /// 5): its prompts, each run as `/server:prompt`, and how many resources it lists. It replaces
    /// what the server offered before. The server's text, escaped and cut by the engine; shown as
    /// text.
    McpOffers {
        server: String,
        #[serde(default)]
        prompts: Vec<McpPrompt>,
        #[serde(default)]
        resources: u32,
    },
    /// The team store changed (sync, publish, pin, directive): counts and what is new for this
    /// person (docs/design/KNOWLEDGE-CORE-2.md §10.4, additive under protocol 5). Not part of a
    /// turn.
    TeamUpdated {
        syncing: bool,
        directives: u64,
        new_directives: u64,
        cards: u64,
        withheld: u64,
        pending_publish: bool,
    },
    /// A proposer question for this session (§6.3), answered by `Op::CardLink` with the same
    /// `request_id`. `card` is a card key; `title` is forge text (shown as text); `share` is the
    /// proposal's share of the score, `reasons` at most 4 lines.
    CardProposed {
        request_id: String,
        card: String,
        title: String,
        share: f32,
        reasons: Vec<String>,
    },
}

/// What became of a waiting prompt a person changed (`AgentEvent::QueueChanged`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QueueChange {
    /// It keeps its place and its attachments and starts with the new text.
    Edited,
    /// It never starts.
    Withdrawn,
    /// It had already started: nothing changed.
    Started,
}

/// One prompt of an MCP server (`AgentEvent::McpOffers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct McpPrompt {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<McpPromptArg>,
}

/// One declared argument of an [`McpPrompt`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct McpPromptArg {
    pub name: String,
    #[serde(default)]
    pub required: bool,
}

/// A knowledge node as `KnowledgeUpdated.added` names it: its key (what `/knowledge open` takes),
/// kind, label (project or model text: shown as text), origin (`det`, `model`, `user`) and the
/// session that added it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct KnowledgeRef {
    pub key: String,
    pub kind: String,
    pub label: String,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// Why the engine reminded the model (`AgentEvent::Reminder`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ReminderKind {
    /// The tool-less answer had no text.
    EmptyAnswer,
    /// The tool-less answer wrote a tool call as text (`<execute_…>`, `<tool_call>`, `<function=…>`).
    Markup,
    /// The tool-less answer announced a next step ("Let me read the file.").
    AnnouncedIntent,
    /// The tool-less answer came right after a failed tool call or non-zero command exit.
    FailedCommand,
    /// The tool-less answer, or the reasoning of an empty one, was mostly non-word characters or
    /// mixed three or more scripts.
    Degenerate,
    /// Five applied edit/write calls with no bash call since; noted on the fifth result.
    VerifyEdits,
    /// Three consecutive calls of one tool failed with the same error despite different arguments.
    RepeatedError,
    /// The reply was cut off at the output limit; the model is asked to continue (T21-003).
    CutOff,
    /// A hook blocked a call, appended to a result or continued the turn (exit 2).
    Hook,
    /// The turn's verdict was `unchecked` or `failing` and no declared check ran
    /// (`verify.remind`).
    Verdict,
    /// A `grep`, `glob` or `list` looked for a name the knowledge map holds before any
    /// `knowledge` call this turn; noted on that result (`knowledge.hint`).
    KnowledgeHint,
}

/// Why a turn ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TurnEnd {
    /// Model replied with text and no tool calls.
    Completed,
    /// `Op::Interrupt`.
    Interrupted,
    /// User rejected a permission without feedback.
    PermissionRejected,
    /// Agent step limit hit; the final step ran with tools disabled.
    MaxSteps,
    /// Unrecoverable error (retries exhausted, auth failure, overflow after compaction...).
    Failed { message: String },
}

/// Connection state of one MCP server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum McpStatus {
    /// A project server not approved for its current definition: no process, no connection.
    Pending,
    Connecting,
    Connected {
        tool_count: usize,
    },
    Disabled,
    /// Could not start, or stopped. `error` is one line, already escaped with [`crate::visible`]:
    /// the server name, what went wrong and what to do. `stderr` is the last lines a local server
    /// wrote (escaped, capped by `hae-mcp`); it is for the user and is never sent to the model.
    Failed {
        error: String,
        /// Absent in streams written before MC1: `other`.
        #[serde(default)]
        cause: McpFailure,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        stderr: Vec<String>,
    },
    /// The server refused with 401/403 and no `Authorization` header is configured: it needs a
    /// sign-in (MC6). `error` is escaped like `Failed`'s.
    NeedsAuth {
        error: String,
    },
}

/// Why an MCP server is [`McpStatus::Failed`] (RS4 §5.5), so a front end can pick the fix line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum McpFailure {
    /// The command was not found or could not be run.
    NotFound,
    /// The process exited (at start or later).
    Exited,
    /// No answer within the startup (or list) timeout.
    Timeout,
    /// 401/403 while an `Authorization` header is configured: the header was rejected.
    Unauthorized,
    /// DNS, connection refused, TLS.
    Network,
    /// The configuration cannot be used (empty command, bad header).
    Config,
    /// A `required: true` server is not connected.
    Required,
    /// Anything else (protocol errors, unexpected answers).
    #[default]
    Other,
}

/// One attachment as a front end names it (0.3.2, docs/design/ATTACH-STEER-IMAGES.md §12.2). A
/// path always names a file on the machine the engine runs on; what comes from a browser is
/// bytes (`attach/put`), never a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum AttachRef {
    /// A file or a folder, as typed: relative to the working folder, or absolute.
    Path {
        path: String,
    },
    Url {
        url: String,
    },
    /// An id `attach/put` gave this slot.
    Upload {
        id: String,
    },
}

/// Commands from a front end to the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Op {
    /// Submit a prompt (raw text; `@file` references are expanded by core).
    UserInput {
        text: String,
        /// 0.3.2: what the person attached, resolved by core before the first request.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachRef>,
    },
    /// Run a built-in command the engine answers (`Run::Engine` in the registry, protocol 5);
    /// the engine replies with one `AgentEvent::CommandReply`.
    Command {
        name: String,
        #[serde(default)]
        args: String,
    },
    /// Run a custom command (`/name args`), or a built-in that becomes a turn (`/learn`).
    RunCommand {
        name: String,
        arguments: String,
        /// 0.3.2: as `UserInput`'s, for a typed `/name` with attachments.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachRef>,
    },
    /// Redirect the running turn (0.3.2, additive under protocol 5): cut the running step, then
    /// continue the same turn with this message. With no turn running: a `UserInput`.
    Steer {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachRef>,
    },
    /// Change or withdraw a prompt that waits for the running turn (0.3.2, additive under protocol
    /// 5). `nth` counts the `UserInput`s sent to this engine, from 1; `text: None` withdraws. A
    /// person's act, answered by `QueueChanged`; refused with an `Error` elsewhere, and for a text
    /// with nothing in it.
    ChangeQueued {
        nth: u64,
        #[serde(default)]
        text: Option<String>,
    },
    /// Cancel the running turn (Esc).
    Interrupt,
    PermissionReply {
        request_id: String,
        reply: PermissionReply,
    },
    /// Change the permission mode; applies to the next permission decision, even mid-turn.
    /// With `approve`, also answer that pending `exit_plan` request `Once` (the plan dialog);
    /// the op is refused when no such request is pending. `Yolo` is refused unless the engine
    /// was started with it allowed.
    SetMode {
        mode: PermissionMode,
        #[serde(default)]
        approve: Option<String>,
    },
    /// Summarise the history now (`/compact`).
    Compact,
    SetAgent {
        name: String,
    },
    SetModel {
        model: String,
        /// `Some`: set the thinking switch and `reasoning_budget` as given (`None` budget is
        /// `high`, no cap); `None` (`/model <id>`): leave both alone.
        #[serde(default)]
        thinking: Option<bool>,
        #[serde(default)]
        reasoning_budget: Option<u32>,
    },
    /// Toggle `chat_template_kwargs.enable_thinking` for the session.
    SetThinking {
        enabled: bool,
    },
    /// The user's decision on a trust item at a trust screen. `hash` is the one the screen
    /// showed (`TrustPending.hash`): the engine recomputes it from the live definition and the
    /// files now and refuses a mismatch. Only a front end with a person at it sends this.
    TrustDecide {
        kind: TrustKind,
        id: String,
        hash: String,
        decision: TrustDecision,
    },
    /// Persist the session and stop the engine task.
    Shutdown,
    /// `/mcp reconnect|enable|disable` (MC3): reconnect a running server now (`enabled: None`),
    /// or turn it on or off and remember that for this project (never in the user's config). Only
    /// a server the engine already started (a project one only after its approval) is touched;
    /// any other is refused with an `Error` event.
    McpRestart {
        server: String,
        #[serde(default)]
        enabled: Option<bool>,
    },
    /// Save the session and start a new, empty one in the same engine (`/new`; CM6). Answered by
    /// `SessionLoaded` and `SessionStarted`.
    NewSession,
    /// Save the session and continue the saved session `id` in the same engine (`/resume`,
    /// `/branch`; CM6). An unknown id is an `Error` and changes nothing.
    LoadSession {
        id: String,
    },
    /// Set the session's title (`/rename`; CM6); an empty title clears it.
    SetTitle {
        title: String,
    },
    /// `/compact <focus>`: summarise the history now, keeping what `focus` names (CM6).
    CompactFocus {
        focus: String,
    },
    /// `/knowledge rebuild [--all]` (docs/design/KNOWLEDGE-CORE.md §5.6, additive under protocol
    /// 5): drop and rebuild the deterministic graph (`all`: also model-made nodes). Refused with an
    /// `Error` event while the engine runs without a knowledge store.
    KnowledgeRebuild {
        #[serde(default)]
        all: bool,
    },
    /// `/team sync` (KNOWLEDGE-CORE-2.md §10.4, additive under protocol 5): fetch, verify and
    /// apply the team repository in the background. Refused with an `Error` event while no team
    /// is configured.
    TeamSync {},
    /// `/card <n>`, the proposer answer, a pin: `card` is a key; `confirmed` is false for
    /// "later"; `confirmed` with no `card` is "no card" (the question's `n`, TKL). `request_id`
    /// is the `CardProposed` it answers, `None` for a typed `/card`.
    CardLink {
        #[serde(default)]
        request_id: Option<String>,
        #[serde(default)]
        card: Option<String>,
        confirmed: bool,
    },
    /// TK6 (KNOWLEDGE-CORE-2.md §5.3, audit F6; additive under protocol 5): the person left this
    /// chat (the last web tab switched away or detached): the session ends for the team, so its
    /// work record is built. Sent by the host, not typed; the engine keeps running. Ignored
    /// without a team or a turn.
    SessionLeft {},
    /// `/skills reload` (HAE-SCOPE SK5, additive under protocol 5): load the skill folders again
    /// so this session sees a skill installed, removed or edited since it started. Answered like
    /// `Op::Command { name: "skills", args: "reload" }`, by one `CommandReply` named `skills`, and
    /// refused the same way under a session's mark. It approves nothing: an installed skill that
    /// is not approved stays pending (`TrustPending`).
    ReloadSkills {},
}
