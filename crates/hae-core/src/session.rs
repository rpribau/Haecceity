//! Session state and JSON persistence.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hae_protocol::{Message, Picture, Todo, Usage};
use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::blobs::Blobs;
use crate::checkpoints::Checkpoints;

/// Version of the session file format, stored as the top-level `format_version` key. A file
/// without the key is version 1 (written before the key existed; same shape). Bump this when a
/// change to [`Session`] or to `hae_protocol::Message` would make an older `hae` misread a file.
///
/// 2 (PV1): `provider`; `model` is the id on that provider. A file without `provider` (1)
/// loads as `nvidia`, which is what it ran on.
///
/// What `save` writes for a chat nobody went back in.
pub const SESSION_FORMAT_VERSION: u32 = 2;
/// 3 (REWIND.md D23): what `save` writes once [`Session::went_back`] is above 0, and the highest
/// `load` reads. 0.3.1 refuses it, so it never numbers a turn after the ones that left.
pub const SESSION_FORMAT_WENT_BACK: u32 = 3;

/// A conversation. History excludes the system prompt (rebuilt every step).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: Option<String>,
    pub agent: String,
    /// The provider id (`hae_config::Config::provider_ids`); absent in version 1 files,
    /// which ran on `nvidia`.
    #[serde(default = "default_provider")]
    pub provider: String,
    /// The model id on `provider` (no provider segment; `Config::model_ref` makes the reference).
    pub model: String,
    pub thinking: bool,
    /// The thinking level's budget (`low` 1024, `medium` 4096; `None` = `high`), kept while
    /// thinking is off. Sent only to a model whose `verified_budgets` list it. Absent in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_budget: Option<u32>,
    /// The project root the session started in (`--continue` resumes within it). Absent in files
    /// written before the key existed; such sessions are resumed only with `--session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
    pub messages: Vec<Message>,
    /// Index into `messages` of the latest compaction summary; the model sees only
    /// `messages[summary_index..]`.
    pub summary_index: Option<usize>,
    /// The index in `messages` of every compaction summary, oldest first (0.3.2); `summary_index`
    /// is its last entry. Absent in older files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summaries: Vec<usize>,
    /// How many times the person went back in this chat or brought turns back (0.3.2); it never
    /// goes down. Above 0 the file is format 3 ([`SESSION_FORMAT_WENT_BACK`]). Absent when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub went_back: u32,
    /// The chat began with no folder and went to `project` (0.3.2, SIDEBAR.md §4). Absent when it
    /// never moved; an older `hae` reads the file and does not show the line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<hae_protocol::wire::Moved>,
    pub todos: Vec<Todo>,
    /// Usage of the last step (drives overflow detection).
    pub last_usage: Usage,
    /// Accumulated usage of the session.
    pub total_usage: Usage,
    /// Unix seconds.
    pub created_at: u64,
    pub updated_at: u64,
}

/// T61-008: `path` (an existing file or folder) set to `mode`, `0700` or `0600`: the transcript
/// is the person's own, as the store, the journals and the notes are. Best effort, unix only.
pub(crate) fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o777 != mode) {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// `bytes` written to `path` (created `0600` when new, and set to it when it existed).
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)?;
    private(path, 0o600);
    Ok(())
}

/// What tells a saved file from the one it replaced: its size, its time and, on unix, which file it is
/// (a save puts a new one in its place).
type Stamp = (u64, Option<std::time::SystemTime>, u64);

fn stamp(meta: &std::fs::Metadata) -> Stamp {
    #[cfg(unix)]
    let file = std::os::unix::fs::MetadataExt::ino(meta);
    #[cfg(not(unix))]
    let file = 0;
    (meta.len(), meta.modified().ok(), file)
}

/// A session file opened without following a link: its [`Stamp`] and its text. What is no regular
/// file is no session.
fn read_own(path: &Path) -> std::io::Result<(Stamp, String)> {
    use std::io::Read;
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK,
    );
    let mut file = options.open(path)?;
    let stamp = stamp(&file.metadata()?);
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok((stamp, text))
}

