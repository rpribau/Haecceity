//! File checkpoints (docs/design/REWIND.md D6, §5; RW1): the content a file had before the
//! agent's `write` or `edit` replaced it, and beside it what going back needs to be taken back.
//! `<data_dir>/checkpoints/<session id>/`, folders `0700`, files `0600`:
//!
//! - `index.jsonl`: one [`Line`] per call that wrote a file. It is appended twice, before the
//!   write and (with `after`) after it, and read back as one.
//! - `objects/<sha256>`: the bytes, written once.
//! - `redo/<k>.json`: a [`Redo`], what the k-th going-back took; `redo.gone/`: the same, dropped
//!   for good and not yet removed ([`Checkpoints::settle`]).
//! - `gen`: the chat's `went_back` count (D22). `note`: what the model is told next (D15).
//!
//! The folder is a row of the credential table, so no tool and no command reaches it, and it is
//! not read through `hae_config::opened`, whose judge refuses that row to every reader. A copy
//! may hold a secret: its bytes go back into the file they came from and nowhere else (R3, R5).
//! What may be kept is judged by the caller ([`crate::PermissionManager`]'s `never_kept`).

use std::collections::{BTreeSet, HashMap};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use hae_knowledge::journal;
use hae_protocol::{LeftWhy, Message, RewindWhat, Todo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::SessionStore;
use crate::blobs::{is_hash, real_folder, write_new};
use crate::run::lock;
use crate::session::{private, sync_path, valid_id};

/// The largest copy of a file.
pub const MAX_FILE: usize = 4 * 1024 * 1024;
/// The objects of one chat together.
pub const MAX_CHAT: u64 = 256 * 1024 * 1024;
/// Going-backs that wait for a redo.
pub const MAX_REDO: usize = 20;
/// A chat's folder goes when neither the chat nor the index was written for this long.
pub const MAX_AGE: Duration = Duration::from_secs(30 * 86_400);

const INDEX: &str = "index.jsonl";
const OBJECTS: &str = "objects";
const REDO: &str = "redo";
const GONE: &str = "redo.gone";
const GEN: &str = "gen";
const NOTE: &str = "note";

/// One call of `write` or `edit`. Every line of a turn for one path says what the file was before
/// the turn's first write, so any of them is the turn's view; the last one's `after` is what the
/// turn left.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The trace's number of the turn. It may repeat in a chat (`verify.trace` off); `message`
    /// never does.
    pub turn: u32,
    /// The index in the session's messages of the turn's first message.
    pub message: u32,
    pub seq: u32,
    /// Project-relative; absolute for a file outside the project.
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub existed: bool,
    /// Unix permission bits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
    /// The object that holds the earlier content; absent: the file did not exist, or `left`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The hash of what was written; absent: the call was cut, or failed, or `left`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The size of `before`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// No copy was kept, and why. Nothing else of the file is recorded then, not even a hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<LeftWhy>,
    /// The subagent that wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child: Option<String>,
}

/// A file about to be replaced, as the caller judged it.
#[derive(Debug, Clone)]
pub struct Found {
    /// As [`Line::path`].
    pub path: String,
    pub mode: Option<u32>,
    /// Its bytes (`None`: it does not exist), or why no copy may be or could be made.
    pub content: Result<Option<Vec<u8>>, LeftWhy>,
    pub child: Option<String>,
}

/// What a going-back took, until the next message (D4, §5.5). It holds the text of the turns
/// that left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Redo {
    pub state: RedoState,
    pub what: RewindWhat,
    /// The first turn that left, and how many.
    pub turn: u32,
    pub turns: u32,
    /// The chat was cut at this message index, and the hash ([`hash_message`]) of the last
    /// message that stays; `None`: none stays.
    pub cut: u32,
    #[serde(default)]
    pub last: Option<String>,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// Of the session as it was: a redo puts them back.
    #[serde(default)]
    pub summaries: Vec<usize>,
    #[serde(default)]
    pub summary_index: Option<usize>,
    #[serde(default)]
    pub todos: Vec<Todo>,
    #[serde(default)]
    pub journal: Vec<journal::Line>,
    #[serde(default)]
    pub lines: Vec<Line>,
    /// `(note id, turn)` of each note that lost its turn.
    #[serde(default)]
    pub notes: Vec<(String, u32)>,
    #[serde(default)]
    pub files: Vec<RedoFile>,
    /// `/retry`: the first message of `turn` stays in the chat, so `cut` is one after it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    #[serde(default)]
    pub told: Told,
}

