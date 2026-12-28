//! The `--json` shapes of `/team`, `/kanban`, `/team triage` and `/ontology` (docs/design/
//! KNOWLEDGE-CORE-2.md §10.1, §10.3): what the engine's commands put in `CommandReply.data` and
//! what `hae team … --json` prints. TK0 fixed them (the design names the views, not the
//! fields); FROZEN for everyone: TK4 fills them, TK2 prints them, TK5 draws them from the JSON
//! pinned in `tests/contract.rs`. `/knowledge me` is `hae_knowledge::MeView`.
//!
//! Every string that came from a forge, a packet or a lead is shown as text (`visible`), never as
//! HTML or Markdown.

use crate::Role;
use crate::directive::Priority;
use crate::vocabulary::{Concept, ConceptProposal};
use serde::{Deserialize, Serialize};

/// A kanban lane (§7.1), in board order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    Backlog,
    Next,
    Doing,
    Review,
    Done,
}

impl Lane {
    pub const ALL: [Lane; 5] = [
        Lane::Backlog,
        Lane::Next,
        Lane::Doing,
        Lane::Review,
        Lane::Done,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Lane::Backlog => "backlog",
            Lane::Next => "next",
            Lane::Doing => "doing",
            Lane::Review => "review",
            Lane::Done => "done",
        }
    }

    pub fn parse(s: &str) -> Option<Lane> {
        Self::ALL.into_iter().find(|l| l.as_str() == s)
    }
}

/// `/team` (status).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamStatus {
    /// `None`: no team configured (every other field empty).
    pub team: Option<TeamInfo>,
    pub role: Role,
    /// `acct:<host>/<login>` this machine publishes as.
    pub account: Option<String>,
    /// `team.publish`: `ask`, `auto` (shown in red), `off`.
    pub publish: String,
    /// `team.level`: `work` or `notes`.
    pub level: String,
    /// Unix seconds of the last sync that reached the remote.
    pub last_sync: Option<u64>,
    pub syncing: bool,
    /// The last sync found the remote unreachable.
    pub offline: bool,
    pub packets_published: u64,
    pub pending_publish: Vec<PendingPublish>,
    /// Packets and forge writes waiting for a push.
    pub outbox: u64,
    /// Closes and comments the forge refused for good that the person was not told yet, a line
    /// each (T106-002).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<String>,
    pub withheld: Vec<crate::Withheld>,
    pub directives: Vec<DirectiveRow>,
    pub unplanned: Vec<UnplannedCount>,
    /// The last `triage --evaluate`, when there is one.
    pub evaluation: Option<Evaluation>,
    /// Everyone the verified roster names, leads first (TK6, additive: the Team place's People
    /// lists the whole roster, not only who the other views name). Absent before a verified
    /// roster.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<PersonRow>,
    /// The team history holds a merge commit (T48-019; [`MERGED_NOTE`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub merged: bool,
    /// The repositories in the team's scope that the team store knows (`repo:<repo id>`, T78-001).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<String>,
    /// What connects the members of the team map (T97-003, additive): a person with a repository
    /// or a card, a card with another card, a repository with another one, and any of them with
    /// a concept. The keys are the team store's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<MapLink>,
}

/// One link of the team map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLink {
    pub from: String,
    pub to: String,
    pub relation: hae_knowledge::Relation,
    /// How many records or cards say it.
    pub count: u64,
}

/// What `/team status` and the Team place say while the team history holds a merge commit
/// (T48-019, docs/TEAM.md): Haecceity orders records by the history, which a merge of a branch
/// forked earlier can reorder for a member who joins after it.
pub const MERGED_NOTE: &str = "the team history has merge commits: which record came first across merged branches is not guaranteed; require a linear history on the team branch";

/// One account of the roster (TK6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonRow {
    /// `acct:<host>/<login>`.
    pub account: String,
    /// `lead` or `member` (a reader is not on the roster).
    pub role: Role,
    /// `active` or `left`.
    pub status: crate::MemberStatus,
    /// Unix seconds: joined, or left.
    pub since: u64,
}