/// Waits until the file or folder at `path` is on the disk.
pub(crate) fn sync_path(path: &Path) -> std::io::Result<()> {
    std::fs::File::open(path)?.sync_all()
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn default_provider() -> String {
    hae_config::DEFAULT_PROVIDER.to_owned()
}

/// Listing entry for `--continue` / a session picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: String,
    pub title: Option<String>,
    pub updated_at: u64,
    pub project: Option<PathBuf>,
    /// Whether the session has a user message; `--continue` skips the rest.
    pub prompted: bool,
}

/// What a list of every project's chats needs of one file (SIDEBAR.md §5.2, R27): never a word of an
/// answer, a tool, an attachment or an expanded command.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatHead {
    pub id: String,
    /// The one the person set, else the first of what they typed; through `visible()`, at most
    /// [`TITLE_CHARS`]. `None`: neither.
    pub title: Option<String>,
    /// Unix seconds.
    pub created_at: u64,
    pub updated_at: u64,
    pub project: Option<PathBuf>,
}

/// The longest title and first prompt of a list.
const TITLE_CHARS: usize = 120;

/// The top of a session file. The messages after the first of the person are passed over, not built.
#[derive(Deserialize)]
struct Head {
    #[serde(default = "version_1")]
    format_version: u64,
    id: String,
    title: Option<String>,
    project: Option<PathBuf>,
    created_at: u64,
    updated_at: u64,
    #[serde(rename = "messages", deserialize_with = "first_typed")]
    typed: Option<String>,
}

fn version_1() -> u64 {
    1
}

fn listed(text: &str) -> Option<String> {
    let text: String = (hae_protocol::visible(text).chars())
        .take(TITLE_CHARS)
        .collect();
    (!text.trim().is_empty()).then_some(text)
}

fn first_typed<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    struct First;
    impl<'de> serde::de::Visitor<'de> for First {
        type Value = Option<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("the messages of a chat")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut typed = None;
            while let Some(message) = seq.next_element::<Message>()? {
                if matches!(message, Message::User { .. }) {
                    typed = listed(crate::knowledge::said(&message));
                    break;
                }
            }
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(typed)
        }
    }
    d.deserialize_seq(First)
}

/// Every chat of the sessions folder, each file read once: what was read is kept by the file's time,
/// size and number, so the next list reads only what changed. A file that cannot be read is left out.
#[derive(Debug, Default)]
pub struct ChatHeads {
    seen: std::sync::Mutex<HashMap<String, (Stamp, Option<ChatHead>)>>,
}

impl ChatHeads {
    /// Most recently updated first.
    pub fn list(&self, store: &SessionStore) -> std::io::Result<Vec<ChatHead>> {
        let entries = match std::fs::read_dir(&store.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut now = HashMap::new();
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Some(id) = name.strip_suffix(".json").filter(|id| valid_id(id)) else {
                continue;
            };
            // Of the name itself, never of what a link leads to.
            let Ok(meta) = entry.metadata() else { continue };
            let kept = match seen.remove(id) {
                Some(kept) if kept.0 == stamp(&meta) => kept,
                _ => match read_own(&entry.path()) {
                    Ok((stamp, text)) => (stamp, head(id, &text)),
                    Err(_) => (stamp(&meta), None),
                },
            };
            now.insert(id.to_owned(), kept);
        }
        *seen = now;
        let mut heads: Vec<ChatHead> = seen.values().filter_map(|(_, h)| h.clone()).collect();
        heads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(heads)
    }
}

/// The same files as [`SessionStore::load`] takes: a known format, the id its name.
fn head(id: &str, text: &str) -> Option<ChatHead> {
    let head: Head = serde_json::from_str(text).ok()?;
    let ours = head.id == id && head.format_version <= u64::from(SESSION_FORMAT_WENT_BACK);
    ours.then(|| ChatHead {
        id: head.id,
        title: head.title.as_deref().and_then(listed).or(head.typed),
        created_at: head.created_at,
        updated_at: head.updated_at,
        project: head.project,
    })
}

