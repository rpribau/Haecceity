//! Trust items: project-supplied code Haecceity would start or contact, approved by the user at
//! the `/trust` screen and remembered by the hash of the whole definition
//! (docs/design/TRUST-WITHOUT-CODE.md §4.3). Types only: the hash and the store live in
//! `hae-core` (`trust_store.rs`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What kind of project code an item is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TrustKind {
    Mcp,
    Hook,
    Lsp,
    Verify,
    Plugin,
    /// A project command with `` !`cmd` `` substitutions.
    Command,
    /// An installed (not "yours") skill.
    Skill,
    /// A team lead's publishing key seen for the first time (docs/design/KNOWLEDGE-CORE-2.md
    /// §8.3 e, TK0): until approved, that key's team files are withheld. Remembered per team,
    /// under `<state_dir>/trust/team/<team hash>/` (audit F15), not per project.
    TeamKey,
}

impl TrustKind {
    pub const ALL: [Self; 8] = [
        Self::Mcp,
        Self::Hook,
        Self::Lsp,
        Self::Verify,
        Self::Plugin,
        Self::Command,
        Self::Skill,
        Self::TeamKey,
    ];

    /// The serialized name (`mcp`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Hook => "hook",
            Self::Lsp => "lsp",
            Self::Verify => "verify",
            Self::Plugin => "plugin",
            Self::Command => "command",
            Self::Skill => "skill",
            Self::TeamKey => "team_key",
        }
    }

    /// The kind named `name`, if any.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == name)
    }
}

/// One trust item: everything its hash covers. Every field is shown on the detail view; values
/// a user should not see in clear (header values) are reduced to a hash here already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TrustItem {
    /// The entry's name (`mcp.<id>`, `hooks.<id>`, …; `verify.command` for the check).
    pub id: String,
    /// Every defining file, relative to the project root, and `plugin <name>[@<version>]` when a
    /// plugin defines it.
    pub sources: Vec<String>,
    /// The `{env:}` names the definition read, sorted.
    pub env_reads: Vec<String>,
    /// Canonical path → SHA-256 of each project file the command names, or the "not checked"
    /// reason (the empty path: the command could not be parsed).
    pub files: BTreeMap<String, String>,
    /// The canonical working directory the process would get, when it runs one.
    pub cwd_resolved: Option<String>,
    #[serde(flatten)]
    pub definition: TrustDefinition,
}

impl TrustItem {
    pub fn kind(&self) -> TrustKind {
        match &self.definition {
            TrustDefinition::Mcp { .. } => TrustKind::Mcp,
            TrustDefinition::Hook { .. } => TrustKind::Hook,
            TrustDefinition::Lsp { .. } => TrustKind::Lsp,
            TrustDefinition::Verify { .. } => TrustKind::Verify,
            TrustDefinition::Plugin { .. } => TrustKind::Plugin,
            TrustDefinition::Command { .. } => TrustKind::Command,
            TrustDefinition::Skill { .. } => TrustKind::Skill,
            TrustDefinition::TeamKey { .. } => TrustKind::TeamKey,
        }
    }
}

/// The per-kind fields of a [`TrustItem`] (§4.3 table), tagged `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrustDefinition {
    Mcp {
        server: McpTrust,
    },
    Hook {
        event: String,
        tools: Option<Vec<String>>,
        command: String,
        timeout_ms: u64,
        enabled: bool,
    },
    Lsp {
        command: Vec<String>,
        env: BTreeMap<String, String>,
        extensions: Option<Vec<String>>,
        initialization: Option<serde_json::Value>,
        enabled: bool,
    },
    Verify {
        command: String,
        timeout_ms: u64,
    },
    /// The template as written (`$ARGUMENTS` left as the placeholder), its `` !`…` `` commands
    /// in order, and the agent it names.
    Command {
        template: String,
        shell: Vec<String>,
        agent: Option<String>,
    },
    /// One approval covers the set: the manifest bytes' hash and each contributed item's hash,
    /// keyed `<kind>.<id>`.
    Plugin {
        name: String,
        version: Option<String>,
        manifest_hash: String,
        items: BTreeMap<String, String>,
    },
    /// `source` is `github:owner/repo@sha`, a URL or a path; `content_hash` covers every file
    /// sorted by relative path, caches excluded.
    Skill {
        source: String,
        content_hash: String,
        trust_level: String,
    },
    /// A lead's publishing key (KNOWLEDGE-CORE-2.md §8.3 e, TK0): the forge account
    /// (`acct:<host>/<login>`) and the key's fingerprint (`SHA256:…`) the member compares.
    TeamKey {
        account: String,
        key_fingerprint: String,
    },
}

/// An MCP server's hashed fields, tagged `type` as in the config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum McpTrust {
    Local {
        command: Vec<String>,
        cwd: Option<String>,
        /// Names and values after `{env:}` expansion.
        environment: BTreeMap<String, String>,
        timeout_ms: Option<u64>,
        enabled: bool,
        /// The per-server options that can widen what the server offers or the model receives
        /// (MC2); the timeouts, which only change timing, are not hashed.
        #[serde(flatten)]
        limits: McpLimits,
    },
    Remote {
        url: String,
        header_names: Vec<String>,
        /// SHA-256 of the sorted `[name, value]` list: a changed value re-asks, the screen never
        /// shows it.
        headers_hash: String,
        timeout_ms: Option<u64>,
        enabled: bool,
        #[serde(flatten)]
        limits: McpLimits,
    },
}

/// MC2 options of an MCP server that a project could use to widen an approved server: which
/// tools it offers (`include`, `exclude`), how much of a result reaches the model
/// (`max_output_chars`), and `required`. Any change to them re-asks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct McpLimits {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub max_output_chars: Option<usize>,
    pub required: bool,
    /// MC6: `oauth` of a remote server. Its client and scope decide what your sign-in grants and
    /// to which client, so a change re-asks. Left out of the hash when unset, so the hash of a
    /// server without it is what it was before MC6.
    #[serde(default, skip_serializing_if = "McpOAuthTrust::is_empty")]
    pub oauth: McpOAuthTrust,
}

/// The hashed `mcp.<name>.oauth` settings (all four: TR3 decision 16).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct McpOAuthTrust {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_metadata_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callback_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

impl McpOAuthTrust {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The user's choice at the screen (§5): `Reject` (for this session), `Session` (approve for
/// this session), `Remember` (approve and write the store), `Forget` (delete the stored
/// approval; the item is pending again).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TrustDecision {
    Reject,
    Session,
    Remember,
    Forget,
}

/// Where an item stands now, as the `/trust` screen lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TrustStatus {
    /// Not approved for this definition; does not run.
    Pending,
    /// Approved at the screen for this session.
    Session,
    /// Approved by a remembered approval (the store) for this definition.
    Remembered,
    /// Approved by a rule in a non-project config layer.
    Rule,
    /// Rejected at the screen this session.
    Rejected,
}

/// One item of [`crate::AgentEvent::TrustState`]: what the screen lists and shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TrustEntry {
    /// `{env:}` values read from the environment shown as `{env:NAME}`.
    pub item: TrustItem,
    /// The definition hash a decision must carry.
    pub hash: String,
    pub status: TrustStatus,
    /// Fields or files changed since an earlier approval.
    pub changed: Vec<String>,
    pub content_not_bound: bool,
    /// The item as the dialog showed it (permission, patterns, metadata), for its detail lines.
    pub request: crate::PermissionRequest,
}
