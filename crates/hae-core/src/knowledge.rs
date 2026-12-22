//! The engine's knowledge core glue and the `knowledge` tool (docs/design/KNOWLEDGE-CORE.md §5.6,
//! §13 KC4). Owner: KC4.
//!
//! [`KnowledgeCore`] holds the project's `Arc<dyn Store>`, the map block frozen at `Engine::start`
//! (§5.4, F4), one worker that applies every write in order on `spawn_blocking` (builds, the paged
//! backfill, observations, re-extractions; §4.3), the current turn's seeds, and the model tier on
//! a spawned task the next user input aborts (§3.2, F9). Everything here is a short synchronous
//! call or a queued job: a turn never waits for the store except the tool's own read.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use futures::future::BoxFuture;
use hae_config::KnowledgeConfig;
use hae_knowledge::extract::extract_project_with;
use hae_knowledge::model::{
    MAX_OUTPUT_TOKENS, SYSTEM_PROMPT, USER_MAX_CHARS, cost, parses, user_prompt,
};
use hae_knowledge::query::{for_model, sanitize};
use hae_knowledge::{
    ADDED_MAX, Answer, Applied, Batch, Budget, CallSummary, ExtractConfig, Language, MeView,
    ModelInput, ModelTier, NodeKind, NodeRef, Observation, Origin, Query, Scope, Seeds, Stats,
    Store, extract_files, extract_memory, map_block, observe, parse_output, registry, should_run,
};
use hae_protocol::wire::{Reading, ReadingPhase};
use hae_protocol::{AgentEvent, KnowledgeRef, ToolDefinition, keys};
use hae_tools::{PermissionAsk, Tool, ToolContext, ToolError, ToolOutput};
use serde_json::json;
use tokio::sync::{mpsc, oneshot};

use crate::session::{Session, SessionStore};
use crate::trace::{ExitStatus, TraceRecord};

pub use crate::prompt::{OWN_TOOLS_HEADING, OwnTools, own_tools, search_pointer, symbol_languages};

/// The tool's name and permission key.
pub const NAME: &str = hae_protocol::keys::KNOWLEDGE;

/// The tool's description (§5.6; docs/research/soul-prompt.md D2): `languages` is
/// `knowledge.languages` when the session has the map, `None` for the team tool without one;
/// `team`: the team tool, which also answers `scope: "team"`.
pub fn description(languages: Option<&[String]>, team: bool) -> String {
    let Some(languages) = languages else {
        return "Answers questions about your team's shared knowledge, without reading files: open a directive, card, person, repository, team or concept by its key (`directive:<id>`, `card:`, `person:`, `repo:`, `team:`, `concept:`), see what past sessions did about one with `recent`, or search them with `find` and `scope: \"team\"`. This project has no knowledge map yet, so other names are not answered.".to_owned();
    };
    let reads = crate::prompt::symbol_languages(languages).map_or_else(
        || {
            "It reads no symbols in this project: every code file is on the map as a file only."
                .to_owned()
        },
        |l| {
            format!(
                "It reads symbols in {l}; files in other languages are on the map as files only."
            )
        },
    );
    let team = if team {
        " `scope: \"team\"` searches the team's shared map."
    } else {
        ""
    };
    format!(
        "Answers questions about this project's structure from its knowledge map, without reading files: what a package, module, document, symbol, session or topic contains and connects to, which things match a question, the shortest chain between two things, and what earlier sessions did about one. Use it first for \"where is X defined\", \"what uses X\", \"what is in this module\", \"how does A reach B\". Every answer cites files and lines, or sessions and turns; read those with `read`. It does not search file contents: for an exact string, an error message or a regular expression use `grep`. {reads} `find` matches whole words, with no stemming. If the answer is `not found` or empty, the map does not have it: use `grep` or `glob`.{team} `scope: \"all\"` searches every project of the user's and always asks the user first."
    )
}

/// The one definition of both copies of the tool (the project's and the team's, G3).
pub fn definition(languages: Option<&[String]>, team: bool) -> ToolDefinition {
    let name = if team {
        "open/recent: a label, a key such as `mod:src/net`, a project path such as `src/net`, or a team key such as `directive:<id>` (directive:, concept:, card:, person:, repo:, team: keys are the team's)"
    } else {
        "open/recent: a label, a key such as `mod:src/net`, or a project path such as `src/net`"
    };
    let scope = if team {
        json!({ "type": "string", "enum": ["project", "all", "team"], "description": "find: this project (default), every project of yours, or the team" })
    } else {
        json!({ "type": "string", "enum": ["project", "all"], "description": "find: this project (default) or every project of yours (always asks the user)" })
    };
    ToolDefinition {
        name: NAME.to_owned(),
        description: description(languages, team),
        parameters: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["open", "find", "path", "recent"], "description": "open: one thing by name; find: things matching words; path: the chain between two things; recent: what past sessions did about one thing" },
                "name": { "type": "string", "description": name },
                "text": { "type": "string", "description": "find: the question or its distinctive words (names and words, not a regular expression)" },
                "from": { "type": "string", "description": "path: one of the two names to connect" },
                "to": { "type": "string", "description": "path: the other name" },
                "kinds": { "type": "array", "items": { "type": "string" }, "description": "find: restrict to node kinds" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 30 },
                "scope": scope
            },
            "required": ["action"]
        }),
    }
}

/// R2 (docs/research/soul-prompt.md D3): the last line of an empty or `not found` answer, with
/// `knowledge.hint` on.
pub const NOTHING_ON_THE_MAP: &str = "Nothing on the map matches. The map holds names and documents, not file contents: use `grep` for literal text.";

/// `answer` with nothing in it: `not found`, a `find` without hits, a `recent` without items.
pub fn is_empty_answer(answer: &Answer) -> bool {
    match answer {
        Answer::NotFound { .. } => true,
        Answer::Found(f) => f.hits.is_empty(),
        Answer::Recent(r) => r.items.is_empty(),
        _ => false,
    }
}

/// Sessions the first build reads (§2.3).
pub const BACKFILL_SESSIONS: usize = 500;
/// Sessions per `apply` of the backfill, so the store and memory are released between pages (F14).
pub const BACKFILL_PAGE: usize = 50;
/// Consecutive model-tier failures that stop the tier for the session (F9).
pub const TIER_FAILURES: u32 = 3;
/// Known `Topic`/`Decision`/`Problem` labels handed to the tier (§3.2).
pub const TIER_KNOWN: usize = 20;
/// Seed paths and names kept per turn.
pub const MAX_SEEDS: usize = 32;

/// `fn(input, used this session, budget) -> run?`: [`should_run`] in production; a test may
/// replace it ([`KnowledgeCore::with_gate`]).
pub type Gate = fn(&ModelInput, u64, &Budget) -> bool;

type Job = Box<dyn FnOnce(&dyn Store) -> Option<AgentEvent> + Send>;

/// The model tier as `/knowledge status` shows it (§5.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TierState {
    On,
    Off,
    OverBudget,
    Stopped,
}

impl TierState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::OverBudget => "over_budget",
            Self::Stopped => "stopped",
        }
    }
}

/// One line `show` prints (T51-005): its leading spaces are the code's indentation and stay; the
/// rest is escaped as untrusted text.
pub fn show_line(line: &str) -> String {
    let body = line.trim_start_matches(' ');
    let indent = " ".repeat(line.len() - body.len());
    format!("{indent}{}", hae_protocol::visible(body))
}

/// `/knowledge show` and `hae knowledge show` (UID-W4): lines `start..=end` (1-based; the whole file without a range)
/// of the project file `rel`, at most [`SHOW_MAX_LINES`], scrubbed. A new path from disk to
/// the page, so it refuses what the walk refuses (hidden, ignored, excluded, a link, over
/// `max_file_bytes`), anything outside the project (`..`, absolute, a link out) and the
/// knowledge store (`knowledge_file`), and a file that is not text.
pub fn show_lines(
    extract: &ExtractConfig,
    data_dir: Option<&Path>,
    rel: &str,
    start: Option<u32>,
    end: Option<u32>,
) -> Result<Shown, String> {
    let outside = || format!("{rel}: outside the project");
    let path = std::path::Path::new(rel);
    if rel.is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(outside());
    }
    let root = canonical(&extract.root);
    let full = root.join(path);
    let real = full
        .canonicalize()
        .map_err(|_| format!("{rel}: no such file"))?;
    if !real.starts_with(&root) {
        return Err(outside());
    }
    if data_dir.is_some_and(|data| hae_knowledge::is_store_path(&canonical(data), &real)) {
        return Err(format!(
            "{rel}: the knowledge store is not shown (knowledge_file)"
        ));
    }
    if !real.is_file() || !extract.accepts(rel) {
        return Err(format!(
            "{rel}: not shown (the map does not read it: hidden, ignored, excluded, a link or too large)"
        ));
    }
    let bytes = std::fs::read(&real).map_err(|e| format!("{rel}: {e}"))?;
    let text = String::from_utf8(bytes)
        .ok()
        .filter(|t| !t.contains('\0'))
        .ok_or_else(|| format!("{rel}: not text"))?;
    let all: Vec<&str> = text.lines().collect();
    let first = start.unwrap_or(1).max(1);
    let last = end.unwrap_or(u32::MAX).max(first).min(all.len() as u32);
    let wanted = last.saturating_sub(first) as usize + 1;
    let lines: Vec<(u32, String)> = (first..=last)
        .take(SHOW_MAX_LINES)
        .map(|n| {
            (
                n,
                // A tab is indentation, not a control character to escape (T51-005).
                hae_protocol::text::scrub(
                    &all[n as usize - 1].replace('\t', "    "),
                    &extract.secrets,
                ),
            )
        })
        .collect();
    Ok(Shown {
        path: rel.to_owned(),
        truncated: first <= last && wanted > SHOW_MAX_LINES,
        lines,
    })
}

