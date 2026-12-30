//! The contract every package compiles against (docs/design/KNOWLEDGE-CORE.md §5.1). Owner: KC0b.
//! FROZEN SHAPE during the wave: doc comments and derives may be added, nothing else changes.
//! TK0 (docs/design/KNOWLEDGE-CORE-2.md §3.6) added format 3: `Trust`, the team kinds and
//! relations, `trust`/`author`/`packet` on nodes and edges and `extra` on edges.

use serde::{Deserialize, Serialize};

/// 2 (UID-W4): nodes carry `first_seen_at` and `added_session`; a format-1 file is migrated on
/// open (`sqlite::migrate`), in one transaction.
/// Format 3: `trust`, `author`, `packet` on nodes and edges, `extra` on edges
/// (docs/design/KNOWLEDGE-CORE-2.md §3.4; TK0). A format-2 file is migrated on open, in one
/// transaction; a format-1 file goes through 1 → 2 → 3 in the same transaction.
/// Format 4 (0.3.1, docs/design/notes/FIND.md): `nodes.parts` (the label's name parts) indexed in
/// `nodes_fts`; an older file gets the column and a rebuilt FTS index on open, and its Rust files
/// are read again on the next build (calls inside macros).
/// Format 5 (0.3.1, docs/design/CHATS-IN-ONTOLOGY.md §10.2; CH1): `sessions_seen.form` (`-1`
/// on every existing row, so the next build reads each chat again), the `forgotten` tombstones,
/// the `edges_session` index and FTS5's `secure-delete` option; no row is rewritten.
pub const KC_FORMAT_VERSION: u32 = 5;

/// What a row is worth (KNOWLEDGE-CORE-2.md §3.4): `Structural` (read from a system of record:
/// files, git, the forge, the roster), `Confirmed` (a named person said so; always has an
/// `author`), `Proposed` (inferred by the proposer or named by a model). Precedence on upsert:
/// `Confirmed > Structural > Proposed` ([`Trust::rank`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    #[default]
    Structural,
    Confirmed,
    Proposed,
}

impl Trust {
    pub const ALL: [Trust; 3] = [Self::Structural, Self::Confirmed, Self::Proposed];

    /// The snake_case name (the serde form; the SQLite `trust` column).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Structural => "structural",
            Self::Confirmed => "confirmed",
            Self::Proposed => "proposed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// The trust a row of `origin` has when nothing else says (the format 2 → 3 migration's
    /// rule): `det` structural, `user` confirmed, `model` proposed.
    pub fn of(origin: Origin) -> Self {
        match origin {
            Origin::Det => Self::Structural,
            Origin::User => Self::Confirmed,
            Origin::Model => Self::Proposed,
        }
    }

    /// What a store keeps: nothing a model writes can be `Confirmed` (§3.4), so a model row
    /// claiming it is stored `Proposed`.
    pub(crate) fn capped(self, origin: Origin) -> Self {
        if origin == Origin::Model && self == Self::Confirmed {
            Self::Proposed
        } else {
            self
        }
    }

    /// The precedence order of §3.4 (audit F3): a live row's trust is never lowered.
    pub fn rank(self) -> u8 {
        match self {
            Self::Proposed => 0,
            Self::Structural => 1,
            Self::Confirmed => 2,
        }
    }
}

fn empty_object() -> serde_json::Value {
    serde_json::json!({})
}

/// The fixed vocabulary of node kinds (§2.1); the level is implied by the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    // level 0
    Package,
    DocArea,
    Conversations,
    Topic,
    /// `examples:.`: the fixture and example projects (packages and document areas under
    /// `tests/`, `fixtures/`, `eval/*/starter`, `bench/verify`; UID-W4, A-K1).
    Examples,
    /// `history:.`: contains the commits (UID-W4, A-K6).
    History,
    // level 1
    Module,
    Document,
    Session,
    Decision,
    Problem,
    // level 2
    File,
    Symbol,
    Heading,
    ConfigKey,
    Dependency,
    Commit,
    Turn,
    Call,
    Verdict,
    MemoryEntry,
    Fact,
    // level 3: created only as targets of model `supports` edges (§2.1)
    Span,
    Message,
    // The team layer (KNOWLEDGE-CORE-2.md §3.2; TK0). None may be created by a model.
    // level 0
    Organization,
    Team,
    Concept,
    // level 1
    Person,
    Repository,
    Card,
    Directive,
    Forge,
    // level 2
    Account,
    Branch,
    PullRequest,
    Issue,
    // Chats in the ontology (CHATS-IN-ONTOLOGY.md §3.1; CH1). Level 2; none may be created by a
    // model.
    /// `mcp:<server name>`: an MCP server a chat's calls used (never its URL or arguments).
    McpServer,
    /// `web:<host><path>`: a page a chat's `webfetch` read (never its title or text).
    WebPage,
}

