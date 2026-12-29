//! A chat's place in the SQLite store (docs/design/CHATS-IN-ONTOLOGY.md §4.3, §5, §6.1; CH3):
//! `made` (the SQL over `edges_session`, `edges_dst` and `extra`, tested against
//! `MemStore::made`, the reference), the chat lines of `recent`, the groups of a chat's `open`,
//! the shape of a chat hit of `find`, and the rows of `/knowledge chats`. Every text here is
//! the store's: the renderings (`query.rs`) quote, sanitize and cut it.

use super::{EDGE_COLS, Sql, degree, edge_row, live_node, node_by_id};
use crate::prov::Guess;
use crate::query::{
    ChatChange, ChatHit, ChatRow, Found, Group, HIT_CHANGES, NodeRef, SAID_CHARS, said_quote, terms,
};
use crate::types::{
    CHANGE_KEY, Edge, How, Made, MadeCommit, MadeHunk, MadeIn, MadeTurn, Node, NodeKind, Partly,
    Relation, unknown,
};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, BTreeSet};

/// `YYYY-MM-DD` of a unix time (UTC).
pub(crate) fn day(at: u64) -> String {
    chrono::DateTime::from_timestamp(at as i64, 0)
        .unwrap_or_default()
        .format("%Y-%m-%d")
        .to_string()
}

fn edges_where(c: &Connection, filter: &str, args: impl rusqlite::Params) -> Sql<Vec<Edge>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {EDGE_COLS} FROM edges WHERE valid_to IS NULL AND {filter} ORDER BY id"
    ))?;
    st.query_map(args, edge_row)?.collect()
}

fn live_by_id(c: &Connection, id: i64) -> Sql<Option<Node>> {
    Ok(node_by_id(c, id)?.filter(Node::live))
}

/// The `produced` commits of a chat's `Session` row, live, newest commit first.
fn produced(c: &Connection, ses: i64) -> Sql<Vec<(Node, How, Option<Partly>)>> {
    let mut out = Vec::new();
    for e in edges_where(c, "src = ?1 AND relation = 'produced'", [ses])? {
        if let (Some(commit), Some(how)) = (
            live_by_id(c, e.dst)?,
            e.extra["how"].as_str().and_then(How::parse),
        ) {
            out.push((commit, how, crate::prov::partly(&e.extra)));
        }
    }
    out.sort_by(|a, b| {
        b.0.valid_from
            .cmp(&a.0.valid_from)
            .then(a.0.key.cmp(&b.0.key))
    });
    Ok(out)
}

