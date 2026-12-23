//! The kanban (docs/design/KNOWLEDGE-CORE-2.md §7): a card's lane by the rule of §7.2, the board.
//! Signatures: TK0, FROZEN; bodies and goldens: TK4.
//!
//! Status = the first rule that applies: (1) forge state wins for `done`; (2) a lead's pin;
//! (3) a member's pin (assignee first, then newest); (4) inferred `review` (an open PR links,
//! structural); (5) inferred `doing` (a branch with a structural link and a commit or session in
//! the last `team.stalled_days`, or a confirmed session link); (6) `next` only by pin;
//! (7) `backlog`. Proposed links never move a card.
//!
//! **The rows read (TK4's reading contract with the team store builder, TK2/TK6).**
//! - `Card` (`card:<repo id>#<n>` or `card:<team hash>/<id>`): label the title; `extra.state`
//!   (`open`/`closed`), `merged`, `is_pull`, `number`, `labels`, `assignees` (logins),
//!   `milestone`, `url`, `updated_at`, `repository` (`repo:<repo id>`, for a team-only card);
//!   `status`, `status_by`, `since`, `history` as [`record`] writes them.
//! - `links` edges into a card ([`hae_knowledge::Store::card_links`]) from `Session`,
//!   `Branch`, `PullRequest` or `Commit` nodes, with their `trust`; a `PullRequest`'s
//!   `extra.state`/`merged`/`number`.
//! - `pinned` edges `Account → Card`: `extra.lane`, `author`, `valid_from` (the line's time);
//!   the pin is a lead's when `extra.role` is `lead` (the roster at apply time) or the
//!   `Account` node's `extra.role` is.
//! - `Session` (`ses:<ref>`): label the title, `extra.day`, `author`; `works_on` its
//!   `Repository` and `Branch` (`branch:<repo id>@<name>`).
//! - Enumeration: the store has no listing by kind, so [`nodes_of`] walks every live edge from
//!   the level-0 nodes (`Team`, `Organization`, `Concept`, …) the overview names: a row the
//!   builder leaves unconnected to any of them is not on the board.

use std::collections::{BTreeMap, HashSet, VecDeque};

use hae_knowledge::{Edge, Node, NodeKind, Relation, Store, Trust};
use serde_json::{Value, json};

use crate::views::{Board, BoardCard, BoardLane, Lane, LaneChange, SessionRow, Unplanned};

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
    Ok(compute(team, &node, stalled_days, now)?.0)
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
) -> crate::Result<(Status, Facts)> {
    let mut facts = Facts::default();
    let links = team.card_links(&card.key)?;
    let mut last_event = card.valid_from.max(u64_of(&card.extra, "updated_at"));
    let (mut open_pr, mut merged_pr, mut branch_recent, mut confirmed_session) =
        (false, false, false, false);
    for link in &links {
        let Some(src) = team.node_by_id(link.src)? else {
            continue;
        };
        if link.trust == Trust::Proposed {
            facts.maybe += 1;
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
                facts.sessions += 1;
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
            _ => {}
        }
    }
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
    let (lane, by) = if forge_done {
        (Lane::Done, "forge".to_owned())
    } else if let Some((lane, account)) = pin(team, card)? {
        facts.pinned_open = lane == Lane::Done;
        (lane, format!("pin:{account}"))
    } else if open_pr || is_open_pull {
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

/// Rules 2 and 3: the newest lead's pin, else a member's (the card's assignee first, then the
/// newest). `None` when no live pin names a lane.
fn pin(team: &dyn Store, card: &Node) -> crate::Result<Option<(Lane, String)>> {
    let assignees: Vec<&str> = (card.extra.get("assignees").and_then(Value::as_array))
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    // (lead, assignee, time, edge id) ranks a pin; the highest wins.
    type Rank = (bool, bool, u64, i64);
    let mut best: Option<(Rank, Lane, String)> = None;
    for edge in team.edges_of(card.id)? {
        if edge.relation != Relation::Pinned || edge.dst != card.id || edge.valid_to.is_some() {
            continue;
        }
        let Some(lane) = (edge.extra.get("lane").or_else(|| edge.extra.get("status")))
            .and_then(Value::as_str)
            .and_then(Lane::parse)
        else {
            continue;
        };
        let Some(account) = team.node_by_id(edge.src)? else {
            continue;
        };
        let who = edge.author.clone().unwrap_or_else(|| account.key.clone());
        let lead = edge.extra.get("role").and_then(Value::as_str) == Some("lead")
            || account.extra.get("role").and_then(Value::as_str) == Some("lead");
        let login = who.rsplit('/').next().unwrap_or("");
        let rank = (lead, assignees.contains(&login), edge.valid_from, edge.id);
        if best.as_ref().is_none_or(|(r, ..)| rank > *r) {
            best = Some((rank, lane, who));
        }
    }
    Ok(best.map(|(_, lane, who)| (lane, who)))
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

/// The repository of a card: its key's `<repo id>` (a mirrored card) or `extra.repository`.
pub(crate) fn card_repository(card: &Node) -> Option<String> {
    if let Some(r) = card.extra.get("repository").and_then(Value::as_str) {
        return Some(r.to_owned());
    }
    let id = card.key.strip_prefix("card:")?;
    let (repo, n) = id.rsplit_once('#')?;
    (n.parse::<u64>().is_ok() && repo.matches('/').count() >= 2).then(|| format!("repo:{repo}"))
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

/// The board of `repository` (or every repository in scope).
pub fn board(
    team: &dyn Store,
    repository: Option<&str>,
    stalled_days: u32,
    now: u64,
) -> crate::Result<Board> {
    let nodes = nodes_of(team, &[NodeKind::Card, NodeKind::Session])?;
    let mut lanes: BTreeMap<Lane, Vec<BoardCard>> =
        Lane::ALL.iter().map(|l| (*l, Vec::new())).collect();
    for card in nodes.iter().filter(|n| n.kind == NodeKind::Card) {
        let repo = card_repository(card);
        if repository.is_some_and(|r| repo.as_deref() != Some(r)) {
            continue;
        }
        let (status, facts) = compute(team, card, stalled_days, now)?;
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
        let since = (card.extra.get("status").and_then(Value::as_str)
            == Some(status.lane.as_str()))
        .then(|| card.extra.get("since").and_then(Value::as_u64))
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
            .any(|(e, _)| e.trust != Trust::Proposed);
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
        cached_age: None,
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
        let (status, _) = compute(team, &card, stalled_days, now)?;
        let before = card.extra.get("status").and_then(Value::as_str);
        let same = before == Some(status.lane.as_str())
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
        extra["status"] = json!(status.lane.as_str());
        extra["status_by"] = json!(status.by);
        extra["stalled"] = json!(status.stalled);
        batch.nodes.push(hae_knowledge::NewNode {
            key: card.key.clone(),
            kind: card.kind,
            label: card.label.clone(),
            text: card.text.clone(),
            origin: card.origin,
            source: card.source.clone(),
            confidence: card.confidence,
            evidence: card.evidence.clone(),
            valid_from: card.valid_from,
            extra,
            trust: card.trust,
            author: card.author.clone(),
            packet: card.packet.clone(),
        });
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
        for (e, card) in neighbours(team, &s, Relation::Links, true)? {
            if card.kind == NodeKind::Card && e.trust != Trust::Proposed {
                *counts.entry(card.key).or_default() += 1;
            }
        }
    }
    let mut out = Vec::new();
    for (key, sessions) in counts {
        let Some(card) = team.node(&key)?.filter(Node::live) else {
            continue;
        };
        let (status, _) = compute(team, &card, stalled_days, now)?;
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
