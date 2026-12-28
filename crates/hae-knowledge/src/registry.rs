//! The personal registry (docs/design/KNOWLEDGE-CORE-2.md §4, TK1):
//! `<data_dir>/knowledge/me/registry.json` (0600) lists every project store the engine opened
//! (project hash, canonical root, repository key, default branch, last session time, node count).
//! Federated, not merged: `find --all` runs the same `find` on every registered store that opens
//! and merges the hits ([`find_all`]); `/knowledge me` is computed at query time from the rows and
//! each store's facts ([`me`]); nothing is stored twice. A row whose root no longer exists is kept
//! [`KEEP_MISSING`] (90 days), then dropped; its store folder is **kept** (TK6, the coordinator's
//! data-loss fix): an [`orphans`] store is listed by `/knowledge status` with its size and is
//! deleted only by the person ([`forget`], `hae knowledge forget <key>`). A moved or renamed
//! folder of the same repository takes its old store back ([`reattach`]).

use crate::extract::{elsewhere, git};
use crate::query::{Answer, Query, Scope, Seeds};
use crate::store::{Result, Store};
use crate::types::MeView;
use crate::{SqliteStore, knowledge_dir, store_dir};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// A row whose root is gone is dropped (its store kept) this long after it was first missed.
pub const KEEP_MISSING: u64 = 90 * 86_400;
/// Symbol names read per store for the `symbol` links of [`me`].
pub const SYMBOLS_MAX: u32 = 20_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub projects: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// The project hash: the store folder's name (16 hex).
    pub hash: String,
    /// The canonical root (this machine's; never leaves it).
    pub root: String,
    /// `repo:<repo id>` or `repo:local/<16 hex>`; `None` outside git (or `knowledge.git` off).
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub last_session_at: Option<u64>,
    #[serde(default)]
    pub nodes: u64,
    /// When the root was first found missing (`None` while it exists).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_since: Option<u64>,
}

impl Row {
    /// The last folder name of the root.
    pub fn name(&self) -> String {
        Path::new(&self.root)
            .file_name()
            .map_or_else(|| self.hash.clone(), |n| n.to_string_lossy().into_owned())
    }

    /// When the row is dropped (its store stays, an orphan), if the root is missing.
    pub fn pending_drop_at(&self) -> Option<u64> {
        self.missing_since.map(|t| t + KEEP_MISSING)
    }
}

/// `<data_dir>/knowledge/me/registry.json`.
pub fn path(data_dir: &Path) -> PathBuf {
    knowledge_dir(data_dir).join("me").join("registry.json")
}

