//! The store contract (§5.2, F1). Owner: KC0b; TK0 added `expire_packet` and `card_links`
//! (KNOWLEDGE-CORE-2.md §3.6). FROZEN during the wave. Two implementations:
//! [`crate::MemStore`] (KC0b; the test double every package uses) and [`crate::SqliteStore`] (KC1;
//! the store of record). The engine holds an `Arc<dyn Store>`.

use crate::map::MapFacts;
use crate::query::{Answer, Overview, Query, Seeds};
use crate::types::{Applied, Batch, Edge, FileSeen, KnowledgeError, Node, Stats};
use std::path::Path;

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
}
