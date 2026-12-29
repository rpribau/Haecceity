//! The SQLite store of record (§4). Owner: KC1. Schema §4.2 (format 1, the F5 `NOT NULL` edge
//! identity), crash safety §4.3 (one `IMMEDIATE` transaction per batch, WAL, `quick_check` on
//! open, `busy_timeout` 5 s), the `Store::apply` order and the §3.1 name resolution exactly as
//! `MemStore` (the reference), the §5.3 ranking in [`rank`] and `map_facts` per `crate::map`.

mod chat;
mod folder;
mod forget;
mod rank;

use crate::map::{DocAreaFact, Labelled, MapFacts, PackageFact};
use crate::query::{Answer, Query, Seeds};
use crate::store::{Result, Store};
use crate::types::{
    Applied, Batch, Derive, Edge, Evidence, FileSeen, How, KC_FORMAT_VERSION, KnowledgeError,
    NewEdge, Node, NodeKind, Origin, Relation, Stats, Trust,
};
use rusqlite::types::Type;
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Row, TransactionBehavior, params,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

const FILE: &str = "core.sqlite";
const BUSY: Duration = Duration::from_secs(5);

type Sql<T> = rusqlite::Result<T>;
/// An edge's identity (§4.2 `UNIQUE`, F5): ends, relation, `Evidence::identity()`.
type EdgeKey = (i64, i64, Relation, (String, i64, String, i64));

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS nodes (
  id            INTEGER PRIMARY KEY,
  key           TEXT NOT NULL UNIQUE,
  kind          TEXT NOT NULL,
  level         INTEGER NOT NULL,
  label         TEXT NOT NULL,
  text          TEXT NOT NULL DEFAULT '',
  origin        TEXT NOT NULL,
  source        TEXT NOT NULL,
  confidence    REAL NOT NULL DEFAULT 1.0,
  evidence_path TEXT, evidence_start INTEGER, evidence_end INTEGER,
  evidence_session TEXT, evidence_turn INTEGER, evidence_message INTEGER,
  evidence_commit TEXT,
  valid_from    INTEGER NOT NULL,
  valid_to      INTEGER,
  observed_at   INTEGER NOT NULL,
  expired_at    INTEGER,
  extra         TEXT NOT NULL DEFAULT '{}',
  first_seen_at INTEGER NOT NULL DEFAULT 0,
  added_session TEXT,
  trust         TEXT NOT NULL DEFAULT 'structural',
  author        TEXT,
  packet        TEXT,
  parts         TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS nodes_kind ON nodes(kind, valid_to);
CREATE INDEX IF NOT EXISTS nodes_label ON nodes(label);
CREATE INDEX IF NOT EXISTS nodes_path ON nodes(evidence_path);
CREATE TABLE IF NOT EXISTS edges (
  id         INTEGER PRIMARY KEY,
  src        INTEGER NOT NULL REFERENCES nodes(id),
  dst        INTEGER NOT NULL REFERENCES nodes(id),
  relation   TEXT NOT NULL,
  origin     TEXT NOT NULL, source TEXT NOT NULL,
  confidence REAL NOT NULL DEFAULT 1.0,
  evidence_path TEXT NOT NULL DEFAULT '', evidence_start INTEGER NOT NULL DEFAULT -1, evidence_end INTEGER,
  evidence_session TEXT NOT NULL DEFAULT '', evidence_turn INTEGER NOT NULL DEFAULT -1, evidence_message INTEGER,
  evidence_commit TEXT,
  valid_from INTEGER NOT NULL, valid_to INTEGER,
  observed_at INTEGER NOT NULL, expired_at INTEGER,
  trust      TEXT NOT NULL DEFAULT 'structural',
  author     TEXT,
  packet     TEXT,
  extra      TEXT NOT NULL DEFAULT '{}',
  UNIQUE(src, dst, relation, evidence_path, evidence_start, evidence_session, evidence_turn)
);
CREATE INDEX IF NOT EXISTS edges_src ON edges(src, relation, valid_to);
CREATE INDEX IF NOT EXISTS edges_dst ON edges(dst, relation, valid_to);
CREATE INDEX IF NOT EXISTS edges_path ON edges(evidence_path);
CREATE INDEX IF NOT EXISTS nodes_author ON nodes(author);
CREATE INDEX IF NOT EXISTS nodes_packet ON nodes(packet);
CREATE INDEX IF NOT EXISTS edges_trust  ON edges(relation, trust, valid_to);
CREATE INDEX IF NOT EXISTS edges_packet ON edges(packet);
CREATE TABLE IF NOT EXISTS files (
  path TEXT PRIMARY KEY, sha256 TEXT NOT NULL, bytes INTEGER NOT NULL, mtime INTEGER NOT NULL,
  language TEXT, extracted_at INTEGER NOT NULL, expired_at INTEGER
);
CREATE TABLE IF NOT EXISTS symbol_refs (
  src INTEGER NOT NULL REFERENCES nodes(id), name TEXT NOT NULL, relation TEXT NOT NULL,
  evidence_start INTEGER, evidence_end INTEGER,
  PRIMARY KEY (src, name, relation, evidence_start)
);
CREATE INDEX IF NOT EXISTS symbol_refs_name ON symbol_refs(name);
CREATE TABLE IF NOT EXISTS sessions_seen (
  session TEXT PRIMARY KEY, turns INTEGER NOT NULL, trace_records INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  form INTEGER NOT NULL DEFAULT -1
);
CREATE TABLE IF NOT EXISTS forgotten (session_sha TEXT PRIMARY KEY, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS edges_session ON edges(evidence_session);
CREATE TABLE IF NOT EXISTS model_budget (session TEXT PRIMARY KEY, tokens INTEGER NOT NULL, calls INTEGER NOT NULL);
CREATE VIRTUAL TABLE IF NOT EXISTS nodes_fts USING fts5(
  label, text, key UNINDEXED, parts, content='nodes', content_rowid='id',
  tokenize = "unicode61 remove_diacritics 2 tokenchars '_'"
);
CREATE TRIGGER IF NOT EXISTS nodes_ai AFTER INSERT ON nodes BEGIN
  INSERT INTO nodes_fts(rowid, label, text, key, parts) VALUES (new.id, new.label, new.text, new.key, new.parts); END;
CREATE TRIGGER IF NOT EXISTS nodes_ad AFTER DELETE ON nodes BEGIN
  INSERT INTO nodes_fts(nodes_fts, rowid, label, text, key, parts) VALUES ('delete', old.id, old.label, old.text, old.key, old.parts); END;
CREATE TRIGGER IF NOT EXISTS nodes_au AFTER UPDATE OF label, text, key, parts ON nodes BEGIN
  INSERT INTO nodes_fts(nodes_fts, rowid, label, text, key, parts) VALUES ('delete', old.id, old.label, old.text, old.key, old.parts);
  INSERT INTO nodes_fts(rowid, label, text, key, parts) VALUES (new.id, new.label, new.text, new.key, new.parts); END;
"#;

/// The node columns in the order [`node_row`] reads them.
const NODE_COLS: &str = "id, key, kind, level, label, text, origin, source, confidence, \
    evidence_path, evidence_start, evidence_end, evidence_session, evidence_turn, evidence_message, \
    evidence_commit, valid_from, valid_to, observed_at, expired_at, extra, first_seen_at, added_session, \
    trust, author, packet";
const EDGE_COLS: &str = "id, src, dst, relation, origin, confidence, evidence_path, evidence_start, \
    evidence_end, evidence_session, evidence_turn, evidence_message, evidence_commit, valid_from, valid_to, \
    trust, author, packet, extra";

pub struct SqliteStore {
    path: PathBuf,
    conn: Mutex<Connection>,
    /// A second, read-only connection for the questions (`answer`, the map, `stats`, nodes):
    /// under WAL it reads the last commit while `conn` writes, so a query never waits behind a
    /// build's transaction (UID-W7: `open` waited a whole start build, about 1 s, on a store
    /// with history).
    reader: Mutex<Connection>,
}

impl SqliteStore {
    /// `<dir>/core.sqlite`: create (dir 0700, file 0600) or open; `quick_check` (a damaged file
    /// is renamed `core.sqlite.corrupt-<now>` and a new one created); format check (a newer
    /// format is refused, a missing one is taken as 1).
    pub fn open(dir: &Path, project_root: &Path, now: u64) -> Result<SqliteStore> {
        let io = |source| KnowledgeError::Io {
            path: dir.to_path_buf(),
            source,
        };
        std::fs::create_dir_all(dir).map_err(io)?;
        set_mode(dir, 0o700).map_err(io)?;
        let path = dir.join(FILE);
        let db = |source| KnowledgeError::Db {
            path: path.clone(),
            source,
        };
        // Created 0600 before SQLite opens it, so the `-wal`/`-shm` files it makes take that mode.
        create_private(&path).map_err(io)?;
        let mut conn = match busy_retry(|| connect(&path)) {
            Ok(conn) => conn,
            Err(e) if is_corrupt(&e) => {
                tracing::warn!(
                    "knowledge store {}: {e}; renamed and rebuilt",
                    path.display()
                );
                quarantine(&path, now).map_err(io)?;
                create_private(&path).map_err(io)?;
                busy_retry(|| connect(&path)).map_err(db)?
            }
            Err(e) => return Err(db(e)),
        };
        set_mode(&path, 0o600).map_err(io)?;
        if let Some(found) = busy_retry(|| init(&mut conn, project_root, now)).map_err(db)? {
            return Err(KnowledgeError::Format {
                path,
                found,
                known: KC_FORMAT_VERSION,
            });
        }
        let reader = busy_retry(|| {
            let c = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            c.busy_timeout(BUSY)?;
            Ok(c)
        })
        .map_err(db)?;
        Ok(SqliteStore {
            path,
            conn: Mutex::new(conn),
            reader: Mutex::new(reader),
        })
    }

    /// The store in `dir` read-only, when it exists (a read creates nothing): no folder or file
    /// is made, nothing is written, a store of another format is refused (a session or
    /// `hae knowledge build` brings an older one up to date). `Ok(None)`: no store there.
    pub fn open_read_only(dir: &Path) -> Result<Option<SqliteStore>> {
        let path = dir.join(FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let db = |source| KnowledgeError::Db {
            path: path.clone(),
            source,
        };
        let connect = || {
            busy_retry(|| {
                let c = Connection::open_with_flags(
                    &path,
                    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )?;
                c.busy_timeout(BUSY)?;
                Ok(c)
            })
            .map_err(db)
        };
        let conn = connect()?;
        let found: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'format_version'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(db)?;
        let known = u64::from(KC_FORMAT_VERSION);
        match found.and_then(|v| v.trim().parse::<u64>().ok()) {
            Some(v) if v == known => {}
            Some(v) if v < known => {
                return Err(KnowledgeError::Invalid(format!(
                    "{}: format {v}; a session or `hae knowledge build` updates it",
                    path.display()
                )));
            }
            found => {
                return Err(KnowledgeError::Format {
                    path,
                    found: found.unwrap_or(u64::MAX),
                    known: KC_FORMAT_VERSION,
                });
            }
        }
        Ok(Some(SqliteStore {
            reader: Mutex::new(connect()?),
            conn: Mutex::new(conn),
            path,
        }))
    }

    /// The line saying why this store was updated to the current format, once: the first caller
    /// that shows it (a build, a session's start) takes it. `None` when there is none or the
    /// store is read-only.
    pub fn take_upgrade_note(&self) -> Option<String> {
        let c = self.lock();
        let note: Option<String> = c
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [UPGRADE_NOTE],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        note.filter(|_| {
            c.execute("DELETE FROM meta WHERE key = ?1", [UPGRADE_NOTE])
                .is_ok()
        })
    }

    /// CH7 (§9.4 step 2, `[A22]`): the delete in one transaction with `secure_delete` on, then
    /// the file rewritten and its log truncated ([`forget::scrub_file`]).
    fn forget(&self, session: &str, now: u64, tombstone: bool) -> Result<crate::types::Forgotten> {
        let mut conn = self.lock();
        self.db((|| {
            conn.execute_batch("PRAGMA secure_delete = ON")?;
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let out = forget::forget_session(&tx, session, now, tombstone)?;
            tx.commit()?;
            if tombstone {
                forget::scrub_file(&conn)?;
            }
            conn.execute_batch("PRAGMA secure_delete = OFF")?;
            Ok(out)
        })())
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One reading transaction on the reader: a consistent snapshot across its statements.
    fn read<T>(&self, f: impl FnOnce(&Connection) -> Sql<T>) -> Result<T> {
        let mut conn = self.reader.lock().unwrap_or_else(|e| e.into_inner());
        self.db((|| {
            let tx = conn.transaction()?;
            let out = f(&tx)?;
            tx.commit()?;
            Ok(out)
        })())
    }

    fn db<T>(&self, r: Sql<T>) -> Result<T> {
        r.map_err(|source| KnowledgeError::Db {
            path: self.path.clone(),
            source,
        })
    }

    /// One writing transaction (`IMMEDIATE`, so two processes queue on the busy timeout instead
    /// of failing on a lock upgrade).
    fn write<T>(&self, f: impl FnOnce(&Connection) -> Sql<T>) -> Result<T> {
        let mut conn = self.lock();
        self.db((|| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let out = f(&tx)?;
            tx.commit()?;
            Ok(out)
        })())
    }
}

/// SQLite does not call the busy handler for every lock it takes while two processes create
/// the same file (the switch to WAL, a lock upgrade): such an open is retried until [`BUSY`].
fn busy_retry<T>(mut f: impl FnMut() -> Sql<T>) -> Sql<T> {
    let deadline = std::time::Instant::now() + BUSY;
    loop {
        match f() {
            Err(e)
                if matches!(
                    e.sqlite_error_code(),
                    Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                ) && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            r => return r,
        }
    }
}

fn connect(path: &Path) -> Sql<Connection> {
    let conn = Connection::open(path)?;
    conn.busy_timeout(BUSY)?;
    let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some(check),
        ));
    }
    conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
    Ok(conn)
}