impl Redo {
    /// The index of the first message whose turn left: from here on the trace, the journal, the
    /// store and the index lose what they hold.
    pub fn from(&self) -> u32 {
        self.cut - u32::from(self.again).min(self.cut)
    }
}

/// What the model may have to be told of a going-back (D15).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    /// The turns changed files, and only the chat went back.
    pub not_back: bool,
    /// A command ran in them.
    pub commands: bool,
    /// They reached outside.
    pub outside: bool,
    /// Files left as they are (the first of them, by path), and how many.
    pub left: Vec<String>,
    pub left_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedoState {
    /// It has not finished: the chat takes no message and nothing is settled (§5.5).
    Started,
    Done,
    /// `/redo` has not finished: written before its first file, gone with the record. An engine
    /// that opens the chat finishes it.
    Redoing,
}

/// One file a going-back touches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedoFile {
    pub path: String,
    /// What it held before the going-back, kept as an object; `None`: it did not exist.
    pub was: Option<String>,
    #[serde(default)]
    pub mode: Option<u32>,
    /// What going back writes; `None`: it removes the file.
    pub now: Option<String>,
    /// Written or removed.
    #[serde(default)]
    pub done: bool,
    /// Set before it is written, and left when that was cut: it may hold the start of `now` (of
    /// `was`, when a redo was cut).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writing: bool,
}

/// The turn whose writes are being kept, and what the person was told.
#[derive(Debug, Default)]
struct State {
    session: String,
    turn: u32,
    message: u32,
    told: BTreeSet<(String, bool)>,
}

/// `<data_dir>/checkpoints`. The engine and its subagents share one, so a subagent's writes are
/// kept under its caller's chat and turn (D18).
#[derive(Debug)]
pub struct Checkpoints {
    root: PathBuf,
    state: Mutex<State>,
    /// The `went_back` count this engine has of each chat it opened (D22).
    held: Mutex<HashMap<String, u32>>,
}

impl Checkpoints {
    /// The checkpoint folder beside `store`'s sessions folder.
    pub fn beside(store: &SessionStore) -> Self {
        Self {
            root: store.dir.with_file_name("checkpoints"),
            state: Mutex::default(),
            held: Mutex::default(),
        }
    }

    /// The writes from here on are of this turn, whose first message has the index `message`.
    pub fn begin(&self, session: &str, turn: u32, message: u32) {
        let mut state = lock(&self.state);
        state.session = session.to_owned();
        state.turn = turn;
        state.message = message;
    }

    /// This engine's chat `session` has gone back `count` times.
    pub(crate) fn hold(&self, session: &str, count: u32) {
        lock(&self.held).insert(session.to_owned(), count);
    }

    /// Another window went back in `session` since this engine loaded it: nothing more that this
    /// one does is recorded for the chat (D22).
    pub(crate) fn stale(&self, session: &str) -> bool {
        let held = lock(&self.held).get(session).copied();
        held.is_some_and(|held| self.went_back(session).is_some_and(|count| count > held))
    }