impl NodeKind {
    pub const ALL: [NodeKind; 38] = [
        Self::Package,
        Self::DocArea,
        Self::Conversations,
        Self::Topic,
        Self::Examples,
        Self::History,
        Self::Module,
        Self::Document,
        Self::Session,
        Self::Decision,
        Self::Problem,
        Self::File,
        Self::Symbol,
        Self::Heading,
        Self::ConfigKey,
        Self::Dependency,
        Self::Commit,
        Self::Turn,
        Self::Call,
        Self::Verdict,
        Self::MemoryEntry,
        Self::Fact,
        Self::Span,
        Self::Message,
        Self::Organization,
        Self::Team,
        Self::Concept,
        Self::Person,
        Self::Repository,
        Self::Card,
        Self::Directive,
        Self::Forge,
        Self::Account,
        Self::Branch,
        Self::PullRequest,
        Self::Issue,
        Self::McpServer,
        Self::WebPage,
    ];

    pub fn level(self) -> u8 {
        match self {
            Self::Package
            | Self::DocArea
            | Self::Conversations
            | Self::Topic
            | Self::Examples
            | Self::History
            | Self::Organization
            | Self::Team
            | Self::Concept => 0,
            Self::Module
            | Self::Document
            | Self::Session
            | Self::Decision
            | Self::Problem
            | Self::Person
            | Self::Repository
            | Self::Card
            | Self::Directive
            | Self::Forge => 1,
            Self::Span | Self::Message => 3,
            _ => 2,
        }
    }

    pub fn model_may_create(self) -> bool {
        // `Span` and `Message`: the evidence anchors a tier reply cites (T49-008), the model's.
        matches!(
            self,
            Self::Topic | Self::Decision | Self::Problem | Self::Fact | Self::Span | Self::Message
        )
    }

    /// The snake_case name (the serde form; the SQLite `kind` column).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::DocArea => "doc_area",
            Self::Conversations => "conversations",
            Self::Topic => "topic",
            Self::Examples => "examples",
            Self::History => "history",
            Self::Module => "module",
            Self::Document => "document",
            Self::Session => "session",
            Self::Decision => "decision",
            Self::Problem => "problem",
            Self::File => "file",
            Self::Symbol => "symbol",
            Self::Heading => "heading",
            Self::ConfigKey => "config_key",
            Self::Dependency => "dependency",
            Self::Commit => "commit",
            Self::Turn => "turn",
            Self::Call => "call",
            Self::Verdict => "verdict",
            Self::MemoryEntry => "memory_entry",
            Self::Fact => "fact",
            Self::Span => "span",
            Self::Message => "message",
            Self::Organization => "organization",
            Self::Team => "team",
            Self::Concept => "concept",
            Self::Person => "person",
            Self::Repository => "repository",
            Self::Card => "card",
            Self::Directive => "directive",
            Self::Forge => "forge",
            Self::Account => "account",
            Self::Branch => "branch",
            Self::PullRequest => "pull_request",
            Self::Issue => "issue",
            Self::McpServer => "mcp_server",
            Self::WebPage => "web_page",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// The fixed relations (§2.1), one direction each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Contains,
    Defines,
    Calls,
    References,
    Imports,
    Configures,
    Touches,
    Ran,
    About,
    Records,
    Supports,
    Groups,
    Supersedes,
    SameAs,
    // The team layer (KNOWLEDGE-CORE-2.md §3.3; TK0). None may be created by a model.
    MemberOf,
    HasAccount,
    HostedOn,
    InRepository,
    Targets,
    Closes,
    WorksOn,
    Links,
    Authored,
    AppliesTo,
    Pinned,
    /// `Session produced Commit` (CHATS-IN-ONTOLOGY.md §3.2; CH1): the commit holds the chat's
    /// work; `extra.how` is a [`How`]. Never created by a model.
    Produced,
}