fn is_corrupt(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

/// Move a damaged store (and its WAL files) aside so a new one can be created.
fn quarantine(path: &Path, now: u64) -> std::io::Result<()> {
    let aside = |suffix: &str| PathBuf::from(format!("{}{suffix}", path.display()));
    std::fs::rename(path, aside(&format!(".corrupt-{now}")))?;
    for wal in ["-wal", "-shm"] {
        if aside(wal).exists() {
            std::fs::rename(aside(wal), aside(&format!(".corrupt-{now}{wal}")))?;
        }
    }
    Ok(())
}

/// An empty file (a valid empty database) with mode 0600, unless it exists.
fn create_private(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        r => r.map(drop),
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

/// Create the schema or check the format; `Some(found)` when the file is newer than this build.
fn init(conn: &mut Connection, root: &Path, now: u64) -> Sql<Option<u64>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let has_meta: bool = tx.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
        [],
        |r| r.get(0),
    )?;
    if has_meta {
        let found: Option<String> = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'format_version'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        // A version that does not parse is not one this build knows.
        let found = found.map_or(Some(1), |v| v.trim().parse::<u64>().ok());
        if found.is_none_or(|v| v > u64::from(KC_FORMAT_VERSION)) {
            return Ok(Some(found.unwrap_or(u64::MAX)));
        }
        if found == Some(1) {
            migrate_1_to_2(&tx)?;
        }
        if found.is_some_and(|v| v < 3) {
            migrate_2_to_3(&tx)?;
        }
        if let Some(v) = found.filter(|v| *v < 4) {
            migrate_to_4(&tx, v)?;
        }
        if let Some(v) = found.filter(|v| *v < 5) {
            migrate_to_5(&tx, v)?;
        }
        repair_rejections(&tx)?;
    }
    let fresh_fts: bool = tx.query_row(
        "SELECT count(*) = 0 FROM sqlite_master WHERE name = 'nodes_fts'",
        [],
        |r| r.get(0),
    )?;
    tx.execute_batch(SCHEMA)?;
    if fresh_fts {
        // A new table over existing rows (the 3 → 4 migration): index them all.
        tx.execute("INSERT INTO nodes_fts(nodes_fts) VALUES ('rebuild')", [])?;
    }
    // Format 5 (`[A22]`): a deleted row leaves no term in the search index. Persistent in the
    // index's own config; set on every open, so a new store and a migrated one both have it.
    tx.execute(
        "INSERT INTO nodes_fts(nodes_fts, rank) VALUES ('secure-delete', 1)",
        [],
    )?;
    let mut put = tx.prepare("INSERT OR IGNORE INTO meta(key, value) VALUES (?1, ?2)")?;
    put.execute(params!["format_version", KC_FORMAT_VERSION.to_string()])?;
    put.execute(params!["project_root", root.display().to_string()])?;
    put.execute(params!["created_at", now.to_string()])?;
    // T97-002: what a file says of another project was not kept before, so an existing store's
    // Python and Markdown files are read again once (a language the walk never reports). No
    // format step: an older build reads this store as it always did.
    let first = put.execute(params!["reads_elsewhere", "1"])? > 0;
    drop(put);
    if first {
        tx.execute(
            "UPDATE files SET language = language || ' (before T97)' \
             WHERE language IN ('python', 'markdown')",
            [],
        )?;
    }
    tx.commit()?;
    Ok(None)
}

/// Format 1 → 2 (UID-W4), inside `init`'s transaction, so a failure rolls back to the format-1
/// file untouched: the two node columns, `first_seen_at` copied from `observed_at` (the best a
/// format-1 store knows), `added_session` from a session's own evidence, the version.
fn migrate_1_to_2(tx: &Connection) -> Sql<()> {
    // A file without a version is taken as 1 (it may already have the columns).
    let has = |sql: &str| tx.query_row(sql, [], |r| r.get::<_, bool>(0));
    let nodes =
        has("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'nodes'")?;
    let done =
        has("SELECT count(*) > 0 FROM pragma_table_info('nodes') WHERE name = 'first_seen_at'")?;
    if nodes && !done {
        tx.execute_batch(
            "ALTER TABLE nodes ADD COLUMN first_seen_at INTEGER NOT NULL DEFAULT 0; \
             ALTER TABLE nodes ADD COLUMN added_session TEXT; \
             UPDATE nodes SET first_seen_at = observed_at, added_session = evidence_session;",
        )?;
    }
    tx.execute(
        "UPDATE meta SET value = '2' WHERE key = 'format_version'",
        [],
    )?;
    tracing::info!("knowledge store migrated from format 1 to 2");
    Ok(())
}

/// Format 2 → 3 (KNOWLEDGE-CORE-2.md §3.4, TK0), inside `init`'s transaction (after
/// [`migrate_1_to_2`] when the file is at 1), so a failure rolls back to the file as it was:
/// `trust`, `author`, `packet` on nodes and edges, `extra` on edges, `trust` from `origin`, the
/// two indexes, the version. The SQL is the design's, verbatim.
fn migrate_2_to_3(tx: &Connection) -> Sql<()> {
    let has = |sql: &str| tx.query_row(sql, [], |r| r.get::<_, bool>(0));
    let nodes =
        has("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'nodes'")?;
    let done = has("SELECT count(*) > 0 FROM pragma_table_info('nodes') WHERE name = 'trust'")?;
    if nodes && !done {
        tx.execute_batch(
            "ALTER TABLE nodes ADD COLUMN trust   TEXT NOT NULL DEFAULT 'structural'; \
             ALTER TABLE nodes ADD COLUMN author  TEXT; \
             ALTER TABLE nodes ADD COLUMN packet  TEXT; \
             ALTER TABLE edges ADD COLUMN trust   TEXT NOT NULL DEFAULT 'structural'; \
             ALTER TABLE edges ADD COLUMN author  TEXT; \
             ALTER TABLE edges ADD COLUMN packet  TEXT; \
             ALTER TABLE edges ADD COLUMN extra   TEXT NOT NULL DEFAULT '{}'; \
             UPDATE nodes SET trust = CASE origin WHEN 'det' THEN 'structural' WHEN 'user' THEN 'confirmed' ELSE 'proposed' END; \
             UPDATE edges SET trust = CASE origin WHEN 'det' THEN 'structural' WHEN 'user' THEN 'confirmed' ELSE 'proposed' END; \
             CREATE INDEX IF NOT EXISTS nodes_author ON nodes(author); \
             CREATE INDEX IF NOT EXISTS edges_trust  ON edges(relation, trust, valid_to);",
        )?;
    }
    tx.execute(
        "UPDATE meta SET value = '3' WHERE key = 'format_version'",
        [],
    )?;
    tracing::info!("knowledge store migrated from format 2 to 3");
    Ok(())
}

/// The meta key of the line saying why a store was updated ([`SqliteStore::take_upgrade_note`]).
const UPGRADE_NOTE: &str = "upgrade_note";

