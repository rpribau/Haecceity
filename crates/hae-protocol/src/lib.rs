//! Shared vocabulary of Haecceity.
//!
//! This crate holds the types that cross crate boundaries (provider ⇄ core ⇄ tools ⇄ TUI).
//! It contains **no business logic** and depends only on serde/serde_json/schemars (and
//! unicode-general-category for [`visible`], the display rule for untrusted text that every
//! front end and `hae-mcp` share), so every other crate can depend on it without cycles. Changing a public item here is a contract
//! change and needs coordinator sign-off (see `docs/ARCHITECTURE.md`).

pub mod catalog;
pub mod commands;
mod event;
mod message;
pub mod page;
mod permission;
mod rewind;
pub mod text;
mod trust;
mod verdict;
pub mod wire;

pub use catalog::{AgentInfo, CommandSource, ModelChoice, SessionSummary, SubagentInfo};
pub use event::{
    AgentEvent, AttachRef, KnowledgeRef, McpFailure, McpPrompt, McpPromptArg, McpStatus, Op,
    PROTOCOL_VERSION, QueueChange, ReminderKind, TurnEnd,
};
pub use message::{
    AttachKind, Attached, FinishReason, Message, Picture, Todo, TodoPriority, TodoStatus, ToolCall,
    ToolDefinition, Usage,
};
pub use permission::{
    ChildRef, ChildStart, PermissionAction, PermissionMode, PermissionReply, PermissionRequest,
    PermissionRule, Ruleset, WEBFETCH_UNSEEN, keys,
};
pub use rewind::{
    BackHow, Draft, FileBack, FileLeft, LeftWhy, OutsideCalls, RecordState, RedoInfo, RewindList,
    RewindPlan, RewindTurn, RewindWhat, SeenChanged, WentBack,
};
pub use text::visible;

/// Set to `1` on every process a session starts (`bash` and its children, hooks, custom
/// commands' shells, MCP and LSP servers; T49-014): the `hae` CLI refuses its verbs that
/// read other projects or act for the person (`knowledge find --all`, `knowledge me`,
/// `knowledge forget --yes`, `team publish --yes`) when it sees it. A `bash` command the person
/// approved through the forced ask for exactly those verbs runs without it.
pub const UNDER_SESSION: &str = "HAE_UNDER_SESSION";
pub use trust::{
    McpLimits, McpOAuthTrust, McpTrust, TrustDecision, TrustDefinition, TrustEntry, TrustItem,
    TrustKind, TrustStatus,
};
pub use verdict::{CallClass, CallRef, CheckRef, Evidence, ExitStatus, Flag, Gap, Verdict};