/// AR1: the `probable` commits not read yet, the newest first ([`crate::Store::guessed`]).
pub(super) fn guessed(c: &Connection) -> Sql<Vec<Guess>> {
    let mut out: Vec<Guess> = c
        .prepare_cached(
            "SELECT s.key, n.key, n.valid_from, e.extra FROM edges e JOIN nodes s ON s.id = e.src \
             JOIN nodes n ON n.id = e.dst WHERE e.relation = 'produced' AND e.valid_to IS NULL \
             AND e.trust = 'proposed' AND s.valid_to IS NULL AND n.valid_to IS NULL",
        )?
        .query_map([], |r| {
            let (ses, commit, time, extra): (String, String, i64, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            let extra = serde_json::from_str(&extra).unwrap_or_default();
            let time = u64::try_from(time).unwrap_or(0);
            Ok(Guess::of(&ses, &commit, time, &extra))
        })?
        .filter_map(Sql::transpose)
        .collect::<Sql<_>>()?;
    Guess::sort(&mut out);
    Ok(out)
}

/// §4.3, the same answer as `MemStore::made` (the reference; `tests/chats_read.rs` compares
/// them on one fixture): the chats whose changes name a file, whose turns touch a symbol, that
/// produced a commit or link a card; per chat its turns with their hunks and the `produced`
/// commits that touch the subject's file (all of them for a card). Newest chat first. The
/// hunks' `now` and the answer's `now` need the file: the engine fills them.
pub(super) fn made(c: &Connection, subject: &Node, limit: u32) -> Sql<Made> {
    type Turns = BTreeMap<u32, (String, BTreeSet<(u32, u32)>)>;
    let mut chats: BTreeMap<String, (Turns, Vec<MadeCommit>)> = BTreeMap::new();
    for e in edges_where(c, "dst = ?1", [subject.id])? {
        let Some(src) = live_by_id(c, e.src)? else {
            continue;
        };
        match (subject.kind, src.kind, e.relation) {
            (NodeKind::File, NodeKind::Call, Relation::Touches)
            | (NodeKind::Symbol, NodeKind::Turn, Relation::Touches) => {
                let kind = match (subject.kind, e.extra.get(CHANGE_KEY)) {
                    (NodeKind::Symbol, _) => "edited".to_owned(),
                    (_, Some(serde_json::Value::String(k))) => k.clone(),
                    _ => continue,
                };
                let session = (e.evidence.session.clone()).or_else(|| src.evidence.session.clone());
                let (Some(session), Some(turn)) = (session, e.evidence.turn) else {
                    continue;
                };
                let turns = &mut chats.entry(session).or_default().0;
                let entry = turns.entry(turn).or_insert((kind, BTreeSet::new()));
                if let Some(a) = e.evidence.start {
                    entry.1.insert((a, e.evidence.end.unwrap_or(a)));
                }
            }
            (NodeKind::Commit, NodeKind::Session, Relation::Produced) => {
                let (Some(how), Some(session)) = (
                    e.extra["how"].as_str().and_then(How::parse),
                    src.key.strip_prefix("ses:"),
                ) else {
                    continue;
                };
                (chats.entry(session.to_owned()).or_default().1).push(MadeCommit {
                    commit: NodeRef::of(subject, 0.0),
                    how,
                    partly: crate::prov::partly(&e.extra),
                });
            }
            (NodeKind::Card, NodeKind::Session, Relation::Links) if e.counts() => {
                if let Some(session) = src.key.strip_prefix("ses:") {
                    chats.entry(session.to_owned()).or_default();
                }
            }
            _ => {}
        }
    }
    let file = match subject.kind {
        NodeKind::File => Some(subject.id),
        NodeKind::Symbol => match subject.evidence.path.as_ref() {
            Some(p) => live_node(c, &format!("file:{p}"))?.map(|n| n.id),
            None => None,
        },
        _ => None,
    };
    let touches_file = |commit: i64| -> Sql<bool> {
        let Some(f) = file else { return Ok(false) };
        c.prepare_cached(
            "SELECT count(*) FROM edges WHERE src = ?1 AND dst = ?2 AND relation = 'touches' \
             AND valid_to IS NULL",
        )?
        .query_row(params![commit, f], |r| r.get::<_, i64>(0))
        .map(|n| n > 0)
    };
    let mut out: Vec<(u64, MadeIn)> = Vec::new();
    for (session, (turns, mut commits)) in chats {
        let Some(ses) = live_node(c, &format!("ses:{session}"))? else {
            continue;
        };
        if subject.kind != NodeKind::Commit {
            for e in edges_where(c, "src = ?1 AND relation = 'produced'", [ses.id])? {
                let (Some(commit), Some(how)) = (
                    live_by_id(c, e.dst)?,
                    e.extra["how"].as_str().and_then(How::parse),
                ) else {
                    continue;
                };
                if subject.kind == NodeKind::Card || touches_file(commit.id)? {
                    commits.push(MadeCommit {
                        commit: NodeRef::of(&commit, 0.0),
                        how,
                        partly: crate::prov::partly(&e.extra),
                    });
                }
            }
        }
        let turns = (turns.into_iter())
            .map(|(turn, (kind, hunks))| MadeTurn {
                turn,
                kind,
                hunks: (hunks.into_iter())
                    .map(|(start, end)| MadeHunk {
                        start,
                        end,
                        now: None,
                        changed_since: false,
                    })
                    .collect(),
            })
            .collect();
        out.push((
            ses.valid_from,
            MadeIn {
                session: NodeRef::of(&ses, 0.0),
                day: day(ses.valid_from),
                turns,
                commits,
                change: None,
                unknown: None,
            },
        ));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.session.key.cmp(&b.1.session.key)));
    let more = out.len().saturating_sub(limit.max(1) as usize) as u32;
    let chats: Vec<MadeIn> = (out.into_iter())
        .take(limit.max(1) as usize)
        .map(|(_, c)| c)
        .collect();
    Ok(Made {
        more,
        subject: NodeRef::of(subject, 0.0),
        unknown: chats.is_empty().then(|| unknown::NO_CHAT.to_owned()),
        chats,
        now: None,
    })
}

