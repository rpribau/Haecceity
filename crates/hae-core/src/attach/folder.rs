//! A folder a person attaches (docs/design/ATTACH-STEER-IMAGES.md §6, D7, `[A22]`; AT3b): the
//! project's paths in the engine's memory (the finder and the chip ask no store), and the cards of
//! a message's folders under one time limit they share.
//!
//! Nothing here opens a path: the folder was opened and judged by the door, which hands over the
//! names of its one level ([`Opened`]); a name shown passes the door's name rule.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use hae_config::opened::{NO_READ, judge_folder, name_below};
use hae_knowledge::ExtractConfig;
use hae_protocol::{AttachKind, Attached, visible};
use serde_json::{Value, json};

use crate::attach::{place_label, shown};
use crate::knowledge::KnowledgeCore;
use crate::retrieve::{self, FolderCard, FolderHead, LISTED, TIME_LIMIT};
use crate::run::lock;

/// Results of the finder at most.
pub const FOUND: usize = 50;
/// Names the finder asks the door about for one answer, so a list gone stale costs a bounded time.
const JUDGED: usize = 4 * FOUND;
/// The finder answers from the list it has, and a list older than this is walked again behind it.
const FRESH: Duration = Duration::from_secs(10);
/// What a message waits for its folders at most: the cards, then the listings of the rest.
pub const WAIT: Duration = Duration::from_millis(2 * TIME_LIMIT.as_millis() as u64);

/// A file, or a folder (`path` ends in `/`) with the files below it.
struct Entry {
    path: String,
    /// What is matched: `path` in lower case.
    lower: String,
    dir: bool,
    /// A file's size; a folder's files.
    n: u64,
    /// A folder's is its newest file's.
    mtime: u64,
}

/// The files and folders of the project at one moment, by path.
pub struct Listed {
    entries: Vec<Entry>,
    files: u64,
    at: Instant,
}

impl Listed {
    fn walk(cfg: &ExtractConfig) -> Self {
        let walked = hae_knowledge::extract::project_files(cfg);
        let mut dirs: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        for f in &walked {
            for (i, _) in f.path.match_indices('/') {
                let (n, mtime) = dirs.entry(&f.path[..=i]).or_default();
                *n += 1;
                *mtime = f.mtime.max(*mtime);
            }
        }
        let entry = |path: &str, dir, n, mtime| Entry {
            path: path.to_owned(),
            lower: path.to_lowercase(),
            dir,
            n,
            mtime,
        };
        let mut entries: Vec<Entry> = (dirs.iter())
            .map(|(path, (n, mtime))| entry(path, true, *n, *mtime))
            .chain((walked.iter()).map(|f| entry(&f.path, false, f.bytes, f.mtime)))
            .collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Self {
            entries,
            files: walked.len() as u64,
            at: Instant::now(),
        }
    }

    /// The files below `dir` (project-relative, `""` for the project), whatever their size.
    pub fn count(&self, dir: &str) -> u64 {
        if dir.is_empty() {
            return self.files;
        }
        let key = format!("{dir}/");
        (self.entries)
            .binary_search_by(|e| e.path.as_str().cmp(&key))
            .map_or(0, |i| self.entries[i].n)
    }

    /// The best matches of `text`, in order: a path or a name that starts with it, one that holds
    /// it, one that holds its letters in order; the shorter first. No text: the newest first.
    /// `(path, folder, files or bytes)`, at most [`FOUND`], and whether there are more.
    pub fn find(
        &self,
        text: &str,
        folders: bool,
        keep: &dyn Fn(&str) -> bool,
    ) -> (Vec<(&str, bool, u64)>, bool) {
        let text = text.trim().trim_start_matches("./").to_lowercase();
        let mut hits: Vec<(u64, usize, &Entry)> = (self.entries.iter())
            .filter(|e| e.dir || !folders)
            .filter_map(|e| {
                if text.is_empty() {
                    // Files only, unless folders are asked for: a new file's folders say no more.
                    return (e.dir == folders).then(|| (u64::MAX - e.mtime, e.path.len(), e));
                }
                rank(&e.lower, &text).map(|r| (r, e.path.len(), e))
            })
            .collect();
        let order = |a: &(u64, usize, &Entry), b: &(u64, usize, &Entry)| {
            (a.0, a.1, &a.2.path).cmp(&(b.0, b.1, &b.2.path))
        };
        let total = hits.len();
        if total > JUDGED {
            hits.select_nth_unstable_by(JUDGED, order);
            hits.truncate(JUDGED);
        }
        hits.sort_unstable_by(order);
        let mut kept: Vec<_> = (hits.iter())
            .filter(|(.., e)| keep(&e.path))
            .take(FOUND + 1)
            .map(|(.., e)| (e.path.as_str(), e.dir, e.n))
            .collect();
        let more = kept.len() > FOUND || total > JUDGED;
        kept.truncate(FOUND);
        (kept, more)
    }
}