/// `/knowledge show` shows at most this many lines.
pub const SHOW_MAX_LINES: usize = 200;

/// The lines `/knowledge show` read: `(line number, scrubbed text)`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Shown {
    pub path: String,
    pub lines: Vec<(u32, String)>,
    /// The range held more than [`SHOW_MAX_LINES`] lines.
    pub truncated: bool,
}

/// What the core reads from the engine at start.
pub struct Options {
    pub config: KnowledgeConfig,
    pub project_root: PathBuf,
    /// `<data_dir>`: memory, traces and sessions live under it (`None` without a store parent).
    pub data_dir: Option<PathBuf>,
    /// The session store the backfill reads (`None`: no backfill).
    pub sessions: Option<SessionStore>,
    /// Values `scrub` hides (`commands::secrets_of`).
    pub secrets: Vec<String>,
}

#[derive(Default)]
struct TierRun {
    failures: u32,
    stopped: bool,
    last: Option<String>,
    rejected: u64,
    task: Option<tokio::task::JoinHandle<()>>,
}

/// The running top-level turn, as the core sees it.
#[derive(Default)]
struct TurnNow {
    session: String,
    turn: u32,
    prompt: String,
    calls: Vec<CallSummary>,
    paths: Vec<String>,
}

pub struct KnowledgeCore {
    store: Arc<dyn Store>,
    opts: Options,
    extract: ExtractConfig,
    /// The `<knowledge_map>` block decided at start; `""`: no block, no tool, no sentence (F4).
    map: String,
    outbox: Arc<Outbox>,
    jobs: mpsc::UnboundedSender<Job>,
    builds: AtomicU32,
    tier: Option<Arc<dyn ModelTier>>,
    tier_run: Mutex<TierRun>,
    gate: Gate,
    turn: Mutex<TurnNow>,
    seeds: Mutex<Seeds>,
    /// Sessions whose `SessionStarted` was observed by this engine.
    started: Mutex<HashSet<String>>,
    /// The one startup warning (§4.3): the store was corrupt and set aside.
    warning: Mutex<Option<String>>,
    /// The team store (docs/design/KNOWLEDGE-CORE-2.md §8.3 step 4, audit F10; TK0): the seam the
    /// `knowledge` tool's routing reads (TK4: keys `directive:`, `concept:`, `card:`, `person:`,
    /// `repo:`, `team:` go here) and TK6 sets with [`KnowledgeCore::with_team`]. `None` today.
    team: Option<Arc<dyn Store>>,
    /// What the build is reading (FR1): [`progress_for`] the project root.
    progress: Arc<Progress>,
}

/// What a build is reading now (V0.3.1 §5.3, FR1): the phase and, for the files and the past
/// sessions, `done` of `total` where `total` was counted before the first was done. Atomics, read
/// by every surface ([`Progress::snapshot`]); no event is sent. A build that reads no file stays
/// quiet: its later phases are not published, and it ends `done`.
pub struct Progress {
    phase: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
    /// This build read files: its later phases are shown.
    loud: AtomicBool,
    /// FR3: one build of the project at a time in this process. The set-up's standalone build
    /// and the engine's start build share this progress; without it they walk the same files
    /// twice and their counts interleave (the reading went back).
    one: Mutex<()>,
}

const PHASES: [ReadingPhase; 6] = [
    ReadingPhase::Off,
    ReadingPhase::Files,
    ReadingPhase::History,
    ReadingPhase::Memory,
    ReadingPhase::Sessions,
    ReadingPhase::Done,
];

impl Default for Progress {
    fn default() -> Self {
        Self {
            phase: AtomicU8::new(0),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
            loud: AtomicBool::new(false),
            one: Mutex::new(()),
        }
    }
}

impl Progress {
    pub fn snapshot(&self) -> Reading {
        let phase = PHASES[usize::from(self.phase.load(Ordering::SeqCst)).min(PHASES.len() - 1)];
        Reading {
            phase,
            done: self.done.load(Ordering::SeqCst),
            total: self.total.load(Ordering::SeqCst),
        }
    }

    fn set(&self, phase: ReadingPhase, done: u64, total: u64) {
        self.done.store(done, Ordering::SeqCst);
        self.total.store(total, Ordering::SeqCst);
        let i = PHASES.iter().position(|p| *p == phase).unwrap_or(0);
        self.phase.store(i as u8, Ordering::SeqCst);
    }

    /// The extractor's callback: `(0, total)` decides whether this build is shown.
    fn files(&self, done: u64, total: u64) {
        if done == 0 {
            self.loud.store(total > 0, Ordering::SeqCst);
        }
        if self.loud.load(Ordering::SeqCst) {
            self.set(ReadingPhase::Files, done, total);
        }
    }

    /// A phase whose count is `done` of `total` (0: not known), shown only after files were read.
    fn phase(&self, phase: ReadingPhase, done: u64, total: u64) {
        if self.loud.load(Ordering::SeqCst) {
            self.set(phase, done, total);
        }
    }

    fn finish(&self) {
        self.loud.store(false, Ordering::SeqCst);
        self.set(ReadingPhase::Done, 0, 0);
    }

    fn off(&self) {
        self.loud.store(false, Ordering::SeqCst);
        self.set(ReadingPhase::Off, 0, 0);
    }
}

/// The one [`Progress`] of a project in this process: the engine's core sets it, and a front end
/// takes it before the engine starts (the core is built inside the engine's task). `off` until a
/// core builds.
pub fn progress_for(project_root: &Path) -> Arc<Progress> {
    static ALL: LazyLock<Mutex<BTreeMap<PathBuf, Arc<Progress>>>> = LazyLock::new(Mutex::default);
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.entry(canonical(project_root)).or_default().clone()
}

/// What [`build_standalone`] did: the counts `hae knowledge build` prints, and its lines for
/// stderr (an upgrade note, the `max_nodes` cut, a registry not written), in order.
pub struct Built {
    pub applied: Applied,
    pub stats: Stats,
    pub notes: Vec<String>,
}

/// `hae knowledge build` without an engine (V0.3.1 §5.3): the store's upkeep, the project's
/// changed files and git history, the memory files, the registry's row; `progress` follows it.
/// The set-up runs the same build. Errors read as the command's always did.
pub fn build_standalone(
    loaded: &hae_config::LoadedConfig,
    project_root: &Path,
    data_dir: &Path,
    progress: Arc<Progress>,
) -> anyhow::Result<Built> {
    use anyhow::Context as _;
    let config = &loaded.config.knowledge;
    if !config.enabled {
        progress.off();
        anyhow::bail!("the knowledge core is off (knowledge.enabled: false)");
    }
    let _one = crate::run::lock(&progress.one);
    let now = now_secs();
    let dir = hae_knowledge::store_dir(data_dir, project_root);
    let store = hae_knowledge::SqliteStore::open(&dir, project_root, now)
        .with_context(|| format!("opening the knowledge store in {}", dir.display()))?;
    let result = (|| {
        let mut notes: Vec<String> = store.take_upgrade_note().into_iter().collect();
        // T51-011: say what the open did to a damaged store, as the engine does.
        notes.extend(set_aside(&dir.join("core.sqlite"), now).map(|l| format!("hae: {l}")));
        // KRET: the store's upkeep, as the engine's start build does it.
        retention_pass(&store, now);
        let secrets = crate::commands::secrets_of(loaded);
        let cfg = extract_config(config, project_root, secrets);
        let mut project = extract_project_with(&cfg, &store.files()?, &|done, total| {
            progress.files(done, total);
            if done == total && cfg.git {
                progress.phase(ReadingPhase::History, 0, 0);
            }
        })?;
        let cut = bound_nodes(&store, &mut project, config.max_nodes);
        if cut > 0 {
            notes.push(format!(
                "knowledge.max_nodes reached: {cut} new nodes of this build were not stored \
                 (raise knowledge.max_nodes or add knowledge.exclude)"
            ));
        }
        let mut applied = store.apply(project, now)?;
        progress.phase(ReadingPhase::Memory, 0, 0);
        let learned = hae_config::legacy::project_path(project_root, crate::LEARNED_FILE);
        let memory = extract_memory(
            &data_dir.join("memory"),
            learned.is_file().then_some(learned.as_path()),
            &cfg.secrets,
            now,
        );
        let more = store.apply(memory, now)?;
        applied.inserted += more.inserted;
        applied.updated += more.updated;
        applied.expired += more.expired;
        applied.resolved_refs += more.resolved_refs;
        applied.rejected_items += more.rejected_items;
        let stats = store.stats()?;
        // T51-004: a store `build` made is a project this machine opened (find --all, me).
        let row = registry::Row {
            nodes: stats.nodes,
            ..registry::row(project_root, config.git, 0, now)
        };
        if let Err(e) = registry::record(data_dir, row, now) {
            notes.push(format!("hae: knowledge registry not written: {e}"));
        }
        anyhow::Ok(Built {
            applied,
            stats,
            notes,
        })
    })();
    progress.finish();
    result
}