/// The chat lines `recent` puts first (§5): the chats that changed a file, a symbol, a commit
/// or a card, and how many more. Nothing for any other kind.
pub(super) fn recent_chats(c: &Connection, node: &Node) -> Sql<(Vec<MadeIn>, u32)> {
    match node.kind {
        NodeKind::File | NodeKind::Symbol | NodeKind::Commit | NodeKind::Card => {
            let made = made(c, node, crate::query::RECENT_CHATS)?;
            Ok((made.chats, made.more))
        }
        _ => Ok(Default::default()),
    }
}

/// The ids of the nodes `edges` reach (their `dst`, or `src` with `from_src`), distinct, in
/// edge order, of `kind`.
fn ends(c: &Connection, edges: &[Edge], from_src: bool, kind: NodeKind) -> Sql<Vec<Node>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in edges {
        let id = if from_src { e.src } else { e.dst };
        if seen.insert(id)
            && let Some(n) = live_by_id(c, id)?.filter(|n| n.kind == kind)
        {
            out.push(n);
        }
    }
    Ok(out)
}

fn is_change(e: &Edge) -> bool {
    e.extra.get(CHANGE_KEY).is_some()
}

/// The groups a chat's `open` adds to its own edges (§4.3 "what came out of a chat"): Changed
/// (files, by its calls' changes), Symbols (its turns' `touches`), Used (MCP servers, pages),
/// Subagents, Notes (saved from its turns), Verdicts. Each is a group of the relation that
/// reaches the members and their kind, so `more` pages it like any other group. And the
/// `produced` commits with their word, and the lines of the files of Changed.
pub(super) fn groups(
    c: &Connection,
    ses: &Node,
    limit: usize,
) -> Sql<(Vec<Group>, Vec<MadeCommit>, Vec<ChatChange>)> {
    let Some(sid) = ses.key.strip_prefix("ses:") else {
        return Ok(Default::default());
    };
    let own = edges_where(c, "evidence_session = ?1", [sid])?;
    let of = |relation: Relation, src: NodeKind| -> Sql<Vec<Edge>> {
        let mut out = Vec::new();
        for e in own.iter().filter(|e| e.relation == relation) {
            if live_by_id(c, e.src)?.is_some_and(|n| n.kind == src) {
                out.push(e.clone());
            }
        }
        Ok(out)
    };
    let touches_by_call = of(Relation::Touches, NodeKind::Call)?;
    let changes: Vec<Edge> = touches_by_call
        .iter()
        .filter(|e| is_change(e))
        .cloned()
        .collect();
    let mut sets: Vec<(Relation, bool, NodeKind, Vec<Node>)> = vec![
        (
            Relation::Touches,
            true,
            NodeKind::File,
            ends(c, &changes, false, NodeKind::File)?,
        ),
        (
            Relation::Touches,
            true,
            NodeKind::Symbol,
            ends(
                c,
                &of(Relation::Touches, NodeKind::Turn)?,
                false,
                NodeKind::Symbol,
            )?,
        ),
        (
            Relation::Ran,
            true,
            NodeKind::McpServer,
            ends(
                c,
                &of(Relation::Ran, NodeKind::Call)?,
                false,
                NodeKind::McpServer,
            )?,
        ),
        (
            Relation::Touches,
            true,
            NodeKind::WebPage,
            ends(c, &touches_by_call, false, NodeKind::WebPage)?,
        ),
        (
            Relation::Contains,
            true,
            NodeKind::Session,
            ends(
                c,
                &of(Relation::Contains, NodeKind::Call)?,
                false,
                NodeKind::Session,
            )?,
        ),
        (
            Relation::Contains,
            true,
            NodeKind::Verdict,
            ends(
                c,
                &of(Relation::Contains, NodeKind::Turn)?,
                false,
                NodeKind::Verdict,
            )?,
        ),
    ];
    // Notes point at a turn (`records`), with the note's own evidence.
    let prefix = format!("turn:{sid}/");
    let mut notes = Vec::new();
    let mut st = c.prepare_cached(&format!(
        "SELECT {EDGE_COLS} FROM edges WHERE valid_to IS NULL AND relation = 'records' AND dst IN \
         (SELECT id FROM nodes WHERE valid_to IS NULL AND kind = 'turn' \
          AND substr(key, 1, length(?1)) = ?1) ORDER BY id"
    ))?;
    let records: Vec<Edge> = st.query_map([&prefix], edge_row)?.collect::<Sql<_>>()?;
    notes.extend(ends(c, &records, true, NodeKind::MemoryEntry)?);
    sets.push((Relation::Records, false, NodeKind::MemoryEntry, notes));
    let mut out = Vec::new();
    for (relation, outgoing, kind, nodes) in sets {
        if nodes.is_empty() {
            continue;
        }
        let mut members = Vec::new();
        for n in nodes {
            members.push((degree(c, n.id)?, n));
        }
        members.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.key.cmp(&b.1.key)));
        out.push(Group {
            relation,
            outgoing,
            kind: Some(kind),
            total: members.len() as u32,
            nodes: (members.into_iter())
                .take(limit)
                .map(|(d, n)| NodeRef::of(&n, d as f32))
                .collect(),
        });
    }
    let commits = (produced(c, ses.id)?.into_iter())
        .map(|(n, how, partly)| MadeCommit {
            commit: NodeRef::of(&n, 0.0),
            how,
            partly,
        })
        .collect();
    let changed = (out.iter())
        .find(|g| g.relation == Relation::Touches && g.kind == Some(NodeKind::File))
        .map(|g| crate::query::changed(&g.nodes, changes.iter()))
        .unwrap_or_default();
    Ok((out, commits, changed))
}