/// The roster's people (leads first, then members, each by account).
pub fn people(roster: Option<&crate::Roster>) -> Vec<PersonRow> {
    let Some(r) = roster else {
        return Vec::new();
    };
    let row = |m: &crate::Member, role| PersonRow {
        account: m.account.clone(),
        role,
        status: m.status,
        since: m.since,
    };
    let mut leads: Vec<PersonRow> = r.leads.iter().map(|m| row(m, Role::Lead)).collect();
    let mut members: Vec<PersonRow> = (r.members.iter())
        .filter(|m| !r.leads.iter().any(|l| l.account == m.account))
        .map(|m| row(m, Role::Member))
        .collect();
    leads.sort_by(|a, b| a.account.cmp(&b.account));
    members.sort_by(|a, b| a.account.cmp(&b.account));
    leads.extend(members);
    leads
}

/// This account's role in the verified roster (§8.1): an active lead, an active member, else a
/// reader; `None` without an account (not joined).
pub fn role_of(roster: Option<&crate::Roster>, account: Option<&str>) -> Role {
    let Some(account) = account else {
        return Role::None;
    };
    let Some(r) = roster else {
        return Role::Reader;
    };
    let active =
        |m: &&crate::Member| m.account == account && m.status == crate::MemberStatus::Active;
    if r.leads.iter().any(|m| active(&m)) {
        Role::Lead
    } else if r.members.iter().any(|m| active(&m)) {
        Role::Member
    } else {
        Role::Reader
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamInfo {
    /// `team:<team hash>`.
    pub key: String,
    pub name: String,
    /// The remote as configured (credentials never shown).
    pub repository: String,
    /// `org:<host>/<org>`.
    pub organization: Option<String>,
    /// The verified roster's version.
    pub roster_version: Option<u64>,
    /// The verified vocabulary's version.
    pub vocabulary_version: Option<u64>,
}

impl PendingPublish {
    /// Its card in words (T106-006).
    pub fn card_text(&self) -> Option<String> {
        let card = self.card.as_deref()?;
        Some(card_text(card, self.proposed))
    }
}

/// A card a record names, in words: a proposal is not a link (T106-006).
pub fn card_text(card: &str, proposed: bool) -> String {
    let card = hae_protocol::text::visible(card);
    match proposed {
        true => format!("{card} (proposed, not confirmed)"),
        false => card,
    }
}

/// A session whose packet waits for the person's answer (§5.3, audit F6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPublish {
    /// The local session id (this person's own; never published).
    pub session: String,
    pub title: String,
    pub files: u64,
    pub commits: u64,
    pub card: Option<String>,
    /// `card` is only proposed: nobody confirmed it (T106-006).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proposed: bool,
    /// The folder of the chat when it is not the one asked about: its record is built from that
    /// folder's knowledge, so it is published there (T102-003).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectiveRow {
    /// `directive:<id>`.
    pub key: String,
    pub title: String,
    pub priority: Priority,
    /// `acct:<host>/<login>`.
    pub author: String,
    /// `YYYY-MM-DD`.
    pub valid_from: String,
    pub valid_to: Option<String>,
    pub state: DirectiveState,
    /// It applies to this session (team, repository or concept, §8.3 step 4).
    pub applies: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectiveState {
    /// Live and not yet seen in `/team`.
    New,
    Live,
    /// Hidden for this person (`/team mute`).
    Muted,
    /// Outside its window.
    Expired,
    /// A live directive supersedes it (T98-002).
    Replaced,
    /// A `suspicious` hit waiting for `/team allow`.
    Held,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnplannedCount {
    /// `repo:<repo id>`.
    pub repository: String,
    pub sessions: u64,
}

/// The proposer's leave-one-out accuracy (§6.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evaluation {
    pub top1: f32,
    pub top3: f32,
    /// Structural and confirmed links evaluated.
    pub links: u64,
    /// Unix seconds.
    pub at: u64,
    /// More than 15 points below the previous run.
    #[serde(default)]
    pub dropped: bool,
}

/// `/kanban [repo]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    /// The repository filter (`repo:<repo id>`), `None` for every repository in scope.
    pub repository: Option<String>,
    /// Seconds since the forge was last read for this repository (for every one: the one read
    /// longest ago); `None` when it never was.
    pub cached_age: Option<u64>,
    /// The five lanes, in [`Lane::ALL`] order, each possibly empty.
    pub lanes: Vec<BoardLane>,
    pub unplanned: Vec<Unplanned>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardLane {
    pub lane: Lane,
    pub cards: Vec<BoardCard>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardCard {
    /// `card:<repo id>#<n>` or `card:<team hash>/<id>`.
    pub key: String,
    pub title: String,
    pub repository: Option<String>,
    /// The issue or PR number of a mirrored card.
    pub number: Option<u64>,
    pub is_pull: bool,
    pub url: Option<String>,
    /// `open` or `closed` (forge state).
    pub state: String,
    pub lane: Lane,
    /// `forge`, `pin:<account>`, `inferred:<reason>`, `default`.
    pub status_by: String,
    /// Unix seconds the card entered its lane.
    pub since: Option<u64>,
    pub stalled: bool,
    /// `done` by a pin while the issue is still open (§7.2).
    #[serde(default)]
    pub pinned_open: bool,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
    pub iteration: Option<String>,
    /// Structural and confirmed session links.
    pub sessions: u64,
    /// Proposed links: the dashed "maybe N" chip.
    pub maybe: u64,
    /// Open or merged PR numbers linked to the card.
    pub pull_requests: Vec<u64>,
    /// The last status changes, newest first (at most 20).
    pub history: Vec<LaneChange>,
    /// CH6 (CHATS-IN-ONTOLOGY.md §7.3): where a team card came from, when that is known: the
    /// author's published chat (`[A17]`, `cards::origin`), or this person's own note. Absent
    /// otherwise, and from older builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came_from: Option<CameFrom>,
}

/// A card's "came from" (§7.3). Every string is other people's or said text: a reader escapes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameFrom {
    /// The chat's title.
    pub chat: String,
    /// `YYYY-MM-DD`.
    pub day: String,
    /// `acct:<host>/<login>` of the chat's author; `None` for this person's own chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// This person's note the card was made from (its text), with the turn the note points at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneChange {
    pub lane: Lane,
    /// `PR #88 opened by bob`, `pinned by acct:…`, `issue closed`, …
    pub cause: String,
    pub at: u64,
}

/// Sessions of a repository with no link (the Unplanned rail).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unplanned {
    pub repository: String,
    pub sessions: Vec<SessionRow>,
}

/// A session as the team sees it (from a packet; never its text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRow {
    /// The session's node key in the team store (`ses:<session ref>`).
    pub key: String,
    pub title: String,
    pub day: String,
    /// `acct:<host>/<login>`.
    pub author: String,
    pub branch: Option<String>,
}