    /// Before a write: keeps the file's content unless the turn already did, and records it. The
    /// line [`Checkpoints::wrote`] takes, and what to tell the person (once a chat).
    pub fn keep(&self, found: Found) -> (Option<Line>, Option<String>) {
        let mut state = lock(&self.state);
        let session = state.session.clone();
        if self.stale(&session) {
            return (None, None);
        }
        let mut reason = String::new();
        let kept = self.lines(&session).and_then(|lines| {
            let mut line = Line {
                child: found.child,
                ..Line::default()
            };
            let earlier = (lines.iter())
                .find(|l| l.message == state.message && l.path == found.path)
                .cloned();
            match (found.content, earlier) {
                // Refused for what it is, whatever the turn kept of it before.
                (Err(why), _) if !matches!(why, LeftWhy::Large | LeftWhy::Error) => {
                    line.left = Some(why);
                }
                (_, Some(first)) => {
                    line = Line {
                        after: None,
                        child: line.child,
                        ..first
                    }
                }
                (Err(why), None) => {
                    line.left = Some(why);
                    reason = "it could not be read".into();
                }
                (Ok(None), None) => {}
                (Ok(Some(bytes)), None) => match self.put(&session, &bytes) {
                    Ok(Some(hash)) => {
                        line.existed = true;
                        line.mode = found.mode;
                        line.bytes = Some(bytes.len() as u64);
                        line.before = Some(hash);
                    }
                    Ok(None) => line.left = Some(LeftWhy::Full),
                    Err(e) => {
                        line.left = Some(LeftWhy::Error);
                        reason = e.to_string();
                    }
                },
            }
            line.turn = state.turn;
            line.message = state.message;
            line.path = found.path;
            line.seq = lines.iter().map(|l| l.seq + 1).max().unwrap_or(0);
            self.append(&session, &line)?;
            let told = lines
                .iter()
                .any(|l| l.left.is_some() && l.left == line.left);
            Ok((line, told))
        });
        let (line, told) = match kept {
            Ok((line, told)) => (Some(line), told),
            Err(e) => {
                reason = e.to_string();
                (None, false)
            }
        };
        let said = match line.as_ref().map_or(Some(LeftWhy::Error), |l| l.left) {
            Some(LeftWhy::Full) => {
                "This chat's checkpoints are full (256 MiB). Files the agent changes from now on \
                 are not kept for going back."
                    .to_owned()
            }
            Some(LeftWhy::Error) => format!(
                "A file's earlier content could not be kept ({reason}). Going back will not put it \
                 back."
            ),
            _ => return (line, None),
        };
        let full = line.as_ref().is_some_and(|l| l.left == Some(LeftWhy::Full));
        let first = state.told.insert((session, full));
        (line, (first && !told).then_some(said))
    }

    /// After the write `line` was made for: what it wrote, as a hash. Nothing for a file that is
    /// not kept.
    pub fn wrote(&self, mut line: Line, bytes: &[u8]) {
        if line.left.is_some() {
            return;
        }
        line.after = Some(hash(bytes));
        let state = lock(&self.state);
        if self.stale(&state.session) {
            return;
        }
        if let Err(e) = self.append(&state.session, &line) {
            // With no `after` the file reads as changed since, and is left.
            tracing::warn!(error = %e, "a checkpoint line is not written");
        }
    }