/// §6.1: the shape of every hit of kind `turn` or `session`: its chat, the day, the turn, at
/// most [`SAID_CHARS`] characters of the stored text around the first word of the question, a
/// few files the chat (the turn, for a turn) changed and the commits that hold its work.
pub(super) fn hits(c: &Connection, found: &Found) -> Sql<Vec<ChatHit>> {
    let words = terms(&found.text);
    let mut out = Vec::new();
    for hit in &found.hits {
        let (sid, turn) = match hit.kind {
            NodeKind::Turn => match (&hit.evidence.session, hit.evidence.turn) {
                (Some(s), Some(t)) => (s.clone(), Some(t)),
                _ => continue,
            },
            NodeKind::Session => match hit.key.strip_prefix("ses:") {
                Some(s) => (s.to_owned(), None),
                None => continue,
            },
            _ => continue,
        };
        let Some(ses) = live_node(c, &format!("ses:{sid}"))? else {
            continue;
        };
        let node = live_by_id(c, hit.id)?;
        let said = match (hit.kind, &node) {
            // A text that looks like instructions anywhere is withheld whole, not quoted around.
            (NodeKind::Turn, Some(n)) if hae_protocol::text::suspicious(&n.text).is_none() => {
                said_quote(&n.text, &words, SAID_CHARS)
            }
            _ => String::new(),
        };
        let at = node.as_ref().map_or(ses.valid_from, |n| n.valid_from);
        let edges = match turn {
            Some(t) => edges_where(
                c,
                "evidence_session = ?1 AND evidence_turn = ?2 AND relation = 'touches'",
                params![sid, t],
            )?,
            None => edges_where(c, "evidence_session = ?1 AND relation = 'touches'", [&sid])?,
        };
        let mut changed: Vec<ChatChange> = Vec::new();
        for e in edges.iter().filter(|e| is_change(e)) {
            let Some(path) = e.evidence.path.clone() else {
                continue;
            };
            if changed.iter().any(|x| x.path == path) {
                continue;
            }
            if changed.len() == HIT_CHANGES {
                break;
            }
            changed.push(ChatChange {
                path,
                start: e.evidence.start,
                end: e.evidence.end,
                ranges: Vec::new(),
            });
        }
        let commits = (produced(c, ses.id)?.into_iter())
            .take(HIT_CHANGES)
            .map(|(n, how, partly)| MadeCommit {
                commit: NodeRef::of(&n, 0.0),
                how,
                partly,
            })
            .collect();
        out.push(ChatHit {
            hit: hit.id,
            chat: NodeRef::of(&ses, 0.0),
            day: day(at),
            turn,
            said,
            changed,
            commits,
        });
    }
    Ok(out)
}