/// "knowledge: git history skipped: <why>" when `knowledge.git` is on and
/// `safe_git::prepare` refuses the project's repository (the key or the git version named).
fn git_skipped(extract: &ExtractConfig) -> Option<String> {
    use hae_knowledge::safe_git;
    if !extract.git {
        return None;
    }
    let why = safe_git::prepare(&extract.root, safe_git::Scope::Isolated, &[]).err()?;
    Some(format!("knowledge: git history skipped: {why}"))
}

/// KRET: the TUI's start line needs at least this many expired rows. Nearly every edit expires
/// some symbols, so a count above zero is the normal state; a line for it every day would be noise.
pub const PURGE_NOTICE_AT: u64 = 1_000;

/// KRET (owner's decision, 2026-12-19): the session-start line about the expired rows (deleted on
/// their own 90 days after they expired), at most once a day per store (`<store dir>/purge-notice`
/// holds the day it was last shown); `None` below [`PURGE_NOTICE_AT`] or when shown today.
pub fn purge_notice(store: &dyn Store, dir: &Path, now: u64) -> Option<String> {
    let n = store
        .expired_before(u64::MAX)
        .ok()
        .filter(|n| *n >= PURGE_NOTICE_AT)?;
    let file = dir.join("purge-notice");
    let today = (now / 86_400).to_string();
    if std::fs::read_to_string(&file).is_ok_and(|d| d.trim() == today) {
        return None;
    }
    // An unwritable folder shows the line every session rather than never.
    if let Err(e) = std::fs::write(&file, &today) {
        tracing::info!(error = %e, "knowledge: purge notice day not written");
    }
    Some(format!(
        "{n} expired knowledge entries: deleted on their own {} days after they expired; /knowledge purge deletes them now",
        hae_knowledge::EXPIRED_KEEP_DAYS
    ))
}

/// KRET (owner's decision, 2026-12-19): the retention pass. Expired rows older than 90 days are
/// deleted, at most [`hae_knowledge::PURGE_PASS_LIMIT`] of each kind (the rest next time);
/// live rows and younger expired rows never. The number deleted.
pub fn retention_pass(store: &dyn Store, now: u64) -> u64 {
    let cutoff = hae_knowledge::expired_cutoff(now);
    match store.purge_expired(cutoff, hae_knowledge::PURGE_PASS_LIMIT) {
        Ok(0) => 0,
        Ok(n) => {
            tracing::info!(n, "knowledge: expired rows older than 90 days deleted");
            n
        }
        Err(e) => {
            tracing::warn!(error = %e, "knowledge: retention pass failed");
            0
        }
    }
}

/// [`purge_notice`] for the TUI's start: the project's store when it exists (never created here).
pub fn startup_purge_notice(
    config: &KnowledgeConfig,
    project_root: &Path,
    data_dir: Option<&Path>,
) -> Option<String> {
    if !config.enabled {
        return None;
    }
    let dir = hae_knowledge::store_dir(data_dir?, project_root);
    if !dir.join("core.sqlite").is_file() {
        return None;
    }
    let now = now_secs();
    let store = hae_knowledge::SqliteStore::open(&dir, project_root, now).ok()?;
    purge_notice(&store, &dir, now)
}

/// TD1 (TUI-DESIGN §4.2): the empty screen's sentence of what hae knows of the project, read
/// from the store's counts before the engine opens it; `None` when the core is off, the store
/// was never built or holds nothing.
pub fn startup_knows_line(
    config: &KnowledgeConfig,
    project_root: &Path,
    data_dir: Option<&Path>,
) -> Option<String> {
    if !config.enabled {
        return None;
    }
    let dir = hae_knowledge::store_dir(data_dir?, project_root);
    if !dir.join("core.sqlite").is_file() {
        return None;
    }
    let store = hae_knowledge::SqliteStore::open(&dir, project_root, now_secs()).ok()?;
    knows_line(&store.stats().ok()?)
}

fn knows_line(stats: &hae_knowledge::Stats) -> Option<String> {
    if stats.nodes == 0 {
        return None;
    }
    let plural = |n: u64, one: &str, many: &str| {
        format!("{} {}", grouped(n), if n == 1 { one } else { many })
    };
    Some(format!(
        "hae knows {} here: {} and {}. /knowledge opens them.",
        plural(stats.nodes, "thing", "things"),
        plural(stats.files, "file", "files"),
        plural(stats.sessions, "session", "sessions"),
    ))
}

