//! The kanban (docs/design/KNOWLEDGE-CORE-2.md §7): a card's lane by the rule of §7.2, the board.
//! Signatures: TK0, FROZEN; bodies and goldens: TK4.
//!
//! Status = the first rule that applies: (1) forge state wins for `done`; (2) a lead's pin;
//! (3) a member's pin (assignee first, then newest); (4) inferred `review` (an open PR links,
//! structural); (5) inferred `doing` (a branch with a structural link and a commit or session in
//! the last `team.stalled_days`, or a confirmed session link); (6) `next` only by pin;
//! (7) `backlog`. Proposed links never move a card. T96-004: an open pull request (the forge's
//! own state) beats a pin to a lane before `review`: a pin holds until the forge is past it.
//! T96-003: a pull request that closes an issue of the board is a chip on the issue's card, not
//! a second card ([`closes`]).
//!
//! **The rows read (TK4's reading contract with the team store builder, TK2/TK6).**
//! - `Card` (`card:<repo id>#<n>` or `card:<team hash>/<id>`): label the title; `extra.state`
//!   (`open`/`closed`), `merged`, `is_pull`, `number`, `labels`, `assignees` (logins),
//!   `milestone`, `url`, `updated_at`, `repository` (`repo:<repo id>`, for a team-only card);
//!   `status`, `status_by`, `since`, `history` as [`record`] writes them.
//! - `links` edges into a card ([`hae_knowledge::Store::card_links`]) from `Session`,
//!   `Branch`, `PullRequest` or `Commit` nodes, with their `trust`; a `PullRequest`'s
//!   `extra.state`/`merged`/`number`. From an `Account`, source [`LOCAL`]: this machine's own
//!   work on the card that no published record says yet (T96-002).
//! - `pinned` edges `Account → Card`: `extra.lane`, `author`, `valid_from` (the line's time);
//!   the pin is a lead's when `extra.role` is `lead` (the roster when it was signed) or the
//!   `Account` node's `extra.role` is. A null `lane` is a pin taken back; a lead's takes back
//!   every pin made until then (T96-004).
//! - `Session` (`ses:<ref>`): label the title, `extra.day`, `author`; `works_on` its
//!   `Repository` and `Branch` (`branch:<repo id>@<name>`).
//! - Enumeration: the store has no listing by kind, so [`nodes_of`] walks every live edge from
//!   the level-0 nodes (`Team`, `Organization`, `Concept`, …) the overview names: a row the
//!   builder leaves unconnected to any of them is not on the board.

use std::collections::{BTreeMap, HashSet, VecDeque};

use hae_knowledge::{Edge, Node, NodeKind, Relation, Store, Trust};
use serde_json::{Value, json};

use crate::views::{Board, BoardCard, BoardLane, Lane, LaneChange, SessionRow, Unplanned};

/// The `source` of the rows that say what this person does on this machine: never published,
/// and kept by a rebuild (no file of the team repository holds them).
pub const LOCAL: &str = "local";

/// `extra.history` keeps this many changes.
pub const HISTORY_MAX: usize = 20;

const DAY: u64 = 86_400;

/// A card's computed status (stored on the `Card` node's `extra.status`, `extra.status_by`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub lane: Lane,
    /// `forge`, `pin:<account>`, `inferred:<reason>`, `default`.
    pub by: String,
    pub stalled: bool,
}

/// The status of `card` in the team store at `now`.
pub fn status(team: &dyn Store, card: &str, stalled_days: u32, now: u64) -> crate::Result<Status> {
    let node = team
        .node(card)?
        .filter(Node::live)
        .ok_or_else(|| crate::TeamError::Invalid(format!("no card {card}")))?;
    Ok(compute(team, &node, stalled_days, now, true)?.0)
}

/// What the rule saw besides the status: the board's chips.
#[derive(Default)]
struct Facts {
    sessions: u64,
    maybe: u64,
    pull_requests: Vec<u64>,
    pinned_open: bool,
}