/// `/team triage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Triage {
    /// `team` (a lead's view of everyone's proposals) or `own` (a member's sessions).
    pub scope: String,
    pub groups: Vec<TriageGroup>,
    /// Topic labels members' packets carry, by how many sessions named them (audit F8).
    pub topics: Vec<TopicCount>,
    pub concept_proposals: Vec<ProposalShown>,
    pub evaluation: Option<Evaluation>,
}

/// Proposals grouped by repository and branch (§6.3): confirming a branch confirms every
/// session of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriageGroup {
    pub repository: String,
    pub branch: Option<String>,
    pub sessions: Vec<SessionRow>,
    /// The top proposals (at most 3), best first.
    pub proposals: Vec<ProposalRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposalRow {
    pub card: String,
    pub title: String,
    pub share: f32,
    pub score: f32,
    /// At most 4.
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicCount {
    pub label: String,
    pub sessions: u64,
}

/// `/ontology`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OntologyView {
    /// The verified vocabulary's version (0 when there is none).
    pub version: u64,
    /// The viewer may edit (a roster lead).
    pub lead: bool,
    pub concepts: Vec<ConceptRow>,
    pub proposals: Vec<ProposalShown>,
}

/// A concept proposal as a lead's row shows it, with its [`ConceptProposal::row_hash`]: Approve
/// sends both, and the engine refuses a proposal that is not the one the row drew (T44-013).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalShown {
    #[serde(flatten)]
    pub proposal: ConceptProposal,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

impl From<ConceptProposal> for ProposalShown {
    fn from(proposal: ConceptProposal) -> Self {
        let hash = proposal.row_hash();
        Self { proposal, hash }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptRow {
    #[serde(flatten)]
    pub concept: Concept,
    /// Sessions linked to it (`Session about Concept`) in the team store.
    pub sessions: u64,
}