/// Format `from` (< 4) → 4 (FIND.md), inside `init`'s transaction after the earlier steps, so a
/// failure rolls back to the file as it was: the old FTS table and its triggers dropped (`init`
/// creates the new ones and indexes every row), `nodes.parts` added and filled from each label,
/// the Rust files' cache rows marked so the next build reads them again (calls inside macros:
/// no stale callers), and one line saying why, for the next build or session to show.
fn migrate_to_4(tx: &Connection, from: u64) -> Sql<()> {
    let has = |sql: &str| tx.query_row(sql, [], |r| r.get::<_, bool>(0));
    tx.execute_batch(
        "DROP TRIGGER IF EXISTS nodes_ai; DROP TRIGGER IF EXISTS nodes_ad; \
         DROP TRIGGER IF EXISTS nodes_au; DROP TABLE IF EXISTS nodes_fts;",
    )?;
    if has("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'nodes'")?
        && !has("SELECT count(*) > 0 FROM pragma_table_info('nodes') WHERE name = 'parts'")?
    {
        tx.execute_batch("ALTER TABLE nodes ADD COLUMN parts TEXT NOT NULL DEFAULT '';")?;
        let labels: Vec<(i64, String)> = tx
            .prepare("SELECT id, label FROM nodes")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Sql<_>>()?;
        let mut put = tx.prepare("UPDATE nodes SET parts = ?2 WHERE id = ?1")?;
        for (id, label) in labels {
            let parts = crate::query::name_parts(&label);
            if !parts.is_empty() {
                put.execute(params![id, parts])?;
            }
        }
    }
    if has("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'files'")? {
        // A language the walk never reports, so `file_extract` reads each such file again.
        tx.execute(
            "UPDATE files SET language = 'rust (format 3)' WHERE language = 'rust'",
            [],
        )?;
    }
    tx.execute(
        "UPDATE meta SET value = '4' WHERE key = 'format_version'",
        [],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES (?1, ?2)",
        params![
            UPGRADE_NOTE,
            format!(
                "knowledge store updated from format {from} to {KC_FORMAT_VERSION}: `find` now \
                 matches parts of names and word prefixes, so its search index was rebuilt; Rust \
                 files are read again on this build (calls inside macros)"
            )
        ],
    )?;
    tracing::info!("knowledge store migrated from format {from} to 4");
    Ok(())
}

/// Format `from` (< 5) → 5 (CHATS-IN-ONTOLOGY.md §10.2; CH1), inside `init`'s transaction after
/// the earlier steps, so a failure rolls back to the file as it was: `sessions_seen.form` added
/// with `-1` on every row (the next build reads each chat again), the version, and the line
/// saying why (appended to the 3 → 4 line when that step ran too, so the person reads one line).
/// `init` creates the `forgotten` table and the `edges_session` index (both `IF NOT EXISTS`)
/// and sets the search index's `secure-delete`. No row is rewritten and no index rebuilt.
fn migrate_to_5(tx: &Connection, from: u64) -> Sql<()> {
    let has = |sql: &str| tx.query_row(sql, [], |r| r.get::<_, bool>(0));
    if has(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'sessions_seen'",
    )? && !has(
        "SELECT count(*) > 0 FROM pragma_table_info('sessions_seen') WHERE name = 'form'",
    )? {
        tx.execute_batch("ALTER TABLE sessions_seen ADD COLUMN form INTEGER NOT NULL DEFAULT -1;")?;
    }
    tx.execute(
        "UPDATE meta SET value = '5' WHERE key = 'format_version'",
        [],
    )?;
    const WHY: &str = "this project's chats are read again on this build (each turn in its \
                       place, and what it changed)";
    let earlier: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [UPGRADE_NOTE],
            |r| r.get(0),
        )
        .optional()?;
    let note = match earlier {
        Some(line) if from < 4 => format!("{line}; {WHY}"),
        _ => format!("knowledge store updated from format {from} to {KC_FORMAT_VERSION}: {WHY}"),
    };
    tx.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES (?1, ?2)",
        params![UPGRADE_NOTE, note],
    )?;
    tracing::info!("knowledge store migrated from format {from} to 5");
    Ok(())
}

/// T49-005: before format 3 a rejection was marked `origin = 'user'`, which format 3 reads as
/// the person's own row and the 2 → 3 migration made `confirmed`. A `user` row whose source is
/// the model is such a rejection (the person's own rows never have that source): it becomes the
/// model's again, `proposed`, with `extra.rejected` (what [`Store::reject`] writes now), and stays
/// expired. Runs on every open of an existing store, so a store migrated before the fix is
/// repaired; the count is logged.
fn repair_rejections(tx: &Connection) -> Sql<()> {
    let has = |sql: &str| tx.query_row(sql, [], |r| r.get::<_, bool>(0));
    if !has("SELECT count(*) > 0 FROM pragma_table_info('nodes') WHERE name = 'trust'")? {
        return Ok(());
    }
    let nodes = tx.execute(
        "UPDATE nodes SET origin = 'model', trust = 'proposed', \
         extra = json_set(CASE WHEN json_valid(extra) THEN extra ELSE '{}' END, '$.rejected', json('true')) \
         WHERE origin = 'user' AND source = 'model'",
        [],
    )?;
    let edges = tx.execute(
        "UPDATE edges SET origin = 'model', trust = 'proposed' \
         WHERE origin = 'user' AND source = 'model'",
        [],
    )?;
    if nodes + edges > 0 {
        tracing::warn!(
            nodes,
            edges,
            "knowledge: rejected model rows marked as the person's were repaired (T49-005): \
             the model's again, proposed, still rejected"
        );
    }
    Ok(())
}

// ---- rows ----

fn conversion(i: usize, what: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(i, Type::Text, format!("unknown {what}").into())
}

fn origin_str(o: Origin) -> &'static str {
    match o {
        Origin::Det => "det",
        Origin::Model => "model",
        Origin::User => "user",
    }
}

fn origin_parse(i: usize, s: &str) -> Sql<Origin> {
    match s {
        "det" => Ok(Origin::Det),
        "model" => Ok(Origin::Model),
        "user" => Ok(Origin::User),
        _ => Err(conversion(i, "origin")),
    }
}

fn trust_parse(i: usize, s: &str) -> Sql<Trust> {
    Trust::parse(s).ok_or_else(|| conversion(i, "trust"))
}

fn u(v: Option<i64>) -> Option<u64> {
    v.and_then(|v| u64::try_from(v).ok())
}

fn u32_of(v: Option<i64>) -> Option<u32> {
    v.and_then(|v| u32::try_from(v).ok())
}

fn i(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

pub(crate) fn node_row(r: &Row) -> Sql<Node> {
    let kind: String = r.get(2)?;
    let origin: String = r.get(6)?;
    let extra: String = r.get(20)?;
    Ok(Node {
        id: r.get(0)?,
        key: r.get(1)?,
        kind: NodeKind::parse(&kind).ok_or_else(|| conversion(2, "kind"))?,
        level: r.get(3)?,
        label: r.get(4)?,
        text: r.get(5)?,
        origin: origin_parse(6, &origin)?,
        source: r.get(7)?,
        confidence: r.get::<_, f64>(8)? as f32,
        evidence: Evidence {
            path: r.get(9)?,
            start: u32_of(r.get(10)?),
            end: u32_of(r.get(11)?),
            session: r.get(12)?,
            turn: u32_of(r.get(13)?),
            message: u32_of(r.get(14)?),
            commit: r.get(15)?,
        },
        valid_from: u(r.get(16)?).unwrap_or_default(),
        valid_to: u(r.get(17)?),
        observed_at: u(r.get(18)?).unwrap_or_default(),
        expired_at: u(r.get(19)?),
        extra: serde_json::from_str(&extra).unwrap_or_else(|_| serde_json::json!({})),
        first_seen_at: u(r.get(21)?).unwrap_or_default(),
        added_session: r.get(22)?,
        trust: trust_parse(23, &r.get::<_, String>(23)?)?,
        author: r.get(24)?,
        packet: r.get(25)?,
    })
}

fn edge_row(r: &Row) -> Sql<Edge> {
    let relation: String = r.get(3)?;
    let origin: String = r.get(4)?;
    let path: String = r.get(6)?;
    let session: String = r.get(9)?;
    Ok(Edge {
        id: r.get(0)?,
        src: r.get(1)?,
        dst: r.get(2)?,
        relation: Relation::parse(&relation).ok_or_else(|| conversion(3, "relation"))?,
        origin: origin_parse(4, &origin)?,
        confidence: r.get::<_, f64>(5)? as f32,
        // '' and -1 are "absent" in the identity columns (F5).
        evidence: Evidence {
            path: (!path.is_empty()).then_some(path),
            start: u32_of(r.get(7)?),
            end: u32_of(r.get(8)?),
            session: (!session.is_empty()).then_some(session),
            turn: u32_of(r.get(10)?),
            message: u32_of(r.get(11)?),
            commit: r.get(12)?,
        },
        valid_from: u(r.get(13)?).unwrap_or_default(),
        valid_to: u(r.get(14)?),
        trust: trust_parse(15, &r.get::<_, String>(15)?)?,
        author: r.get(16)?,
        packet: r.get(17)?,
        extra: serde_json::from_str(&r.get::<_, String>(18)?)
            .unwrap_or_else(|_| serde_json::json!({})),
    })
}

fn edge_key(e: &Edge) -> EdgeKey {
    (e.src, e.dst, e.relation, e.evidence.identity())
}

// ---- reads shared by apply and the queries ----

pub(crate) fn node_by_key(c: &Connection, key: &str) -> Sql<Option<Node>> {
    c.query_row(
        &format!("SELECT {NODE_COLS} FROM nodes WHERE key = ?1"),
        [key],
        node_row,
    )
    .optional()
}

pub(crate) fn live_node(c: &Connection, key: &str) -> Sql<Option<Node>> {
    Ok(node_by_key(c, key)?.filter(Node::live))
}

pub(crate) fn node_by_id(c: &Connection, id: i64) -> Sql<Option<Node>> {
    c.query_row(
        &format!("SELECT {NODE_COLS} FROM nodes WHERE id = ?1"),
        [id],
        node_row,
    )
    .optional()
}

pub(crate) fn nodes_where(
    c: &Connection,
    filter: &str,
    args: impl rusqlite::Params,
) -> Sql<Vec<Node>> {
    let mut st = c.prepare_cached(&format!("SELECT {NODE_COLS} FROM nodes WHERE {filter}"))?;
    st.query_map(args, node_row)?.collect()
}

/// Live edges touching `id` in either direction, by edge id.
pub(crate) fn edges_of(c: &Connection, id: i64) -> Sql<Vec<Edge>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {EDGE_COLS} FROM edges WHERE valid_to IS NULL AND src = ?1 \
         UNION SELECT {EDGE_COLS} FROM edges WHERE valid_to IS NULL AND dst = ?1 ORDER BY id"
    ))?;
    st.query_map([id], edge_row)?.collect()
}