fn compute(
    team: &dyn Store,
    card: &Node,
    stalled_days: u32,
    now: u64,
    // Count this machine's unpublished work ([`LOCAL`]): not for what leaves the machine.
    local: bool,
) -> crate::Result<(Status, Facts)> {
    let mut facts = Facts::default();
    let links = team.card_links(&card.key)?;
    let mut last_event = card.valid_from.max(u64_of(&card.extra, "updated_at"));
    let (mut open_pr, mut merged_pr, mut branch_recent, mut confirmed_session) =
        (false, false, false, false);
    let mut maybe: HashSet<i64> = HashSet::new();
    let mut sessions: HashSet<i64> = HashSet::new();
    for link in &links {
        let Some(src) = team.node_by_id(link.src)? else {
            continue;
        };
        if link.trust == Trust::Proposed {
            if !decided(team, &src)? {
                maybe.insert(src.id);
            }
            continue;
        }
        // T100-004: a link taken back is still an edge, of a person's own word.
        if !link.counts() {
            continue;
        }
        let at = link.valid_from.max(src.valid_from);
        match src.kind {
            NodeKind::PullRequest => {
                if let Some(n) = src.extra.get("number").and_then(Value::as_u64) {
                    facts.pull_requests.push(n);
                }
                last_event = last_event.max(at.max(u64_of(&src.extra, "updated_at")));
                if link.trust == Trust::Structural && is_open(&src.extra) {
                    open_pr = true;
                }
                if link.trust == Trust::Structural
                    && src.extra.get("merged").and_then(Value::as_bool) == Some(true)
                {
                    merged_pr = true;
                }
            }
            NodeKind::Session => {
                // Its branch and its person may both have linked it (T106-001).
                sessions.insert(src.id);
                facts.sessions = sessions.len() as u64;
                last_event = last_event.max(at);
                if link.trust == Trust::Confirmed {
                    confirmed_session = true;
                }
                if link.trust == Trust::Structural && recent(at, stalled_days, now) {
                    branch_recent = true;
                }
            }
            NodeKind::Branch | NodeKind::Commit => {
                last_event = last_event.max(at);
                if link.trust == Trust::Structural && recent(at, stalled_days, now) {
                    branch_recent = true;
                }
            }
            // This person's own work here (`LOCAL`): the link's time, not the account's.
            NodeKind::Account if local => {
                last_event = last_event.max(link.valid_from);
                branch_recent |=
                    link.trust == Trust::Structural && recent(link.valid_from, stalled_days, now);
                confirmed_session |= link.trust == Trust::Confirmed;
            }
            _ => {}
        }
    }
    facts.maybe = maybe.len() as u64;
    facts.pull_requests.sort_unstable();
    facts.pull_requests.dedup();
    // Rule 1: the issue closed, the card's own pull request merged, or a pull request linked by
    // the forge (structural) merged.
    let forge_done = merged_pr
        || card.extra.get("state").and_then(Value::as_str) == Some("closed")
        || card.extra.get("merged").and_then(Value::as_bool) == Some(true);
    // An open card that is itself a pull request is in review.
    let is_open_pull =
        card.extra.get("is_pull").and_then(Value::as_bool) == Some(true) && is_open(&card.extra);
    let in_review = open_pr || is_open_pull;
    let pin = (pins_of(team, card)?.into_iter().next())
        .filter(|(lane, _)| !in_review || *lane >= Lane::Review);
    let (lane, by) = if forge_done {
        (Lane::Done, "forge".to_owned())
    } else if let Some((lane, account)) = pin {
        // A team-only card has no issue to be still open.
        facts.pinned_open = lane == Lane::Done && card_number(card).is_some();
        (lane, format!("pin:{account}"))
    } else if in_review {
        (Lane::Review, "inferred:pr".to_owned())
    } else if branch_recent {
        (Lane::Doing, "inferred:branch".to_owned())
    } else if confirmed_session {
        (Lane::Doing, "inferred:session".to_owned())
    } else {
        (Lane::Backlog, "default".to_owned())
    };
    let stalled =
        matches!(lane, Lane::Doing | Lane::Review) && !recent(last_event, stalled_days, now);
    Ok((Status { lane, by, stalled }, facts))
}