/// 0: `path` or its last name starts with `text`; 1: `path` holds it; 2: its letters, in order.
fn rank(path: &str, text: &str) -> Option<u64> {
    let trimmed = path.trim_end_matches('/');
    let name = trimmed.rfind('/').map_or(path, |i| &path[i + 1..]);
    if path.starts_with(text) || name.starts_with(text) {
        return Some(0);
    }
    if path.contains(text) {
        return Some(1);
    }
    let mut letters = path.chars();
    (text.chars().all(|c| letters.any(|p| p == c))).then_some(2)
}

/// The path list of one project in this process, and whether a build is reading its files.
#[derive(Default)]
pub struct Paths {
    listed: Mutex<Option<Arc<Listed>>>,
    walking: AtomicBool,
    reading: AtomicBool,
}

impl Paths {
    /// The one of the project at `root`, whatever engine or command asks.
    pub fn of(root: &Path) -> Arc<Self> {
        static ALL: LazyLock<Mutex<BTreeMap<PathBuf, Arc<Paths>>>> = LazyLock::new(Mutex::default);
        lock(&ALL).entry(real(root)).or_default().clone()
    }

    pub(crate) fn set_reading(&self, reading: bool) {
        self.reading.store(reading, Ordering::SeqCst);
    }

    /// A build of the map has not stored the project's files yet.
    pub fn reading(&self) -> bool {
        self.reading.load(Ordering::SeqCst)
    }

    /// Walk the project now (a build's worker, a test).
    pub fn take(&self, cfg: &ExtractConfig) {
        let listed = Listed::walk(cfg);
        *lock(&self.listed) = Some(Arc::new(listed));
    }