/// The project hash of `root` (the 16 hex of [`store_dir`]).
pub fn project_hash(root: &Path) -> String {
    let dir = store_dir(Path::new(""), root);
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_hash(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The registry, empty when the file is absent or unreadable.
pub fn load(data_dir: &Path) -> Registry {
    std::fs::read(path(data_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Written whole to a temporary file (0600) and renamed over the old one.
fn save(data_dir: &Path, registry: &Registry) -> std::io::Result<()> {
    let path = path(data_dir);
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let tmp = dir.join(format!("registry.json.{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(registry).map_err(std::io::Error::other)?)?;
    file.sync_all()?;
    std::fs::rename(&tmp, &path)
}

/// This project's row at `now` (the git identity read when `git`).
pub fn row(root: &Path, git_reads: bool, nodes: u64, now: u64) -> Row {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let id = git_reads.then(|| git::identity(&root)).flatten();
    Row {
        hash: project_hash(&root),
        root: root.to_string_lossy().into_owned(),
        repository: id.as_ref().map(|i| i.repository.clone()),
        default_branch: id.and_then(|i| i.default_branch),
        last_session_at: Some(now),
        nodes,
        missing_since: None,
    }
}

/// Append or refresh `row`, then sweep: a row whose root is missing is marked, and dropped
/// [`KEEP_MISSING`] after it was first missed; its store folder is never deleted here (it is an
/// orphan from then on, [`orphans`]). The hashes whose rows were dropped.
// shortcut: read-modify-write without a lock; two engines opening at the same instant can lose
// one row until that project's next open. Upgrade to a lock file if rows are seen missing.
pub fn record(data_dir: &Path, row: Row, now: u64) -> std::io::Result<Vec<String>> {
    // T49-012: the folder's birth mark goes with its store, so a dropped row keeps it.
    let store = knowledge_dir(data_dir).join(&row.hash);
    if row.repository.is_some()
        && store.is_dir()
        && let Some(mark) = plant_birth(Path::new(&row.root))
    {
        let _ = std::fs::write(store.join(BIRTH), mark);
    }
    let mut registry = load(data_dir);
    registry.projects.retain(|r| r.hash != row.hash);
    registry.projects.push(row);
    let mut dropped = Vec::new();
    registry.projects.retain_mut(|r| {
        if Path::new(&r.root).exists() {
            r.missing_since = None;
            return true;
        }
        let since = *r.missing_since.get_or_insert(now);
        if now.saturating_sub(since) < KEEP_MISSING {
            return true;
        }
        dropped.push(r.hash.clone());
        false
    });
    registry.projects.sort_by(|a, b| a.hash.cmp(&b.hash));
    save(data_dir, &registry)?;
    Ok(dropped)
}

/// A project store on this machine that no live project uses: its row was dropped (the root
/// gone for [`KEEP_MISSING`]), or its root is missing now (`root` names it). Never deleted but by
/// [`forget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orphan {
    /// The store folder's name (16 hex): the key `hae knowledge forget` takes.
    pub hash: String,
    /// The root the registry last knew (`None` once the row was dropped).
    pub root: Option<String>,
    /// The repository the store records (`repo:<id>`), when it has one.
    pub repository: Option<String>,
    /// The folder's size on disk.
    pub bytes: u64,
    /// When the root was first found missing, while the row stands.
    pub missing_since: Option<u64>,
}

fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map_or(0, |d| {
        d.flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() => dir_bytes(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            })
            .sum()
    })
}

fn read_only(dir: &Path) -> Option<Connection> {
    let c = Connection::open_with_flags(
        dir.join("core.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    c.busy_timeout(std::time::Duration::from_secs(1)).ok()?;
    Some(c)
}

/// The project root a store was last opened for (its `meta`), read-only.
fn store_root(dir: &Path) -> Option<String> {
    read_only(dir)?
        .query_row(
            "SELECT value FROM meta WHERE key = 'project_root'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
}

/// The `Repository` a store records (read-only; `None` without one or when it does not open).
fn store_repository(dir: &Path) -> Option<String> {
    let c = read_only(dir)?;
    c.query_row(
        "SELECT key FROM nodes WHERE kind = 'repository' AND valid_to IS NULL \
         ORDER BY observed_at DESC LIMIT 1",
        [],
        |r| r.get::<_, String>(0),
    )
    .ok()
}

/// Whether the store in `dir` holds a live `commit:` node among `history` (read-only).
/// The file in a store folder that holds its project's [`birth`] mark.
const BIRTH: &str = "birth";

/// The file in a repository's git directory that holds its [`birth`] secret.
const SECRET: &str = "sentinel-birth";

/// T49-012, T49-017, T49-018: the mark of the person's own copy of a repository: the SHA-256 of
/// a random secret Haecceity keeps in its git directory (`sentinel-birth`, written once by
/// [`plant_birth`], mode 0600). A folder moved or renamed keeps it; a clone, a copy of a public
/// history or a forged commit graph does not, as git never sends it, and nothing in the commits
/// derives it (a reflog line of an `init`-made project did: T49-017). Any ref format has it
/// (reftable keeps no `logs/HEAD`: T49-018). `None` without a secret.
pub fn birth(root: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let repo = crate::safe_git::locate(root, true).ok()??;
    let secret = std::fs::read(repo.git_dir.join(SECRET)).ok()?;
    (secret.len() >= 32).then(|| format!("{:x}", Sha256::digest(&secret)))
}

/// [`birth`] for `root`, writing its secret first when the repository has none.
fn plant_birth(root: &Path) -> Option<String> {
    if let Some(mark) = birth(root) {
        return Some(mark);
    }
    let repo = crate::safe_git::locate(root, true).ok()??;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(repo.git_dir.join(SECRET)).ok()?;
    std::io::Write::write_all(&mut file, secret.as_bytes()).ok()?;
    birth(root)
}

fn shares_history(dir: &Path, history: &std::collections::HashSet<String>) -> bool {
    if history.is_empty() {
        return false;
    }
    let Some(c) = read_only(dir) else {
        return false;
    };
    let Ok(mut stmt) =
        c.prepare("SELECT key FROM nodes WHERE kind = 'commit' AND valid_to IS NULL")
    else {
        return false;
    };
    stmt.query_map([], |r| r.get::<_, String>(0))
        .map(|rows| rows.flatten().any(|key| history.contains(&key)))
        .unwrap_or(false)
}

/// Every store folder of `<data_dir>/knowledge/` no live project uses: rows whose root is
/// missing, and folders with a store file and no row (a dropped row). By hash.
pub fn orphans(data_dir: &Path) -> Vec<Orphan> {
    let registry = load(data_dir);
    let base = knowledge_dir(data_dir);
    let mut out: Vec<Orphan> = Vec::new();
    for r in registry.projects.iter().filter(|r| is_hash(&r.hash)) {
        if Path::new(&r.root).exists() {
            continue;
        }
        let dir = base.join(&r.hash);
        out.push(Orphan {
            hash: r.hash.clone(),
            root: Some(r.root.clone()),
            repository: r.repository.clone(),
            bytes: dir_bytes(&dir),
            missing_since: r.missing_since,
        });
    }
    if let Ok(entries) = std::fs::read_dir(&base) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_hash(&name)
                || !e.path().join("core.sqlite").is_file()
                || registry.projects.iter().any(|r| r.hash == name)
                // a store used without the engine (the CLI registers nothing): its folder lives
                || store_root(&e.path()).is_some_and(|r| Path::new(&r).exists())
            {
                continue;
            }
            out.push(Orphan {
                repository: store_repository(&e.path()),
                bytes: dir_bytes(&e.path()),
                hash: name,
                root: None,
                missing_since: None,
            });
        }
    }
    out.sort_by(|a, b| a.hash.cmp(&b.hash));
    out
}

/// Delete the orphan store `hash` (its folder and its row): what `hae knowledge forget`
/// runs after the person confirms. A store whose project folder still exists is refused (it is
/// in use, and the next open would build it again). The bytes freed.
pub fn forget(data_dir: &Path, hash: &str) -> std::result::Result<u64, String> {
    if !is_hash(hash) {
        return Err(format!(
            "not a store key (16 hex, as /knowledge status lists them): {}",
            hae_protocol::text::visible(hash)
        ));
    }
    let Some(orphan) = orphans(data_dir).into_iter().find(|o| o.hash == hash) else {
        let live = load(data_dir)
            .projects
            .into_iter()
            .find(|r| r.hash == hash && Path::new(&r.root).exists());
        return Err(match live {
            Some(r) => format!(
                "{hash} is the store of {}, whose folder exists: it is not an orphan",
                hae_protocol::text::visible(&r.root)
            ),
            None => format!("no orphan store {hash}"),
        });
    };
    let dir = knowledge_dir(data_dir).join(hash);
    std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut registry = load(data_dir);
    let before = registry.projects.len();
    registry.projects.retain(|r| r.hash != hash);
    if registry.projects.len() != before {
        save(data_dir, &registry).map_err(|e| e.to_string())?;
    }
    Ok(orphan.bytes)
}

/// A project opened at `root` for the first time (no store file yet) whose `repository` is the
/// one an orphan store records takes that store back: a moved or renamed folder keeps its
/// knowledge. Only with proof that it is the same copy of the repository (T49-004, T49-012): the
/// folder's [`birth`] mark is the one recorded with the store, and one of its commits
/// ([`crate::extract::git::history`]: the last 500 and the root commits, replace refs off, no
/// grafts or shallow file) is a live `commit:` node of the orphan store; a remote is only a
/// claim, and commit ids are public. Never a store whose root still
/// exists (two clones keep two stores), never a `repo:local/<project hash>` (that key changes
/// with the folder). The hash taken over.
pub fn reattach(data_dir: &Path, root: &Path, repository: &str, now: u64) -> Option<String> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let hash = project_hash(&root);
    let base = knowledge_dir(data_dir);
    let target = base.join(&hash);
    if target.join("core.sqlite").exists() || repository == format!("repo:local/{hash}") {
        return None;
    }
    let mut candidates: Vec<Orphan> = orphans(data_dir)
        .into_iter()
        .filter(|o| o.hash != hash && o.repository.as_deref() == Some(repository))
        .collect();
    // The most recently used first (a row's last session; a dropped row's store by size).
    let registry = load(data_dir);
    let last = |h: &str| {
        registry
            .projects
            .iter()
            .find(|r| r.hash == h)
            .and_then(|r| r.last_session_at)
            .unwrap_or(0)
    };
    candidates.sort_by(|a, b| {
        last(&b.hash)
            .cmp(&last(&a.hash))
            .then(b.bytes.cmp(&a.bytes))
    });
    if candidates.is_empty() {
        return None;
    }
    // T49-012: the folder must be the same copy (its birth mark), not only the same history.
    let mark = birth(&root)?;
    candidates.retain(|o| {
        std::fs::read_to_string(base.join(&o.hash).join(BIRTH)).is_ok_and(|m| m.trim() == mark)
    });
    let history: std::collections::HashSet<String> = crate::extract::git::history(&root)
        .into_iter()
        .map(|sha| format!("commit:{sha}"))
        .collect();
    let old = candidates
        .into_iter()
        .find(|o| shares_history(&base.join(&o.hash), &history))?;
    if target.exists() {
        // an empty folder from an earlier failed open
        let _ = std::fs::remove_dir(&target);
    }
    std::fs::rename(base.join(&old.hash), &target).ok()?;
    let mut registry = load(data_dir);
    if let Some(row) = registry.projects.iter_mut().find(|r| r.hash == old.hash) {
        row.hash = hash.clone();
        row.root = root.to_string_lossy().into_owned();
        row.missing_since = None;
        row.last_session_at = Some(now);
    }
    let _ = save(data_dir, &registry);
    Some(old.hash)
}

/// §4.3 `open repo:<key>` on this machine: the registered projects whose repository is `repo`.
pub fn on_repository(data_dir: &Path, repo: &str) -> Vec<Row> {
    load(data_dir)
        .projects
        .into_iter()
        .filter(|r| r.repository.as_deref() == Some(repo))
        .collect()
}

/// One session of a project store that links a card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSession {
    /// The project's name (its folder).
    pub project: String,
    /// `ses:<id>` in that project's store.
    pub key: String,
    pub title: String,
    /// `confirmed`, `structural` or `proposed`.
    pub trust: String,
    pub at: u64,
}

/// §4.3 `recent card:<key>` across projects: every registered store's sessions that link
/// `card` (read-only), newest first.
pub fn card_sessions(data_dir: &Path, card: &str) -> Vec<CardSession> {
    let mut out = Vec::new();
    for r in load(data_dir).projects.iter().filter(|r| is_hash(&r.hash)) {
        let file = knowledge_dir(data_dir).join(&r.hash).join("core.sqlite");
        let Ok(c) = Connection::open_with_flags(
            &file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            continue;
        };
        let _ = c.busy_timeout(std::time::Duration::from_secs(1));
        let Ok(mut st) = c.prepare(
            "SELECT s.key, s.label, e.trust, e.valid_from FROM edges e \
             JOIN nodes s ON s.id = e.src JOIN nodes k ON k.id = e.dst \
             WHERE k.key = ?1 AND e.relation = 'links' AND e.valid_to IS NULL \
             AND s.kind = 'session' AND s.valid_to IS NULL",
        ) else {
            continue;
        };
        let rows = st.query_map([card], |row| {
            Ok(CardSession {
                project: r.name(),
                key: row.get(0)?,
                title: row.get(1)?,
                trust: row.get(2)?,
                at: row.get::<_, i64>(3)?.max(0) as u64,
            })
        });
        if let Ok(rows) = rows {
            out.extend(rows.flatten());
        }
    }
    out.sort_by(|a, b| b.at.cmp(&a.at).then(a.key.cmp(&b.key)));
    out
}

/// `find` over every registered store that opens (`Query::Find` with `scope: all`; §4 point 2):
/// `own` answers for its project (with this turn's `seeds`), every other store is opened on its
/// file (never created) and asked with `scope: project`; the hits are merged by score, each label
/// prefixed with its project's name, one row for the folders of one repository
/// ([`crate::query::merge_found`]). A store that does not open
/// is skipped.
pub fn find_all(
    data_dir: &Path,
    own: Option<(&Path, &dyn Store)>,
    query: &Query,
    seeds: &Seeds,
    now: u64,
) -> Result<Answer> {
    let Query::Find {
        text, kinds, limit, ..
    } = query
    else {
        return Err(crate::KnowledgeError::Invalid(
            "find --all takes a find".into(),
        ));
    };
    let one = Query::Find {
        text: text.clone(),
        kinds: kinds.clone(),
        limit: *limit,
        scope: Scope::Project,
    };
    let mut rows = load(data_dir).projects;
    let own_hash = own.map(|(root, _)| project_hash(root));
    if let Some((root, _)) = own
        && !rows.iter().any(|r| Some(&r.hash) == own_hash.as_ref())
    {
        rows.push(row(root, false, 0, now));
    }
    let mut parts = Vec::new();
    for r in rows.iter().filter(|r| is_hash(&r.hash)) {
        let answer = match own {
            Some((_, store)) if Some(&r.hash) == own_hash.as_ref() => store.answer(&one, seeds),
            _ => {
                // A read: another project's store is opened read-only, never made or migrated.
                let dir = knowledge_dir(data_dir).join(&r.hash);
                match SqliteStore::open_read_only(&dir) {
                    Ok(None) => continue,
                    Ok(Some(s)) => s.answer(&one, &Seeds::default()),
                    Err(e) => Err(e),
                }
            }
        };
        match answer {
            Ok(a) => parts.push((r, a)),
            Err(e) => tracing::warn!(error = %e, project = %r.hash, "find --all: store skipped"),
        }
    }
    // T107-008: a repository's folders hold the same things, so one row for them: this project's,
    // else the first by name of the best.
    parts.sort_by_key(|(r, _)| (Some(&r.hash) != own_hash.as_ref(), r.name()));
    let parts = (parts.into_iter())
        .map(|(r, a)| {
            let repository = r.repository.clone().unwrap_or_else(|| r.hash.clone());
            (r.name(), repository, a)
        })
        .collect();
    Ok(crate::query::merge_found(text, *limit, parts))
}

/// What [`me`] reads of one store, read-only on its file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectFacts {
    pub nodes: u64,
    /// `(key, label)` of the live `Branch` nodes, newest first.
    pub branches: Vec<(String, String)>,
    /// `<ecosystem>:<name>` of the live `Dependency` nodes a manifest declares. The programs a
    /// session ran (`dep:program:…`) are not among them (T97-002).
    pub dependencies: BTreeSet<String>,
    /// Live `Symbol` labels (at most [`SYMBOLS_MAX`]) with the paths that define each.
    pub symbols: BTreeMap<String, BTreeSet<String>>,
    /// `<ecosystem>:<name>` of the packages the project itself is made of.
    pub packages: BTreeSet<String>,
    /// The Python imports that are neither the project's nor declared: `(module, name)`, `*` for
    /// the whole module.
    pub imports: BTreeSet<(String, String)>,
    /// `owner/name` or `host/owner/name` in lower case, with the documents that name it.
    pub repositories: BTreeMap<String, BTreeSet<String>>,
    /// The content hash of each file that defines a symbol, by path.
    pub files: BTreeMap<String, String>,
}

/// The subjects of the commits `shas` of `repository`, from this machine's own stores of its
/// folders (T101-006): what the project's own map calls them.
pub fn commit_subjects(
    data_dir: &Path,
    repository: &str,
    shas: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let on_it = |r: &Row| {
        (r.repository.as_deref()).is_some_and(|k| k.eq_ignore_ascii_case(repository))
            && is_hash(&r.hash)
    };
    for row in load(data_dir).projects.iter().filter(|r| on_it(r)) {
        let file = knowledge_dir(data_dir).join(&row.hash).join("core.sqlite");
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let Ok(c) = Connection::open_with_flags(&file, flags) else {
            continue;
        };
        _ = c.busy_timeout(std::time::Duration::from_secs(1));
        let Ok(mut st) =
            c.prepare("SELECT label FROM nodes WHERE key = ?1 AND valid_to IS NULL LIMIT 1")
        else {
            continue;
        };
        for sha in shas {
            // a commit the map knows by its id alone is named like that
            if !out.contains_key(sha)
                && let Ok(label) =
                    st.query_row([format!("commit:{sha}")], |r| r.get::<_, String>(0))
                && !label.is_empty()
                && !sha.starts_with(&label)
            {
                out.insert(sha.clone(), label);
            }
        }
    }
    out
}

/// The facts of the store in `dir`, `None` when it has no file or does not open read-only.
pub fn facts(dir: &Path) -> Option<ProjectFacts> {
    let file = dir.join("core.sqlite");
    if !file.is_file() {
        return None;
    }
    let c = Connection::open_with_flags(
        &file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    c.busy_timeout(std::time::Duration::from_secs(1)).ok()?;
    let strings = |sql: &str| -> Option<Vec<(String, String)>> {
        let mut st = c.prepare(sql).ok()?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .ok()?;
        rows.collect::<std::result::Result<_, _>>().ok()
    };
    let nodes: u64 = c
        .query_row(
            "SELECT count(*) FROM nodes WHERE valid_to IS NULL",
            [],
            |r| r.get::<_, i64>(0),
        )
        .ok()? as u64;
    let branches = strings(
        "SELECT key, label FROM nodes WHERE kind = 'branch' AND valid_to IS NULL \
         ORDER BY valid_from DESC, id DESC",
    )?;
    let dependencies =
        strings("SELECT key, label FROM nodes WHERE kind = 'dependency' AND valid_to IS NULL")?
            .into_iter()
            .map(|(k, _)| k.strip_prefix("dep:").unwrap_or(&k).to_owned())
            .filter(|k| !k.starts_with("program:"))
            .collect();
    let by_name = |rows: Vec<(String, String)>| {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (name, path) in rows {
            out.entry(name).or_default().insert(path);
        }
        out
    };
    let symbols = by_name(strings(&format!(
        "SELECT DISTINCT label, coalesce(evidence_path, '') FROM nodes \
         WHERE kind = 'symbol' AND valid_to IS NULL LIMIT {SYMBOLS_MAX}"
    ))?);
    let packages = strings(
        "SELECT json_extract(extra, '$.ecosystem'), label FROM nodes WHERE kind = 'package' \
         AND valid_to IS NULL AND json_extract(extra, '$.ecosystem') IS NOT NULL",
    )?
    .into_iter()
    .map(|(ecosystem, name)| format!("{ecosystem}:{name}"))
    .collect();
    // What the files say of other projects (`extract::elsewhere`).
    let said = |prefix: &str| -> Option<Vec<(String, String)>> {
        let rows = strings(&format!(
            "SELECT DISTINCT substr(r.name, {}), coalesce(n.evidence_path, '') \
             FROM symbol_refs r JOIN nodes n ON n.id = r.src \
             WHERE r.name GLOB '{prefix}*' AND n.valid_to IS NULL",
            prefix.len() + 1
        ))?;
        Some(rows)
    };
    let imports = said(elsewhere::IMPORT)?
        .into_iter()
        .filter_map(|(import, _)| {
            let (module, name) = import.split_once(' ')?;
            Some((module.to_owned(), name.to_owned()))
        })
        .collect();
    let repositories = by_name(said(elsewhere::REPOSITORY)?);
    let files = strings("SELECT path, sha256 FROM files WHERE expired_at IS NULL")?
        .into_iter()
        .collect();
    Some(ProjectFacts {
        nodes,
        branches,
        dependencies,
        symbols,
        packages,
        imports,
        repositories,
        files,
    })
}

/// `/knowledge me` (§4.3): the registry's rows with each store's [`facts`]; the rows whose root
/// is missing are shown with their drop time. `cards` stay empty until a team store is wired.
pub fn me(data_dir: &Path) -> MeView {
    let rows: Vec<(Row, Option<ProjectFacts>)> = load(data_dir)
        .projects
        .into_iter()
        .filter(|r| is_hash(&r.hash))
        .map(|r| {
            let facts = facts(&knowledge_dir(data_dir).join(&r.hash));
            (r, facts)
        })
        .collect();
    crate::query::me_view(&rows)
}
