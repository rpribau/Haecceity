//! Permission vocabulary shared by config (rules), tools (requests), core (evaluation) and
//! the TUI (dialog). Semantics follow OpenCode V1: ordered rules, **last match wins**, no
//! match means [`PermissionAction::Ask`].

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Permission keys used by built-in tools. MCP tools use their full `<server>_<tool>` name.
pub mod keys {
    pub const READ: &str = "read";
    /// Covers `edit` and `write`.
    pub const EDIT: &str = "edit";
    pub const BASH: &str = "bash";
    pub const GLOB: &str = "glob";
    pub const GREP: &str = "grep";
    pub const LIST: &str = "list";
    pub const TODOWRITE: &str = "todowrite";
    pub const WEBFETCH: &str = "webfetch";
    /// The `web_search` tool (docs/design/WEB-ENGINE.md §4.1): pattern = the query, metadata
    /// `{query, hosts}` (the hosts the plan may contact). One ask covers the call's source
    /// requests and page reads.
    pub const WEB_SEARCH: &str = "web_search";
    /// Any path outside the project root; pattern is `<parent dir>/*`.
    pub const EXTERNAL_DIRECTORY: &str = "external_directory";
    /// Three identical consecutive tool calls; pattern is the tool name.
    pub const DOOM_LOOP: &str = "doom_loop";
    /// Starting an MCP server defined by a *project* config file; pattern is the server name.
    pub const MCP_PROJECT_SERVER: &str = "mcp_project_server";
    /// Running code a *project* config layer defines (today a project command's `` !`cmd` ``);
    /// pattern is the shell command. Like [`MCP_PROJECT_SERVER`], decided only by rules from
    /// non-project layers and the user's answer.
    pub const PROJECT_CODE: &str = "project_code";
    /// Delegating to a subagent through the `task` tool; pattern is the agent name.
    pub const TASK: &str = "task";
    /// Whether a call's name is the `task` tool. The registry resolves names without case, so
    /// the model's spelling (`Task`) is never compared exactly (T70-001).
    pub fn is_task(name: &str) -> bool {
        name.eq_ignore_ascii_case(TASK)
    }
    /// Loading a skill through the `skill` tool; pattern is the skill name.
    pub const SKILL: &str = "skill";
    /// Presenting a plan in plan mode through the `exit_plan` tool; pattern `*`, metadata
    /// `{plan}`. Always asks: no rule allows it and "always" is never offered.
    pub const EXIT_PLAN: &str = "exit_plan";
    /// Asking the user a question in plan mode through the `ask_user` tool; pattern `*`,
    /// metadata `{question, options}`. Always asks; the answer is `Reject { feedback }`.
    pub const ASK_USER: &str = "ask_user";
    /// An `edit`/`write` of a file an approved trust item runs (TRUST-WITHOUT-CODE §4.5); pattern
    /// is the canonical path, metadata `{kind: "edit", file, items, message}`. Always asks (yolo
    /// too), never offers "always"; allowing it un-approves the items.
    pub const BOUND_FILE: &str = "bound_file";
    /// An `edit`/`write`, or a `bash` command that is not provably read-only, naming a path in
    /// Haecceity's memory folder (`<data_dir>/memory/`, AG3): text there reaches every later
    /// session's prompt without `/memory approve`. Patterns are the paths named. Always asks
    /// (yolo too), never offers "always", no rule lifts it; a deny rule still denies.
    pub const MEMORY_FILE: &str = "memory_file";
    /// The `knowledge` tool (docs/design/KNOWLEDGE-CORE.md §5.6): a read of the project's
    /// knowledge map; allowed by the mode rules wherever `read` is.
    pub const KNOWLEDGE: &str = "knowledge";
    /// An `edit`/`write`, or a `bash` command that is not provably read-only, naming a path in
    /// the knowledge store folder (`<data_dir>/knowledge/`, §8.4): every later session reads it.
    /// Like [`MEMORY_FILE`]: always asks (yolo too), never offers "always", no rule lifts it, a
    /// deny rule still denies, and nobody approves it unattended (`--auto`, headless).
    pub const KNOWLEDGE_FILE: &str = "knowledge_file";
    /// An `edit`/`write`, or a `bash` command that is not provably read-only, naming a path in
    /// the team folder (`<data_dir>/team/`: the team clone and store; docs/design/
    /// KNOWLEDGE-CORE-2.md §10.4, T15). Like [`KNOWLEDGE_FILE`]: always asks (yolo too), never
    /// offers "always", no rule lifts it, a deny rule still denies, and nobody approves it
    /// unattended. There is no `forge_write` (audit F16).
    pub const TEAM_FILE: &str = "team_file";
    /// Saving a prompt snippet the agent proposes through the `snippet` tool (0.3.2,
    /// docs/design/ATTACH-STEER-IMAGES.md §8.3); pattern is the snippet's name, metadata the
    /// whole text. Always asks (yolo too), never offers "always".
    pub const SNIPPET: &str = "snippet";
    /// Sending an MCP server's prompt as the person's message (0.3.2, docs/design/V0.3.2-PART-B.md
    /// §5.2); pattern `<server>:<prompt>`, metadata `{server, prompt, typed, text}`, `text` whole as
    /// it is sent. Always asks (yolo too), never offers "always". No `_` in it, so no tool of a
    /// server (`<server>_<tool>`) can have its name.
    pub const SERVER_PROMPT: &str = "server-prompt";
}