impl Relation {
    pub const ALL: [Relation; 26] = [
        Self::Contains,
        Self::Defines,
        Self::Calls,
        Self::References,
        Self::Imports,
        Self::Configures,
        Self::Touches,
        Self::Ran,
        Self::About,
        Self::Records,
        Self::Supports,
        Self::Groups,
        Self::Supersedes,
        Self::SameAs,
        Self::MemberOf,
        Self::HasAccount,
        Self::HostedOn,
        Self::InRepository,
        Self::Targets,
        Self::Closes,
        Self::WorksOn,
        Self::Links,
        Self::Authored,
        Self::AppliesTo,
        Self::Pinned,
        Self::Produced,
    ];

    pub fn model_may_create(self) -> bool {
        matches!(
            self,
            Self::Supports | Self::Groups | Self::Supersedes | Self::SameAs
        )
    }

    /// The snake_case name (the serde form; the SQLite `relation` column).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Contains => "contains",
            Self::Defines => "defines",
            Self::Calls => "calls",
            Self::References => "references",
            Self::Imports => "imports",
            Self::Configures => "configures",
            Self::Touches => "touches",
            Self::Ran => "ran",
            Self::About => "about",
            Self::Records => "records",
            Self::Supports => "supports",
            Self::Groups => "groups",
            Self::Supersedes => "supersedes",
            Self::SameAs => "same_as",
            Self::MemberOf => "member_of",
            Self::HasAccount => "has_account",
            Self::HostedOn => "hosted_on",
            Self::InRepository => "in_repository",
            Self::Targets => "targets",
            Self::Closes => "closes",
            Self::WorksOn => "works_on",
            Self::Links => "links",
            Self::Authored => "authored",
            Self::AppliesTo => "applies_to",
            Self::Pinned => "pinned",
            Self::Produced => "produced",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Det,
    Model,
    User,
}

/// Where a node or edge comes from. At least one group is set (a `Conversations` root may have none).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Evidence {
    pub path: Option<String>,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub session: Option<String>,
    pub turn: Option<u32>,
    pub message: Option<u32>,
    pub commit: Option<String>,
}