/// `9412` → `9,412`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl KnowledgeCore {
    /// The project's store: `injected` (tests hand in a `MemStore`) or `SqliteStore` at
    /// `store_dir(data_dir, root)`. `None` when the core is off or the store does not open (one
    /// warning in the log; the session runs without the core, §4.2).
    pub fn open(
        config: &KnowledgeConfig,
        injected: Option<Arc<dyn Store>>,
        project_root: &Path,
        data_dir: Option<&Path>,
    ) -> Option<Arc<dyn Store>> {
        if !config.enabled {
            return None;
        }
        if let Some(store) = injected {
            return Some(store);
        }
        let data_dir = data_dir?;
        let dir = hae_knowledge::store_dir(data_dir, project_root);
        let now = now_secs();
        // TK6: a moved or renamed folder of the same repository takes its old store back.
        let row = registry::row(project_root, config.git, 0, now);
        let mut left = None;
        if !dir.join("core.sqlite").exists()
            && let Some(repository) = &row.repository
        {
            match registry::reattach(data_dir, project_root, repository, now) {
                Some(old) => {
                    tracing::info!(old, "knowledge: the store of a moved project reattached")
                }
                // T49-018: an old store of this repository that this folder cannot prove its
                // own is said once at start, not left behind unannounced.
                None => {
                    left = registry::orphans(data_dir)
                        .into_iter()
                        .find(|o| o.repository.as_deref() == Some(repository.as_str()))
                        .map(|o| {
                            format!(
                                "knowledge store: an older store of {repository} ({}) was not \
                                 taken, as this folder cannot show it is the same copy; \
                                 `hae knowledge forget {}` removes it",
                                o.hash, o.hash
                            )
                        });
                }
            }
        }
        match hae_knowledge::SqliteStore::open(&dir, project_root, now) {
            Ok(store) => {
                // FIND.md: a store brought up to this format says why, once, with the start notes.
                let left = [left, store.take_upgrade_note()]
                    .into_iter()
                    .flatten()
                    .reduce(|a, b| format!("{a}\n{b}"));
                if let Some(note) = left {
                    let _ = std::fs::write(dir.join(NOT_TAKEN), note);
                }
                // The personal registry's row (KNOWLEDGE-CORE-2.md §4, TK1).
                let nodes = store.stats().map_or(0, |s| s.nodes);
                let row = registry::Row { nodes, ..row };
                match registry::record(data_dir, row, now) {
                    Ok(dropped) if !dropped.is_empty() => {
                        tracing::info!(
                            ?dropped,
                            "knowledge: rows of roots gone 90 days dropped (stores kept)"
                        );
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(error = %e, "knowledge registry not written"),
                }
                Some(Arc::new(store))
            }
            Err(e) => {
                tracing::warn!(error = %e, "knowledge core off for this session");
                None
            }
        }
    }

    /// The core over `store`, with the map decided now from the store as it is (§5.4, F4), and
    /// its write worker started (inside a tokio runtime). `tier`: the model tier, `None` where it
    /// never runs (no person, `knowledge.model.mode: "off"`).
    pub fn new(
        store: Arc<dyn Store>,
        opts: Options,
        events: mpsc::Sender<AgentEvent>,
        tier: Option<Arc<dyn ModelTier>>,
    ) -> Arc<Self> {
        let map = match opts.config.map_tokens {
            0 => String::new(),
            tokens => map_block(&*store, tokens).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "knowledge map not read; no map this session");
                String::new()
            }),
        };
        let extract = extract_config(&opts.config, &opts.project_root, opts.secrets.clone());
        let warning = store
            .path()
            .and_then(|p| set_aside(p, now_secs().saturating_sub(10)));
        let note = store.path().and_then(|p| {
            let file = p.with_file_name(NOT_TAKEN);
            let note = std::fs::read_to_string(&file).ok();
            let _ = std::fs::remove_file(&file);
            note
        });
        // T49-013: a refused repository is said once, where the person looks.
        let warning = [warning, note, git_skipped(&extract)]
            .into_iter()
            .flatten()
            .reduce(|a, b| format!("{a}\n{b}"));
        let (jobs, rx) = mpsc::unbounded_channel();
        let outbox = Arc::new(Outbox {
            max_nodes: opts.config.max_nodes,
            events,
            state: Mutex::default(),
        });
        tokio::spawn(work(store.clone(), rx, outbox.clone()));
        let progress = progress_for(&opts.project_root);
        Arc::new(Self {
            store,
            opts,
            extract,
            map,
            outbox,
            jobs,
            builds: AtomicU32::new(0),
            tier,
            tier_run: Mutex::default(),
            gate: should_run,
            turn: Mutex::default(),
            seeds: Mutex::default(),
            started: Mutex::default(),
            warning: Mutex::new(warning),
            team: None,
            progress,
        })
    }

    /// Set the team store (TK6's wiring; tests hand in a `MemStore`), before the core is shared.
    pub fn with_team(self: Arc<Self>, team: Option<Arc<dyn Store>>) -> Arc<Self> {
        let mut me = Arc::try_unwrap(self).unwrap_or_else(|_| panic!("with_team before sharing"));
        me.team = team;
        Arc::new(me)
    }

    /// The team store, when one is open (TK0 seam; see the field).
    pub fn team(&self) -> Option<&Arc<dyn Store>> {
        self.team.as_ref()
    }

    /// Replace [`should_run`] (tests: the base's stub never runs the tier).
    pub fn with_gate(self: Arc<Self>, gate: Gate) -> Arc<Self> {
        let mut me = Arc::try_unwrap(self).unwrap_or_else(|_| panic!("with_gate before sharing"));
        me.gate = gate;
        Arc::new(me)
    }

    pub fn store(&self) -> &Arc<dyn Store> {
        &self.store
    }

    /// What this core's build is reading (V0.3.1 §5.3); the same as [`progress_for`] its root.
    pub fn progress(&self) -> Arc<Progress> {
        self.progress.clone()
    }

    /// The session got the map, the tool and the base-prompt sentence (decided once, §5.4).
    pub fn offered(&self) -> bool {
        !self.map.is_empty()
    }

    /// The frozen `<knowledge_map>` block (`""` when not offered).
    pub fn map(&self) -> &str {
        &self.map
    }

    pub fn tool_max_chars(&self) -> usize {
        self.opts.config.tool_max_chars
    }

    /// The session's `knowledge` config (read once at start).
    pub fn config(&self) -> &KnowledgeConfig {
        &self.opts.config
    }

    /// `/knowledge show`: [`show_lines`] in this project, with this core's data dir and secrets.
    pub fn show(&self, rel: &str, start: Option<u32>, end: Option<u32>) -> Result<Shown, String> {
        show_lines(
            &self.extract,
            self.opts.data_dir.as_deref(),
            rel,
            start,
            end,
        )
    }

    /// Run `job` on the worker, after every job queued before it.
    fn submit(&self, job: impl FnOnce(&dyn Store) -> Option<AgentEvent> + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }

    /// Resolves once every job queued so far has run.
    pub async fn settled(&self) {
        let (tx, rx) = oneshot::channel();
        self.submit(move |_| {
            let _ = tx.send(());
            None
        });
        let _ = rx.await;
    }

    /// A build is queued or running.
    pub fn building(&self) -> bool {
        self.builds.load(Ordering::SeqCst) > 0
    }

    /// Queue a build: the project walk (changed files only, F14), the memory files and the paged
    /// backfill of past sessions (§2.3). `clear`: `/knowledge rebuild [--all]` drops the store
    /// first and always reports; a start build reports only when something changed.
    pub fn build(self: &Arc<Self>, clear: Option<bool>) {
        self.builds.fetch_add(1, Ordering::SeqCst);
        if clear.is_some()
            && let Some(event) = updated(&*self.store, true, 0)
        {
            self.outbox.deliver(event);
        }
        let me = self.clone();
        self.submit(move |store| {
            me.build_now(store, clear);
            let left = me.builds.fetch_sub(1, Ordering::SeqCst) - 1;
            // The start build is silent: it races the user's first input, so its event could
            // not have a fixed place in the stream; its map reaches the model next session and
            // the page reads the store when it opens. A rebuild (the user's action) reports.
            clear.and_then(|_| updated(store, left > 0, 0))
        });
    }

    fn build_now(&self, store: &dyn Store, clear: Option<bool>) -> bool {
        // FR3: a standalone build of this project (the set-up's) finishes first; this one then
        // finds its files known and reads nothing.
        let _one = crate::run::lock(&self.progress.one);
        let now = now_secs();
        // The store's upkeep: in the background worker, so a large store does not delay the start.
        retention_pass(store, now);
        let mut changed = false;
        if let Some(all) = clear {
            match store.clear(all) {
                Ok(()) => changed = true,
                Err(e) => tracing::warn!(error = %e, "knowledge rebuild: clear failed"),
            }
        }
        let known = store.files().unwrap_or_default();
        let progress = &self.progress;
        let git = self.extract.git;
        match extract_project_with(&self.extract, &known, &|done, total| {
            progress.files(done, total);
            if done == total && git {
                progress.phase(ReadingPhase::History, 0, 0);
            }
        }) {
            Ok(batch) => changed |= self.apply_bounded(store, batch, now).is_some(),
            Err(e) => tracing::warn!(error = %e, "knowledge build: walk failed"),
        }
        progress.phase(ReadingPhase::Memory, 0, 0);
        changed |= self.memory_now(store, now);
        changed |= self.backfill(store, now);
        progress.finish();
        changed
    }

    /// Apply an extractor batch within `knowledge.max_nodes` (§4.3): beyond the cap the batch's
    /// new nodes are cut, with one warning naming the cut.
    fn apply_bounded(&self, store: &dyn Store, mut batch: Batch, now: u64) -> Option<Applied> {
        bound_nodes(store, &mut batch, self.opts.config.max_nodes);
        applied(store, batch, now)
    }

    fn memory_now(&self, store: &dyn Store, now: u64) -> bool {
        let Some(data) = &self.opts.data_dir else {
            return false;
        };
        let learned =
            hae_config::legacy::project_path(&self.opts.project_root, crate::LEARNED_FILE);
        let learned = learned.is_file().then_some(learned.as_path());
        let batch = extract_memory(&data.join("memory"), learned, &self.opts.secrets, now);
        apply(store, batch, now)
    }

    /// `/memory approve` saved an entry: re-read the memory files (§2.3).
    pub fn memory_changed(self: &Arc<Self>) {
        let me = self.clone();
        self.submit(move |store| {
            let changed = me.memory_now(store, now_secs());
            changed.then(|| updated(store, me.building(), 0)).flatten()
        });
    }

    /// The backfill (§2.3, F14): this project's newest sessions, 50 per `apply`, each skipped when
    /// its turn and trace-record counts are what the store last saw.
    fn backfill(&self, store: &dyn Store, now: u64) -> bool {
        let (Some(sessions), Some(data)) = (&self.opts.sessions, &self.opts.data_dir) else {
            return false;
        };
        let root = canonical(&self.opts.project_root);
        let ids: Vec<String> = (sessions.list().unwrap_or_default().into_iter())
            .filter(|s| s.prompted && s.project.as_deref().map(canonical) == Some(root.clone()))
            .take(BACKFILL_SESSIONS)
            .map(|s| s.id)
            .collect();
        let total = ids.len() as u64;
        let mut done = 0;
        let mut changed = false;
        for page in ids.chunks(BACKFILL_PAGE) {
            let mut batch = Batch::default();
            let mut marks = Vec::new();
            for id in page {
                self.progress.phase(ReadingPhase::Sessions, done, total);
                done += 1;
                let Ok(session) = sessions.load(id) else {
                    continue;
                };
                let records = read_trace(&data.join("traces").join(format!("{id}.jsonl")));
                let turns = user_turns(&session);
                let seen = (turns, records.len() as u32);
                if store.session_seen(id).ok().flatten() == Some(seen) {
                    continue;
                }
                let accepts = |p: &str| self.extract.accepts(p);
                for o in session_observations(&session, &records, &root, &accepts) {
                    let b = self.observed(store, &o);
                    merge(&mut batch, b);
                }
                marks.push((id.clone(), seen));
            }
            batch.sort();
            changed |= apply(store, batch, now);
            for (id, (turns, records)) in marks {
                if let Err(e) = store.mark_session(&id, turns, records, now) {
                    tracing::warn!(error = %e, "knowledge backfill bookkeeping failed");
                }
            }
        }
        changed
    }

    /// `observe(o)`, less the `File` nodes the store already has: a call that only read a file
    /// must not overwrite what the extractors stored (the edges are kept).
    fn observed(&self, store: &dyn Store, o: &Observation) -> Batch {
        let mut batch = observe(o, &self.opts.secrets);
        if matches!(o, Observation::Call { .. }) {
            batch.nodes.retain(|n| {
                n.kind != NodeKind::File || store.node(&n.key).ok().flatten().is_none()
            });
        }
        batch
    }

    /// Queue `observe(o)` and its `apply`. A turn's observations send no `KnowledgeUpdated`: only
    /// a build, a rebuild, a model pass or a re-extraction does (so a turn that changes no file
    /// adds no event to the stream).
    fn record(self: &Arc<Self>, o: Observation) {
        let me = self.clone();
        self.submit(move |store| {
            let batch = me.observed(store, &o);
            apply(store, batch, now_secs());
            None
        });
    }

    /// A top-level turn started with `prompt`, the raw `Op::UserInput` text before `@file`
    /// expansion (F12). `turn`: the trace's turn number, else the core counts. Resets the seeds;
    /// the session's `SessionStarted` comes first the first time. Returns what was observed.
    pub fn turn_started(
        self: &Arc<Self>,
        session: &Session,
        turn: Option<u32>,
        prompt: &str,
    ) -> Vec<Observation> {
        let at = now_secs();
        let mut out = Vec::new();
        if crate::run::lock(&self.started).insert(session.id.clone()) {
            out.push(Observation::SessionStarted {
                session: session.id.clone(),
                title: session_title(session),
                project_root: self.extract.root.display().to_string(),
                at,
            });
        }
        let n = {
            let mut now = crate::run::lock(&self.turn);
            let n = match turn {
                Some(n) => n,
                None if now.session == session.id => now.turn + 1,
                None => 1,
            };
            *now = TurnNow {
                session: session.id.clone(),
                turn: n,
                prompt: prompt.to_owned(),
                ..TurnNow::default()
            };
            n
        };
        *crate::run::lock(&self.seeds) = Seeds {
            names: hae_knowledge::query::terms(prompt)
                .into_iter()
                .take(MAX_SEEDS)
                .collect(),
            session: Some(session.id.clone()),
            paths: Vec::new(),
        };
        out.push(Observation::TurnStarted {
            session: session.id.clone(),
            turn: n,
            prompt: prompt.to_owned(),
            at,
        });
        // Turn 1 labels the session with its prompt (KC3); the session's own title wins, unless
        // it is only the engine's cut of this prompt (A-K7).
        if let (1, Some(title)) = (n, &session.title)
            && !auto_title(title, prompt)
        {
            out.push(Observation::TitleChanged {
                session: session.id.clone(),
                title: title.clone(),
            });
        }
        for o in &out {
            self.record(o.clone());
        }
        // `Session works_on Repository/Branch` at the session's start (KNOWLEDGE-CORE-2.md
        // §4.2, TK1), after its `SessionStarted`; git runs on the worker.
        if self.extract.git && matches!(out.first(), Some(Observation::SessionStarted { .. })) {
            let (root, id) = (self.extract.root.clone(), session.id.clone());
            self.submit(move |store| {
                let ident = hae_knowledge::extract::git::identity(&root)?;
                let batch = hae_knowledge::extract::git::identity_batch(&ident, Some(&id), at);
                apply(store, batch, at);
                None
            });
        }
        out
    }

    /// One `TraceRecord::Call` of `session` (the top-level session; a subagent's record carries
    /// its own id as `child`): observed, its paths added to the seeds and the tier's call list,
    /// and the files it changed re-extracted (§3.1 Freshness). `None` for other records.
    pub fn call(self: &Arc<Self>, record: &TraceRecord, session: &str) -> Option<Observation> {
        let accepts = |p: &str| self.extract.accepts(p);
        let o = call_observation(record, session, now_secs(), &accepts)?;
        let Observation::Call {
            tool,
            class,
            paths,
            changed,
            exit,
            ..
        } = &o
        else {
            return None;
        };
        if matches!(class.as_str(), "read" | "look" | "change") {
            let mut seeds = crate::run::lock(&self.seeds);
            for p in paths {
                if seeds.paths.len() < MAX_SEEDS && !seeds.paths.contains(p) {
                    seeds.paths.push(p.clone());
                }
            }
        }
        {
            let mut turn = crate::run::lock(&self.turn);
            let mut all = paths.clone();
            all.extend(changed.iter().cloned());
            for p in &all {
                if !turn.paths.contains(p) {
                    turn.paths.push(p.clone());
                }
            }
            turn.calls.push(CallSummary {
                tool: tool.clone(),
                paths: all,
                exit: exit.clone(),
            });
        }
        let mut fresh: Vec<String> = changed.clone();
        if class == "change" {
            fresh.extend(paths.iter().cloned());
        }
        self.record(o.clone());
        if !fresh.is_empty() {
            fresh.sort();
            fresh.dedup();
            let me = self.clone();
            let session = session.to_owned();
            self.submit(move |store| {
                let known = store.files().unwrap_or_default();
                let mut batch = extract_files(&me.extract, &fresh, &known);
                batch.session = Some(session);
                let a = me.apply_bounded(store, batch, now_secs())?;
                updated_with(store, me.building(), 0, &a.added)
            });
        }
        Some(o)
    }

    /// The turn's verdict (`TurnVerdict`).
    pub fn verdict(self: &Arc<Self>, verdict: &hae_protocol::Verdict) -> Observation {
        let (session, turn) = {
            let now = crate::run::lock(&self.turn);
            (now.session.clone(), now.turn)
        };
        let o = Observation::Verdict {
            session,
            turn,
            class: snake(&verdict.evidence),
            summary: verdict.summary.clone(),
            at: now_secs(),
        };
        self.record(o.clone());
        o
    }

    /// A top-level turn ended (`TurnFinished`) with `answer`, the last assistant text. `tier`: a
    /// person is there, the mode is not plan and the turn completed; then the model tier runs
    /// on a spawned task (§3.2, F9).
    pub fn turn_finished(self: &Arc<Self>, end: &str, answer: &str, tier: bool) -> Observation {
        let (session, turn, prompt, calls, paths) = {
            let now = crate::run::lock(&self.turn);
            (
                now.session.clone(),
                now.turn,
                now.prompt.clone(),
                now.calls.clone(),
                now.paths.clone(),
            )
        };
        let at = now_secs();
        let o = Observation::TurnFinished {
            session: session.clone(),
            turn,
            end: end.to_owned(),
            answer: answer.to_owned(),
            at,
            prompt: prompt.clone(),
        };
        self.record(o.clone());
        if tier {
            let scrub = |t: &str| hae_protocol::text::scrub(t, &self.opts.secrets);
            self.tier_pass(
                ModelInput {
                    session,
                    turn,
                    prompt: scrub(&prompt),
                    answer: scrub(answer),
                    calls,
                    known: Vec::new(),
                    now: at,
                },
                paths,
            );
        }
        o
    }

    /// A session's title changed (`Op::SetTitle`).
    pub fn title_changed(self: &Arc<Self>, session: &str, title: &str) {
        self.record(Observation::TitleChanged {
            session: session.to_owned(),
            title: title.to_owned(),
        });
    }

    /// A top-level turn is about to emit `TurnStarted`: hold `KnowledgeUpdated` until it ends.
    pub fn turn_began(&self) {
        crate::run::lock(&self.outbox.state).in_turn = true;
    }

    /// The turn emitted `TurnFinished`: send what was held, then deliver at once again.
    pub fn turn_ended(&self) {
        let mut s = crate::run::lock(&self.outbox.state);
        s.in_turn = false;
        if let Some(event) = s.held.take()
            && let Err(e) = self.outbox.events.try_send(event)
        {
            s.held = Some(e.into_inner());
        }
    }

    /// The startup warning, once (`SqliteStore::open` set a corrupt store aside and rebuilt it;
    /// git history skipped, T49-013).
    pub fn take_warning(&self) -> Option<String> {
        crate::run::lock(&self.warning).take()
    }

    /// Why the build reads no git history here, if `knowledge.git` is on and the shared git
    /// decision refuses the project's repository (`/knowledge status`, T49-013).
    pub fn git_skipped(&self) -> Option<String> {
        git_skipped(&self.extract)
    }

    /// `knowledge.git`.
    pub fn reads_git(&self) -> bool {
        self.extract.git
    }

    /// The next `Op::UserInput` arrived: a model-tier pass still running is aborted and applies
    /// nothing (F9).
    pub fn user_input(&self) {
        if let Some(task) = crate::run::lock(&self.tier_run).task.take() {
            task.abort();
        }
    }

    fn budget(&self) -> Budget {
        Budget {
            max_tokens_per_turn: self.opts.config.model.max_tokens_per_turn,
            max_tokens_per_session: self.opts.config.model.max_tokens_per_session,
        }
    }

    /// The tier's state for `session` (§5.6).
    pub fn tier_state(&self, session: &str) -> TierState {
        let run = crate::run::lock(&self.tier_run);
        if self.tier.is_none() {
            TierState::Off
        } else if run.stopped {
            TierState::Stopped
        } else if self.store.budget_used(session).map_or(0, |b| b.0)
            >= u64::from(self.budget().max_tokens_per_session)
        {
            TierState::OverBudget
        } else {
            TierState::On
        }
    }

    /// One model-tier pass for a finished turn, unless the tier is off, stopped (three failures
    /// in a row) or over the session budget, or the gate says the turn does not qualify.
    fn tier_pass(self: &Arc<Self>, mut input: ModelInput, paths: Vec<String>) {
        let Some(tier) = self.tier.clone() else {
            return;
        };
        let used = self.store.budget_used(&input.session).map_or(0, |b| b.0);
        let budget = self.budget();
        match self.tier_state(&input.session) {
            TierState::On => {}
            TierState::OverBudget => {
                tracing::info!(session = %input.session, "knowledge tier over its session budget");
                return;
            }
            TierState::Off | TierState::Stopped => return,
        }
        input.known = known_notes(&*self.store, &paths);
        if !(self.gate)(&input, used, &budget) {
            return;
        }
        let me = self.clone();
        let task = tokio::spawn(async move {
            let user = user_prompt(&input, USER_MAX_CHARS);
            let reply = tier.complete(SYSTEM_PROMPT, &user, MAX_OUTPUT_TOKENS).await;
            me.tier_done(input, reply);
        });
        let mut run = crate::run::lock(&self.tier_run);
        if let Some(old) = run.task.replace(task) {
            old.abort();
        }
    }

    fn tier_done(self: &Arc<Self>, input: ModelInput, reply: Result<String, String>) {
        let mut run = crate::run::lock(&self.tier_run);
        let raw = match reply {
            Ok(raw) => raw,
            Err(e) => {
                tracing::info!(error = %e, "knowledge tier call failed");
                return fail(&mut run, format!("error: {e}"));
            }
        };
        // A call that answered is charged its estimate, as `should_run` counted it (KC3).
        if let Err(e) = self.store.add_budget(&input.session, cost(&input)) {
            tracing::warn!(error = %e, "knowledge tier budget not recorded");
        }
        let store = self.store.clone();
        let resolve = move |name: &str| resolve_key(&*store, name);
        let (mut batch, rejected) = parse_output(&raw, &input, &self.opts.secrets, &resolve);
        batch.session = Some(input.session.clone());
        run.rejected += rejected;
        // A reply without a readable JSON object is a failure; one that parses resets the count
        // even when every item was dropped (KC3).
        if !parses(&raw) {
            return fail(&mut run, "unreadable reply (no JSON object)".to_owned());
        }
        run.failures = 0;
        run.last = Some(format!(
            "{} nodes added, {rejected} items rejected",
            batch.nodes.len()
        ));
        drop(run);
        let me = self.clone();
        self.submit(move |store| {
            let applied = store.apply(batch, now_secs()).ok().unwrap_or_default();
            updated_with(
                store,
                me.building(),
                rejected + applied.rejected_items,
                &applied.added,
            )
        });
    }

    /// `(state, last outcome, rejected items)` for `/knowledge status`.
    pub fn tier_status(&self, session: &str) -> (TierState, Option<String>, u64) {
        let state = self.tier_state(session);
        let run = crate::run::lock(&self.tier_run);
        (state, run.last.clone(), run.rejected)
    }

    /// The tool's and the command's read, with the running turn's seeds. `find` with `scope:
    /// all` runs on every registered project store (TK1); the tool calls this on
    /// `spawn_blocking`.
    pub fn answer(&self, query: &Query) -> Result<Answer, String> {
        // KNOWLEDGE-CORE-2.md §10.1 (audit F10; TK4): team keys and `find` with `scope: team`.
        if let Some(team) = self.team.as_deref().filter(|_| crate::team::to_team(query)) {
            return crate::team::team_answer(team, query);
        }
        let seeds = crate::run::lock(&self.seeds).clone();
        if let (Query::Find { scope, .. }, Some(data)) = (query, &self.opts.data_dir)
            && *scope == Scope::All
        {
            let own = (self.extract.root.as_path(), &*self.store);
            let mut answer = registry::find_all(data, Some(own), query, &seeds, now_secs())
                .map_err(|e| e.to_string())?;
            // What leaves a project passes T45-001's credential shapes (T49-003).
            if let Answer::Found(found) = &mut answer {
                for hit in &mut found.hits {
                    hit.label = crate::session_search::hide_credentials(&hit.label);
                    hit.display = hit
                        .display
                        .as_deref()
                        .map(crate::session_search::hide_credentials);
                }
            }
            return Ok(answer);
        }
        self.store.answer(query, &seeds).map_err(|e| e.to_string())
    }

    /// `/knowledge me` (§4.3): the person's projects from the registry (empty without a data
    /// dir).
    pub fn me(&self) -> MeView {
        self.opts
            .data_dir
            .as_deref()
            .map(registry::me)
            .unwrap_or_default()
    }

    /// `/knowledge status`: the registry's rows (empty without a data dir).
    pub fn registered(&self) -> Vec<registry::Row> {
        (self.opts.data_dir.as_deref())
            .map(|d| registry::load(d).projects)
            .unwrap_or_default()
    }

    /// §4.3 (TK6): the registered projects on `repo` (`open repo:<key>`).
    pub fn on_repository(&self, repo: &str) -> Vec<registry::Row> {
        (self.opts.data_dir.as_deref())
            .map(|d| registry::on_repository(d, repo))
            .unwrap_or_default()
    }

    /// §4.3 (TK6): the sessions of every registered project that link `card`
    /// (`recent card:<key>`).
    pub fn card_sessions(&self, card: &str) -> Vec<registry::CardSession> {
        (self.opts.data_dir.as_deref())
            .map(|d| registry::card_sessions(d, card))
            .unwrap_or_default()
    }

    /// `/knowledge status` (TK6): the stores no live project uses, kept until the person runs
    /// `hae knowledge forget <key>`.
    pub fn orphans(&self) -> Vec<registry::Orphan> {
        (self.opts.data_dir.as_deref())
            .map(registry::orphans)
            .unwrap_or_default()
    }
}