/// T45-005: an id is a file name and a field shown to the model: letters, digits, `_`, `-`, `.`
/// (not first), at most 128.
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// `f` on every picture the messages hold: a tool result's `metadata.image` and the person's.
fn each_picture(messages: &mut [Message], mut f: impl FnMut(&mut Picture)) {
    for message in messages {
        match message {
            Message::Tool { metadata, .. } => {
                let Some(image) = metadata.get_mut("image") else {
                    continue;
                };
                // Not a picture as we write them: left as it is.
                let Ok(mut picture) = Picture::deserialize(&*image) else {
                    continue;
                };
                let before = picture.clone();
                f(&mut picture);
                if picture != before {
                    *image = serde_json::json!(picture);
                }
            }
            Message::User { attachments, .. } => attachments
                .iter_mut()
                .filter_map(|a| a.picture.as_mut())
                .for_each(&mut f),
            _ => {}
        }
    }
}

/// The inline `picture` written to the blob folder of `session`: its reference, once the file
/// reads back as the same bytes, since the caller then drops the inline ones.
pub(crate) fn picture_out(
    blobs: &Blobs,
    session: &str,
    picture: &Picture,
) -> Result<Picture, String> {
    let bytes = STANDARD
        .decode(picture.data.as_deref().unwrap_or_default())
        .map_err(|e| format!("not base64: {e}"))?;
    let mut reference = blobs.put(session, &bytes).map_err(|e| e.to_string())?;
    match blobs.open(session, &reference.sha256) {
        Ok((_, kept)) if kept == bytes => {}
        Ok(_) => return Err("its file holds something else".into()),
        Err(e) => return Err(e.to_string()),
    }
    reference.unsent = picture.unsent;
    Ok(reference)
}

/// One JSON file per session under `dir` (`<data_dir>/sessions`), written atomically
/// (temp file + rename) after every step. shortcut: whole-file rewrite; switch to SQLite or
/// an append log when sessions get large.
#[derive(Debug, Clone)]
pub struct SessionStore {
    pub dir: PathBuf,
}

impl SessionStore {
    /// `<dir>/<id>.json`; ids that could escape `dir` are rejected.
    fn path(&self, id: &str) -> Result<PathBuf, CoreError> {
        if !valid_id(id) {
            return Err(CoreError::SessionNotFound(id.to_owned()));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    pub fn save(&self, session: &Session) -> Result<(), CoreError> {
        self.write(session, false)
    }

    /// [`SessionStore::save`], on the disk when it returns: the point of no return of a
    /// going-back (REWIND.md §5.5).
    pub fn save_synced(&self, session: &Session) -> Result<(), CoreError> {
        self.write(session, true)
    }

    fn write(&self, session: &Session, sync: bool) -> Result<(), CoreError> {
        let path = self.path(&session.id)?;
        let io = |source| CoreError::Io {
            path: path.clone(),
            source,
        };
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        private(&self.dir, 0o700);
        let mut value = serde_json::to_value(session).map_err(|e| io(e.into()))?;
        value["format_version"] = match session.went_back {
            0 => SESSION_FORMAT_VERSION,
            _ => SESSION_FORMAT_WENT_BACK,
        }
        .into();
        let json = serde_json::to_vec(&value).map_err(|e| io(e.into()))?;
        let tmp = self.dir.join(format!(".{}.json.tmp", session.id));
        write_private(&tmp, &json).map_err(io)?;
        if sync {
            sync_path(&tmp).map_err(io)?;
        }
        std::fs::rename(&tmp, &path).map_err(io)?;
        if sync {
            sync_path(&self.dir).map_err(io)?;
        }
        Ok(())
    }

    /// CH7 (§9.4 step 4): remove `<id>.json`, a temporary file a save left, and first the chat's
    /// pictures and checkpoints, so a failure leaves a chat that can be deleted again. `Ok(false)` when there was
    /// no session file.
    pub fn delete(&self, id: &str) -> Result<bool, CoreError> {
        let path = self.path(id)?;
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!(".{id}.json.")) && name.ends_with(".tmp") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        Blobs::beside(self)
            .remove_session(id)
            .and_then(|_| Checkpoints::beside(self).remove_session(id))
            .map_err(|source| CoreError::Io {
                path: path.clone(),
                source,
            })?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(CoreError::Io { path, source }),
        }
    }