/// Someone already said which card `session` is about (or that none is): its other proposals
/// are no longer a "maybe".
pub fn decided(team: &dyn Store, session: &Node) -> crate::Result<bool> {
    if session.extra.get("no_card").and_then(Value::as_bool) == Some(true) {
        return Ok(true);
    }
    Ok(neighbours(team, session, Relation::Links, true)?
        .iter()
        .any(|(e, n)| n.kind == NodeKind::Card && e.counts()))
}

/// The issue's card that `card`, a pull request, closes, when that card says it all: the pull
/// request is a chip on it (T96-003). `None` for an issue, for a pull request that closes none
/// (or one the forge never listed), and while it is open after its issue was closed.
pub fn closes(team: &dyn Store, card: &Node) -> crate::Result<Option<Node>> {
    if card.extra.get("is_pull").and_then(Value::as_bool) != Some(true) {
        return Ok(None);
    }
    let Some(pr) = (card.key.strip_prefix("card:"))
        .map(|id| team.node(&format!("pr:{id}")))
        .transpose()?
        .flatten()
        .filter(Node::live)
    else {
        return Ok(None);
    };
    let issues = neighbours(team, &pr, Relation::Links, true)?;
    Ok(issues.into_iter().map(|(_, n)| n).find(|n| {
        n.kind == NodeKind::Card
            && n.key != card.key
            && n.extra.get("is_pull").and_then(Value::as_bool) != Some(true)
            && n.extra.get("state").is_some()
            && (is_open(&n.extra) || !is_open(&card.extra))
    }))
}

/// The cards the board shows, sorted by key.
pub fn cards(team: &dyn Store) -> crate::Result<Vec<Node>> {
    let mut out = Vec::new();
    for card in nodes_of(team, &[NodeKind::Card])? {
        if closes(team, &card)?.is_none() {
            out.push(card);
        }
    }
    Ok(out)
}

fn recent(at: u64, stalled_days: u32, now: u64) -> bool {
    now.saturating_sub(at) <= u64::from(stalled_days) * DAY
}

fn is_open(extra: &Value) -> bool {
    extra.get("state").and_then(Value::as_str) != Some("closed")
        && extra.get("merged").and_then(Value::as_bool) != Some(true)
}