pub(crate) fn degree(c: &Connection, id: i64) -> Sql<usize> {
    let mut st = c.prepare_cached(
        "SELECT (SELECT count(*) FROM edges WHERE valid_to IS NULL AND src = ?1) + \
         (SELECT count(*) FROM edges WHERE valid_to IS NULL AND dst = ?1 AND src != ?1)",
    )?;
    st.query_row([id], |r| r.get::<_, i64>(0))
        .map(|n| n as usize)
}

/// Keys of live `kind` nodes that `contains` node `id` (one per edge, as `MemStore`).
fn parents_of_kind(c: &Connection, id: i64, kind: NodeKind) -> Sql<Vec<String>> {
    let mut st = c.prepare_cached(
        "SELECT n.key FROM edges e JOIN nodes n ON n.id = e.src WHERE e.dst = ?1 \
         AND e.relation = 'contains' AND e.valid_to IS NULL AND n.valid_to IS NULL AND n.kind = ?2 \
         ORDER BY e.id",
    )?;
    st.query_map(params![id, kind.as_str()], |r| r.get(0))?
        .collect()
}

// ---- apply ----

fn expire_node(c: &Connection, id: i64, now: u64) -> Sql<u64> {
    expire_node_but(c, id, now, false)
}

/// [`expire_node`] that leaves live, with `keep_chats`, what a chat did to the node
/// (`source = 'engine'` `touches` edges): a file that is not in the folder today (another
/// branch, or deleted) was still changed by that chat (T102-004).
fn expire_node_but(c: &Connection, id: i64, now: u64, keep_chats: bool) -> Sql<u64> {
    let n = c
        .prepare_cached(
            "UPDATE nodes SET valid_to = ?1, expired_at = ?1 WHERE id = ?2 AND valid_to IS NULL",
        )?
        .execute(params![i(now), id])?;
    if n == 0 {
        return Ok(0);
    }
    c.prepare_cached(
        "UPDATE edges SET valid_to = ?1, expired_at = ?1 WHERE valid_to IS NULL AND (src = ?2 OR dst = ?2) \
         AND NOT (?3 AND source = 'engine' AND relation = 'touches' AND evidence_session != '')",
    )?
    .execute(params![i(now), id, keep_chats])?;
    Ok(1)
}

fn expire_edge(c: &Connection, id: i64, now: u64) -> Sql<()> {
    c.prepare_cached(
        "UPDATE edges SET valid_to = ?1, expired_at = ?1 WHERE id = ?2 AND valid_to IS NULL",
    )?
    .execute(params![i(now), id])?;
    Ok(())
}

/// Every live `det` node and edge of `path` not kept; the number of nodes expired.
fn expire_file(
    c: &Connection,
    path: &str,
    keep_nodes: &HashSet<&str>,
    keep_edges: &HashSet<EdgeKey>,
    now: u64,
) -> Sql<u64> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {EDGE_COLS} FROM edges WHERE valid_to IS NULL AND origin = 'det' AND evidence_path = ?1 \
         AND source != 'engine'"
    ))?;
    let edges: Vec<Edge> = st.query_map([path], edge_row)?.collect::<Sql<_>>()?;
    for e in edges.iter().filter(|e| !keep_edges.contains(&edge_key(e))) {
        expire_edge(c, e.id, now)?;
    }
    let mut st = c.prepare_cached(
        "SELECT id, key FROM nodes WHERE valid_to IS NULL AND origin = 'det' AND evidence_path = ?1",
    )?;
    let nodes: Vec<(i64, String)> = st
        .query_map([path], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Sql<_>>()?;
    let mut expired = 0;
    for (id, key) in nodes {
        if !keep_nodes.contains(key.as_str()) {
            // Nothing kept: the whole file is gone.
            expired += expire_node_but(c, id, now, keep_nodes.is_empty())?;
        }
    }
    Ok(expired)
}

/// Drop the refs whose source node (live or not) has `path` as evidence.
fn drop_refs_of(c: &Connection, path: &str) -> Sql<()> {
    c.prepare_cached(
        "DELETE FROM symbol_refs WHERE src IN (SELECT id FROM nodes WHERE evidence_path = ?1)",
    )?
    .execute([path])?;
    Ok(())
}