/// What the walk reads, from `knowledge.*` (already through the project-layer rules) and the
/// root: one mapping for the engine and `hae knowledge build`.
pub fn extract_config(
    config: &KnowledgeConfig,
    root: &Path,
    secrets: Vec<String>,
) -> ExtractConfig {
    ExtractConfig {
        root: canonical(root),
        languages: languages(&config.languages),
        exclude: config.exclude.clone(),
        max_files: config.max_files,
        max_file_bytes: config.max_file_bytes,
        git: config.git,
        secrets,
    }
}

/// Cut `batch` to `knowledge.max_nodes` (`max`) against what `store` holds (§4.3), with one
/// warning naming the cut; the number of nodes cut.
pub fn bound_nodes(store: &dyn Store, batch: &mut Batch, max: u64) -> usize {
    let have = store.stats().map(|s| s.nodes).unwrap_or(0);
    let exists = |key: &str| store.node(key).ok().flatten().is_some();
    let cut = cap_new_nodes(batch, max.saturating_sub(have), &exists);
    if cut > 0 {
        tracing::warn!(
            max_nodes = max,
            "knowledge.max_nodes reached: {cut} new nodes of this build were not stored"
        );
    }
    cut
}

/// Keep at most `room` of the batch's nodes that do not `exist` yet (known keys are updates and
/// always kept); the number cut (§4.3 `knowledge.max_nodes`). Edges to a cut node are refused
/// by the store.
pub fn cap_new_nodes(batch: &mut Batch, room: u64, exists: &dyn Fn(&str) -> bool) -> usize {
    let mut fresh = 0u64;
    let before = batch.nodes.len();
    batch.nodes.retain(|n| {
        if exists(&n.key) {
            return true;
        }
        fresh += 1;
        fresh <= room
    });
    before - batch.nodes.len()
}