impl Evidence {
    /// The edge identity part of the evidence (§4.2, F5): `NULL`-free, `''` and `-1` for absent.
    pub fn identity(&self) -> (String, i64, String, i64) {
        (
            self.path.clone().unwrap_or_default(),
            self.start.map_or(-1, i64::from),
            self.session.clone().unwrap_or_default(),
            self.turn.map_or(-1, i64::from),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewNode {
    pub key: String,
    pub kind: NodeKind,
    pub label: String,
    pub text: String,
    pub origin: Origin,
    pub source: String,
    pub confidence: f32,
    pub evidence: Evidence,
    pub valid_from: u64,
    /// JSON object: `language`, `symbol_kind`, `heading_level`, `call_class`, `exit_text`, `truncated`, ...
    pub extra: serde_json::Value,
    /// What the row is worth (format 3, §3.4); `Structural` when absent.
    #[serde(default)]
    pub trust: Trust,
    /// Who vouches: `acct:<host>/<login>`, or `None` (this machine's deterministic rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The packet id the row came from (team store), else `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewEdge {
    pub src_key: String,
    pub dst_key: String,
    pub relation: Relation,
    pub origin: Origin,
    pub source: String,
    pub confidence: f32,
    pub evidence: Evidence,
    pub valid_from: u64,
    /// What the row is worth (format 3, §3.4); `Structural` when absent.
    #[serde(default)]
    pub trust: Trust,
    /// Who vouches: `acct:<host>/<login>`, or `None` (this machine's deterministic rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The packet id the row came from (team store), else `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet: Option<String>,
    /// JSON object (audit F2): `status`, `status_by`, `reasons`, `score`, `share`, `history`, …;
    /// `{}` by default.
    #[serde(default = "empty_object")]
    pub extra: serde_json::Value,
}

/// A name a symbol uses that may resolve to a symbol defined elsewhere (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnresolvedRef {
    pub src_key: String,
    pub name: String,
    pub relation: Relation,
    pub start: u32,
    pub end: u32,
}

/// Work the store does against what it holds when it applies a batch (§2.3, F2): a pure producer
/// cannot know which module a path belongs to or what the session touched before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "derive", rename_all = "snake_case")]
pub enum Derive {
    /// `Turn about Module` for the module of each live `File` among `paths`, and the session's
    /// `Session about Package` edges recomputed: the 3 packages whose files the session's turns
    /// touched most (ties by package key), older `about` edges of the session expired.
    About {
        session: String,
        turn: u32,
        paths: Vec<String>,
    },
    /// The document areas nested by folder (UID-W4, A-K4, A-K1), recomputed from every live
    /// `DocArea`: each is contained by the area of its nearest ancestor folder of the same kind
    /// (a fixture area by a fixture area), a fixture area without one by `examples:.`; a
    /// `contains` edge of this derive that no longer holds expires. See
    /// [`crate::extract::doc_area_parent`].
    DocAreas,
    /// CH2 (CHATS-IN-ONTOLOGY.md §3.2, `[A4]`): one change of `path` by call `seq` of the turn.
    /// The call's older `touches` edge to the file without lines expires (a format-4 row, or the
    /// `Call` observation's own), and the turn `touches` every live `Symbol` of the file whose
    /// lines overlap one of `hunks` (`start..=end`, lines as the call left them).
    Change {
        session: String,
        turn: u32,
        seq: u32,
        path: String,
        hunks: Vec<(u32, u32)>,
    },
    /// CH2 (§4.1): the chat's `carried` and `probable` commits recomputed from its change edges'
    /// blobs and the history's `Commit touches File` blobs ([`crate::prov::produced`]); a
    /// `produced` edge of those two words that no longer holds expires. `None`: every chat
    /// with a change (a build, after the history was read). `made` edges are not touched.
    Produced { session: Option<String> },
}

/// Everything one extraction step produced, applied in one transaction.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    pub nodes: Vec<NewNode>,
    pub edges: Vec<NewEdge>,
    pub refs: Vec<UnresolvedRef>,
    /// Keys whose nodes (and their edges) stopped being true at `now`.
    pub expire: Vec<String>,
    /// Files this batch fully describes (re-extracted): the store expires every `det` node and
    /// edge whose `evidence.path` is the file and that is not in `nodes`/`edges`, drops the refs
    /// whose source is in the file, and records the `FileSeen`.
    pub replaces_files: Vec<FileSeen>,
    /// Files the walk no longer finds: every `det` node and edge of the path expires.
    pub gone_files: Vec<String>,
    /// Files seen unchanged (same size and mtime, or same hash): only the `files` row is refreshed.
    pub seen_files: Vec<FileSeen>,
    pub derive: Vec<Derive>,
    /// The session whose observation, tool call or model pass produced the batch (`None`: a
    /// build). A node the batch inserts records it as `added_session` (UID-W4, A-K8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl Batch {
    /// The order every producer leaves a batch in (§5.1, F11), so goldens do not depend on walk
    /// order: nodes by key, edges by `(src_key, relation, dst_key)` then evidence, refs by
    /// `(src_key, name, start)`, the string lists sorted and deduplicated.
    pub fn sort(&mut self) {
        self.nodes.sort_by(|a, b| a.key.cmp(&b.key));
        self.edges.sort_by(|a, b| {
            (&a.src_key, a.relation, &a.dst_key, a.evidence.identity()).cmp(&(
                &b.src_key,
                b.relation,
                &b.dst_key,
                b.evidence.identity(),
            ))
        });
        self.refs
            .sort_by(|a, b| (&a.src_key, &a.name, a.start).cmp(&(&b.src_key, &b.name, b.start)));
        self.expire.sort();
        self.expire.dedup();
        for files in [&mut self.replaces_files, &mut self.seen_files] {
            files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        self.gone_files.sort();
        self.gone_files.dedup();
    }

    pub fn is_empty(&self) -> bool {
        self == &Batch::default()
    }
}

/// One file as the walk saw it; `mtime` (unix s) and `bytes` decide whether it is hashed again (F14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSeen {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub mtime: u64,
    pub language: Option<String>,
}

/// A stored node as queries return it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: i64,
    pub key: String,
    pub kind: NodeKind,
    pub level: u8,
    pub label: String,
    pub text: String,
    pub origin: Origin,
    pub source: String,
    pub confidence: f32,
    pub evidence: Evidence,
    pub valid_from: u64,
    pub valid_to: Option<u64>,
    pub observed_at: u64,
    pub expired_at: Option<u64>,
    pub extra: serde_json::Value,
    /// When the key was first inserted (format 2); `observed_at` keeps its meaning (the last
    /// time a batch restated it). A format-1 store's nodes take their `observed_at`.
    #[serde(default)]
    pub first_seen_at: u64,
    /// The session whose batch first inserted the node (`Batch::session`); `None` for what a
    /// build read from the files, git or the memory files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_session: Option<String>,
    /// What the row is worth (format 3, §3.4); `Structural` when absent.
    #[serde(default)]
    pub trust: Trust,
    /// Who vouches: `acct:<host>/<login>`, or `None` (this machine's deterministic rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The packet id the row came from (team store), else `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet: Option<String>,
}

