//! Forgetting a chat (docs/design/CHATS-IN-ONTOLOGY.md §9.4 step 2; CH1 the tombstone check, CH7
//! the delete). The rows go, not expire: the chat's own nodes (`ses:<id>`, its turns, calls,
//! verdicts, messages, and every node whose evidence names it), every edge whose evidence names
//! it or that ends at one of those nodes, a model-named node left with no evidence, the chat's
//! rows in `sessions_seen` and `model_budget`; a surviving node it first added loses that mark.
//! The same answer as `MemStore::forget_session`, the reference. The caller runs this in one
//! transaction with `secure_delete` on, then [`scrub_file`].
//!
//! [`drop_turns`] (REWIND.md §6.4): the same delete for some turns of a chat that lives on.

use crate::store::Dropped;
use crate::types::{Forgotten, NodeKind, Origin, Relation, forgotten_sha};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;

/// `true` when `session` has a tombstone in `forgotten`.
pub(super) fn is_forgotten(c: &Connection, session: &str) -> rusqlite::Result<bool> {
    Ok(
        c.prepare_cached("SELECT 1 FROM forgotten WHERE session_sha = ?1")?
            .query_row([forgotten_sha(session)], |_| Ok(()))
            .optional()?
            .is_some(),
    )
}

/// Delete `session`'s rows. `tombstone`: also record it in `forgotten`, so nothing of it is ever
/// read back in (`/knowledge forget`); without it (chats turned off) a later build may read the
/// chat again.
pub(super) fn forget_session(
    c: &Connection,
    session: &str,
    now: u64,
    tombstone: bool,
) -> rusqlite::Result<Forgotten> {
    let prefixes = ["turn:", "call:", "verdict:", "msg:"].map(|p| format!("{p}{session}/"));
    let mut own = c.prepare_cached(
        "SELECT id FROM nodes WHERE evidence_session = ?1 OR key = 'ses:' || ?1 \
         OR substr(key, 1, length(?2)) = ?2 OR substr(key, 1, length(?3)) = ?3 \
         OR substr(key, 1, length(?4)) = ?4 OR substr(key, 1, length(?5)) = ?5",
    )?;
    let nodes: HashSet<i64> = own
        .query_map(
            params![session, prefixes[0], prefixes[1], prefixes[2], prefixes[3]],
            |r| r.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?;
    drop(own);
    let edges = c
        .prepare_cached("SELECT id, src, dst FROM edges WHERE evidence_session = ?1")?
        .query_map([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let out = delete(c, nodes, edges)?;
    c.execute(
        "UPDATE nodes SET added_session = NULL WHERE added_session = ?1",
        [session],
    )?;
    c.execute("DELETE FROM sessions_seen WHERE session = ?1", [session])?;
    c.execute("DELETE FROM model_budget WHERE session = ?1", [session])?;
    if tombstone {
        c.execute(
            "INSERT OR IGNORE INTO forgotten(session_sha, at) VALUES (?1, ?2)",
            params![forgotten_sha(session), now as i64],
        )?;
    }
    Ok(out)
}

/// `Store::drop_turns`: the rows `gone` names, deleted as [`forget_session`]'s, in the caller's
/// transaction with `secure_delete` on.
pub(super) fn drop_turns(c: &Connection, gone: &Dropped<'_>) -> rusqlite::Result<u64> {
    let mut own = HashSet::new();
    let mut notes = Vec::new();
    // Its evidence, its keys (`_` in a chat's id is only a wider net) and every subagent's row.
    let sql = format!(
        "SELECT {} FROM nodes WHERE evidence_session = ?1 OR key LIKE '%:' || ?1 || '/%' \
         OR kind = 'session'",
        super::NODE_COLS
    );
    let mut rows = c.prepare_cached(&sql)?;
    for n in rows.query_map([gone.session], super::node_row)? {
        let n = n?;
        if gone.node(&n) {
            own.insert(n.id);
        } else if Dropped::is_note(&n) && n.evidence.turn.is_some_and(|t| gone.turns.contains(&t)) {
            notes.push(n.id);
        }
    }
    drop(rows);
    let mut edges = HashSet::new();
    let mut cards = Vec::new();
    let sql = format!(
        "SELECT {} FROM edges WHERE evidence_session = ?1",
        super::EDGE_COLS
    );
    let mut rows = c.prepare_cached(&sql)?;
    for e in rows.query_map([gone.session], super::edge_row)? {
        let e = e?;
        if gone.edge(&e) {
            edges.insert((e.id, e.src, e.dst));
        } else if gone.unlinks(&e) {
            cards.push(e.id);
        }
    }
    drop(rows);
    let out = delete(c, own, edges)?;
    for id in notes {
        c.prepare_cached("UPDATE nodes SET evidence_turn = NULL WHERE id = ?1")?
            .execute([id])?;
    }
    for id in cards {
        // The same card named by the note without a turn already: one edge is enough.
        c.prepare_cached("UPDATE OR REPLACE edges SET evidence_turn = -1 WHERE id = ?1")?
            .execute([id])?;
    }
    Ok(out.nodes + out.edges)
}

/// Delete `nodes`, the edges `own` (`id, src, dst`) and every edge that ends at one of the
/// nodes; a model-named node that loses its last evidence goes with them.
fn delete(
    c: &Connection,
    mut nodes: HashSet<i64>,
    own: HashSet<(i64, i64, i64)>,
) -> rusqlite::Result<Forgotten> {
    let incident = |nodes: &HashSet<i64>| -> rusqlite::Result<HashSet<(i64, i64, i64)>> {
        let mut out = own.clone();
        let mut by_end =
            c.prepare_cached("SELECT id, src, dst FROM edges WHERE src = ?1 OR dst = ?1")?;
        for id in nodes {
            for row in by_end.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
                out.insert(row?);
            }
        }
        Ok(out)
    };
    let gone = incident(&nodes)?;
    let gone_ids: HashSet<i64> = gone.iter().map(|e| e.0).collect();
    let touched: HashSet<i64> = gone
        .iter()
        .flat_map(|e| [e.1, e.2])
        .filter(|id| !nodes.contains(id))
        .collect();
    // A model-named node whose every `supports`/`groups` edge goes with the chat goes too; the
    // lines or the message it named (`span:`, `msg:`) stay while another one names them.
    let mut node_of = c.prepare_cached("SELECT origin, kind, key FROM nodes WHERE id = ?1")?;
    let mut evidence = c.prepare_cached(
        "SELECT id FROM edges WHERE (src = ?1 AND relation IN (?2, ?3)) \
             OR (dst = ?1 AND relation = ?2 AND ?4)",
    )?;
    let mut orphans = Vec::new();
    let mut notes_unlinked = 0;
    for id in &touched {
        let Some((origin, kind, key)) = node_of
            .query_row([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .optional()?
        else {
            continue;
        };
        if origin == super::origin_str(Origin::Model) {
            let kept = evidence
                .query_map(
                    params![
                        id,
                        Relation::Supports.as_str(),
                        Relation::Groups.as_str(),
                        [NodeKind::Span.as_str(), NodeKind::Message.as_str()]
                            .contains(&kind.as_str()),
                    ],
                    |r| r.get::<_, i64>(0),
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .any(|e| !gone_ids.contains(&e));
            if !kept {
                orphans.push(*id);
                continue;
            }
        }
        if kind == NodeKind::MemoryEntry.as_str() && key.starts_with("mem:note/") {
            notes_unlinked += 1;
        }
    }
    drop((node_of, evidence));
    nodes.extend(orphans);
    let edges: HashSet<i64> = incident(&nodes)?.into_iter().map(|e| e.0).collect();
    let mut del_edge = c.prepare_cached("DELETE FROM edges WHERE id = ?1")?;
    for id in &edges {
        del_edge.execute([id])?;
    }
    let mut del_refs = c.prepare_cached("DELETE FROM symbol_refs WHERE src = ?1")?;
    let mut del_node = c.prepare_cached("DELETE FROM nodes WHERE id = ?1")?;
    for id in &nodes {
        del_refs.execute([id])?;
        del_node.execute([id])?;
    }
    Ok(Forgotten {
        nodes: nodes.len() as u64,
        edges: edges.len() as u64,
        notes_unlinked,
    })
}

/// After the delete's commit: copy the live pages into a new file (`VACUUM`, its scratch copy in
/// memory, so no temporary file holds the old pages) and truncate the write-ahead log, so no
/// freed page or older row version of the file keeps the chat's words. `secure_delete` zeroes
/// what the delete frees; `VACUUM` also drops what earlier updates left in free space, which
/// `secure_delete` cannot reach after the fact.
pub(super) fn scrub_file(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("PRAGMA temp_store = MEMORY; VACUUM;")?;
    let busy: i64 = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    if busy != 0 {
        // Another process holds a read of the old pages: the log is truncated at its next
        // checkpoint. shortcut: reported to the log only; the person's answer says a chat open in
        // another `hae` is not reached.
        tracing::info!("knowledge forget: the log is still read by another process");
    }
    Ok(())
}