/// The note [`KnowledgeCore::open`] leaves in a new store folder for the start's one warning:
/// an old store of the same repository was not taken (T49-018), or the store was brought up to
/// this format (FIND.md).
const NOT_TAKEN: &str = "not-taken.txt";

/// `<db>.corrupt-<unix>` beside `db`, renamed at or after `since` (KC1's `quick_check` rule, §4.3):
/// the warning the session shows once.
pub fn set_aside(db: &Path, since: u64) -> Option<String> {
    let dir = db.parent()?;
    let prefix = format!("{}.corrupt-", db.file_name()?.to_string_lossy());
    let found = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let at: u64 = name.strip_prefix(&prefix)?.parse().ok()?;
            (at >= since).then_some(name)
        })
        .max()?;
    Some(format!(
        "knowledge store: {} was damaged; it was set aside as {found} and is being rebuilt \
         (only model-made nodes are lost)",
        db.display()
    ))
}

/// Where every `KnowledgeUpdated` goes (deterministic by construction): while a top-level turn
/// runs ([`KnowledgeCore::turn_began`] .. [`KnowledgeCore::turn_ended`]) events are held and
/// coalesced, and the turn's end sends them right after `TurnFinished`; otherwise they are sent at
/// once. The flag and the send share one lock, and the engine sets the flag before it emits
/// `TurnStarted` and clears it after `TurnFinished`, so no background event can land between two
/// events of a turn.
struct Outbox {
    /// `knowledge.max_nodes`: a delivered count at or past it sets `capped`.
    max_nodes: u64,
    events: mpsc::Sender<AgentEvent>,
    state: Mutex<OutboxState>,
}

#[derive(Default)]
struct OutboxState {
    in_turn: bool,
    held: Option<AgentEvent>,
}

impl Outbox {
    fn deliver(&self, mut event: AgentEvent) {
        if let AgentEvent::KnowledgeUpdated { nodes, capped, .. } = &mut event {
            *capped = *nodes >= self.max_nodes;
        }
        let mut s = crate::run::lock(&self.state);
        let event = coalesce(s.held.take(), event);
        if s.in_turn {
            s.held = Some(event);
        } else if let Err(e) = self.events.try_send(event) {
            // A full channel keeps the newest counts for the next delivery point.
            s.held = Some(coalesce(s.held.take(), e.into_inner()));
        }
    }
}

/// The newer counts, with the rejected items and the added nodes of both.
fn coalesce(old: Option<AgentEvent>, new: AgentEvent) -> AgentEvent {
    match (old, new) {
        (
            Some(AgentEvent::KnowledgeUpdated {
                rejected_items: a,
                added: added_a,
                ..
            }),
            AgentEvent::KnowledgeUpdated {
                nodes,
                edges,
                model_nodes,
                building,
                rejected_items: b,
                added: added_b,
                capped,
            },
        ) => {
            let mut added: Vec<_> = added_a.into_iter().chain(added_b).flatten().collect();
            added.truncate(ADDED_MAX);
            AgentEvent::KnowledgeUpdated {
                nodes,
                edges,
                model_nodes,
                building,
                rejected_items: a + b,
                added: (!added.is_empty()).then_some(added),
                capped,
            }
        }
        (_, new) => new,
    }
}