/// `/knowledge chats` (§5): this project's chats (not a subagent's), newest first, at most
/// `limit`, each with what it produced in counts.
pub(super) fn chats(c: &Connection, limit: u32) -> Sql<Vec<ChatRow>> {
    let sessions: Vec<Node> = super::nodes_where(
        c,
        "kind = 'session' AND valid_to IS NULL \
         AND json_extract(CASE WHEN json_valid(extra) THEN extra ELSE '{}' END, '$.parent_call') IS NULL \
         ORDER BY valid_from DESC, key LIMIT ?1",
        [i64::from(limit)],
    )?;
    let count = |sql: &str, sid: &str| -> Sql<u32> {
        c.prepare_cached(sql)?
            .query_row([sid], |r| r.get::<_, i64>(0))
            .map(|n| n as u32)
    };
    let mut out = Vec::new();
    for ses in sessions {
        let Some(sid) = ses.key.strip_prefix("ses:") else {
            continue;
        };
        let turns = count(
            "SELECT count(*) FROM edges e JOIN nodes n ON n.id = e.dst WHERE e.src = \
             (SELECT id FROM nodes WHERE key = 'ses:' || ?1) AND e.relation = 'contains' \
             AND e.valid_to IS NULL AND n.kind = 'turn' AND n.valid_to IS NULL",
            sid,
        )?;
        let files = count(
            "SELECT count(DISTINCT e.dst) FROM edges e JOIN nodes n ON n.id = e.src \
             WHERE e.evidence_session = ?1 AND e.relation = 'touches' AND e.valid_to IS NULL \
             AND n.kind = 'call' AND json_extract(CASE WHEN json_valid(e.extra) THEN e.extra \
             ELSE '{}' END, '$.change') IS NOT NULL",
            sid,
        )?;
        let symbols = count(
            "SELECT count(DISTINCT e.dst) FROM edges e JOIN nodes n ON n.id = e.src \
             WHERE e.evidence_session = ?1 AND e.relation = 'touches' AND e.valid_to IS NULL \
             AND n.kind = 'turn'",
            sid,
        )?;
        let notes = count(
            "SELECT count(DISTINCT e.src) FROM edges e WHERE e.relation = 'records' \
             AND e.valid_to IS NULL AND e.dst IN (SELECT id FROM nodes WHERE valid_to IS NULL \
             AND kind = 'turn' AND substr(key, 1, length('turn:' || ?1 || '/')) = 'turn:' || ?1 || '/')",
            sid,
        )?;
        let (mut made, mut carried, mut probable) = (0, 0, 0);
        for (_, how, _) in produced(c, ses.id)? {
            match how {
                How::Made => made += 1,
                How::Carried | How::Listed => carried += 1,
                How::Probable => probable += 1,
            }
        }
        let mut links = edges_where(c, "src = ?1 AND relation = 'links'", [ses.id])?;
        links.retain(Edge::counts);
        let cards = ends(c, &links, false, NodeKind::Card)?;
        out.push(ChatRow {
            session: NodeRef::of(&ses, 0.0),
            day: day(ses.valid_from),
            turns,
            files,
            symbols,
            made,
            carried,
            probable,
            notes,
            cards: cards.iter().map(|n| NodeRef::of(n, 0.0)).collect(),
        });
    }
    Ok(out)
}