    /// The index of `session`, oldest first, one line a call; a line that does not parse is
    /// skipped.
    pub fn lines(&self, session: &str) -> io::Result<Vec<Line>> {
        let bytes = match self.read(session, "", INDEX) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            read => read?,
        };
        let mut lines: Vec<Line> = Vec::new();
        let mut at: HashMap<(u32, u32, String), usize> = HashMap::new();
        for line in String::from_utf8_lossy(&bytes).lines() {
            let Ok(line) = serde_json::from_str::<Line>(line) else {
                continue;
            };
            // The second half of a call replaces the first; parallel calls interleave.
            let call = (line.seq, line.message, line.path.clone());
            match at.get(&call) {
                Some(&first) => lines[first] = line,
                None => {
                    at.insert(call, lines.len());
                    lines.push(line);
                }
            }
        }
        Ok(lines)
    }

    /// The index written again as `lines` (the turns that left are gone from it).
    pub fn set_lines(&self, session: &str, lines: &[Line]) -> io::Result<()> {
        let _state = lock(&self.state);
        let mut text = Vec::new();
        for line in lines {
            text.push(b'\n');
            serde_json::to_writer(&mut text, line)?;
        }
        self.place(session, "", INDEX, &text)
    }

    /// Keeps `bytes`; its name, or `None` when the chat's folder is full.
    pub fn put(&self, session: &str, bytes: &[u8]) -> io::Result<Option<String>> {
        if bytes.len() > MAX_FILE {
            return Err(io::Error::other("larger than 4 MiB"));
        }
        let name = hash(bytes);
        if self.object(session, &name).is_ok() {
            return Ok(Some(name));
        }
        if self.stored(session)? + bytes.len() as u64 > MAX_CHAT {
            return Ok(None);
        }
        self.place(session, OBJECTS, &name, bytes)?;
        Ok(Some(name))
    }

    /// The bytes kept as `name`: an error when they do not hash to it (R2 e).
    pub fn object(&self, session: &str, name: &str) -> io::Result<Vec<u8>> {
        if !is_hash(name) {
            return Err(io::Error::other("not the name of a copy"));
        }
        let bytes = self.read(session, OBJECTS, name)?;
        if hash(&bytes) == name {
            Ok(bytes)
        } else {
            Err(io::Error::other("the copy is damaged"))
        }
    }

    /// The bytes of the objects of `session`.
    pub fn stored(&self, session: &str) -> io::Result<u64> {
        Ok((self.names(session, OBJECTS)?.iter())
            .map(|(_, size)| size)
            .sum())
    }

    /// The going-backs that wait for a redo, oldest first, each with its number. A record that
    /// cannot be read is an error: it may be the only copy of what was overwritten.
    pub fn redos(&self, session: &str) -> io::Result<Vec<(u32, Redo)>> {
        self.records(session, REDO)
    }

    fn records(&self, session: &str, folder: &str) -> io::Result<Vec<(u32, Redo)>> {
        let mut out = Vec::new();
        for (name, _) in self.names(session, folder)? {
            let number = name.strip_suffix(".json").and_then(|n| n.parse().ok());
            let Some(number) = number else { continue };
            let bytes = self.read(session, folder, &name)?;
            out.push((number, serde_json::from_slice(&bytes)?));
        }
        out.sort_by_key(|(number, _)| *number);
        Ok(out)
    }

    /// Writes the record `number`, synced, its folder too.
    pub fn set_redo(&self, session: &str, number: u32, redo: &Redo) -> io::Result<()> {
        let bytes = serde_json::to_vec(redo)?;
        self.place(session, REDO, &format!("{number}.json"), &bytes)?;
        // The copies it names were put before it.
        for folder in [OBJECTS, REDO] {
            match self.folder(session, folder) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                at => sync_path(&at?)?,
            }
        }
        sync_path(&self.dir(session)?)
    }

    /// Removes the record `number` (a redo brought it back).
    pub fn remove_redo(&self, session: &str, number: u32) -> io::Result<()> {
        self.folder(session, REDO)?;
        std::fs::remove_file(self.dir(session)?.join(REDO).join(format!("{number}.json")))
    }

    /// The chat's `went_back` count as the last engine that went back wrote it (D22); `None`:
    /// nobody did, or it cannot be read.
    pub fn went_back(&self, session: &str) -> Option<u32> {
        let bytes = self.read(session, "", GEN).ok()?;
        std::str::from_utf8(&bytes).ok()?.trim().parse().ok()
    }

    pub fn set_went_back(&self, session: &str, count: u32) -> io::Result<()> {
        self.place(session, "", GEN, count.to_string().as_bytes())
    }

    /// What the model is told after the next message (D15).
    pub fn set_note(&self, session: &str, text: &str) -> io::Result<()> {
        self.place(session, "", NOTE, text.as_bytes())
    }

    /// The note, which is then gone.
    pub fn take_note(&self, session: &str) -> Option<String> {
        let text = String::from_utf8(self.read(session, "", NOTE).ok()?).ok()?;
        std::fs::remove_file(self.dir(session).ok()?.join(NOTE)).ok()?;
        Some(text)
    }

    /// The next turn starts: Redo is over (§6.8). `dropped` gets the records and removes what
    /// only they named outside this folder (pictures, spill folders); it runs again if this was
    /// stopped half-way. `Ok(false)`: nothing was dropped, or a going-back has not finished.
    pub fn settle(&self, session: &str, dropped: impl Fn(&[Redo])) -> io::Result<bool> {
        self.finish(session, &dropped)?;
        let redos = self.redos(session)?;
        if redos.is_empty() || redos.iter().any(|(_, r)| r.state != RedoState::Done) {
            return Ok(false);
        }
        let dir = self.dir(session)?;
        std::fs::rename(dir.join(REDO), dir.join(GONE))?;
        self.finish(session, &dropped)
    }

    /// Finishes a [`Checkpoints::settle`] that was stopped after Redo ended; also when an engine
    /// opens the chat. `Ok(false)`: there was none.
    pub fn finish(&self, session: &str, dropped: &impl Fn(&[Redo])) -> io::Result<bool> {
        let gone = self.dir(session)?.join(GONE);
        if gone.symlink_metadata().is_err() {
            return Ok(false);
        }
        let _state = lock(&self.state);
        let records = self.records(session, GONE)?;
        dropped(&records.into_iter().map(|(_, r)| r).collect::<Vec<_>>());
        // What the index names stays, and what a going-back still to be redone names.
        let mut named: BTreeSet<String> = (self.lines(session)?.into_iter())
            .filter_map(|l| l.before)
            .collect();
        for (_, redo) in self.redos(session)? {
            named.extend(redo.lines.into_iter().filter_map(|l| l.before));
            named.extend(
                redo.files
                    .into_iter()
                    .flat_map(|f| [f.was, f.now])
                    .flatten(),
            );
        }
        let objects = self.dir(session)?.join(OBJECTS);
        for (name, _) in self.names(session, OBJECTS)? {
            if !named.contains(&name) {
                std::fs::remove_file(objects.join(name))?;
            }
        }
        std::fs::remove_dir_all(gone)?;
        Ok(true)
    }

    /// Removes everything kept for `session`. `Ok(false)`: nothing was.
    pub fn remove_session(&self, session: &str) -> io::Result<bool> {
        let dir = self.dir(session)?;
        match real_folder(&self.root).and_then(|()| std::fs::remove_dir_all(&dir)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Removes the folder of each chat whose session file is gone, or that nobody wrote in for
    /// [`MAX_AGE`] (R10, `[R9]`), but not of `open`. The ids.
    pub fn sweep(&self, store: &SessionStore, open: &str, now: SystemTime) -> Vec<String> {
        let old = |path: &Path| match path.symlink_metadata().and_then(|m| m.modified()) {
            Ok(at) => Some(now.duration_since(at).is_ok_and(|age| age > MAX_AGE)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            // Not known: kept.
            Err(_) => Some(false),
        };
        let mut swept = Vec::new();
        if real_folder(&self.root).is_err() {
            return swept;
        }
        for entry in std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            if id == open || !valid_id(&id) || !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let goes = match old(&store.dir.join(format!("{id}.json"))) {
                None => true,
                Some(chat) => chat && old(&entry.path().join(INDEX)).unwrap_or(true),
            };
            if goes && self.remove_session(&id).unwrap_or(false) {
                swept.push(id);
            }
        }
        swept
    }

    fn dir(&self, session: &str) -> io::Result<PathBuf> {
        if !valid_id(session) {
            return Err(io::Error::other("not the id of a chat"));
        }
        Ok(self.root.join(session))
    }

    /// `folder` of the chat (`""`: its own), each part of it a folder itself and no link.
    fn folder(&self, session: &str, folder: &str) -> io::Result<PathBuf> {
        let dir = self.dir(session)?;
        real_folder(&self.root)?;
        real_folder(&dir)?;
        let at = dir.join(folder);
        real_folder(&at)?;
        Ok(at)
    }

    /// The names in `folder` with their sizes; none without it.
    fn names(&self, session: &str, folder: &str) -> io::Result<Vec<(String, u64)>> {
        let at = match self.folder(session, folder) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            at => at?,
        };
        let mut out = Vec::new();
        for entry in std::fs::read_dir(at)? {
            let entry = entry?;
            if let Ok(name) = entry.file_name().into_string() {
                out.push((name, entry.metadata()?.len()));
            }
        }
        Ok(out)
    }

    fn read(&self, session: &str, folder: &str, name: &str) -> io::Result<Vec<u8>> {
        let path = self.folder(session, folder)?.join(name);
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        let mut bytes = Vec::new();
        open_own(&mut options, &path)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn make(&self, session: &str, folder: &str) -> io::Result<PathBuf> {
        let dir = self.dir(session)?;
        for at in [&self.root, &dir, &dir.join(folder)] {
            std::fs::create_dir_all(at)?;
            real_folder(at)?;
            private(at, 0o700);
        }
        Ok(dir.join(folder))
    }

    /// `bytes` as the whole of `name`: a temporary file, synced, then renamed.
    fn place(&self, session: &str, folder: &str, name: &str, bytes: &[u8]) -> io::Result<()> {
        let at = self.make(session, folder)?;
        let tmp = at.join(format!(".{:016x}.tmp", crate::retry::random_u64()));
        let written = write_new(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, at.join(name)));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// Each line starts with its line break, so one cut short spoils no other.
    fn append(&self, session: &str, line: &Line) -> io::Result<()> {
        let path = self.make(session, "")?.join(INDEX);
        let mut bytes = vec![b'\n'];
        serde_json::to_writer(&mut bytes, line)?;
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        open_own(&mut options, &path)?.write_all(&bytes)
    }
}

/// The hash a chat's message is recognised by ([`Redo::last`]).
pub fn hash_message(message: &Message) -> String {
    hash(&serde_json::to_vec(message).unwrap_or_default())
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// `path` opened when it is a regular file and no link; made `0600`.
fn open_own(options: &mut std::fs::OpenOptions, path: &Path) -> io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options
            .mode(0o600)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::Error::other("no ordinary file"))
    }
}