fn fail(run: &mut TierRun, last: String) {
    run.failures += 1;
    run.last = Some(last);
    if run.failures >= TIER_FAILURES {
        run.stopped = true;
        tracing::info!("knowledge tier stopped for this session after {TIER_FAILURES} failures");
    }
}

/// The worker: one job at a time, on `spawn_blocking`, in queue order (§4.3).
async fn work(store: Arc<dyn Store>, mut jobs: mpsc::UnboundedReceiver<Job>, outbox: Arc<Outbox>) {
    while let Some(job) = jobs.recv().await {
        let store = store.clone();
        match tokio::task::spawn_blocking(move || job(&*store)).await {
            Ok(Some(event)) => outbox.deliver(event),
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "knowledge job failed"),
        }
    }
}

/// Apply a non-empty batch; whether anything changed.
fn apply(store: &dyn Store, batch: Batch, now: u64) -> bool {
    applied(store, batch, now).is_some()
}

/// Apply a non-empty batch; what it did when anything changed.
fn applied(store: &dyn Store, batch: Batch, now: u64) -> Option<Applied> {
    if batch.is_empty() {
        return None;
    }
    match store.apply(batch, now) {
        Ok(a) => (a.inserted + a.updated + a.expired + a.resolved_refs + a.rejected_items > 0)
            .then_some(a),
        Err(e) => {
            // A writer that fails skips the batch; the next re-walk heals it (§4.3).
            tracing::warn!(error = %e, "knowledge batch skipped");
            None
        }
    }
}

fn merge(into: &mut Batch, b: Batch) {
    into.nodes.extend(b.nodes);
    into.edges.extend(b.edges);
    into.refs.extend(b.refs);
    into.expire.extend(b.expire);
    into.replaces_files.extend(b.replaces_files);
    into.gone_files.extend(b.gone_files);
    into.seen_files.extend(b.seen_files);
    into.derive.extend(b.derive);
}

/// `KnowledgeUpdated` from the store's counts (§5.6), with the nodes a session's batch added.
fn updated(store: &dyn Store, building: bool, rejected_items: u64) -> Option<AgentEvent> {
    updated_with(store, building, rejected_items, &[])
}

fn updated_with(
    store: &dyn Store,
    building: bool,
    rejected_items: u64,
    added: &[String],
) -> Option<AgentEvent> {
    let s = store.stats().ok()?;
    let added: Vec<KnowledgeRef> = (added.iter())
        .filter_map(|key| store.node(key).ok().flatten())
        .map(|n| KnowledgeRef {
            kind: n.kind.as_str().to_owned(),
            origin: match n.origin {
                Origin::Det => "det",
                Origin::Model => "model",
                Origin::User => "user",
            }
            .to_owned(),
            key: n.key,
            label: n.label,
            session: n.added_session,
        })
        .collect();
    Some(AgentEvent::KnowledgeUpdated {
        nodes: s.nodes,
        edges: s.edges,
        model_nodes: s.model_nodes,
        building,
        rejected_items,
        added: (!added.is_empty()).then_some(added),
        capped: false, // set by the outbox, which knows `knowledge.max_nodes`
    })
}

/// A label or key the model named → a live node key: the key itself, else an `open` that
/// resolves to one node.
fn resolve_key(store: &dyn Store, name: &str) -> Option<String> {
    if let Ok(Some(node)) = store.node(name)
        && node.live()
    {
        return Some(node.key);
    }
    let q = Query::Open {
        name: name.to_owned(),
        limit: Some(1),
    };
    match store.answer(&q, &Seeds::default()) {
        Ok(Answer::Opened(o)) => Some(o.node.key),
        _ => None,
    }
}

/// The live model-made `Topic`/`Decision`/`Problem` nodes attached to the turn's files (the
/// `notes` of opening each), at most [`TIER_KNOWN`].
fn known_notes(store: &dyn Store, paths: &[String]) -> Vec<NodeRef> {
    let mut out: Vec<NodeRef> = Vec::new();
    for path in paths {
        let q = Query::Open {
            name: format!("file:{path}"),
            limit: None,
        };
        if let Ok(Answer::Opened(o)) = store.answer(&q, &Seeds::default()) {
            for note in o.notes {
                let wanted = matches!(
                    note.kind,
                    NodeKind::Topic | NodeKind::Decision | NodeKind::Problem
                );
                if wanted && out.len() < TIER_KNOWN && !out.iter().any(|n| n.key == note.key) {
                    out.push(note);
                }
            }
        }
    }
    out
}

/// The `knowledge.languages` names as the walk's languages (`typescript` also enables TSX).
pub fn languages(names: &[String]) -> Vec<Language> {
    use Language::*;
    [
        Rust, TypeScript, Tsx, JavaScript, Python, Go, Bash, Swift, C, Cpp, CSharp, Markdown,
    ]
    .into_iter()
    .filter(|l| names.iter().any(|n| n == l.config_name()))
    .collect()
}

/// The trace JSONL reader of the backfill (§2.3, F12): every record after the header; the header
/// and unreadable lines are skipped. A missing file is no records.
pub fn read_trace(path: &Path) -> Vec<TraceRecord> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<TraceRecord>(line).ok())
        .collect()
}

/// The observation of one `TraceRecord::Call`: its paths and tree changes split by `accepts`
/// into accepted (`paths`, `changed`) and `refused` (F10). `None` for any other record.
pub fn call_observation(
    record: &TraceRecord,
    session: &str,
    at: u64,
    accepts: &dyn Fn(&str) -> bool,
) -> Option<Observation> {
    let TraceRecord::Call {
        turn,
        step,
        seq,
        tool,
        class,
        paths,
        programs,
        command,
        exit,
        tree,
        child,
        ..
    } = record
    else {
        return None;
    };
    let mut refused = Vec::new();
    let mut split = |list: &[String]| -> Vec<String> {
        let mut kept = Vec::new();
        for p in list {
            if accepts(p) {
                kept.push(p.clone());
            } else if !refused.contains(p) {
                refused.push(p.clone());
            }
        }
        kept
    };
    let paths = split(paths);
    let changed = split(tree.as_ref().map_or(&[][..], |t| &t.changed[..]));
    Some(Observation::Call {
        session: session.to_owned(),
        turn: *turn,
        step: *step,
        seq: *seq,
        tool: tool.clone(),
        class: snake(class),
        paths,
        changed,
        refused,
        programs: programs.clone(),
        command: command.clone(),
        exit: exit_text(exit),
        is_error: *exit == ExitStatus::ToolError,
        at,
        child: child.clone(),
    })
}

/// `exit` as the `Call` node's `exit_text`.
pub fn exit_text(exit: &ExitStatus) -> String {
    match exit {
        ExitStatus::Code(code) => code.to_string(),
        ExitStatus::Signal(signal) => format!("signal {signal}"),
        ExitStatus::Timeout => "timeout".into(),
        ExitStatus::ToolError => "tool error".into(),
        ExitStatus::Unknown => "unknown".into(),
        ExitStatus::NotApplicable => String::new(),
    }
}