impl Node {
    pub fn live(&self) -> bool {
        self.valid_to.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub id: i64,
    pub src: i64,
    pub dst: i64,
    pub relation: Relation,
    pub origin: Origin,
    pub confidence: f32,
    pub evidence: Evidence,
    pub valid_from: u64,
    pub valid_to: Option<u64>,
    /// What the row is worth (format 3, §3.4); `Structural` when absent.
    #[serde(default)]
    pub trust: Trust,
    /// Who vouches: `acct:<host>/<login>`, or `None` (this machine's deterministic rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// The packet id the row came from (team store), else `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet: Option<String>,
    /// JSON object (audit F2): `status`, `status_by`, `reasons`, `score`, `share`, `history`, …;
    /// `{}` by default.
    #[serde(default = "empty_object")]
    pub extra: serde_json::Value,
}

impl Edge {
    /// Whether a `links` edge says its ends belong together: not a proposal nobody confirmed, not
    /// refused, not taken back (docs/TEAM.md "What a link is"; T100-004).
    pub fn counts(&self) -> bool {
        self.trust != Trust::Proposed && !self.says("unlinked") && !self.says("rejected")
    }

    /// `extra.<key>` is `true`.
    pub fn says(&self, key: &str) -> bool {
        self.extra.get(key).and_then(serde_json::Value::as_bool) == Some(true)
    }
}

impl Edge {
    /// Live and worth more than `trust`: a restatement at `trust` must not replace it (§3.4).
    pub fn live_above(&self, trust: Trust) -> bool {
        self.valid_to.is_none() && self.trust.rank() > trust.rank()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub nodes: u64,
    pub edges: u64,
    pub files: u64,
    pub sessions: u64,
    pub model_nodes: u64,
    pub last_build_at: Option<u64>,
    pub bytes_on_disk: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum KnowledgeError {
    #[error("knowledge store {path}: format {found} is newer than {known}")]
    Format {
        path: std::path::PathBuf,
        found: u64,
        known: u32,
    },
    #[error("knowledge store {path}: {source}")]
    Db {
        path: std::path::PathBuf,
        #[source]
        source: rusqlite::Error,
    },
    #[error("knowledge store {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Invalid(String),
}

impl KnowledgeError {
    /// The store file is damaged (not a database, or corrupt): `hae knowledge build` replaces it.
    pub fn is_damaged(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        matches!(self, Self::Db { source, .. }
            if matches!(source.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)))
    }
}

/// What [`crate::Store::apply`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub inserted: u64,
    pub updated: u64,
    pub expired: u64,
    pub resolved_refs: u64,
    /// Items refused: a model-origin node of a kind a model may not create, an edge whose ends
    /// are not live nodes, a model edge of a relation a model may not create.
    pub rejected_items: u64,
    /// Keys of the nodes this batch inserted (new keys only, in batch order), at most
    /// [`ADDED_MAX`]: what `KnowledgeUpdated.added` reports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
}

/// At most this many keys in [`Applied::added`].
pub const ADDED_MAX: usize = 50;

/// `/knowledge me --json` (docs/design/KNOWLEDGE-CORE-2.md §4.3; TK0 fixes the shape, TK1 fills
/// it from the registry and the stores, TK5 draws it): the person's projects, the repositories
/// they are on, the cards they worked on (from the team store, when there is one) and the links
/// between projects. Computed at query time; nothing is stored twice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MeView {
    pub projects: Vec<MeProject>,
    pub repositories: Vec<MeRepository>,
    #[serde(default)]
    pub cards: Vec<MeCard>,
    #[serde(default)]
    pub links: Vec<MeLink>,
}