fn any_id(c: &Connection, key: &str) -> Sql<Option<i64>> {
    c.prepare_cached("SELECT id FROM nodes WHERE key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()
}

fn live_id(c: &Connection, key: &str) -> Sql<Option<i64>> {
    c.prepare_cached("SELECT id FROM nodes WHERE key = ?1 AND valid_to IS NULL")?
        .query_row([key], |r| r.get(0))
        .optional()
}

/// The batch edge's identity when both ends exist (live or not).
fn new_edge_key(c: &Connection, e: &NewEdge) -> Sql<Option<EdgeKey>> {
    Ok(match (any_id(c, &e.src_key)?, any_id(c, &e.dst_key)?) {
        (Some(s), Some(d)) => Some((s, d, e.relation, e.evidence.identity())),
        _ => None,
    })
}

/// Insert or revive-and-update by identity; `false` when an end is not a live node.
fn upsert_edge(c: &Connection, e: &NewEdge, now: u64, applied: &mut Applied) -> Sql<bool> {
    let (Some(src), Some(dst)) = (live_id(c, &e.src_key)?, live_id(c, &e.dst_key)?) else {
        return Ok(false);
    };
    let (path, start, session, turn) = e.evidence.identity();
    let existing: Option<(i64, bool, String)> = c
        .prepare_cached(
            "SELECT id, valid_to IS NULL, trust FROM edges WHERE src = ?1 AND dst = ?2 AND relation = ?3 \
             AND evidence_path = ?4 AND evidence_start = ?5 AND evidence_session = ?6 AND evidence_turn = ?7",
        )?
        .query_row(
            params![src, dst, e.relation.as_str(), path, start, session, turn],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let trust = e.trust.capped(e.origin);
    // §3.4 (audit F3): a live row's trust is never lowered; a restatement below it refreshes
    // `observed_at` only.
    if let Some((id, true, old)) = &existing
        && Trust::parse(old).is_some_and(|old| old.rank() > trust.rank())
    {
        c.prepare_cached("UPDATE edges SET observed_at = ?1 WHERE id = ?2")?
            .execute(params![i(now), id])?;
        applied.updated += 1;
        return Ok(true);
    }
    let extra = e.extra.to_string();
    let rest = params![
        origin_str(e.origin),
        e.source,
        f64::from(e.confidence),
        e.evidence.end,
        e.evidence.message,
        e.evidence.commit,
        i(e.valid_from),
        i(now),
        trust.as_str(),
        e.author,
        e.packet,
        extra,
    ];
    if let Some((id, _, _)) = existing {
        c.prepare_cached(
            "UPDATE edges SET origin = ?1, source = ?2, confidence = ?3, evidence_end = ?4, \
             evidence_message = ?5, evidence_commit = ?6, valid_from = ?7, valid_to = NULL, \
             observed_at = ?8, expired_at = NULL, trust = ?9, author = ?10, packet = ?11, \
             extra = ?12 WHERE id = ?13",
        )?
        .execute(rusqlite::params_from_iter(
            rest.iter()
                .copied()
                .chain(std::iter::once(&id as &dyn rusqlite::ToSql)),
        ))?;
        applied.updated += 1;
    } else {
        c.prepare_cached(
            "INSERT INTO edges (origin, source, confidence, evidence_end, evidence_message, \
             evidence_commit, valid_from, observed_at, trust, author, packet, extra, src, dst, \
             relation, evidence_path, evidence_start, evidence_session, evidence_turn) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18, ?19)",
        )?
        .execute(rusqlite::params_from_iter(rest.iter().copied().chain([
            &src as &dyn rusqlite::ToSql,
            &dst,
            &e.relation.as_str(),
            &path,
            &start,
            &session,
            &turn,
        ])))?;
        applied.inserted += 1;
    }
    Ok(true)
}

fn det_edge(src: &str, dst: &str, relation: Relation, evidence: Evidence, now: u64) -> NewEdge {
    NewEdge {
        src_key: src.to_owned(),
        dst_key: dst.to_owned(),
        relation,
        origin: Origin::Det,
        source: "derive".into(),
        confidence: 1.0,
        evidence,
        valid_from: now,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: serde_json::json!({}),
    }
}

/// `(dir, key)` of every live `Package`.
fn packages(c: &Connection) -> Sql<Vec<(String, String)>> {
    let mut st = c.prepare_cached(
        "SELECT key FROM nodes WHERE kind = 'package' AND valid_to IS NULL ORDER BY key",
    )?;
    let keys: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Sql<_>>()?;
    Ok(keys
        .into_iter()
        .filter_map(|k| Some((k.strip_prefix("pkg:")?.to_owned(), k)))
        .collect())
}

/// The live package whose directory is the longest prefix of `path` (`pkg:.` matches all).
fn package_of(packages: &[(String, String)], path: &str) -> Option<String> {
    (packages.iter())
        .filter(|(dir, _)| dir == "." || path == dir || path.starts_with(&format!("{dir}/")))
        .map(|(dir, key)| (if dir == "." { 0 } else { dir.len() + 1 }, key))
        .max()
        .map(|(_, k)| k.clone())
}

struct PendingRef {
    src: i64,
    name: String,
    relation: Relation,
    start: u32,
    end: u32,
}

/// §3.1 name resolution of one ref; `true` when it resolved to at least one symbol.
/// A live symbol a ref may resolve to: `(id, key, evidence path)`.
struct Sym {
    id: i64,
    key: String,
    path: String,
}

/// The live symbols labelled `name`, by id: read once per name and resolution pass (KC6: a full
/// row per ref made the first build of a 2 000-file project take minutes).
fn symbols_named(c: &Connection, name: &str) -> Sql<Vec<Sym>> {
    c.prepare_cached(
        // The label index: SQLite's guess without statistics is `nodes_kind`, every symbol.
        "SELECT id, key, coalesce(evidence_path, '') FROM nodes INDEXED BY nodes_label \
         WHERE label = ?1 AND kind = 'symbol' AND valid_to IS NULL ORDER BY id",
    )?
    .query_map([name], |r| {
        Ok(Sym {
            id: r.get(0)?,
            key: r.get(1)?,
            path: r.get(2)?,
        })
    })?
    .collect()
}

fn resolve_ref(
    c: &Connection,
    r: &PendingRef,
    symbols: &[Sym],
    pkgs: &[(String, String)],
    now: u64,
) -> Sql<bool> {
    let Some(src) = node_by_id(c, r.src)?.filter(Node::live) else {
        return Ok(false);
    };
    let src_path = src.evidence.path.clone().unwrap_or_default();
    let same_file: Vec<(String, f32)> = (symbols.iter())
        .filter(|n| n.path == src_path)
        .map(|n| (n.key.clone(), 1.0))
        .collect();
    let targets = if !same_file.is_empty() {
        same_file
    } else {
        let package = package_of(pkgs, &src_path);
        let same_package: Vec<String> = (symbols.iter())
            .filter(|n| package.is_some() && package_of(pkgs, &n.path) == package)
            .map(|n| n.key.clone())
            .collect();
        if (1..=5).contains(&same_package.len()) {
            let confidence = 0.7 / same_package.len() as f32;
            same_package.into_iter().map(|k| (k, confidence)).collect()
        } else {
            Vec::new()
        }
    };
    let target_ids: HashSet<i64> = (symbols.iter())
        .filter(|n| targets.iter().any(|(k, _)| *k == n.key))
        .map(|n| n.id)
        .collect();
    // Earlier resolutions of this ref that are no longer targets expire: same source, relation
    // and start, and a target labelled with this ref's name (two refs on one line keep theirs).
    let stale: Vec<(i64, i64)> = c
        .prepare_cached(
            "SELECT e.id, e.dst FROM edges e JOIN nodes d ON d.id = e.dst WHERE e.valid_to IS NULL \
             AND e.source = 'resolve' AND e.src = ?1 AND e.relation = ?2 AND e.evidence_start = ?3 \
             AND d.label = ?4",
        )?
        .query_map(
            params![src.id, r.relation.as_str(), r.start, r.name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<Sql<_>>()?;
    for (id, dst) in stale {
        if !target_ids.contains(&dst) {
            expire_edge(c, id, now)?;
        }
    }
    let evidence = Evidence {
        path: Some(src_path),
        start: Some(r.start),
        end: Some(r.end),
        ..Evidence::default()
    };
    let mut sink = Applied::default();
    for (dst_key, confidence) in &targets {
        let edge = NewEdge {
            src_key: src.key.clone(),
            dst_key: dst_key.clone(),
            relation: r.relation,
            origin: Origin::Det,
            source: "resolve".into(),
            confidence: *confidence,
            evidence: evidence.clone(),
            valid_from: now,
            trust: Trust::Structural,
            author: None,
            packet: None,
            extra: serde_json::json!({}),
        };
        upsert_edge(c, &edge, now, &mut sink)?;
    }
    Ok(!targets.is_empty())
}

fn derive_about(c: &Connection, session: &str, turn: u32, paths: &[String], now: u64) -> Sql<()> {
    let Some(turn_node) = live_node(c, &format!("turn:{session}/{turn}"))? else {
        return Ok(());
    };
    let evidence = Evidence {
        session: Some(session.to_owned()),
        turn: Some(turn),
        ..Evidence::default()
    };
    let mut sink = Applied::default();
    for path in paths {
        let Some(file) = live_id(c, &format!("file:{path}"))? else {
            continue;
        };
        for module in parents_of_kind(c, file, NodeKind::Module)? {
            let edge = det_edge(
                &turn_node.key,
                &module,
                Relation::About,
                evidence.clone(),
                now,
            );
            upsert_edge(c, &edge, now, &mut sink)?;
        }
    }
    let Some(ses) = live_node(c, &format!("ses:{session}"))? else {
        return Ok(());
    };
    let prefix = format!("turn:{session}/");
    let modules: Vec<i64> = c
        .prepare_cached(
            "SELECT e.dst FROM edges e JOIN nodes t ON t.id = e.src WHERE e.relation = 'about' \
             AND e.valid_to IS NULL AND t.kind = 'turn' AND t.valid_to IS NULL \
             AND substr(t.key, 1, length(?1)) = ?1 ORDER BY e.id",
        )?
        .query_map([&prefix], |r| r.get(0))?
        .collect::<Sql<_>>()?;
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for module in modules {
        for package in parents_of_kind(c, module, NodeKind::Package)? {
            *counts.entry(package).or_default() += 1;
        }
    }
    let mut ranked: Vec<(String, u32)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top: Vec<String> = ranked.into_iter().take(3).map(|(k, _)| k).collect();
    let mut top_ids = HashSet::new();
    for key in &top {
        top_ids.extend(any_id(c, key)?);
    }
    let stale: Vec<(i64, i64)> = c
        .prepare_cached(
            "SELECT id, dst FROM edges WHERE src = ?1 AND relation = 'about' AND valid_to IS NULL",
        )?
        .query_map([ses.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Sql<_>>()?;
    for (id, dst) in stale {
        if !top_ids.contains(&dst) {
            expire_edge(c, id, now)?;
        }
    }
    let evidence = Evidence {
        session: Some(session.to_owned()),
        ..Evidence::default()
    };
    for package in top {
        let edge = det_edge(&ses.key, &package, Relation::About, evidence.clone(), now);
        upsert_edge(c, &edge, now, &mut sink)?;
    }
    Ok(())
}

/// `Derive::DocAreas`: the `contains` edges (source `nest`) into every live `DocArea` from the
/// area of its nearest ancestor folder or `examples:.` (`extract::doc_area_parent`); the old
/// ones that no longer hold expire.
fn derive_doc_areas(c: &Connection, now: u64) -> Sql<()> {
    let areas: Vec<String> = c
        .prepare_cached("SELECT key FROM nodes WHERE kind = 'doc_area' AND valid_to IS NULL")?
        .query_map([], |r| r.get(0))?
        .collect::<Sql<_>>()?;
    let dirs: HashSet<&str> = areas
        .iter()
        .filter_map(|k| k.strip_prefix("docarea:"))
        .collect();
    let mut want: HashSet<(String, String)> = HashSet::new();
    for dir in &dirs {
        if let Some(parent) = crate::extract::doc_area_parent(dir, &dirs) {
            want.insert((parent, format!("docarea:{dir}")));
        }
    }
    let old: Vec<(i64, String, String)> = c
        .prepare_cached(
            "SELECT e.id, s.key, d.key FROM edges e JOIN nodes s ON s.id = e.src \
             JOIN nodes d ON d.id = e.dst WHERE e.source = 'nest' AND e.valid_to IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Sql<_>>()?;
    for (id, src, dst) in old {
        if !want.remove(&(src, dst)) {
            expire_edge(c, id, now)?;
        }
    }
    let mut sink = Applied::default();
    let mut want: Vec<(String, String)> = want.into_iter().collect();
    want.sort();
    for (src, dst) in want {
        let evidence = crate::extract::nest_evidence(&dst);
        let mut edge = det_edge(&src, &dst, Relation::Contains, evidence, now);
        edge.source = "nest".into();
        upsert_edge(c, &edge, now, &mut sink)?;
    }
    Ok(())
}

/// `Derive::Change` (CH2, `[A4]`): the call's line-less `touches` edge to the file expires once
/// it has change edges, and the turn `touches` each live symbol of the file a hunk overlaps.
fn derive_change(
    c: &Connection,
    session: &str,
    turn: u32,
    seq: u32,
    path: &str,
    hunks: &[(u32, u32)],
    now: u64,
) -> Sql<()> {
    let (Some(call), Some(file)) = (
        live_id(c, &format!("call:{session}/{turn}/{seq}"))?,
        live_id(c, &format!("file:{path}"))?,
    ) else {
        return Ok(());
    };
    let live_on = |where_path: &str| -> Sql<Vec<i64>> {
        c.prepare_cached(
            "SELECT id FROM edges WHERE src = ?1 AND dst = ?2 AND relation = 'touches' \
             AND valid_to IS NULL AND evidence_path = ?3",
        )?
        .query_map(params![call, file, where_path], |r| r.get(0))?
        .collect()
    };
    if !live_on(path)?.is_empty() {
        for id in live_on("")? {
            expire_edge(c, id, now)?;
        }
    }
    let Some(turn_node) = live_node(c, &format!("turn:{session}/{turn}"))? else {
        return Ok(());
    };
    let symbols: Vec<(String, Option<u32>, Option<u32>)> = c
        .prepare_cached(
            "SELECT key, evidence_start, evidence_end FROM nodes WHERE evidence_path = ?1 \
             AND kind = 'symbol' AND valid_to IS NULL ORDER BY key",
        )?
        .query_map([path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Sql<_>>()?;
    let mut sink = Applied::default();
    for (key, start, end) in symbols {
        let (Some(start), Some(end)) = (start, end.or(start)) else {
            continue;
        };
        for &(a, b) in hunks.iter().filter(|(a, b)| *a <= end && start <= *b) {
            let evidence = Evidence {
                path: Some(path.to_owned()),
                start: Some(a),
                end: Some(b),
                session: Some(session.to_owned()),
                turn: Some(turn),
                ..Evidence::default()
            };
            let mut edge = det_edge(&turn_node.key, &key, Relation::Touches, evidence, now);
            edge.source = crate::observe::SOURCE.into();
            upsert_edge(c, &edge, now, &mut sink)?;
        }
    }
    Ok(())
}

/// `Derive::Produced` (CH2, §4.1): the `carried` and `probable` commits of one chat, or of every
/// chat with a change, by [`crate::prov::produced`]; those of the two words that no longer hold
/// expire. `made` edges are the journal's and stay.
fn derive_produced(c: &Connection, session: Option<&str>, now: u64) -> Sql<()> {
    use crate::prov::{ChangeRow, CommitRow};
    let sessions: Vec<String> = match session {
        Some(s) => vec![s.to_owned()],
        None => c
            .prepare_cached(
                "SELECT DISTINCT e.evidence_session FROM edges e JOIN nodes n ON n.id = e.src \
                 WHERE e.relation = 'touches' AND e.valid_to IS NULL AND n.kind = 'call' \
                 AND e.source = 'engine' AND e.evidence_path != '' AND e.evidence_session != ''",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Sql<_>>()?,
    };
    if sessions.is_empty() {
        return Ok(());
    }
    let json = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap_or_default();
    // A commit still holds a file that left the folder with a branch (T102-004).
    let commits: Vec<CommitRow> = c
        .prepare_cached(
            "SELECT n.key, n.valid_from, f.key, e.extra FROM edges e JOIN nodes n ON n.id = e.src \
             JOIN nodes f ON f.id = e.dst WHERE e.relation = 'touches' \
             AND (e.valid_to IS NULL OR f.valid_to IS NOT NULL) \
             AND n.kind = 'commit' AND n.valid_to IS NULL AND f.kind = 'file'",
        )?
        .query_map([], |r| {
            let (key, time, file, extra): (String, i64, String, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            Ok((key, time, file, extra))
        })?
        .collect::<Sql<Vec<_>>>()?
        .into_iter()
        .filter_map(|(key, time, file, extra)| {
            Some(CommitRow {
                sha: key.strip_prefix("commit:")?.to_owned(),
                time: u64::try_from(time).unwrap_or(0),
                path: file.strip_prefix("file:")?.to_owned(),
                blob: json(&extra)[crate::prov::BLOB_KEY]
                    .as_str()
                    .map(str::to_owned),
            })
        })
        .collect();
    let mut sink = Applied::default();
    for session in sessions {
        let Some(ses) = live_node(c, &format!("ses:{session}"))? else {
            continue;
        };
        let changes: Vec<ChangeRow> = c
            .prepare_cached(
                "SELECT f.key, e.extra, e.valid_from FROM edges e JOIN nodes n ON n.id = e.src \
                 JOIN nodes f ON f.id = e.dst WHERE e.evidence_session = ?1 AND e.relation = 'touches' \
                 AND e.valid_to IS NULL AND n.kind = 'call' AND f.kind = 'file' AND e.source = 'engine' \
                 AND e.evidence_path != ''",
            )?
            .query_map([&session], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })?
            .collect::<Sql<Vec<_>>>()?
            .into_iter()
            .filter_map(|(file, extra, at)| {
                let extra = json(&extra);
                extra.get(crate::types::CHANGE_KEY)?;
                Some(ChangeRow {
                    path: file.strip_prefix("file:")?.to_owned(),
                    blob: extra[crate::prov::BLOB_KEY].as_str().map(str::to_owned),
                    bytes: extra[crate::prov::BYTES_KEY].as_u64(),
                    at: u64::try_from(at).unwrap_or(0),
                })
            })
            .collect();
        let old: Vec<(i64, String, String)> = c
            .prepare_cached(
                "SELECT e.id, n.key, e.extra FROM edges e JOIN nodes n ON n.id = e.dst \
                 WHERE e.src = ?1 AND e.relation = 'produced' AND e.valid_to IS NULL",
            )?
            .query_map([ses.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Sql<_>>()?;
        let how_of = |extra: &str| json(extra)["how"].as_str().and_then(How::parse);
        let made: BTreeSet<String> = (old.iter())
            .filter(|(_, _, extra)| how_of(extra) == Some(How::Made))
            .filter_map(|(_, key, _)| key.strip_prefix("commit:").map(str::to_owned))
            .collect();
        let want = crate::prov::produced(&changes, &commits, &made);
        for (id, key, extra) in &old {
            let sha = key.strip_prefix("commit:").unwrap_or_default();
            if how_of(extra)
                .is_some_and(|h| h != How::Made && want.get(sha).map(|w| w.0) != Some(h))
            {
                expire_edge(c, *id, now)?;
            }
        }
        let evidence = Evidence {
            session: Some(session.clone()),
            ..Evidence::default()
        };
        for (sha, (how, paths)) in want.into_iter().take(crate::observe::COMMITS_MAX) {
            let key = format!("commit:{sha}");
            let was = (old.iter().find(|(_, k, _)| *k == key)).map(|(_, _, extra)| json(extra));
            let mut edge = det_edge(&ses.key, &key, Relation::Produced, evidence.clone(), now);
            edge.trust = how.trust();
            edge.extra = crate::prov::edge_extra(how, &paths, was.as_ref());
            upsert_edge(c, &edge, now, &mut sink)?;
        }
    }
    Ok(())
}

fn put_file(c: &Connection, f: &FileSeen, now: u64, extracted: bool) -> Sql<()> {
    c.prepare_cached(
        "INSERT INTO files (path, sha256, bytes, mtime, language, extracted_at, expired_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL) ON CONFLICT(path) DO UPDATE SET sha256 = ?2, \
         bytes = ?3, mtime = ?4, language = ?5, expired_at = NULL, \
         extracted_at = CASE WHEN ?7 THEN ?6 ELSE extracted_at END",
    )?
    .execute(params![
        f.path,
        f.sha256,
        i(f.bytes),
        i(f.mtime),
        f.language,
        i(now),
        extracted
    ])?;
    Ok(())
}

fn expire_file_row(c: &Connection, path: &str, now: u64) -> Sql<()> {
    c.prepare_cached("UPDATE files SET expired_at = ?1 WHERE path = ?2 AND expired_at IS NULL")?
        .execute(params![i(now), path])?;
    Ok(())
}

fn apply_tx(c: &Connection, batch: &Batch, now: u64) -> Sql<Applied> {
    use crate::types::ADDED_MAX;
    let mut a = Applied::default();
    // §9.4 step 5: nothing of a forgotten chat comes back (a queued observation, a restored
    // session file).
    let mut gone = BTreeSet::new();
    for session in crate::store::sessions_of(batch) {
        if forget::is_forgotten(c, &session)? {
            gone.insert(session);
        }
    }
    let kept;
    let batch = if gone.is_empty() {
        batch
    } else {
        let mut b = batch.clone();
        a.rejected_items += crate::store::drop_forgotten(&mut b, &gone);
        kept = b;
        &kept
    };
    let (no_nodes, no_edges) = (HashSet::new(), HashSet::new());
    for path in &batch.gone_files {
        a.expired += expire_file(c, path, &no_nodes, &no_edges, now)?;
        expire_file_row(c, path, now)?;
        drop_refs_of(c, path)?;
    }
    let keep_nodes: HashSet<&str> = batch.nodes.iter().map(|n| n.key.as_str()).collect();
    let mut keep_edges: HashSet<EdgeKey> = HashSet::new();
    for e in &batch.edges {
        keep_edges.extend(new_edge_key(c, e)?);
    }
    for f in &batch.replaces_files {
        drop_refs_of(c, &f.path)?;
        a.expired += expire_file(c, &f.path, &keep_nodes, &keep_edges, now)?;
        put_file(c, f, now, true)?;
    }
    let mut names: BTreeSet<String> = BTreeSet::new();
    for key in &batch.expire {
        if let Some(node) = live_node(c, key)? {
            if node.kind == NodeKind::Symbol {
                names.insert(node.label.clone());
            }
            a.expired += expire_node(c, node.id, now)?;
        }
    }
    for n in &batch.nodes {
        if n.origin == Origin::Model && !n.kind.model_may_create() {
            a.rejected_items += 1;
            continue;
        }
        let existing: Option<(i64, bool, i64, bool)> = c
            .prepare_cached(
                "SELECT id, valid_to IS NULL, valid_from, \
                 coalesce(json_extract(CASE WHEN json_valid(extra) THEN extra ELSE '{}' END, \
                 '$.rejected'), 0) FROM nodes WHERE key = ?1",
            )?
            .query_row([&n.key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?;
        // T49-005: the person rejected this key; the model naming it again changes nothing.
        if n.origin == Origin::Model && existing.is_some_and(|(_, _, _, rejected)| rejected) {
            a.rejected_items += 1;
            continue;
        }
        let extra = n.extra.to_string();
        let parts = crate::query::name_parts(&n.label);
        let ev = &n.evidence;
        let values = params![
            n.key,
            n.kind.as_str(),
            n.kind.level(),
            n.label,
            n.text,
            origin_str(n.origin),
            n.source,
            f64::from(n.confidence),
            ev.path,
            ev.start,
            ev.end,
            ev.session,
            ev.turn,
            ev.message,
            ev.commit,
            // valid_from: kept while the node stays live, the batch's when it is new or revived
            match existing {
                Some((_, true, from, _)) => from,
                _ => i(n.valid_from),
            },
            i(now),
            extra,
            n.trust.capped(n.origin).as_str(),
            n.author,
            n.packet,
            parts,
        ];
        if let Some((_, was_live, _, _)) = existing {
            c.prepare_cached(
                "UPDATE nodes SET kind = ?2, level = ?3, label = ?4, text = ?5, origin = ?6, \
                 source = ?7, confidence = ?8, evidence_path = ?9, evidence_start = ?10, \
                 evidence_end = ?11, evidence_session = ?12, evidence_turn = ?13, \
                 evidence_message = ?14, evidence_commit = ?15, valid_from = ?16, valid_to = NULL, \
                 observed_at = ?17, expired_at = NULL, extra = ?18, trust = ?19, author = ?20, \
                 packet = ?21, parts = ?22 WHERE key = ?1",
            )?
            .execute(values)?;
            if !was_live && n.kind == NodeKind::Symbol {
                names.insert(n.label.clone());
            }
            a.updated += 1;
        } else {
            let added = batch.session.as_ref().or(ev.session.as_ref());
            c.prepare_cached(
                "INSERT INTO nodes (key, kind, level, label, text, origin, source, confidence, \
                 evidence_path, evidence_start, evidence_end, evidence_session, evidence_turn, \
                 evidence_message, evidence_commit, valid_from, observed_at, extra, \
                 trust, author, packet, parts, first_seen_at, added_session) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
                 ?18, ?19, ?20, ?21, ?22, ?17, ?23)",
            )?
            .execute(rusqlite::params_from_iter(
                values
                    .iter()
                    .copied()
                    .chain(std::iter::once(&added as &dyn rusqlite::ToSql)),
            ))?;
            if a.added.len() < ADDED_MAX {
                a.added.push(n.key.clone());
            }
            if n.kind == NodeKind::Symbol {
                names.insert(n.label.clone());
            }
            a.inserted += 1;
        }
    }
    for e in &batch.edges {
        let refused = e.origin == Origin::Model && !e.relation.model_may_create();
        if refused || !upsert_edge(c, e, now, &mut a)? {
            a.rejected_items += 1;
        }
    }
    for r in &batch.refs {
        names.insert(r.name.clone());
        // shortcut: a ref whose source node does not exist yet is not kept (the table keys it by
        // node id); producers emit the source symbol in the same batch, so this does not happen.
        if let Some(src) = any_id(c, &r.src_key)? {
            c.prepare_cached(
                "INSERT OR IGNORE INTO symbol_refs (src, name, relation, evidence_start, evidence_end) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![src, r.name, r.relation.as_str(), r.start, r.end])?;
        }
    }
    if !names.is_empty() {
        let pkgs = packages(c)?;
        for name in &names {
            let pending: Vec<PendingRef> = c
                .prepare_cached(
                    "SELECT src, relation, evidence_start, evidence_end FROM symbol_refs \
                     WHERE name = ?1 ORDER BY rowid",
                )?
                .query_map([name], |r| {
                    let relation: String = r.get(1)?;
                    Ok(PendingRef {
                        src: r.get(0)?,
                        name: name.clone(),
                        relation: Relation::parse(&relation)
                            .ok_or_else(|| conversion(1, "relation"))?,
                        start: r.get::<_, Option<u32>>(2)?.unwrap_or_default(),
                        end: r.get::<_, Option<u32>>(3)?.unwrap_or_default(),
                    })
                })?
                .collect::<Sql<_>>()?;
            let symbols = symbols_named(c, name)?;
            for r in &pending {
                a.resolved_refs += u64::from(resolve_ref(c, r, &symbols, &pkgs, now)?);
            }
        }
    }
    for d in &batch.derive {
        match d {
            Derive::About {
                session,
                turn,
                paths,
            } => derive_about(c, session, *turn, paths, now)?,
            Derive::DocAreas => derive_doc_areas(c, now)?,
            Derive::Change {
                session,
                turn,
                seq,
                path,
                hunks,
            } => derive_change(c, session, *turn, *seq, path, hunks, now)?,
            Derive::Produced { session } => derive_produced(c, session.as_deref(), now)?,
        }
    }
    for f in &batch.seen_files {
        put_file(c, f, now, false)?;
    }
    if !(batch.replaces_files.is_empty()
        && batch.seen_files.is_empty()
        && batch.gone_files.is_empty())
    {
        c.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('last_build_at', ?1)",
            [now.to_string()],
        )?;
    }
    Ok(a)
}

fn count(c: &Connection, sql: &str) -> Sql<u64> {
    c.query_row(sql, [], |r| r.get::<_, i64>(0))
        .map(|n| n.max(0) as u64)
}

fn map_facts(c: &Connection) -> Sql<MapFacts> {
    let item = |r: &Row| -> Sql<Labelled> {
        Ok(Labelled {
            key: r.get(0)?,
            label: r.get(1)?,
        })
    };
    // Counted per live edge, as `MemStore` does.
    let mut st = c.prepare(
        "SELECT p.key, p.label, \
         (SELECT count(*) FROM edges e JOIN nodes m ON m.id = e.dst WHERE e.src = p.id \
          AND e.relation = 'contains' AND e.valid_to IS NULL AND m.kind = 'module' AND m.valid_to IS NULL), \
         (SELECT count(*) FROM edges e1 JOIN nodes m ON m.id = e1.dst \
          JOIN edges e2 ON e2.src = m.id JOIN nodes f ON f.id = e2.dst \
          JOIN edges e3 ON e3.src = f.id JOIN nodes s ON s.id = e3.dst \
          WHERE e1.src = p.id AND e1.relation = 'contains' AND e1.valid_to IS NULL \
          AND m.kind = 'module' AND m.valid_to IS NULL \
          AND e2.relation = 'contains' AND e2.valid_to IS NULL AND f.kind = 'file' AND f.valid_to IS NULL \
          AND e3.relation = 'defines' AND e3.valid_to IS NULL AND s.kind = 'symbol' AND s.valid_to IS NULL) AS symbols \
         FROM nodes p WHERE p.kind = 'package' AND p.valid_to IS NULL ORDER BY symbols DESC, p.key",
    )?;
    let packages = st
        .query_map([], |r| {
            Ok(PackageFact {
                item: item(r)?,
                modules: r.get::<_, i64>(2)? as u64,
                symbols: r.get::<_, i64>(3)? as u64,
            })
        })?
        .collect::<Sql<_>>()?;
    let mut st = c.prepare(
        "SELECT d.key, d.label, \
         (SELECT count(*) FROM edges e JOIN nodes n ON n.id = e.dst WHERE e.src = d.id \
          AND e.relation = 'contains' AND e.valid_to IS NULL AND n.kind = 'document' AND n.valid_to IS NULL) AS docs \
         FROM nodes d WHERE d.kind = 'doc_area' AND d.valid_to IS NULL ORDER BY docs DESC, d.key",
    )?;
    let doc_areas = st
        .query_map([], |r| {
            Ok(DocAreaFact {
                item: item(r)?,
                documents: r.get::<_, i64>(2)? as u64,
            })
        })?
        .collect::<Sql<_>>()?;
    let (sessions, last): (i64, Option<i64>) = c.query_row(
        "SELECT count(*), max(valid_from) FROM nodes WHERE kind = 'session' AND valid_to IS NULL",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut st = c.prepare(
        "SELECT p.key, p.label, count(*) AS n FROM edges e JOIN nodes s ON s.id = e.src \
         JOIN nodes p ON p.id = e.dst WHERE e.relation = 'about' AND e.valid_to IS NULL \
         AND s.kind = 'session' AND s.valid_to IS NULL AND p.kind = 'package' \
         GROUP BY p.id ORDER BY n DESC, p.key LIMIT 3",
    )?;
    let most_about = st.query_map([], item)?.collect::<Sql<_>>()?;
    let mut st = c.prepare(
        "SELECT t.key, t.label, (SELECT count(*) FROM edges e WHERE e.src = t.id \
         AND e.relation = 'groups' AND e.valid_to IS NULL) AS n FROM nodes t \
         WHERE t.kind = 'topic' AND t.origin = 'model' AND t.valid_to IS NULL ORDER BY n DESC, t.key",
    )?;
    let topics = st.query_map([], item)?.collect::<Sql<_>>()?;
    Ok(MapFacts {
        packages,
        doc_areas,
        sessions: sessions.max(0) as u64,
        last_session_at: u(last),
        most_about,
        topics,
        decisions: count(
            c,
            "SELECT count(*) FROM nodes WHERE kind = 'decision' AND origin = 'model' AND valid_to IS NULL",
        )?,
        examples: 0,
    }
    .grouped())
}

/// The nodes a purge at `?1` deletes: expired before it, no live edge (KRET).
/// A rejected node is never purged (T49-005): its row is the mark the model cannot undo.
const PURGED_NODES: &str = "SELECT id FROM nodes n WHERE n.expired_at < ?1 AND NOT EXISTS \
     (SELECT 1 FROM edges e WHERE e.valid_to IS NULL AND (e.src = n.id OR e.dst = n.id)) \
     AND coalesce(json_extract(CASE WHEN json_valid(n.extra) THEN n.extra ELSE '{}' END, \
     '$.rejected'), 0) = 0";

impl Store for SqliteStore {
    fn path(&self) -> Option<&Path> {
        Some(&self.path)
    }

    fn stats(&self) -> Result<Stats> {
        let c = self.reader.lock().unwrap_or_else(|e| e.into_inner());
        let get = |sql| self.db(count(&c, sql));
        let last: Option<String> = self.db(c
            .query_row(
                "SELECT value FROM meta WHERE key = 'last_build_at'",
                [],
                |r| r.get(0),
            )
            .optional())?;
        let bytes_on_disk = ["", "-wal", "-shm"]
            .iter()
            .filter_map(|s| std::fs::metadata(format!("{}{s}", self.path.display())).ok())
            .map(|m| m.len())
            .sum();
        Ok(Stats {
            nodes: get("SELECT count(*) FROM nodes WHERE valid_to IS NULL")?,
            edges: get("SELECT count(*) FROM edges WHERE valid_to IS NULL")?,
            files: get("SELECT count(*) FROM files WHERE expired_at IS NULL")?,
            sessions: get(
                "SELECT count(*) FROM nodes WHERE kind = 'session' AND valid_to IS NULL",
            )?,
            model_nodes: get(
                "SELECT count(*) FROM nodes WHERE origin = 'model' AND valid_to IS NULL",
            )?,
            last_build_at: last.and_then(|v| v.parse().ok()),
            bytes_on_disk,
        })
    }

    fn apply(&self, batch: Batch, now: u64) -> Result<Applied> {
        self.write(|c| apply_tx(c, &batch, now))
    }

    fn files(&self) -> Result<Vec<FileSeen>> {
        let c = self.lock();
        self.db((|| {
            let mut st = c.prepare(
                "SELECT path, sha256, bytes, mtime, language FROM files WHERE expired_at IS NULL ORDER BY path",
            )?;
            st.query_map([], |r| {
                Ok(FileSeen {
                    path: r.get(0)?,
                    sha256: r.get(1)?,
                    bytes: u(r.get(2)?).unwrap_or_default(),
                    mtime: u(r.get(3)?).unwrap_or_default(),
                    language: r.get(4)?,
                })
            })?
            .collect()
        })())
    }

    fn expire_path(&self, path: &str, now: u64) -> Result<u64> {
        self.write(|c| {
            expire_file_row(c, path, now)?;
            expire_file(c, path, &HashSet::new(), &HashSet::new(), now)
        })
    }

    fn node(&self, key: &str) -> Result<Option<Node>> {
        self.read(|c| node_by_key(c, key))
    }

    fn node_by_id(&self, id: i64) -> Result<Option<Node>> {
        self.read(|c| node_by_id(c, id))
    }

    fn files_under(&self, dir: &str) -> Result<Vec<(String, u64)>> {
        self.read(|c| folder::files_under(c, dir))
    }

    fn folder_facts(
        &self,
        dir: &str,
        deadline: std::time::Instant,
    ) -> Result<Option<crate::folder::FolderFacts>> {
        self.read(|c| folder::folder_facts(c, dir, deadline))
    }

    fn labelled(&self, label: &str, limit: usize) -> Result<Vec<Node>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.read(|c| {
            nodes_where(
                c,
                "label = ?1 AND valid_to IS NULL ORDER BY level, key LIMIT ?2",
                rusqlite::params![label, limit],
            )
        })
    }

    fn edges_of(&self, id: i64) -> Result<Vec<Edge>> {
        self.read(|c| edges_of(c, id))
    }

    fn answer(&self, q: &Query, seeds: &Seeds) -> Result<Answer> {
        self.read(|c| rank::answer(c, q, seeds))
    }

    fn map_facts(&self) -> Result<MapFacts> {
        self.read(map_facts)
    }

    fn overview(&self) -> Result<crate::query::Overview> {
        self.read(|c| {
            let mut st =
                c.prepare("SELECT id, key, kind, label FROM nodes WHERE valid_to IS NULL")?;
            let nodes = st
                .query_map([], |r| {
                    let kind: String = r.get(2)?;
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        NodeKind::parse(&kind).ok_or_else(|| conversion(2, "kind"))?,
                        r.get(3)?,
                    ))
                })?
                .collect::<Sql<Vec<_>>>()?;
            let mut st =
                c.prepare("SELECT src, dst, relation FROM edges WHERE valid_to IS NULL")?;
            let edges = st
                .query_map([], |r| {
                    let relation: String = r.get(2)?;
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        Relation::parse(&relation).ok_or_else(|| conversion(2, "relation"))?,
                    ))
                })?
                .collect::<Sql<Vec<_>>>()?;
            Ok(crate::query::overview_of(&nodes, &edges))
        })
    }

    fn session_seen(&self, session: &str) -> Result<Option<(u32, u32)>> {
        self.db(self
            .lock()
            .query_row(
                "SELECT turns, trace_records FROM sessions_seen WHERE session = ?1",
                [session],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional())
    }

    fn mark_session(&self, session: &str, turns: u32, trace_records: u32, now: u64) -> Result<()> {
        // An upsert, not a replace: the row's `form` (format 5) is kept.
        self.write(|c| {
            c.execute(
                "INSERT INTO sessions_seen (session, turns, trace_records, updated_at) \
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT(session) DO UPDATE SET \
                 turns = excluded.turns, trace_records = excluded.trace_records, \
                 updated_at = excluded.updated_at",
                params![session, turns, trace_records, i(now)],
            )
            .map(drop)
        })
    }

    fn session_form(&self, session: &str) -> Result<Option<i8>> {
        self.db(self
            .lock()
            .query_row(
                "SELECT form FROM sessions_seen WHERE session = ?1",
                [session],
                |r| r.get(0),
            )
            .optional())
    }

    fn mark_session_form(&self, session: &str, form: i8) -> Result<()> {
        self.write(|c| {
            c.execute(
                "UPDATE sessions_seen SET form = ?2 WHERE session = ?1",
                params![session, form],
            )
            .map(drop)
        })
    }

    fn scrub_file(&self) -> Result<()> {
        let conn = self.lock();
        self.db(conn
            .execute_batch("PRAGMA secure_delete = ON")
            .and_then(|()| forget::scrub_file(&conn))
            .and_then(|()| conn.execute_batch("PRAGMA secure_delete = OFF")))
    }

    fn forgotten(&self, session: &str) -> Result<bool> {
        self.read(|c| forget::is_forgotten(c, session))
    }

    fn forget_session(&self, session: &str, now: u64) -> Result<crate::types::Forgotten> {
        self.forget(session, now, true)
    }

    fn drop_session(&self, session: &str, now: u64) -> Result<crate::types::Forgotten> {
        self.forget(session, now, false)
    }

    fn drop_turns(&self, session: &str, turns: &[u32], from_message: u32) -> Result<u64> {
        let gone = crate::store::Dropped {
            session,
            turns: turns.iter().copied().collect(),
            from_message,
        };
        let mut conn = self.lock();
        self.db((|| {
            conn.execute_batch("PRAGMA secure_delete = ON")?;
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let out = forget::drop_turns(&tx, &gone)?;
            tx.commit()?;
            conn.execute_batch("PRAGMA secure_delete = OFF")?;
            Ok(out)
        })())
    }

    fn chats(&self, limit: u32) -> Result<Vec<crate::query::ChatRow>> {
        self.read(|c| chat::chats(c, limit))
    }

    fn guessed(&self) -> Result<Vec<crate::prov::Guess>> {
        self.read(chat::guessed)
    }

    fn made(&self, name: &str, limit: u32) -> Result<crate::types::Made> {
        match self.answer(
            &Query::Made {
                name: name.to_owned(),
                limit: Some(limit),
            },
            &Seeds::default(),
        )? {
            Answer::Made(made) => Ok(made),
            Answer::Ambiguous { .. } => Err(KnowledgeError::Invalid(format!(
                "{name} is ambiguous; name it by key"
            ))),
            _ => Err(KnowledgeError::Invalid(format!("not found: {name}"))),
        }
    }

    fn budget_used(&self, session: &str) -> Result<(u64, u32)> {
        let used: Option<(i64, u32)> = self.db(self
            .lock()
            .query_row(
                "SELECT tokens, calls FROM model_budget WHERE session = ?1",
                [session],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional())?;
        Ok(used.map_or((0, 0), |(t, c)| (t.max(0) as u64, c)))
    }

    fn add_budget(&self, session: &str, tokens: u64) -> Result<()> {
        self.write(|c| {
            c.execute(
                "INSERT INTO model_budget (session, tokens, calls) VALUES (?1, ?2, 1) \
                 ON CONFLICT(session) DO UPDATE SET tokens = tokens + ?2, calls = calls + 1",
                params![session, i(tokens)],
            )
            .map(drop)
        })
    }

    fn reject(&self, id: i64, now: u64) -> Result<bool> {
        self.write(|c| {
            let model_live =
                node_by_id(c, id)?.is_some_and(|n| n.live() && n.origin == Origin::Model);
            if !model_live {
                return Ok(false);
            }
            expire_node(c, id, now)?;
            // T49-005: the mark is the rejection itself, never `origin = user` (the person's).
            c.execute(
                "UPDATE nodes SET extra = json_set(CASE WHEN json_valid(extra) THEN extra \
                 ELSE '{}' END, '$.rejected', json('true')) WHERE id = ?1",
                [id],
            )?;
            Ok(true)
        })
    }

    fn unlink(&self, id: i64, now: u64) -> Result<bool> {
        self.write(|c| {
            expire_edge(c, id, now)?;
            Ok(c.changes() > 0)
        })
    }

    fn clear(&self, all: bool) -> Result<()> {
        self.write(|c| {
            c.execute_batch(
                "DELETE FROM symbol_refs; DELETE FROM files; DELETE FROM sessions_seen;",
            )?;
            if all {
                c.execute_batch("DELETE FROM edges; DELETE FROM nodes; DELETE FROM model_budget;")?;
            } else {
                c.execute_batch(
                    "DELETE FROM edges WHERE origin = 'det' \
                     OR src IN (SELECT id FROM nodes WHERE origin = 'det') \
                     OR dst IN (SELECT id FROM nodes WHERE origin = 'det'); \
                     DELETE FROM nodes WHERE origin = 'det';",
                )?;
            }
            c.execute("DELETE FROM meta WHERE key = 'last_build_at'", [])?;
            Ok(())
        })
    }

    fn expired_before(&self, before: u64) -> Result<u64> {
        let c = self.reader.lock().unwrap_or_else(|e| e.into_inner());
        let sql = format!(
            "SELECT (SELECT count(*) FROM ({PURGED_NODES})) \
             + (SELECT count(*) FROM edges WHERE valid_to IS NOT NULL AND (expired_at < ?1 \
                OR src IN ({PURGED_NODES}) OR dst IN ({PURGED_NODES}))) \
             + (SELECT count(*) FROM files WHERE expired_at < ?1)"
        );
        let n: i64 = self.db(c.query_row(&sql, [i(before)], |r| r.get(0)))?;
        Ok(n as u64)
    }

    fn purge_expired(&self, before: u64, limit: u64) -> Result<u64> {
        self.write(|c| {
            let (b, l) = (i(before), i(limit));
            c.execute_batch(
                "CREATE TEMP TABLE IF NOT EXISTS purge_n (id INTEGER PRIMARY KEY); \
                 DELETE FROM purge_n;",
            )?;
            c.execute(
                &format!("INSERT INTO purge_n {PURGED_NODES} ORDER BY id LIMIT ?2"),
                [b, l],
            )?;
            // What points at a purged node goes first (foreign keys are on; FTS has its trigger).
            c.execute(
                "DELETE FROM symbol_refs WHERE src IN (SELECT id FROM purge_n)",
                [],
            )?;
            let edges = c.execute(
                "DELETE FROM edges WHERE valid_to IS NOT NULL AND (id IN (SELECT id FROM edges \
                 WHERE valid_to IS NOT NULL AND expired_at < ?1 ORDER BY id LIMIT ?2) \
                 OR src IN (SELECT id FROM purge_n) OR dst IN (SELECT id FROM purge_n))",
                [b, l],
            )?;
            let nodes = c.execute("DELETE FROM nodes WHERE id IN (SELECT id FROM purge_n)", [])?;
            let files = c.execute(
                "DELETE FROM files WHERE rowid IN \
                 (SELECT rowid FROM files WHERE expired_at < ?1 LIMIT ?2)",
                [b, l],
            )?;
            c.execute("DELETE FROM purge_n", [])?;
            Ok((edges + nodes + files) as u64)
        })
    }

    fn expire_packet(&self, packet: &str, now: u64) -> Result<u64> {
        self.write(|c| {
            let edges = c
                .prepare_cached(
                    "UPDATE edges SET valid_to = ?1, expired_at = ?1 \
                     WHERE packet = ?2 AND valid_to IS NULL",
                )?
                .execute(params![i(now), packet])? as u64;
            let ids: Vec<i64> = c
                .prepare_cached("SELECT id FROM nodes WHERE packet = ?1 AND valid_to IS NULL")?
                .query_map([packet], |r| r.get(0))?
                .collect::<Sql<_>>()?;
            let mut nodes = 0;
            for id in ids {
                nodes += expire_node(c, id, now)?;
            }
            Ok(edges + nodes)
        })
    }

    fn card_links(&self, card_key: &str) -> Result<Vec<Edge>> {
        self.read(|c| {
            let Some(card) = live_id(c, card_key)? else {
                return Ok(Vec::new());
            };
            let mut st = c.prepare_cached(&format!(
                "SELECT {EDGE_COLS} FROM edges WHERE dst = ?1 AND relation = 'links' \
                 AND valid_to IS NULL ORDER BY id"
            ))?;
            st.query_map([card], edge_row)?.collect()
        })
    }
}