    /// The list as it is, `None` before the first walk. An old or missing one is walked on a
    /// thread of its own: the caller, the op router among them, never waits for the disk.
    pub fn now(self: &Arc<Self>, cfg: &ExtractConfig) -> Option<Arc<Listed>> {
        let listed = lock(&self.listed).clone();
        let old = listed.as_ref().is_none_or(|l| l.at.elapsed() > FRESH);
        if old && !self.walking.swap(true, Ordering::SeqCst) {
            let (me, cfg) = (self.clone(), cfg.clone());
            let walk = move || {
                me.take(&cfg);
                me.walking.store(false, Ordering::SeqCst);
            };
            if std::thread::Builder::new().spawn(walk).is_err() {
                self.walking.store(false, Ordering::SeqCst);
            }
        }
        listed
    }
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

/// `real` below the resolved `root`, as the map writes it (`""`: the project itself).
fn relative(root: &Path, real: &Path) -> Option<String> {
    let rel = real.strip_prefix(root).ok()?;
    Some(rel.to_str()?.replace('\\', "/"))
}

// ---- What a message sends of its folders ----

/// A folder the door opened: judged, its asks answered, and its one level read through the
/// descriptor (`open_for_person`, called by [`crate::attach::resolve`]).
pub struct Opened {
    /// As the tools name it: project-relative (`.` for the project), or absolute outside.
    pub path: String,
    /// Where the kernel says the opened folder is.
    pub real: PathBuf,
    /// Each name, and whether it is a folder.
    pub entries: Vec<(String, bool)>,
}

/// What the message gets of one folder.
pub struct Sent {
    /// The `<folder>` block.
    pub text: String,
    /// The chip in the chat.
    pub attached: Attached,
    /// The trace's note (§12.5) after `attach: `: never a path outside the project.
    pub note: String,
    /// The map's card, not a listing.
    pub card: bool,
}

/// One [`Sent`] for each of `folders`, in order, within [`WAIT`] in all: the cards under one
/// [`TIME_LIMIT`] they share, then a listing for each folder the map does not hold or did not
/// answer for in time. No build is waited for.
pub async fn send(
    knowledge: Option<&Arc<KnowledgeCore>>,
    root: &Path,
    secrets: &[String],
    folders: Vec<Opened>,
) -> Vec<Sent> {
    let started = Instant::now();
    let until = |d: Duration| tokio::time::Instant::from_std(started + d);
    let root = real(root);
    let paths = Paths::of(&root);
    // Asked before the store: files stored after this are not claimed to be all there.
    let reading = knowledge.is_some() && paths.reading();
    let rels: Vec<Option<String>> = folders.iter().map(|f| relative(&root, &f.real)).collect();

    type Cards = Vec<Option<(FolderCard, u128)>>;
    let cards: Arc<Mutex<Cards>> = Arc::new(Mutex::new(vec![None; folders.len()]));
    if let Some(kc) = knowledge.cloned() {
        let (out, rels, root, secrets) =
            (cards.clone(), rels.clone(), root.clone(), secrets.to_vec());
        let task = tokio::task::spawn_blocking(move || {
            for (i, rel) in rels.iter().enumerate() {
                let Some(rel) = rel else { continue };
                let at = Instant::now();
                match card(&kc, &root, rel, &secrets, started + TIME_LIMIT) {
                    Ok(Some(c)) => lock(&out)[i] = Some((c, at.elapsed().as_millis())),
                    Ok(None) => {}
                    Err(retrieve::TimedOut) => break,
                }
            }
        });
        // Half a limit more for a lookup that was running when the limit passed.
        let _ = tokio::time::timeout_at(until(TIME_LIMIT * 3 / 2), task).await;
    }
    let cards = std::mem::take(&mut *lock(&cards));
    let late = knowledge.is_some() && started.elapsed() >= TIME_LIMIT;

    // The names of the folders without a card, judged one by one while there is time.
    let names: Arc<Mutex<Vec<Option<Vec<String>>>>> =
        Arc::new(Mutex::new(vec![None; folders.len()]));
    let totals: Vec<usize> = folders.iter().map(|f| f.entries.len()).collect();
    let mut heads = Vec::new();
    let mut todo = Vec::new();
    for (i, f) in folders.into_iter().enumerate() {
        if cards.get(i).is_none_or(Option::is_none) {
            todo.push((i, f.real, f.entries, rels[i].is_some()));
        }
        heads.push(f.path);
    }
    if !todo.is_empty() {
        let (out, root) = (names.clone(), root.clone());
        let task = tokio::task::spawn_blocking(move || {
            for (i, real, entries, inside) in todo {
                let root = if inside { &root } else { &real };
                match judged(root, &real, entries, started + WAIT) {
                    Some(kept) => lock(&out)[i] = Some(kept),
                    None => break,
                }
            }
        });
        let _ = tokio::time::timeout_at(until(WAIT), task).await;
    }
    let names = std::mem::take(&mut *lock(&names));

    let asks = knowledge.is_some_and(|k| k.offered());
    let listed = lock(&paths.listed).clone();
    (heads.iter().enumerate())
        .map(|(i, path)| {
            let outside = rels[i].is_none();
            let card = cards.get(i).and_then(Option::as_ref);
            let head = FolderHead {
                path,
                known: card.is_some() && !reading,
                building: reading,
                outside,
                asks,
            };
            let (text, what) = match card {
                Some((c, ms)) => (
                    head.card(c),
                    format!("{} files ({}), card {ms} ms", c.files, visible(path)),
                ),
                None => {
                    let files = (rels[i].as_deref())
                        .and_then(|rel| Some(listed.as_ref()?.count(rel)))
                        .filter(|n| *n > 0);
                    let names = names.get(i).and_then(Option::as_deref);
                    let place = match outside {
                        true => "outside the project".to_owned(),
                        false => visible(path),
                    };
                    let why = if late && !outside {
                        " (time limit)"
                    } else {
                        ""
                    };
                    let ms = started.elapsed().as_millis();
                    (
                        head.listing(files, names, totals[i], secrets),
                        format!("{} entries ({place}), list {ms} ms{why}", totals[i]),
                    )
                }
            };
            Sent {
                text,
                attached: Attached {
                    kind: AttachKind::Folder,
                    name: shown(path),
                    path: Some(visible(path)),
                    url: None,
                    bytes: 0,
                    picture: None,
                    refused: None,
                    note: card.is_none().then(|| "a list only".to_owned()),
                },
                note: format!("folder {what}"),
                card: card.is_some(),
            }
        })
        .collect()
}

fn card(
    kc: &KnowledgeCore,
    root: &Path,
    rel: &str,
    secrets: &[String],
    deadline: Instant,
) -> Result<Option<FolderCard>, retrieve::TimedOut> {
    let chats = kc.config().chats.enabled && kc.config().chats.retrieve;
    let keep = |path: &str| name_below(root, &root.join(path));
    retrieve::folder_card(&**kc.store(), rel, secrets, chats, &keep, deadline)
}

/// The first [`LISTED`] names the door lets through, folders first; `None` past `deadline`.
fn judged(
    root: &Path,
    real: &Path,
    mut entries: Vec<(String, bool)>,
    deadline: Instant,
) -> Option<Vec<String>> {
    entries.sort_by(|a, b| (!a.1, &a.0).cmp(&(!b.1, &b.0)));
    let mut kept = Vec::new();
    for (name, dir) in entries {
        if kept.len() == LISTED {
            break;
        }
        if Instant::now() >= deadline {
            return None;
        }
        if name_below(root, &real.join(&name)) {
            kept.push(if dir { name + "/" } else { name });
        }
    }
    Some(kept)
}

// ---- What a front end asks before the message is sent (`/attach find`, `/attach folder`) ----

/// The project a front end's question is about.
pub struct Project<'a> {
    pub root: &'a Path,
    pub cwd: &'a Path,
    pub extract: ExtractConfig,
    pub knowledge: Option<&'a Arc<KnowledgeCore>>,
    pub secrets: &'a [String],
}