/// The URL provenance guard's ask marker (WEB-ENGINE.md S13): added to the patterns of a `webfetch`
/// ask for a URL the engine has not shown in this session that could carry data out (a query
/// string, a fragment with `=`, a path over 200 characters, a host label of 24+ characters or more
/// than 4 labels), and of a `web_search` ask whose `site` has such a host. A forced ask in every
/// mode but yolo; `--auto` refuses it with feedback. Not a key: it is a pattern, like the `bash`
/// check's markers.
pub const WEBFETCH_UNSEEN: &str = "<a URL the web engine has not shown in this session>";

/// How much the session asks before tool calls (docs/design/V0.2.1.md §B2). A front end sets it
/// with [`crate::Op::SetMode`]; it is never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    /// Reads run; edits, shell, web and MCP tools ask.
    Manual,
    /// As manual, but file edits inside the project run without asking.
    AcceptEdits,
    /// Read-only; the model presents a plan with `exit_plan`.
    Plan,
    /// Everything runs except hae's guard asks and the user's own `ask` rules.
    Auto,
    /// Asks nothing except trust, doom-loop and config-file asks; only with `hae --yolo`.
    Yolo,
}

impl PermissionMode {
    /// The serialized name (`accept-edits`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AcceptEdits => "accept-edits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::Yolo => "yolo",
        }
    }
}

/// What to do when a rule matches. Ordered by strictness: `Allow < Ask < Deny`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PermissionAction {
    Allow,
    Ask,
    Deny,
}

/// One rule: `permission` and `pattern` are wildcards (`*`, `?`; a trailing ` *` also matches
/// the bare command, so `git *` matches `git`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PermissionRule {
    pub permission: String,
    pub pattern: String,
    pub action: PermissionAction,
}

/// Ordered rule list. Order is significant: the last matching rule wins.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(transparent)]
pub struct Ruleset(pub Vec<PermissionRule>);

/// A pending question to the user, emitted by core as [`crate::AgentEvent::PermissionRequested`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PermissionRequest {
    /// Unique per request; echoed in [`crate::Op::PermissionReply`].
    pub id: String,
    pub session_id: String,
    /// Tool call that triggered it, if any.
    pub tool_call_id: Option<String>,
    /// Permission key, e.g. [`keys::BASH`].
    pub permission: String,
    /// Concrete values being checked (paths, commands, URLs).
    pub patterns: Vec<String>,
    /// Patterns that "always" would remember for the rest of the session (e.g. `git status *`).
    pub always: Vec<String>,
    /// Tool-specific display data, e.g. `{"filepath": ..., "diff": ...}` for edits.
    pub metadata: serde_json::Value,
    /// SUBAGENTS SA0 (additive under protocol 5): set by the harness when a subagent asks:
    /// which one. Absent for the top-level session. No tool can set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<ChildRef>,
}

/// The subagent behind a [`PermissionRequest`] (docs/design/SUBAGENTS.md §7.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ChildRef {
    pub agent: String,
    /// The `task` call that started it.
    pub call_id: String,
    /// The call's `description`, else the first 40 characters of its brief. Model text: show it
    /// quoted, through [`crate::visible`].
    pub label: String,
}

/// What the harness knows of a subagent when it starts (docs/design/SUBAGENTS.md §8.3): which
/// child of its call it is, before it has a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ChildStart {
    /// Its place in the call's `tasks` list, from 0; absent when the call has one task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
    pub read_only: bool,
    /// Its model, when that is not the session's. Config text: show it through
    /// [`crate::visible`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The user's answer to a [`PermissionRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PermissionReply {
    /// Allow this request only.
    Once,
    /// Allow and remember the request's `always` patterns for this session (not persisted).
    Always,
    /// Deny. Without feedback the turn stops and every other pending request of the session is
    /// rejected too; with feedback the text is returned to the model as the tool error.
    Reject { feedback: Option<String> },
}
