//! The store contract (§5.2, F1). Owner: KC0b; TK0 added `expire_packet` and `card_links`
//! (KNOWLEDGE-CORE-2.md §3.6). FROZEN during the wave. Two implementations:
//! [`crate::MemStore`] (KC0b; the test double every package uses) and [`crate::SqliteStore`] (KC1;
//! the store of record). The engine holds an `Arc<dyn Store>`.

use crate::folder::FolderFacts;
use crate::map::MapFacts;
use crate::query::{Answer, Overview, Query, Seeds};
use crate::types::{
    Applied, Batch, Edge, Evidence, FileSeen, Forgotten, KnowledgeError, Made, Node, Origin,
    Relation, Stats, Trust,
};
use std::path::Path;
use std::time::Instant;

pub type Result<T> = std::result::Result<T, KnowledgeError>;

/// How long an expired row is kept (owner's decision, 2026-12-19): the retention pass at session
/// start deletes it 90 days after it expired; `/knowledge purge` deletes every expired row sooner.
pub const EXPIRED_KEEP_DAYS: u64 = 90;

/// At most this many nodes, and as many expired edges and file rows, per retention pass: a large
/// store is trimmed over several sessions instead of delaying one.
pub const PURGE_PASS_LIMIT: u64 = 20_000;

/// The `before` of the retention pass at `now`.
pub fn expired_cutoff(now: u64) -> u64 {
    now.saturating_sub(EXPIRED_KEEP_DAYS * 86_400)
}

/// One project's store. Every method is short and synchronous; the engine calls the writing ones
/// on `spawn_blocking`, one at a time per store.
pub trait Store: Send + Sync {
    /// The database file; `None` for an in-memory store.
    fn path(&self) -> Option<&Path>;
    fn stats(&self) -> Result<Stats>;

    /// One transaction, in this order: `gone_files`, `replaces_files` (expire what the batch does
    /// not restate), `expire`, upsert `nodes` by key (an expired key comes back to life), upsert
    /// `edges` by identity (src, dst, relation, evidence path/start/session/turn; F5), store
    /// `refs` and resolve every pending ref whose name is among this batch's refs or among the
    /// labels of `Symbol`s inserted or expired by it (§3.1), then `derive` (F2), then `seen_files`.
    fn apply(&self, batch: Batch, now: u64) -> Result<Applied>;
    /// Every live row of the incremental cache, sorted by path (the walk compares size and mtime,
    /// then the hash; F14).
    fn files(&self) -> Result<Vec<FileSeen>>;
    /// Expire everything from `path` (a deleted file); the number of nodes expired.
    fn expire_path(&self, path: &str, now: u64) -> Result<u64>;

    fn node(&self, key: &str) -> Result<Option<Node>>;
    fn node_by_id(&self, id: i64) -> Result<Option<Node>>;
    /// Live nodes labelled exactly `label`, by level then key, at most `limit`: a read-only
    /// lookup on the label index (the search tools' hint, `knowledge.hint`).
    fn labelled(&self, label: &str, limit: usize) -> Result<Vec<Node>>;
    /// Live edges touching `id` in either direction, ordered by edge id.
    fn edges_of(&self, id: i64) -> Result<Vec<Edge>>;
    /// Live nodes only, unless the query says otherwise (§5.3).
    fn answer(&self, q: &Query, seeds: &Seeds) -> Result<Answer>;
    /// The counts and labels the `<knowledge_map>` block is drawn from (§5.4); see
    /// [`crate::map::map_block`].
    fn map_facts(&self) -> Result<MapFacts>;
    /// The level-0 sizes, the links between level-0 nodes and their nesting (UID-W4, the
    /// `/knowledge` data); see [`crate::query::overview_of`].
    fn overview(&self) -> Result<Overview>;

    /// Backfill bookkeeping (§2.3): `(turns, trace_records)` seen for a session.
    fn session_seen(&self, session: &str) -> Result<Option<(u32, u32)>>;
    fn mark_session(&self, session: &str, turns: u32, trace_records: u32, now: u64) -> Result<()>;
    /// Model budget bookkeeping (§3.2): `(tokens, calls)` used by a session.
    fn budget_used(&self, session: &str) -> Result<(u64, u32)>;
    fn add_budget(&self, session: &str, tokens: u64) -> Result<()>;

    /// `/knowledge reject <id>`: expire a live `model`-origin node and its edges; `false` when
    /// the id is unknown, not live or not model-made.
    fn reject(&self, id: i64, now: u64) -> Result<bool>;
    /// `/card unlink`: expire the live edge `id`; its ends stay. `false` when none is live.
    fn unlink(&self, id: i64, now: u64) -> Result<bool>;
    /// `/knowledge rebuild`: drop every `det` row (and with `all`: every row), keep `meta`.
    fn clear(&self, all: bool) -> Result<()>;