impl Project<'_> {
    /// `/attach find`: the reply's data (§12.4). No store is asked and no walk waited for:
    /// `looking` says that the first one is still running.
    pub fn find(&self, text: &str, folders: bool) -> Value {
        let root = real(self.root);
        let paths = Paths::of(&root);
        let listed = paths.now(&self.extract);
        let keep = |path: &str| name_below(&root, &root.join(path));
        let (found, more) =
            (listed.as_ref()).map_or_else(Default::default, |l| l.find(text, folders, &keep));
        let entries: Vec<Value> = (found.iter())
            .map(|(path, dir, n)| match dir {
                true => json!({ "path": path, "dir": true, "files": n }),
                false => json!({ "path": path, "bytes": n }),
            })
            .collect();
        let mut data = json!({
            "entries": entries,
            "known": self.knowledge.is_some() && !paths.reading(),
            "more": more,
        });
        if listed.is_none() {
            data["looking"] = json!(true);
        }
        // The results are of the project, and a typed reference is of the working folder.
        if real(self.cwd) != root {
            data["root"] = json!(self.root);
        }
        data
    }

    /// The chip of the folder `path` as typed: one look at the disk and a count from memory.
    /// `Err`: the sentence that says why it cannot be attached.
    pub fn chip(&self, path: &str) -> Result<Chip, String> {
        let typed = match (path.strip_prefix('~'), std::env::home_dir()) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            _ => self.cwd.join(path),
        };
        let root = real(self.root);
        let at = real(&typed);
        let shown = visible(path);
        if judge_folder(None, &typed, &at).is_err_and(|e| e.to_string().starts_with(NO_READ)) {
            return Err(format!(
                "Haecceity never sends this folder to a model: {}.",
                place_label(&at.to_string_lossy(), None).unwrap_or("a protected place")
            ));
        }
        let Some(rel) = relative(&root, &at) else {
            // Nothing of a place outside is looked at before its ask is answered.
            return Ok(Chip {
                path: typed.to_string_lossy().into_owned(),
                files: None,
                state: "listed",
                rel: None,
            });
        };
        if !at.is_dir() {
            return Err(format!("{shown} is not a folder."));
        }
        let paths = Paths::of(&root);
        let files = paths.now(&self.extract).map(|l| l.count(&rel));
        let state = match (self.knowledge, paths.reading()) {
            (Some(_), true) => "reading",
            (Some(_), false) if files != Some(0) => "known",
            _ => "listed",
        };
        Ok(Chip {
            path: if rel.is_empty() {
                ".".into()
            } else {
                rel.clone()
            },
            files,
            state,
            rel: Some(rel),
        })
    }

    /// `/attach folder`: the chip and, for a folder of the map, what the agent will get of it.
    /// It asks the store: never on the op router.
    pub fn folder(&self, path: &str) -> Value {
        let chip = match self.chip(path) {
            Ok(chip) => chip,
            Err(refused) => return json!({ "refused": refused }),
        };
        let mut data = json!({ "path": chip.path, "state": chip.state });
        if let Some(files) = chip.files {
            data["files"] = json!(files);
        }
        if let (Some(kc), Some(rel)) = (self.knowledge, &chip.rel) {
            let deadline = Instant::now() + TIME_LIMIT;
            match card(kc, &real(self.root), rel, self.secrets, deadline) {
                Ok(Some(card)) => data["card"] = json!(card),
                // Not on the map (ignored, or past the walk's limits): the agent gets a list.
                Ok(None) if chip.state == "known" => data["state"] = json!("listed"),
                _ => {}
            }
        }
        data
    }
}

/// The chip of a chosen folder.
pub struct Chip {
    /// The folder as a reference names it.
    pub path: String,
    /// `None`: outside the project, or the first walk is still running.
    pub files: Option<u64>,
    /// `known`, `reading` or `listed` (§6.2).
    pub state: &'static str,
    rel: Option<String>,
}