/// One registered project store (a registry row as the map shows it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeProject {
    /// The project hash (the store folder's name, 16 hex).
    pub hash: String,
    /// The last folder name of the root.
    pub name: String,
    /// Set when another project has the same folder name: as much of the root's end as tells
    /// them apart (T97-002, additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// The canonical root (this machine's; never leaves it).
    pub root: String,
    /// `repo:<repo id>`, or `repo:local/<project hash>` without a remote.
    pub repository: Option<String>,
    pub default_branch: Option<String>,
    /// Unix seconds of the last session the engine saw in the project.
    pub last_session_at: Option<u64>,
    pub nodes: u64,
    /// The root no longer exists; the row is dropped after 90 days (`pending_drop_at`), the
    /// store kept until the person forgets it (TK6).
    #[serde(default)]
    pub missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_drop_at: Option<u64>,
}

impl MeProject {
    /// What to call it beside the person's other projects.
    pub fn shown(&self) -> &str {
        self.display.as_deref().unwrap_or(&self.name)
    }
}

/// A repository and the person's projects on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeRepository {
    /// `repo:<repo id>`.
    pub key: String,
    /// `<owner>/<name>`; with its host when another host has one of that name.
    pub label: String,
    /// The hashes of its folders, the one last worked in first.
    pub projects: Vec<String>,
    /// Branches seen in sessions, newest first.
    #[serde(default)]
    pub branches: Vec<String>,
}

/// A card the person's sessions link to (team store), with its lane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeCard {
    pub key: String,
    pub title: String,
    pub repository: String,
    /// `backlog`, `next`, `doing`, `review` or `done` (§7.1).
    pub lane: String,
    pub sessions: u64,
}

/// A link between two projects (§4.1 point 3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeLink {
    /// `repo:<repo id>`, or the project hash of a folder without a repository (T101-003).
    pub from: String,
    pub to: String,
    /// `uses` and `mentions` (`from` uses or names `to`), `dependency` (a library both declare)
    /// or `symbol` (a file both hold): `me_view` has the rule.
    pub why: String,
    /// The first three names: what is used, the documents or cards that name the other, the
    /// libraries, the symbols.
    pub label: String,
    pub count: u64,
}

// ---- Chats in the ontology (docs/design/CHATS-IN-ONTOLOGY.md §3, §4; CH1) ----

/// How a commit holds a chat's work: the `extra.how` of a `Session produced Commit` edge (§4.1).
/// `Made` and `Carried` are structural; `Probable` is a guess, stored `proposed`. `unknown` is
/// no edge at all, said as a reason ([`Made::unknown`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Made,
    Carried,
    Probable,
    /// A teammate's work record names the commit (T100-002). The record does not say whether the
    /// chat made it or another person committed the chat's work; a guess is never in one.
    Listed,
}

impl How {
    pub const ALL: [How; 4] = [Self::Made, Self::Carried, Self::Probable, Self::Listed];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Made => "made",
            Self::Carried => "carried",
            Self::Probable => "probable",
            Self::Listed => "listed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.as_str() == s)
    }

    /// The trust of a `produced` edge of this word (§3.2).
    pub fn trust(self) -> Trust {
        match self {
            Self::Made | Self::Carried | Self::Listed => Trust::Structural,
            Self::Probable => Trust::Proposed,
        }
    }
}

/// What one change did to a file (§3.3): `changed` is a `bash` call's tree delta (no lines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Edited,
    Created,
    Deleted,
    Changed,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edited => "edited",
            Self::Created => "created",
            Self::Deleted => "deleted",
            Self::Changed => "changed",
        }
    }
}

/// One run of added lines of a change, as the call left the file (§3.3, `[A3]`): `start..=end`,
/// `lines` added (0: a pure deletion at `start`), `fp` the first 16 hex of the SHA-256 of the
/// added lines (trailing white space removed, joined by `\n`), `None` for a deletion.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hunk {
    pub start: u32,
    pub end: u32,
    pub lines: u32,
    pub fp: Option<String>,
}

/// The edge `extra` key that marks a `Call touches File` edge as a change (CH1 contract for CH2,
/// read by `made`): its value is the [`ChangeKind`] name; the edge's evidence `start`/`end` are
/// the hunk's lines. A read's `touches` edge has no such key.
pub const CHANGE_KEY: &str = "change";
/// T133-003: the `extra` key of a git `Commit` that lists the changed files with no `touches` edge
/// (hidden, ignored or deleted ones).
pub const OTHER_FILES_KEY: &str = "other_files";
/// What the engine's trace writes for a path outside the project: no file has it (T98-005).
pub const OUTSIDE: &str = "<outside>";