/// A unit enum's serde name (`CallClass::Change` → `change`).
fn snake(value: &impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The user's own text of a saved user message: what precedes the `@file` contents and any
/// reminder the engine appended (§2.3: file contents and their secrets never become nodes).
/// `title` is the engine's automatic title for `prompt`: its first line cut (`run.rs`, 50
/// characters), not one the user set (A-K7).
fn auto_title(title: &str, prompt: &str) -> bool {
    let first = prompt.lines().next().unwrap_or("").trim();
    !title.is_empty() && first.starts_with(title) && first.len() > title.len()
}

/// The title a session's knowledge label starts from (A-K7): the first prompt's first line when
/// the saved title is only the automatic cut of it (the label then cuts at 100 characters on a
/// word boundary), else the saved title.
fn session_title(session: &Session) -> Option<String> {
    let title = session.title.clone()?;
    let first = (session.messages.iter()).find_map(|m| match m {
        hae_protocol::Message::User { content } => Some(raw_prompt(content)),
        _ => None,
    });
    Some(match first {
        Some(p) if auto_title(&title, p) => p.lines().next().unwrap_or("").trim().to_owned(),
        _ => title,
    })
}

pub fn raw_prompt(content: &str) -> &str {
    let cut = [
        "\n\n<file path=\"",
        "\n\n<system-reminder>",
        "\n\n<project_knowledge>\n",
    ]
    .iter()
    .filter_map(|m| content.find(m))
    .min()
    .unwrap_or(content.len());
    &content[..cut]
}

fn user_turns(session: &Session) -> u32 {
    (session.messages.iter())
        .filter(|m| matches!(m, hae_protocol::Message::User { .. }))
        .count() as u32
}

/// What a saved session and its trace tell the core (the backfill, §2.3): the session, each user
/// message as a turn (its raw text) with the last assistant text before the next one, and the
/// trace's calls and top-level verdicts.
pub fn session_observations(
    session: &Session,
    records: &[TraceRecord],
    project_root: &Path,
    accepts: &dyn Fn(&str) -> bool,
) -> Vec<Observation> {
    use hae_protocol::Message;
    let id = &session.id;
    let mut out = vec![Observation::SessionStarted {
        session: id.clone(),
        title: session_title(session),
        project_root: project_root.display().to_string(),
        at: session.created_at,
    }];
    let ts = |n: u32| {
        records
            .iter()
            .find_map(|r| match r {
                TraceRecord::Turn {
                    turn,
                    ts,
                    child: None,
                } if *turn == n => Some(*ts),
                _ => None,
            })
            .unwrap_or(session.created_at)
    };
    let mut turn = 0;
    let mut answer: Option<String> = None;
    let mut prompt = "";
    let finish = |out: &mut Vec<Observation>, turn: u32, answer: &mut Option<String>, prompt| {
        if turn > 0 {
            out.push(Observation::TurnFinished {
                session: id.clone(),
                turn,
                end: "unknown".into(),
                answer: answer.take().unwrap_or_default(),
                at: ts(turn),
                prompt,
            });
        }
    };
    for m in &session.messages {
        match m {
            Message::User { content } => {
                finish(&mut out, turn, &mut answer, prompt.to_owned());
                prompt = raw_prompt(content);
                turn += 1;
                out.push(Observation::TurnStarted {
                    session: id.clone(),
                    turn,
                    prompt: raw_prompt(content).to_owned(),
                    at: ts(turn),
                });
                // Turn 1 labels the session with its prompt (KC3); the saved title wins, unless it
                // is only the engine's cut of this prompt (A-K7).
                if let (1, Some(title)) = (turn, &session.title)
                    && !auto_title(title, prompt)
                {
                    out.push(Observation::TitleChanged {
                        session: id.clone(),
                        title: title.clone(),
                    });
                }
            }
            Message::Assistant {
                content: Some(text),
                ..
            } if !text.trim().is_empty() => answer = Some(text.clone()),
            _ => {}
        }
    }
    finish(&mut out, turn, &mut answer, prompt.to_owned());
    for r in records {
        match r {
            TraceRecord::Call { .. } => {
                out.extend(call_observation(r, id, ts(record_turn(r)), accepts));
            }
            TraceRecord::Verdict {
                turn,
                verdict,
                child: None,
                ..
            } => out.push(Observation::Verdict {
                session: id.clone(),
                turn: *turn,
                class: snake(&verdict.evidence),
                summary: verdict.summary.clone(),
                at: ts(*turn),
            }),
            _ => {}
        }
    }
    out
}

fn record_turn(record: &TraceRecord) -> u32 {
    match record {
        TraceRecord::Call { turn, .. } => *turn,
        _ => 0,
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// The forced ask before a write into the knowledge store folder (`keys::KNOWLEDGE_FILE`, §8.4).
pub(crate) fn write_ask(dir: &Path, named: Vec<String>) -> PermissionAsk {
    PermissionAsk {
        permission: keys::KNOWLEDGE_FILE.to_owned(),
        patterns: named,
        always: Vec::new(),
        metadata: json!({
            "kind": "knowledge",
            "dir": dir.display().to_string(),
            "message": "this writes Haecceity's knowledge store directly: what is there reaches \
                        later sessions' prompts and tool answers; Haecceity updates it itself",
        }),
    }
}

/// The `knowledge` tool (§5.6), offered only to sessions that got the map at start.
pub struct KnowledgeTool(pub Arc<KnowledgeCore>);

impl Tool for KnowledgeTool {
    fn name(&self) -> &str {
        NAME
    }

    fn definition(&self) -> ToolDefinition {
        definition(Some(&self.0.config().languages), false)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let query: Query = serde_json::from_value(args.clone())
                .map_err(|e| ToolError::InvalidArguments(format!("knowledge: {e}")))?;
            ctx.permissions.ask(tool_ask(&query, &args)).await?;
            let core = self.0.clone();
            let q = query.clone();
            let answer = tokio::task::spawn_blocking(move || core.answer(&q))
                .await
                .map_err(|e| ToolError::Failed(e.to_string()))?
                .map_err(ToolError::Failed)?;
            let mut output = for_model(&answer, self.0.tool_max_chars());
            if self.0.config().hint && is_empty_answer(&answer) {
                output.push_str(&format!("\n{NOTHING_ON_THE_MAP}"));
            }
            let mut shown = answer;
            sanitize(&mut shown);
            Ok(ToolOutput {
                title: title(&query),
                output,
                metadata: json!({ "knowledge": shown }),
            })
        })
    }
}

/// The `knowledge` tool's ask (both the project and the team tool). Its own project and the team:
/// pattern = the action, allowed in every mode's rules (asks only when a user rule says so).
/// `find` with `scope: "all"` (T49-003, as T45-001's `session_search`): pattern [`ALL`], a forced
/// ask in every mode with no "always", refused in plan mode and unattended
/// (`permission.rs::beyond_project`).
pub(crate) fn tool_ask(query: &Query, args: &serde_json::Value) -> PermissionAsk {
    let action = snake_action(query);
    if matches!(
        query,
        Query::Find {
            scope: Scope::All,
            ..
        }
    ) {
        return PermissionAsk {
            permission: NAME.to_owned(),
            patterns: vec![ALL.to_owned()],
            always: Vec::new(),
            metadata: json!({
                "query": args,
                "searches": "the knowledge of every project on this machine, not only this one",
            }),
        };
    }
    PermissionAsk {
        permission: NAME.to_owned(),
        patterns: vec![action.to_owned()],
        always: vec![action.to_owned()],
        metadata: json!({ "query": args }),
    }
}

/// [`tool_ask`]'s pattern for a `find` across every project.
pub(crate) const ALL: &str = "all";

fn snake_action(query: &Query) -> &'static str {
    match query {
        Query::Open { .. } => "open",
        Query::Find { .. } => "find",
        Query::Path { .. } => "path",
        Query::Recent { .. } => "recent",
        Query::More { .. } => "more",
    }
}

/// The tool row's title: `knowledge open <name>`.
pub fn title(query: &Query) -> String {
    let what = match query {
        Query::Open { name, .. } | Query::Recent { name, .. } | Query::More { name, .. } => {
            name.clone()
        }
        Query::Find { text, .. } => text.clone(),
        Query::Path { from, to } => format!("{from} -> {to}"),
    };
    let what: String = what.chars().take(80).collect();
    format!("{NAME} {} {}", snake_action(query), what)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TD1: the empty screen's sentence, counts grouped, nothing for an empty store.
    #[test]
    fn knows_line_counts_with_grouping() {
        let stats = |nodes, files, sessions| hae_knowledge::Stats {
            nodes,
            files,
            sessions,
            ..Default::default()
        };
        assert_eq!(
            knows_line(&stats(9_412, 812, 1)).as_deref(),
            Some("hae knows 9,412 things here: 812 files and 1 session. /knowledge opens them.")
        );
        assert_eq!(knows_line(&stats(0, 0, 0)), None);
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(999), "999");
    }

    #[test]
    fn raw_prompt_drops_pasted_files_and_reminders() {
        assert_eq!(
            raw_prompt("fix @a.rs\n\n<file path=\"a.rs\">\nkey\n</file>"),
            "fix @a.rs"
        );
        assert_eq!(raw_prompt("go\n\n<system-reminder>\nx"), "go");
        assert_eq!(raw_prompt("plain"), "plain");
    }

    #[test]
    fn languages_follow_the_config_names() {
        let names = ["rust".to_owned(), "typescript".to_owned()];
        assert_eq!(
            languages(&names),
            [Language::Rust, Language::TypeScript, Language::Tsx]
        );
    }

    /// T49-018: an old store of the same repository that a folder cannot prove its own is said
    /// once at the next start (the note the start's warning takes), naming `forget`.
    #[test]
    fn an_old_store_not_taken_is_named() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let data = base.join("data");
        let git = |dir: &Path, args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .output()
                .is_ok_and(|o| o.status.success())
        };
        let config = KnowledgeConfig::default();
        let mut stores = Vec::new();
        for name in ["old", "copy"] {
            let dir = base.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            if !git(&dir, &["init", "-q"]) {
                eprintln!("git is not available here");
                return;
            }
            assert!(git(
                &dir,
                &["remote", "add", "origin", "https://github.com/acme/x.git"]
            ));
            if name == "copy" {
                std::fs::remove_dir_all(base.join("old")).unwrap();
            }
            stores.push(KnowledgeCore::open(&config, None, &dir, Some(&data)).unwrap());
        }
        let old = hae_knowledge::store_dir(&data, &base.join("old"));
        let db = stores[1].path().unwrap();
        let note = std::fs::read_to_string(db.with_file_name(NOT_TAKEN)).unwrap();
        let hash = old.file_name().unwrap().to_string_lossy();
        assert!(
            note.contains(&format!("hae knowledge forget {hash}")),
            "{note}"
        );
    }

    #[test]
    fn exit_texts() {
        assert_eq!(exit_text(&ExitStatus::Code(2)), "2");
        assert_eq!(exit_text(&ExitStatus::ToolError), "tool error");
        assert_eq!(exit_text(&ExitStatus::NotApplicable), "");
    }
}