    /// Rows of `packet` and their edges expire at `now` (a packet withdrawn or superseded). The count.
    /// (KNOWLEDGE-CORE-2.md §3.6, TK0: the count is of nodes and edges this call expired.)
    fn expire_packet(&self, packet: &str, now: u64) -> Result<u64>;
    /// Live `links` edges into `card`, with their trust, author and `extra.score` (§6, §7).
    /// By edge id; empty when the card is not a live node.
    fn card_links(&self, card_key: &str) -> Result<Vec<Edge>>;

    /// KRET: the expired rows a purge at `before` deletes: nodes expired before it with no live
    /// edge, the expired edges that expired before it or touch such a node, and the expired file
    /// rows of the incremental cache. A count only. Live rows are never among them.
    fn expired_before(&self, before: u64) -> Result<u64>;
    /// KRET: delete the rows [`Store::expired_before`] counts, at most `limit` nodes (by id),
    /// `limit` edges expired before `before` plus the expired edges of those nodes, and `limit`
    /// file rows; with them the nodes' unresolved refs. One transaction; the number deleted.
    fn purge_expired(&self, before: u64, limit: u64) -> Result<u64>;

    // ---- Chats in the ontology (CHATS-IN-ONTOLOGY.md §10.1; CH1). Default bodies so every
    // double compiles; `MemStore` holds the reference bodies, `SqliteStore` the store's. ----

    /// CH3 (CHATS-IN-ONTOLOGY.md §5): this project's chats for `/knowledge chats`, newest first,
    /// at most `limit`. The default (a store double) has none.
    fn chats(&self, _limit: u32) -> Result<Vec<crate::query::ChatRow>> {
        Ok(Vec::new())
    }

    /// AR1 (V0.3.2-PART-B.md §7.3): the live `probable` commits whose diff was not read yet, the
    /// newest commit first.
    fn guessed(&self) -> Result<Vec<crate::prov::Guess>> {
        Ok(Vec::new())
    }

    /// §4.3: which chats made `name` (a file, a symbol, a commit or a card), newest first, at
    /// most `limit`. `Invalid` when the name does not resolve.
    fn made(&self, name: &str, limit: u32) -> Result<Made> {
        let _ = limit;
        Err(KnowledgeError::Invalid(format!(
            "{name}: which chat made it is not known to this store"
        )))
    }
    /// §9.4 step 2: delete (not expire) every row of `session` and leave its tombstone.
    fn forget_session(&self, session: &str, now: u64) -> Result<Forgotten> {
        let _ = (session, now);
        Err(KnowledgeError::Invalid(
            "this store cannot forget a chat".into(),
        ))
    }
    /// CH7 (§10.3 `knowledge.chats.enabled: false`): delete `session`'s rows as
    /// [`Store::forget_session`] does, with no tombstone, so turning chats on again reads it again.
    fn drop_session(&self, session: &str, now: u64) -> Result<Forgotten> {
        let _ = (session, now);
        Err(KnowledgeError::Invalid(
            "this store cannot drop a chat's rows".into(),
        ))
    }
    /// REWIND.md §6.4, §11.6 (0.3.2): delete every row of `session` whose evidence names one of
    /// `turns`, and every `msg:` row or evidence message at or after `from_message`, as
    /// [`Store::forget_session`] deletes them, with no tombstone: the next turn may take the
    /// number. What was worked out from the whole chat goes too (its guessed commits, the packages
    /// it is about, the cards proposed for it): the caller derives the first two again. A
    /// person's note stays, with its card and its chat, and names no turn. The number of rows deleted.
    fn drop_turns(&self, _session: &str, _turns: &[u32], _from_message: u32) -> Result<u64> {
        Ok(0)
    }
    /// T61-005: rewrite the file and empty its write-ahead log, which still hold the pages that
    /// first wrote text later dropped or aged (`knowledge.chats.enabled: false`, `retain_days`),
    /// as forget does.
    fn scrub_file(&self) -> Result<()> {
        Ok(())
    }
    /// `true` when `session` was forgotten: `apply` drops its rows (§9.4 step 5).
    fn forgotten(&self, session: &str) -> Result<bool> {
        let _ = session;
        Ok(false)
    }
    /// `[A1]` The re-read mark of §10.2 (`sessions_seen.form`): `None` never read, else
    /// [`crate::types::form`]'s `-1`, `0` or `1`. `session_seen` and `mark_session` keep theirs.
    fn session_form(&self, session: &str) -> Result<Option<i8>> {
        let _ = session;
        Ok(None)
    }
    /// Set the mark of a session already marked by `mark_session` (no row: nothing happens).
    fn mark_session_form(&self, session: &str, form: i8) -> Result<()> {
        let _ = (session, form);
        Ok(())
    }

    // ---- A folder a person attaches (ATTACH-STEER-IMAGES.md §6, `[A22]`; AT3b). Read-only, on
    // the reader connection, so neither waits behind a build. The default has no file. ----