/// The fixed reasons of an `unknown` answer (§4.3): never an empty list, always one of these.
/// The word "chat" comes from the one table (`crate::words`, CH3).
pub mod unknown {
    pub const NO_CHAT: &str = concat!(
        "no ",
        crate::chat_word!(chat),
        " on this machine changed it"
    );
    pub const BEFORE_031: &str = "recorded before 0.3.1";
    /// A teammate's chat whose work record lists no commit (T100-002): there is no journal here
    /// to say more, whatever version recorded it.
    pub const NOT_IN_RECORD: &str = "its published record names none";
    pub const HISTORY_NOT_READ: &str = "history not read";
    /// A commit the map does not hold: older than the last 500, or made since the last build
    /// (T97-005: it was always said to be older).
    pub const NOT_AMONG_READ: &str = "not among the commits read (the last 500, at the last build)";
    pub const CHATS_OFF: &str = concat!(
        crate::chat_word!(chats),
        " are off (web page: Settings, Knowledge and chats)"
    );
    pub const JOURNAL_FULL: &str =
        concat!("the journal of that ", crate::chat_word!(chat), " is full");
}

/// `Query::Made` (§4.3): which chats made `subject` (a file, a symbol, a commit or a card),
/// newest first, each with its word. `unknown` holds the reason when nothing is known (or for
/// what is before the oldest chat); `now` compares the file as it is with the last change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub subject: crate::query::NodeRef,
    pub chats: Vec<MadeIn>,
    /// Chats past the limit, which `chats` leaves out (T107-001).
    #[serde(default, skip_serializing_if = "crate::query::is_zero")]
    pub more: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown: Option<String>,
}

/// One chat of a [`Made`] answer: its `Session` row, the day (`YYYY-MM-DD`), what each turn
/// changed and the commits that hold its work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MadeIn {
    pub session: crate::query::NodeRef,
    pub day: String,
    pub turns: Vec<MadeTurn>,
    pub commits: Vec<MadeCommit>,
    /// A teammate's chat (T100-001): what its work record says it did to the file (`created`,
    /// `edited`, `deleted`). A record has no turns and no lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<String>,
    /// CH3: why this chat names no commit, one of [`unknown`]'s reasons (`None`: it names some,
    /// or the reader did not ask).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown: Option<String>,
}

/// One turn's change of the subject; `kind` is a [`ChangeKind`] name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeTurn {
    pub turn: u32,
    pub kind: String,
    pub hunks: Vec<MadeHunk>,
}

/// A hunk's lines as the call left them; `now` where they are in the file today (found by the
/// fingerprint), `changed_since` when they are not there any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeHunk {
    pub start: u32,
    pub end: u32,
    pub now: Option<(u32, u32)>,
    pub changed_since: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MadeCommit {
    pub commit: crate::query::NodeRef,
    pub how: How,
    /// AR1: a `probable` commit that holds some of the chat's lines, proven by their fingerprints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partly: Option<Partly>,
}

/// AR1 (V0.3.2-PART-B.md §7.3): `runs` of the chat's `of` runs of lines are among the lines the
/// commit added, `lines` in all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partly {
    pub runs: u32,
    pub of: u32,
    pub lines: u32,
}

/// What [`crate::Store::forget_session`] deleted (§9.4 step 2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forgotten {
    pub nodes: u64,
    pub edges: u64,
    pub notes_unlinked: u64,
}

/// The tombstone of a forgotten chat (§9.4 step 5): the hex SHA-256 of its id, so the store
/// keeps no id of a chat the person forgot.
pub fn forgotten_sha(session: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(session.as_bytes()))
}

/// `sessions_seen.form` (§10.2): never read by format 5, short (300 + 300), long.
pub mod form {
    pub const UNREAD: i8 = -1;
    pub const SHORT: i8 = 0;
    pub const LONG: i8 = 1;
    /// CH7 (§9.5): older than `knowledge.chats.retain_days`: labels and edges kept, turn text
    /// emptied.
    pub const AGED: i8 = 2;
}