fn u64_of(extra: &Value, key: &str) -> u64 {
    extra.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// The pins that stand on `card` (its key), the one that counts first: a lead's, else a member's
/// (the card's assignee first), the newest of each. A lane and `acct:<host>/<login>`.
pub fn pins(team: &dyn Store, card: &str) -> crate::Result<Vec<(Lane, String)>> {
    match team.node(card)?.filter(Node::live) {
        Some(card) => pins_of(team, &card),
        None => Ok(Vec::new()),
    }
}

/// Rules 2 and 3, over the live `pinned` edges.
fn pins_of(team: &dyn Store, card: &Node) -> crate::Result<Vec<(Lane, String)>> {
    let assignees: Vec<&str> = (card.extra.get("assignees").and_then(Value::as_array))
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut edges = team.edges_of(card.id)?;
    edges.retain(|e| e.relation == Relation::Pinned && e.dst == card.id && e.valid_to.is_none());
    let by_lead = |e: &Edge| e.extra.get("role").and_then(Value::as_str) == Some("lead");
    // T96-004: a lead's unpin takes back every pin made until then.
    let taken_back = (edges.iter())
        .filter(|e| by_lead(e) && e.extra.get("lane").is_some_and(Value::is_null))
        .map(|e| e.valid_from)
        .max();
    // (lead, assignee, time, edge id) ranks a pin; the highest counts.
    let mut out = Vec::new();
    for edge in edges {
        let Some(lane) = (edge.extra.get("lane").or_else(|| edge.extra.get("status")))
            .and_then(Value::as_str)
            .and_then(Lane::parse)
        else {
            continue;
        };
        if taken_back.is_some_and(|at| edge.valid_from <= at) {
            continue;
        }
        let Some(account) = team.node_by_id(edge.src)? else {
            continue;
        };
        let lead =
            by_lead(&edge) || account.extra.get("role").and_then(Value::as_str) == Some("lead");
        let who = edge.author.unwrap_or(account.key);
        let login = who.rsplit('/').next().unwrap_or("");
        let rank = (lead, assignees.contains(&login), edge.valid_from, edge.id);
        out.push((rank, lane, who));
    }
    out.sort_by_key(|(rank, ..)| std::cmp::Reverse(*rank));
    Ok(out.into_iter().map(|(_, lane, who)| (lane, who)).collect())
}

/// Every live node of `kinds` reachable from the store's level-0 nodes over live edges (see the
/// module's reading contract), sorted by key.
// shortcut: a walk because `Store` has no listing by kind; a `Store` method when the trait reopens.
pub fn nodes_of(team: &dyn Store, kinds: &[NodeKind]) -> crate::Result<Vec<Node>> {
    let mut queue: VecDeque<Node> = VecDeque::new();
    let mut seen: HashSet<i64> = HashSet::new();
    for key in team.overview()?.sizes.keys() {
        if let Some(n) = team.node(key)?.filter(Node::live)
            && seen.insert(n.id)
        {
            queue.push_back(n);
        }
    }
    let mut out = Vec::new();
    while let Some(n) = queue.pop_front() {
        for e in team.edges_of(n.id)? {
            let other = if e.src == n.id { e.dst } else { e.src };
            if seen.insert(other)
                && let Some(m) = team.node_by_id(other)?.filter(Node::live)
            {
                queue.push_back(m);
            }
        }
        if kinds.contains(&n.kind) {
            out.push(n);
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(out)
}

/// What no file of the team repository holds, for [`crate::rebuild`]: the forge's rows of the
/// repositories in `scope` (cards with their lane history, pull requests, the last poll) and
/// the [`LOCAL`] links to their cards.
pub(crate) fn mirrored(
    team: &dyn Store,
    scope: Option<&crate::Scope>,
) -> crate::Result<hae_knowledge::Batch> {
    let kinds = [
        NodeKind::Team,
        NodeKind::Account,
        NodeKind::Repository,
        NodeKind::Card,
        NodeKind::PullRequest,
    ];
    let found = nodes_of(team, &kinds)?;
    let in_scope = |key: &str| scope.is_none_or(|s| s.contains(key));
    let mut keys: BTreeMap<i64, String> = BTreeMap::new();
    let mut batch = hae_knowledge::Batch::default();
    let by = |e: &Edge| e.extra.get("by").and_then(Value::as_str).map(str::to_owned);
    for n in &found {
        let forge = n.source == "forge"
            && match n.kind {
                NodeKind::Repository => in_scope(&n.key),
                // `card:<repo id>#<n>`, `pr:<repo id>#<n>`
                _ => (n
                    .key
                    .split_once(':')
                    .and_then(|(_, id)| id.rsplit_once('#')))
                .is_some_and(|(id, _)| in_scope(&format!("repo:{id}"))),
            };
        if forge {
            batch.nodes.push(renew(n, n.extra.clone()));
        } else if n.kind == NodeKind::Team
            || (n.kind == NodeKind::Account
                && (team.edges_of(n.id)?.iter()).any(|e| by(e).as_deref() == Some(LOCAL)))
        {
            // the ends of the kept edges; the clone's own files write them again
            batch.nodes.push(renew(n, json!({})));
        } else {
            continue;
        }
        keys.insert(n.id, n.key.clone());
    }
    for n in &found {
        for e in team.edges_of(n.id)? {
            let Some(source) = by(&e).filter(|b| b == "forge" || b == LOCAL) else {
                continue;
            };
            if e.src != n.id || e.valid_to.is_some() {
                continue;
            }
            if let (Some(src), Some(dst)) = (keys.get(&e.src), keys.get(&e.dst)) {
                batch.edges.push(hae_knowledge::NewEdge {
                    src_key: src.clone(),
                    dst_key: dst.clone(),
                    relation: e.relation,
                    origin: e.origin,
                    source,
                    confidence: e.confidence,
                    evidence: e.evidence,
                    valid_from: e.valid_from,
                    trust: e.trust,
                    author: e.author,
                    packet: e.packet,
                    extra: e.extra,
                });
            }
        }
    }
    Ok(batch)
}

/// `n` as a batch writes it, with `extra`.
fn renew(n: &Node, extra: Value) -> hae_knowledge::NewNode {
    hae_knowledge::NewNode {
        key: n.key.clone(),
        kind: n.kind,
        label: n.label.clone(),
        text: n.text.clone(),
        origin: n.origin,
        source: n.source.clone(),
        confidence: n.confidence,
        evidence: n.evidence.clone(),
        valid_from: n.valid_from,
        extra,
        trust: n.trust,
        author: n.author.clone(),
        packet: n.packet.clone(),
    }
}

/// The live neighbours of `node` over `relation` in one direction, with the edge.
pub fn neighbours(
    store: &dyn Store,
    node: &Node,
    relation: Relation,
    outgoing: bool,
) -> crate::Result<Vec<(Edge, Node)>> {
    let mut out = Vec::new();
    for e in store.edges_of(node.id)? {
        let (from, to) = if outgoing {
            (e.src, e.dst)
        } else {
            (e.dst, e.src)
        };
        if e.relation != relation || from != node.id || e.valid_to.is_some() {
            continue;
        }
        if let Some(n) = store.node_by_id(to)?.filter(Node::live) {
            out.push((e, n));
        }
    }
    Ok(out)
}

/// T100-003: what an answer about `node`, a card or a pull request, says of where it stands: the
/// card's lane, the issue's and each linked pull request's state on the forge, and how old the
/// forge's part is (the last sync that read its repository). `None` for any other row.
pub fn state_line(
    team: &dyn Store,
    node: &Node,
    stalled_days: u32,
    now: u64,
) -> crate::Result<Option<String>> {
    let on_forge = |extra: &Value| match extra.get("state").and_then(Value::as_str) {
        _ if extra.get("merged").and_then(Value::as_bool) == Some(true) => Some("merged"),
        Some("closed") => Some("closed"),
        Some(_) => Some("open"),
        None => None,
    };
    let mut parts = Vec::new();
    let repo = match node.kind {
        NodeKind::Card => {
            let (status, _) = compute(team, node, stalled_days, now, true)?;
            parts.push(format!("lane {}", status.lane.as_str()));
            if status.stalled {
                parts.push("stalled".to_owned());
            }
            let pull = node.extra.get("is_pull").and_then(Value::as_bool) == Some(true);
            let what = if pull { "pull request" } else { "issue" };
            // T106-006: a team-only card has a state and no issue.
            match card_number(node) {
                Some(_) => parts.extend(on_forge(&node.extra).map(|s| format!("{what} {s}"))),
                None => parts.push("the team's own card, no issue".to_owned()),
            }
            // A mirrored card's own pull request says the same again.
            let own = node.key.replacen("card:", "pr:", 1);
            for (e, pr) in neighbours(team, node, Relation::Links, false)? {
                if pr.kind == NodeKind::PullRequest
                    && pr.key != own
                    && e.trust != Trust::Proposed
                    && let (Some(n), Some(s)) = (u64_at(&pr.extra, "number"), on_forge(&pr.extra))
                {
                    parts.push(format!("pull request #{n} {s}"));
                }
            }
            // A team-only card is on no forge.
            if card_number(node).is_none() {
                return Ok(Some(parts.join(" · ")));
            }
            card_repository(node)
        }
        NodeKind::PullRequest => {
            parts.extend(on_forge(&node.extra).map(|s| format!("pull request {s}")));
            (node
                .key
                .strip_prefix("pr:")
                .and_then(|k| k.rsplit_once('#')))
            .map(|(id, _)| format!("repo:{id}"))
        }
        _ => return Ok(None),
    };
    let polled = match repo {
        Some(r) => (team.node(&r)?.filter(Node::live))
            .and_then(|r| r.extra.get("forge_polled_at").and_then(Value::as_u64)),
        None => None,
    };
    parts.push(match polled {
        Some(at) => format!("the forge as of {}", ago(now.saturating_sub(at))),
        None => "its repository was not read from the forge yet".to_owned(),
    });
    Ok(Some(parts.join(" · ")))
}

fn u64_at(extra: &Value, key: &str) -> Option<u64> {
    extra.get(key).and_then(Value::as_u64)
}

/// `40 seconds ago`, `3 minutes ago`, `2 hours ago`, `5 days ago`.
fn ago(secs: u64) -> String {
    let (n, unit) = match secs {
        0..60 => (secs, "second"),
        60..3_600 => (secs / 60, "minute"),
        3_600..DAY => (secs / 3_600, "hour"),
        _ => (secs / DAY, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// The repository of a card: its key's `<repo id>` (a mirrored card) or `extra.repository`.
pub fn card_repository(card: &Node) -> Option<String> {
    if let Some(r) = card.extra.get("repository").and_then(Value::as_str) {
        return Some(r.to_owned());
    }
    let id = card.key.strip_prefix("card:")?;
    let (repo, n) = id.rsplit_once('#')?;
    (n.parse::<u64>().is_ok() && repo.matches('/').count() >= 2).then(|| format!("repo:{repo}"))
}

/// A card's key as a person reads it: `owner/name#n`, or a team-only card's whole key.
pub fn short(card: &str) -> &str {
    match (card.strip_prefix("card:"), card.contains('#')) {
        (Some(id), true) => id.split_once('/').map_or(id, |(_, rest)| rest),
        _ => card,
    }
}

/// The issue or PR number of a mirrored card.
pub(crate) fn card_number(card: &Node) -> Option<u64> {
    (card.extra.get("number").and_then(Value::as_u64))
        .or_else(|| card.key.rsplit_once('#')?.1.parse().ok())
}

/// A session as the team sees it, and its repository.
pub(crate) fn session_row(
    store: &dyn Store,
    session: &Node,
) -> crate::Result<(SessionRow, Option<String>)> {
    let mut repository = None;
    let mut branch = None;
    for (_, n) in neighbours(store, session, Relation::WorksOn, true)? {
        match n.kind {
            NodeKind::Repository => repository = Some(n.key.clone()),
            NodeKind::Branch => branch = Some(branch_name(&n)),
            _ => {}
        }
    }
    let row = SessionRow {
        key: session.key.clone(),
        title: session.label.clone(),
        day: (session.extra.get("day").and_then(Value::as_str))
            .map_or_else(|| day_of(session.valid_from), str::to_owned),
        author: session.author.clone().unwrap_or_default(),
        branch,
    };
    Ok((row, repository))
}

/// A `Branch` node's name: the key after `@` (`branch:<repo id>@<name>`), else the label.
pub(crate) fn branch_name(branch: &Node) -> String {
    branch
        .key
        .split_once('@')
        .map_or_else(|| branch.label.clone(), |(_, n)| n.to_owned())
}

fn day_of(at: u64) -> String {
    chrono::DateTime::from_timestamp(i64::try_from(at).unwrap_or(0), 0)
        .unwrap_or_default()
        .format("%Y-%m-%d")
        .to_string()
}

/// How long ago the forge was read for `repository` (`None`: the one read longest ago).
pub fn forge_age(
    team: &dyn Store,
    repository: Option<&str>,
    now: u64,
) -> crate::Result<Option<u64>> {
    let repositories = match repository {
        Some(key) => team.node(key)?.filter(Node::live).into_iter().collect(),
        None => nodes_of(team, &[NodeKind::Repository])?,
    };
    Ok((repositories.iter())
        .filter_map(|r| r.extra.get("forge_polled_at")?.as_u64())
        .min()
        .map(|at| now.saturating_sub(at)))
}

/// The board of `repository` (or every repository in scope).
pub fn board(
    team: &dyn Store,
    repository: Option<&str>,
    stalled_days: u32,
    now: u64,
) -> crate::Result<Board> {
    board_of(team, repository, stalled_days, now, true)
}

/// T133-002: the board as the team's files say it, for what leaves this machine: nothing of
/// [`LOCAL`] moves a card, dates it or marks it stalled.
pub fn published_board(
    team: &dyn Store,
    repository: Option<&str>,
    stalled_days: u32,
    now: u64,
) -> crate::Result<Board> {
    board_of(team, repository, stalled_days, now, false)
}

fn board_of(
    team: &dyn Store,
    repository: Option<&str>,
    stalled_days: u32,
    now: u64,
    local: bool,
) -> crate::Result<Board> {
    let nodes = nodes_of(team, &[NodeKind::Card, NodeKind::Session])?;
    let mut lanes: BTreeMap<Lane, Vec<BoardCard>> =
        Lane::ALL.iter().map(|l| (*l, Vec::new())).collect();
    for card in nodes.iter().filter(|n| n.kind == NodeKind::Card) {
        let repo = card_repository(card);
        if repository.is_some_and(|r| repo.as_deref() != Some(r)) || closes(team, card)?.is_some() {
            continue;
        }
        let (status, facts) = compute(team, card, stalled_days, now, local)?;
        // A number or a key someone once named and no file or forge ever described: nothing is
        // left to show once its pin and links are gone (T96-005).
        if card.label == card.key && status.by == "default" && facts.maybe == 0 {
            continue;
        }
        let strings = |key: &str| -> Vec<String> {
            (card.extra.get(key).and_then(Value::as_array))
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let history: Vec<LaneChange> = (card.extra.get("history").cloned())
            .and_then(|h| serde_json::from_value(h).ok())
            .unwrap_or_default();
        let (lane_key, since_key) = match local {
            true => ("status", "since"),
            false => ("published_status", "published_since"),
        };
        let since = (card.extra.get(lane_key).and_then(Value::as_str)
            == Some(status.lane.as_str()))
        .then(|| card.extra.get(since_key).and_then(Value::as_u64))
        .flatten();
        lanes.entry(status.lane).or_default().push(BoardCard {
            key: card.key.clone(),
            title: card.label.clone(),
            repository: repo,
            number: card_number(card),
            is_pull: card.extra.get("is_pull").and_then(Value::as_bool) == Some(true),
            url: card
                .extra
                .get("url")
                .and_then(Value::as_str)
                .map(str::to_owned),
            state: (card.extra.get("state").and_then(Value::as_str))
                .unwrap_or("open")
                .to_owned(),
            lane: status.lane,
            status_by: status.by,
            since,
            stalled: status.stalled,
            pinned_open: facts.pinned_open
                && card.extra.get("state").and_then(Value::as_str) != Some("closed"),
            assignees: strings("assignees"),
            labels: strings("labels"),
            iteration: (card.extra.get("milestone").and_then(Value::as_str)).map(str::to_owned),
            sessions: facts.sessions,
            maybe: facts.maybe,
            pull_requests: facts.pull_requests,
            history,
            came_from: match crate::cards::origin(team, card) {
                Some(row) => {
                    let (row, _) = session_row(team, &row)?;
                    Some(crate::views::CameFrom {
                        chat: row.title,
                        day: row.day,
                        author: Some(row.author).filter(|a| !a.is_empty()),
                        note: None,
                        turn: None,
                    })
                }
                None => None,
            },
        });
    }
    let mut unplanned: BTreeMap<String, Vec<SessionRow>> = BTreeMap::new();
    for session in nodes.iter().filter(|n| n.kind == NodeKind::Session) {
        let linked = neighbours(team, session, Relation::Links, true)?
            .iter()
            .any(|(e, _)| e.counts());
        if linked {
            continue;
        }
        let (row, repo) = session_row(team, session)?;
        let Some(repo) = repo else { continue };
        if repository.is_some_and(|r| r != repo) {
            continue;
        }
        unplanned.entry(repo).or_default().push(row);
    }
    Ok(Board {
        repository: repository.map(str::to_owned),
        cached_age: forge_age(team, repository, now)?,
        lanes: lanes
            .into_iter()
            .map(|(lane, cards)| BoardLane { lane, cards })
            .collect(),
        unplanned: unplanned
            .into_iter()
            .map(|(repository, mut sessions)| {
                sessions.sort_by(|a, b| b.day.cmp(&a.day).then(a.key.cmp(&b.key)));
                Unplanned {
                    repository,
                    sessions,
                }
            })
            .collect(),
    })
}

/// Store every card's status on its node (`extra.status`, `status_by`, `since`, `stalled`) and
/// a changed lane in `extra.history` (newest first, at most [`HISTORY_MAX`]) with `cause`: the
/// engine runs it after each sync (§7.2: every status change is an event with cause and time).
/// The number of cards whose lane changed.
pub fn record(team: &dyn Store, stalled_days: u32, now: u64) -> crate::Result<u64> {
    let mut batch = hae_knowledge::Batch::default();
    let mut changed = 0;
    for card in nodes_of(team, &[NodeKind::Card])? {
        let (status, _) = compute(team, &card, stalled_days, now, true)?;
        // T133-002: the day of the lane the export says, kept apart from this machine's.
        let published = compute(team, &card, stalled_days, now, false)?
            .0
            .lane
            .as_str();
        let moved = card.extra.get("published_status").and_then(Value::as_str) != Some(published);
        let before = card.extra.get("status").and_then(Value::as_str);
        let same = !moved
            && before == Some(status.lane.as_str())
            && card.extra.get("status_by").and_then(Value::as_str) == Some(status.by.as_str())
            && card.extra.get("stalled").and_then(Value::as_bool) == Some(status.stalled);
        if same {
            continue;
        }
        let mut extra = card.extra.clone();
        if !extra.is_object() {
            extra = json!({});
        }
        if before != Some(status.lane.as_str()) {
            changed += 1;
            let mut history: Vec<LaneChange> = (extra.get("history").cloned())
                .and_then(|h| serde_json::from_value(h).ok())
                .unwrap_or_default();
            history.insert(
                0,
                LaneChange {
                    lane: status.lane,
                    cause: cause(&status.by),
                    at: now,
                },
            );
            history.truncate(HISTORY_MAX);
            extra["history"] = json!(history);
            extra["since"] = json!(now);
        }
        if moved {
            extra["published_status"] = json!(published);
            extra["published_since"] = json!(now);
        }
        extra["status"] = json!(status.lane.as_str());
        extra["status_by"] = json!(status.by);
        extra["stalled"] = json!(status.stalled);
        batch.nodes.push(renew(&card, extra));
    }
    if !batch.nodes.is_empty() {
        team.apply(batch, now)?;
    }
    Ok(changed)
}

/// `/knowledge me`'s cards (§4.3; TK6): the cards `account`'s sessions link to (confirmed or
/// structural; a proposal is not the person's card), with their lane and how many of the
/// person's sessions link each. By lane order, then key.
pub fn me_cards(
    team: &dyn Store,
    account: &str,
    stalled_days: u32,
    now: u64,
) -> crate::Result<Vec<hae_knowledge::MeCard>> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for s in nodes_of(team, &[NodeKind::Session])? {
        if s.author.as_deref() != Some(account) {
            continue;
        }
        let cards: std::collections::BTreeSet<String> =
            (neighbours(team, &s, Relation::Links, true)?.into_iter())
                .filter(|(e, card)| card.kind == NodeKind::Card && e.counts())
                .map(|(_, card)| card.key)
                .collect();
        for card in cards {
            *counts.entry(card).or_default() += 1;
        }
    }
    let mut out = Vec::new();
    for (key, sessions) in counts {
        let Some(card) = team.node(&key)?.filter(Node::live) else {
            continue;
        };
        let (status, _) = compute(team, &card, stalled_days, now, true)?;
        out.push(hae_knowledge::MeCard {
            repository: card_repository(&card).unwrap_or_default(),
            title: card.label.clone(),
            lane: status.lane.as_str().to_owned(),
            key,
            sessions,
        });
    }
    let rank =
        |l: &str| Lane::parse(l).map_or(9, |l| Lane::ALL.iter().position(|x| *x == l).unwrap_or(9));
    out.sort_by(|a, b| rank(&a.lane).cmp(&rank(&b.lane)).then(a.key.cmp(&b.key)));
    Ok(out)
}

fn cause(by: &str) -> String {
    match by {
        "forge" => "closed on the forge".to_owned(),
        "inferred:pr" => "pull request open".to_owned(),
        "inferred:branch" => "branch active".to_owned(),
        "inferred:session" => "confirmed session".to_owned(),
        "default" => "nothing started".to_owned(),
        by => match by.strip_prefix("pin:") {
            Some(who) => format!("pinned by {who}"),
            None => by.to_owned(),
        },
    }
}