    /// The live files below `dir` (project-relative, no `/` at its end; `""`: the project), by
    /// path, with their size.
    fn files_under(&self, dir: &str) -> Result<Vec<(String, u64)>> {
        let _ = dir;
        Ok(Vec::new())
    }
    /// What the map says of the folder `dir`; `None` when `deadline` passed first.
    fn folder_facts(&self, dir: &str, deadline: Instant) -> Result<Option<FolderFacts>> {
        let _ = (dir, deadline);
        Ok(Some(FolderFacts::default()))
    }
}

/// The turns [`Store::drop_turns`] deletes, and which rows are theirs: one rule for both stores.
pub(crate) struct Dropped<'a> {
    pub session: &'a str,
    pub turns: std::collections::HashSet<u32>,
    pub from_message: u32,
}

impl Dropped<'_> {
    fn evidence(&self, e: &Evidence) -> bool {
        e.session.as_deref() == Some(self.session)
            && (e.turn.is_some_and(|t| self.turns.contains(&t))
                || e.message.is_some_and(|m| m >= self.from_message))
    }

    /// The number after `<prefix><session>/` in `key`.
    fn number(&self, key: &str, prefix: &str) -> Option<u32> {
        let rest = key.strip_prefix(prefix)?.strip_prefix(self.session)?;
        rest.strip_prefix('/')?.split('/').next()?.parse().ok()
    }

    fn of_turn(&self, key: &str) -> bool {
        ["turn:", "call:", "verdict:"]
            .iter()
            .any(|p| (self.number(key, p)).is_some_and(|t| self.turns.contains(&t)))
    }

    pub fn is_note(n: &Node) -> bool {
        n.key.starts_with(crate::observe::NOTE_PREFIX)
    }

    pub fn node(&self, n: &Node) -> bool {
        !Self::is_note(n)
            && (self.evidence(&n.evidence)
                || self.of_turn(&n.key)
                || (self.number(&n.key, "msg:")).is_some_and(|m| m >= self.from_message)
                // A subagent's own row, labelled with its task: it goes with the call that ran it.
                || n.extra["parent_call"].as_str().is_some_and(|k| self.of_turn(k)))
    }

    pub fn edge(&self, e: &Edge) -> bool {
        if e.evidence.session.as_deref() != Some(self.session) || Self::keeps(e) {
            return false;
        }
        let of_chat = e.evidence.turn.is_none();
        self.evidence(&e.evidence)
            || match e.relation {
                Relation::Produced => match e.extra["turn"].as_u64() {
                    Some(t) => u32::try_from(t).is_ok_and(|t| self.turns.contains(&t)),
                    None => true,
                },
                Relation::About => of_chat,
                Relation::Links => of_chat && e.trust == Trust::Proposed,
                _ => false,
            }
    }

    /// The card of a person's note.
    fn keeps(e: &Edge) -> bool {
        e.origin == Origin::User && e.relation == Relation::Links
    }

    /// A kept card of a note that still names a turn that goes.
    pub fn unlinks(&self, e: &Edge) -> bool {
        Self::keeps(e) && self.evidence(&e.evidence)
    }
}

/// The sessions a batch speaks for: its own and every node's and edge's evidence session.
pub(crate) fn sessions_of(batch: &Batch) -> std::collections::BTreeSet<String> {
    use crate::types::Derive;
    (batch.session.iter())
        .chain(
            batch
                .nodes
                .iter()
                .filter_map(|n| n.evidence.session.as_ref()),
        )
        .chain(
            batch
                .edges
                .iter()
                .filter_map(|e| e.evidence.session.as_ref()),
        )
        .chain(batch.derive.iter().filter_map(|d| match d {
            Derive::About { session, .. } | Derive::Change { session, .. } => Some(session),
            Derive::Produced { session } => session.as_ref(),
            Derive::DocAreas => None,
        }))
        .cloned()
        .collect()
}

/// §9.4 step 5 (CH1): what a forgotten chat would add is dropped before `apply` writes anything.
/// A batch of a forgotten session is dropped whole; of a batch that mixes chats (the backfill's
/// pages) only the rows whose evidence names a forgotten session. The number of items dropped.
pub(crate) fn drop_forgotten(batch: &mut Batch, gone: &std::collections::BTreeSet<String>) -> u64 {
    use crate::types::Derive;
    if gone.is_empty() {
        return 0;
    }
    if batch.session.as_ref().is_some_and(|s| gone.contains(s)) {
        let n = batch.nodes.len() + batch.edges.len() + batch.refs.len();
        *batch = Batch::default();
        return n as u64;
    }
    let named = |s: &Option<String>| s.as_ref().is_some_and(|s| gone.contains(s));
    let before = batch.nodes.len() + batch.edges.len();
    batch.nodes.retain(|n| !named(&n.evidence.session));
    batch.edges.retain(|e| !named(&e.evidence.session));
    batch.derive.retain(|d| match d {
        Derive::About { session, .. } | Derive::Change { session, .. } => !gone.contains(session),
        Derive::Produced { session } => session.as_ref().is_none_or(|s| !gone.contains(s)),
        Derive::DocAreas => true,
    });
    (before - batch.nodes.len() - batch.edges.len()) as u64
}