    /// AT2 (ATTACH-STEER-IMAGES.md §10.2, `[A20]`): every picture inline in `messages`, as 0.3.1
    /// wrote them, goes to the blob folder of `session` and leaves its reference. One that fails
    /// any step stays inline as it was; the reasons. Nothing is saved here: until the next save
    /// the old file is whole, and doing this again finds the same files by their hash.
    pub fn move_pictures(&self, session: &str, messages: &mut [Message]) -> Vec<String> {
        let blobs = Blobs::beside(self);
        let mut stayed = Vec::new();
        each_picture(messages, |picture| {
            if picture.data.is_some() {
                match picture_out(&blobs, session, picture) {
                    Ok(reference) => *picture = reference,
                    Err(e) => stayed.push(e),
                }
            }
        });
        stayed
    }

    /// The pictures `copy` (a branch: a new id over the messages of the chat `from`) refers to,
    /// copied to its own folder, since a chat's pictures go with it. One whose file cannot be
    /// read is already lost to `from` too and does not stop the branch.
    pub(crate) fn copy_pictures(&self, from: &str, copy: &mut Session) -> std::io::Result<()> {
        let blobs = Blobs::beside(self);
        let mut result = Ok(());
        each_picture(&mut copy.messages, |picture| {
            if picture.data.is_some() || result.is_err() {
                return;
            }
            match blobs.open(from, &picture.sha256) {
                Ok((_, bytes)) => result = blobs.put(&copy.id, &bytes).map(drop),
                Err(e) => {
                    tracing::warn!(picture = %picture.sha256, error = %e, "a picture is not copied")
                }
            }
        });
        if result.is_err() {
            let _ = blobs.remove_session(&copy.id);
        }
        result
    }

    pub fn load(&self, id: &str) -> Result<Session, CoreError> {
        let path = self.path(id)?;
        // T61-008: a file and folder an older build made world-readable are closed on open.
        private(&self.dir, 0o700);
        private(&path, 0o600);
        let text = std::fs::read_to_string(&path).map_err(|source| match source.kind() {
            std::io::ErrorKind::NotFound => CoreError::SessionNotFound(id.to_owned()),
            _ => CoreError::Io {
                path: path.clone(),
                source,
            },
        })?;
        Self::parse(path, id, &text)
    }

    /// The session `id` from the `text` of its file at `path`.
    fn parse(path: PathBuf, id: &str, text: &str) -> Result<Session, CoreError> {
        let parse_error = |path, e: serde_json::Error| CoreError::Io {
            path,
            source: e.into(),
        };
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| parse_error(path.clone(), e))?;
        // Missing means 1; a non-integer is treated as unknown (newer), never guessed at.
        let found = match value.get("format_version") {
            None => 1,
            Some(v) => v.as_u64().unwrap_or(u64::MAX),
        };
        if found > u64::from(SESSION_FORMAT_WENT_BACK) {
            return Err(CoreError::SessionFormat {
                path,
                found,
                known: SESSION_FORMAT_WENT_BACK,
            });
        }
        let session: Session = serde_json::from_value(value).map_err(|e| parse_error(path, e))?;
        // T45-005: the file's `id` must be its name; another is a forged or moved file.
        if session.id != id {
            return Err(CoreError::SessionNotFound(id.to_owned()));
        }
        Ok(session)
    }

    /// PG2 (V0.3.2-PART-B.md §4.2, `[B8]`): gives the closed chat `id` of `project` a title (empty: none)
    /// and changes nothing else in its file, which is opened without following a link. Nobody locks the
    /// file: it is written only while it is still the one that was read, so a turn another program saved
    /// meanwhile stays; [`CoreError::SessionBusy`] when it changed three times.
    pub fn retitle(&self, project: &Path, id: &str, title: &str) -> Result<(), CoreError> {
        self.retitle_with(project, id, title, || {})
    }

    /// [`SessionStore::retitle`], with `read` called after each read of the file: for the tests, which
    /// save the chat there.
    #[doc(hidden)]
    pub fn retitle_with(
        &self,
        project: &Path,
        id: &str,
        title: &str,
        read: impl FnMut(),
    ) -> Result<(), CoreError> {
        self.rewrite(id, read, |session, value| {
            let here = session.project.as_deref() == Some(project);
            value["title"] = (!title.is_empty()).then_some(title).into();
            here
        })
    }

    /// SIDEBAR.md §4, R10: the closed chat `id`, whose project is one of `from`, goes to the folder
    /// `to`; with `moved` (the project's name and its folder as shown) the file says where its line
    /// stands. Nothing else in it changes. As [`SessionStore::retitle`] for the rest.
    pub fn refile(
        &self,
        id: &str,
        from: &[PathBuf],
        to: &Path,
        moved: Option<(&str, &str)>,
    ) -> Result<(), CoreError> {
        self.rewrite(
            id,
            || {},
            |session, value| {
                value["project"] = serde_json::json!(to);
                if let Some((name, path)) = moved {
                    value["moved"] = serde_json::json!(hae_protocol::wire::Moved {
                        after: session.messages.len() as u32,
                        name: name.to_owned(),
                        path: path.to_owned(),
                    });
                }
                (session.project.as_ref()).is_some_and(|p| from.contains(p))
                    && (moved.is_none() || session.moved.is_none())
            },
        )
    }

    /// `change` on the file of the closed chat `id`; `false` from it: the chat is not the one meant.
    fn rewrite(
        &self,
        id: &str,
        mut read: impl FnMut(),
        change: impl Fn(&Session, &mut serde_json::Value) -> bool,
    ) -> Result<(), CoreError> {
        let path = self.path(id)?;
        let io = |source: std::io::Error| match source.kind() {
            std::io::ErrorKind::NotFound => CoreError::SessionNotFound(id.to_owned()),
            _ => CoreError::Io {
                path: path.clone(),
                source,
            },
        };
        // Not the name `write` uses: a program that saves this chat now would write into it.
        let tmp = (self.dir).join(format!(".{id}.json.{}.tmp", std::process::id()));
        for _ in 0..3 {
            let (seen, text) = read_own(&path).map_err(io)?;
            let session = Self::parse(path.clone(), id, &text)?;
            // The value and not the `Session`: what this build does not know stays.
            let mut value: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| io(e.into()))?;
            if !change(&session, &mut value) {
                return Err(CoreError::SessionNotFound(id.to_owned()));
            }
            let json = serde_json::to_vec(&value).map_err(|e| io(e.into()))?;
            read();
            let _ = std::fs::remove_file(&tmp);
            let written = crate::blobs::write_new(&tmp, &json).and_then(|()| {
                let same = stamp(&std::fs::symlink_metadata(&path)?) == seen;
                if same {
                    std::fs::rename(&tmp, &path)?;
                }
                Ok(same)
            });
            if !matches!(written, Ok(true)) {
                let _ = std::fs::remove_file(&tmp);
            }
            if written.map_err(io)? {
                return Ok(());
            }
        }
        Err(CoreError::SessionBusy)
    }

    /// Most recently updated first.
    pub fn list(&self) -> Result<Vec<SessionSummary>, CoreError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(CoreError::Io {
                    path: self.dir.clone(),
                    source,
                });
            }
        };
        let mut sessions: Vec<SessionSummary> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json")?;
                // Unreadable or foreign files are skipped rather than failing the listing.
                let s = self.load(id).ok()?;
                let prompted = s.messages.iter().any(|m| matches!(m, Message::User { .. }));
                Some(SessionSummary {
                    id: s.id,
                    title: s.title,
                    updated_at: s.updated_at,
                    project: s.project,
                    prompted,
                })
            })
            .collect();
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(sessions)
    }

    /// The `limit` most recently written sessions (file modification time), loaded, newest
    /// `updated_at` first; unreadable or foreign files are skipped (AG4 `session_search`).
    pub fn recent(&self, limit: usize) -> Result<Vec<Session>, CoreError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(CoreError::Io {
                    path: self.dir.clone(),
                    source,
                });
            }
        };
        let mut files: Vec<(std::time::SystemTime, String)> = entries
            .flatten()
            .filter_map(|e| {
                let id = e
                    .file_name()
                    .into_string()
                    .ok()?
                    .strip_suffix(".json")?
                    .to_owned();
                Some((e.metadata().ok()?.modified().ok()?, id))
            })
            .collect();
        files.sort_by(|a, b| b.cmp(a));
        files.truncate(limit);
        // `load` refuses ids that could leave `dir`; the temp files (`.id.json.tmp`) never match.
        let mut sessions: Vec<Session> = files
            .iter()
            .filter_map(|(_, id)| self.load(id).ok())
            .collect();
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(sessions)
    }

    /// Whether a saved session other than `current` exists (no file is parsed).
    pub fn has_other(&self, current: &str) -> bool {
        std::fs::read_dir(&self.dir).is_ok_and(|entries| {
            entries.flatten().any(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.strip_suffix(".json")
                    .is_some_and(|id| id != current && !id.starts_with('.'))
            })
        })
    }

    /// The most recently updated session of `project` that has a prompt: what `--continue` resumes.
    pub fn latest(&self, project: &Path) -> Result<Option<SessionSummary>, CoreError> {
        Ok(self
            .list()?
            .into_iter()
            .find(|s| s.prompted && s.project.as_deref() == Some(project)))
    }

    /// T51-010: `latest`, plus one line (file and reason) for each session file that cannot be
    /// read and was written after the one chosen (all of them when none was), so `--continue`
    /// never falls back to an older session without saying so.
    pub fn latest_noting(
        &self,
        project: &Path,
    ) -> Result<(Option<SessionSummary>, Vec<String>), CoreError> {
        let found = self.latest(project)?;
        let after = found.as_ref().and_then(|s| {
            std::fs::metadata(self.path(&s.id).ok()?)
                .ok()?
                .modified()
                .ok()
        });
        let mut skipped = Vec::new();
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| !id.starts_with('.')) else {
                continue;
            };
            let newer = match (after, e.metadata().and_then(|m| m.modified())) {
                (Some(after), Ok(mtime)) => mtime > after,
                _ => true,
            };
            if let (true, Err(reason)) = (newer, self.load(id)) {
                skipped.push(format!("{} was skipped: {reason}", e.path().display()));
            }
        }
        Ok((found, skipped))
    }
}

#[cfg(all(test, unix))]
mod private_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    /// T61-008: `sessions/` is `0700` and its files `0600`; what an older build left `0644` is
    /// closed when the file is saved or read.
    #[test]
    fn sessions_are_private() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("sessions");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let store = SessionStore { dir: dir.clone() };
        let session = |id: &str| Session {
            id: id.into(),
            ..Session::default()
        };
        store.save(&session("ses_a")).unwrap();
        assert_eq!((mode(&dir), mode(&dir.join("ses_a.json"))), (0o700, 0o600));
        // an older build's file and folder, only read
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let old = dir.join("ses_a.json");
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();
        store.load("ses_a").unwrap();
        assert_eq!((mode(&dir), mode(&old)), (0o700, 0o600));
        // a save over a `0644` file
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();
        store.save(&session("ses_a")).unwrap();
        assert_eq!(mode(&old), 0o600);
    }
}
