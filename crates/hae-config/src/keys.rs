//! The model key file (FR5, `docs/design/V0.3.1.md` §5.7 with `[P1]`, `[P2]`, `[P3]`):
//! `<data_dir>/model-keys/keys.json`, the folder 0700 and the file 0600, one entry per provider.
//! It is read **after** a provider's config and environment (`hae_provider::ApiKey::resolve_with`)
//! and a stored key is bound to the origin of the `base_url` it was saved for.
//!
//! No function here prints, logs or returns a key in an error or a warning: a warning is one of a
//! fixed list of reasons and the path, never a byte of the file (serde's own messages quote the
//! value they could not read, so they are never shown).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The folder under the data folder that holds the key file and nothing else.
pub const DIR: &str = "model-keys";
/// The key file's name.
pub const FILE: &str = "keys.json";
/// The format this build writes and reads.
const VERSION: u64 = 1;
/// A larger file is not read.
const MAX_BYTES: u64 = 64 * 1024;
/// A temporary file left by a crashed save is deleted by the next save after this long.
const STALE_SECS: u64 = 60;
/// The placeholder of a stored value in [`crate::LoadedConfig::substitutions`]: `{keys.json:<id>}`.
pub const MARK: &str = "{keys.json:";
/// `O_NONBLOCK` for the key file's open (std has no constant, `libc` is no dependency); 0 where
/// the value is not known here, and the check before the open still applies.
const O_NONBLOCK: i32 = if cfg!(target_os = "macos") {
    0x0004
} else if cfg!(all(
    target_os = "linux",
    any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "arm",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )
)) {
    0o4000
} else {
    0
};

/// A key. `Debug` prints `Secret(<redacted>)`; there is no `Display`, `Serialize` or
/// `Deserialize`, so it cannot reach a log line, a reply or a file by accident.
pub struct Secret(String);

impl Secret {
    pub fn new(text: String) -> Secret {
        Secret(text)
    }

    /// The key, for the request to its provider and for the key file only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// One stored key: the key, the origin it was saved for (`https://api.openai.com`) and when.
#[derive(Debug)]
pub struct Stored {
    pub key: Secret,
    /// The origin (scheme, host, port when not the scheme's default) of the provider's
    /// `base_url` when the key was saved ([`origin`]). The field keeps the design's name.
    pub host: String,
    /// Unix seconds.
    pub saved_at: u64,
}

/// Why a save or a remove was refused; each is one fixed sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyFileError {
    #[error("the key file is a link; remove it and save the key again")]
    FileIsLink,
    #[error("the key file is not a regular file")]
    NotAFile,
    #[error("the key folder is a link or not a folder; remove it and save the key again")]
    FolderIsLink,
    #[error("the key folder can be written by other users; run chmod 700 on it")]
    FolderWritable,
    #[error("the key folder or file belongs to another user")]
    NotOwned,
    #[error("the key file cannot be read as a key file; it was left as it is (move it away first)")]
    Unreadable,
    #[error(
        "the key folder is inside the project or a git work tree; put the data folder outside the repository (XDG_DATA_HOME), keys are never saved in one"
    )]
    InProject,
    #[error(
        "the key folder's .lock is a link or not a regular file; remove it and save the key again"
    )]
    LockNotAFile,
    #[error("the key file is busy: another program holds model-keys/.lock; try again in a moment")]
    Busy,
    #[error("not a provider name")]
    BadProvider,
    #[error("the key folder could not be written")]
    Io,
}

/// T56-010: a Haecceity session started this process (the mark every child of a session carries).
/// The stored key is then not used: nothing a session legitimately runs needs the person's key
/// through a second `hae`, and a command the model wrote may have set `HTTPS_PROXY` and
/// `SSL_CERT_FILE` itself.
pub fn under_session() -> bool {
    std::env::var_os(crate::UNDER_SESSION).is_some()
}

/// The key file under the data folder `data_dir`.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(DIR).join(FILE)
}

/// The data folder (`$XDG_DATA_HOME/hae`, else `$HOME/.local/share/hae`) of an environment
/// snapshot, as [`crate::data_dir`] resolves it for the process: the loader and the providers read
/// the key file of the environment they were given (a test's, or the process's).
pub fn dir_in(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let base = match env.get("XDG_DATA_HOME").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ => PathBuf::from(env.get("HOME").filter(|h| !h.is_empty())?).join(".local/share"),
    };
    Some(base.join("hae"))
}

/// What shows in place of a text that may hold a key (T56-011).
pub const NOT_SHOWN: &str = "the provider's text is not shown: it may hold your key";

/// T56-011: whether `text` may let `key` be read back: the key in another case, split by spaces
/// or marks, percent-encoded, in hex or in base64 (standard or URL alphabet, at any offset in
/// the text), or any 8 of its characters in a row in those forms. For every sink of a text
/// that came from a server (provider errors and answers, forge answers).
// shortcut: reversed, encrypted or otherwise re-keyed text, and a key split across two chunks of
// a stream, are not recognised; the server that does that already holds the key.
pub fn echoes(text: &str, key: &str) -> bool {
    use base64::Engine;
    if key.is_empty() {
        return false;
    }
    let squash = |s: &str| -> Vec<char> {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let has = |hay: &str, needle: &[char]| hay.contains(&needle.iter().collect::<String>());
    let wanted = squash(key);
    let hex: Vec<char> = key
        .bytes()
        .flat_map(|b| format!("{b:02x}").chars().collect::<Vec<_>>())
        .collect();
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hexpair = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match (
            bytes[i],
            hexpair.and_then(|h| u8::from_str_radix(h, 16).ok()),
        ) {
            (b'%', Some(b)) => {
                decoded.push(b);
                i += 3;
            }
            (b, _) => {
                decoded.push(b);
                i += 1;
            }
        }
    }
    [
        text.to_owned(),
        String::from_utf8_lossy(&decoded).into_owned(),
    ]
    .iter()
    .any(|t| {
        let flat: String = squash(t).iter().collect();
        if has(&flat, &wanted) || has(&flat, &hex) {
            return true;
        }
        if wanted.len() >= 8 && wanted.windows(8).any(|w| has(&flat, w)) {
            return true;
        }
        let b64: String = t
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '=')
            .map(|c| match c {
                '-' => '+',
                '_' => '/',
                c => c,
            })
            .collect();
        (0..3usize).any(|k| {
            let mut raw = vec![0u8; k];
            raw.extend(key.bytes());
            let e = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&raw);
            // The leading characters hold the padding bytes, the last two the next bytes.
            let from = if k == 0 { 0 } else { k + 1 };
            let e = e.get(from..e.len().saturating_sub(2)).unwrap_or("");
            e.len() >= 8 && b64.contains(e)
        })
    })
}

/// 8 to 512 printable ASCII characters, no space: what a key can be.
pub fn check_text(key: &str) -> Result<(), &'static str> {
    if key.len() < 8 {
        return Err("a key has at least 8 characters");
    }
    if key.len() > 512 {
        return Err("a key has at most 512 characters");
    }
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("a key is printable ASCII without spaces");
    }
    Ok(())
}

/// A provider id the file may hold: `[A-Za-z0-9_-]{1,64}`.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `[P3]` The origin a key is bound to: `scheme://host[:port]`, lower-case, the port only when it
/// is not the scheme's default (so `https://h:443` and `https://h` are one origin and
/// `http://h:443` is another). `None` for anything but an `http` or `https` URL with a host.
/// T56-001: parsed by the `url` crate, the parser the HTTP client connects with, never by cutting
/// the string; a text the two could read differently (a backslash, a space or control character,
/// userinfo) is not an origin.
pub fn origin(base_url: &str) -> Option<String> {
    let text = base_url.trim();
    if text.bytes().any(|b| b == b'\\' || b <= b' ' || b == 0x7f) {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() {
        return None;
    }
    if url.password().is_some() || url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

/// `[P3]` A stored key may go to `origin`: `https`, or plain `http` to this machine only
/// (`localhost`, a `127.*` literal, `[::1]`).
pub fn secure(origin: &str) -> bool {
    if origin.starts_with("https://") {
        return true;
    }
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    let host = if rest.starts_with('[') {
        rest.split_inclusive(']').next().unwrap_or(rest)
    } else {
        rest.split(':').next().unwrap_or(rest)
    };
    host == "localhost"
        || host == "[::1]"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// `YYYY-MM-DD` (UTC) of Unix seconds, for "key file, saved <date>".
pub fn date(secs: u64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Unix seconds now.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The keys of the file under `data_dir`. Never fails: a file that is a link, not a regular file,
/// readable or writable by group or others, not owned by this user, larger than 64 KiB, not this
/// JSON or of a newer `v`, or a key folder inside one of `project` (the project root, the working
/// directory: `[P2]`), gives no keys and one warning that names the path and the reason. A missing
/// file gives nothing and no warning (it is the usual case).
pub fn load(data_dir: &Path, project: &[&Path]) -> (BTreeMap<String, Stored>, Vec<String>) {
    let file = path(data_dir);
    let warn = |why: &str| vec![format!("{}: {why}; no stored key is used", file.display())];
    match fs::symlink_metadata(&file) {
        Err(_) => return (BTreeMap::new(), Vec::new()),
        Ok(_) if refused_place(&data_dir.join(DIR), project) => {
            return (
                BTreeMap::new(),
                warn("the key folder is inside the project or a git work tree"),
            );
        }
        Ok(_) => {}
    }
    match read(&file) {
        Ok(keys) => {
            (keys.values()).for_each(|s| hae_protocol::text::hold(s.key.expose()));
            (keys, Vec::new())
        }
        Err(why) => (BTreeMap::new(), warn(why)),
    }
}

/// Saves `key` for `provider`, bound to `host` (an [`origin`]), replacing any key it had: this is
/// how a key is rotated. Refuses ([`KeyFileError`]) a file or folder that is a link, a folder
/// others can write or another user owns, a file it cannot parse (never overwrites what it could
/// not read) and a key folder inside one of `project`. The folder is created 0700, the temporary
/// file 0600 before any byte is written; then it is synced and renamed over the file, under a lock
/// on `model-keys/.lock` so two saves never lose each other's entry.
pub fn save(
    data_dir: &Path,
    project: &[&Path],
    provider: &str,
    key: &Secret,
    host: &str,
    now: u64,
) -> Result<PathBuf, KeyFileError> {
    save_observed(data_dir, project, provider, key, host, now, &mut |_| {})
}

/// [`save`] with `observe` called on the temporary file between its creation and its first byte
/// (the tests check its mode there).
#[doc(hidden)]
pub fn save_observed(
    data_dir: &Path,
    project: &[&Path],
    provider: &str,
    key: &Secret,
    host: &str,
    now: u64,
    observe: &mut dyn FnMut(&Path),
) -> Result<PathBuf, KeyFileError> {
    if !valid_id(provider) {
        return Err(KeyFileError::BadProvider);
    }
    hae_protocol::text::hold(key.expose());
    change(data_dir, project, observe, |keys| {
        keys.insert(
            provider.to_owned(),
            Stored {
                key: Secret(key.expose().to_owned()),
                host: host.to_owned(),
                saved_at: now,
            },
        );
    })
    .map(|_| path(data_dir))
}

/// Removes `provider`'s key; `false` when it had none. The last entry removes the file.
pub fn remove(data_dir: &Path, project: &[&Path], provider: &str) -> Result<bool, KeyFileError> {
    if !valid_id(provider) {
        return Err(KeyFileError::BadProvider);
    }
    // No folder, nothing to clean. A folder without a key file still gets `change`'s clean-up of
    // a crashed first save's temporary file (T56-009).
    if fs::symlink_metadata(data_dir.join(DIR)).is_err() {
        return Ok(false);
    }
    change(data_dir, project, &mut |_| {}, |keys| {
        keys.remove(provider).is_some()
    })
}

/// How long a save or a remove waits for `model-keys/.lock` (T56-013).
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The lock file, only ever as a regular file of the folder: created with `create_new` (which
/// follows no link), a link or anything else is refused before any open, and the opened file
/// is the one the path named (T56-013).
fn open_lock(path: &Path) -> Result<File, KeyFileError> {
    let created = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path);
    if let Ok(file) = created {
        return Ok(file);
    }
    let before = fs::symlink_metadata(path).map_err(|_| KeyFileError::Io)?;
    if !before.is_file() {
        return Err(KeyFileError::LockNotAFile);
    }
    let file = OpenOptions::new()
        .write(true)
        .custom_flags(O_NONBLOCK)
        .open(path)
        .map_err(|_| KeyFileError::Io)?;
    let meta = file.metadata().map_err(|_| KeyFileError::Io)?;
    if !meta.is_file() || (meta.dev(), meta.ino()) != (before.dev(), before.ino()) {
        return Err(KeyFileError::LockNotAFile);
    }
    Ok(file)
}

/// Read, change and write the file under the lock; `f`'s answer is returned.
fn change<T>(
    data_dir: &Path,
    project: &[&Path],
    observe: &mut dyn FnMut(&Path),
    f: impl FnOnce(&mut BTreeMap<String, Stored>) -> T,
) -> Result<T, KeyFileError> {
    let dir = data_dir.join(DIR);
    if refused_place(&dir, project) {
        return Err(KeyFileError::InProject);
    }
    folder(&dir)?;
    let lock = open_lock(&dir.join(".lock"))?;
    // T56-013: a limit, not a wait for ever.
    let started = std::time::Instant::now();
    while let Err(e) = lock.try_lock() {
        match e {
            std::fs::TryLockError::WouldBlock if started.elapsed() < LOCK_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            std::fs::TryLockError::WouldBlock => return Err(KeyFileError::Busy),
            _ => return Err(KeyFileError::Io),
        }
    }
    let file = dir.join(FILE);
    let mut keys = match fs::symlink_metadata(&file) {
        Err(_) => BTreeMap::new(),
        Ok(meta) if meta.file_type().is_symlink() => return Err(KeyFileError::FileIsLink),
        Ok(meta) if !meta.is_file() => return Err(KeyFileError::NotAFile),
        Ok(_) => read(&file).map_err(|_| KeyFileError::Unreadable)?,
    };
    let answer = f(&mut keys);
    clean_stale(&dir);
    if keys.is_empty() {
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(KeyFileError::Io),
        }
        return Ok(answer);
    }
    let tmp = dir.join(format!(
        "{FILE}.{}.{:08x}.tmp",
        std::process::id(),
        random() as u32
    ));
    let written = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|_| KeyFileError::Io)?;
        observe(&tmp);
        out.write_all(&encode(&keys))
            .and_then(|()| out.sync_all())
            .map_err(|_| KeyFileError::Io)?;
        fs::rename(&tmp, &file).map_err(|_| KeyFileError::Io)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written?;
    if let Ok(d) = File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(answer)
}

/// The key folder exists, is a real folder of this user and no one else can write it; created
/// 0700 when missing.
pub(crate) fn folder(dir: &Path) -> Result<(), KeyFileError> {
    if fs::symlink_metadata(dir).is_err() {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent).map_err(|_| KeyFileError::Io)?;
        }
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(KeyFileError::Io),
        }
    }
    let meta = fs::symlink_metadata(dir).map_err(|_| KeyFileError::Io)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(KeyFileError::FolderIsLink);
    }
    if Some(meta.uid()) != current_uid() {
        return Err(KeyFileError::NotOwned);
    }
    if meta.mode() & 0o022 != 0 {
        return Err(KeyFileError::FolderWritable);
    }
    Ok(())
}

/// The file at `file`, checked on the open handle: a regular file of this user, 0600 or
/// stricter, at most 64 KiB, the same file the path names without a link (`[P2]`), this JSON.
fn read(file: &Path) -> Result<BTreeMap<String, Stored>, &'static str> {
    decode(&read_private(file)?)
}

/// The bytes of a private file of this user, with the checks of [`read`] (ST7a: a secret file's
/// too).
pub(crate) fn read_private(file: &Path) -> Result<Vec<u8>, &'static str> {
    let before = fs::symlink_metadata(file).map_err(|_| "it cannot be opened")?;
    if before.file_type().is_symlink() {
        return Err("it is a link");
    }
    // Not opened at all unless a regular file: a FIFO's open blocks until a writer comes (T56-008).
    if !before.is_file() {
        return Err("it is not a regular file");
    }
    // O_NONBLOCK too: a FIFO swapped in after the check still cannot block the open.
    let mut handle = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(file)
        .map_err(|_| "it cannot be opened")?;
    let meta = handle.metadata().map_err(|_| "it cannot be opened")?;
    // The path still names the file that was opened: no link was swapped in between.
    let after = fs::symlink_metadata(file).map_err(|_| "it cannot be opened")?;
    if after.file_type().is_symlink()
        || (meta.dev(), meta.ino()) != (before.dev(), before.ino())
        || (meta.dev(), meta.ino()) != (after.dev(), after.ino())
    {
        return Err("it is a link");
    }
    if !meta.is_file() {
        return Err("it is not a regular file");
    }
    if Some(meta.uid()) != current_uid() {
        return Err("it belongs to another user");
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err("other users can read or write it (run chmod 600 on it)");
    }
    if meta.len() > MAX_BYTES {
        return Err("it is larger than 64 KiB");
    }
    let mut bytes = Vec::new();
    (&mut handle)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "it cannot be read")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("it is larger than 64 KiB");
    }
    Ok(bytes)
}

#[derive(serde::Deserialize)]
struct RawFile {
    v: u64,
    #[serde(default)]
    keys: BTreeMap<String, RawEntry>,
}

#[derive(serde::Deserialize)]
struct RawEntry {
    key: String,
    host: String,
    #[serde(default)]
    saved_at: u64,
}

fn decode(bytes: &[u8]) -> Result<BTreeMap<String, Stored>, &'static str> {
    // serde's message quotes what it could not read: only a fixed reason is ever shown.
    let raw: RawFile = serde_json::from_slice(bytes).map_err(|_| "it is not a key file")?;
    if raw.v > VERSION {
        return Err("it was written by a newer Haecceity");
    }
    if raw.v != VERSION {
        return Err("it is not a key file");
    }
    let mut out = BTreeMap::new();
    for (id, entry) in raw.keys {
        if !valid_id(&id) || check_text(&entry.key).is_err() {
            return Err("it holds an entry that is not a key");
        }
        out.insert(
            id,
            Stored {
                key: Secret(entry.key),
                host: entry.host,
                saved_at: entry.saved_at,
            },
        );
    }
    Ok(out)
}

fn encode(keys: &BTreeMap<String, Stored>) -> Vec<u8> {
    let entries: serde_json::Map<String, serde_json::Value> = keys
        .iter()
        .map(|(id, s)| {
            (
                id.clone(),
                serde_json::json!({ "key": s.key.expose(), "host": s.host, "saved_at": s.saved_at }),
            )
        })
        .collect();
    let mut out = serde_json::to_vec_pretty(&serde_json::json!({ "v": VERSION, "keys": entries }))
        .unwrap_or_default();
    out.push(b'\n');
    out
}

/// Deletes temporary files of crashed saves (older than [`STALE_SECS`]).
fn clean_stale(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(&format!("{FILE}.")) && name.ends_with(".tmp")) {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() > STALE_SECS);
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// `[P2]` The real path of `dir` (or of its nearest existing parent, with the rest appended) is
/// inside one of `project`. One exception, for `hae run` from the home folder: the **default** key
/// folder (`<home>/.local/share/hae/model-keys`, or `secrets` beside it, ST7a) under a project that is the home folder or above
/// it. T56-005: a folder that was moved (`XDG_DATA_HOME`) is never exempt, whatever `HOME` says.
pub(crate) fn in_project(dir: &Path, project: &[&Path]) -> bool {
    let real = real_path(dir);
    let home = std::env::home_dir().map(|h| real_path(&h));
    let default = home
        .as_ref()
        .is_some_and(|h| real.parent() == Some(h.join(".local/share/hae").as_path()));
    project.iter().any(|p| {
        let p = real_path(p);
        real.starts_with(&p) && !(default && home.as_ref().is_some_and(|h| h.starts_with(&p)))
    })
}

/// T56-012: the key folder is where a key is never saved or read: inside the project (`[P2]`), or
/// inside any git work tree (a `.git` in the folder or one above it), whatever `HOME` says.
/// A home folder that is a git repository (dotfiles) is refused too: put the data folder outside it.
// shortcut: only a `.git` entry is looked for; GIT_DIR/core.worktree and a bare `--work-tree` are not seen.
pub(crate) fn refused_place(dir: &Path, project: &[&Path]) -> bool {
    in_project(dir, project)
        || real_path(dir)
            .ancestors()
            .any(|a| fs::symlink_metadata(a.join(".git")).is_ok())
}

pub(crate) fn real_path(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = at.canonicalize() {
            return rest.iter().rev().fold(real, |p, part| p.join(part));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// The real user id of this process without `unsafe` or a new dependency: the owner of a pipe
/// it creates (both macOS and Linux give a pipe its creator's id).
fn current_uid() -> Option<u32> {
    let (reader, _writer) = std::io::pipe().ok()?;
    let file = File::from(std::os::fd::OwnedFd::from(reader));
    file.metadata().ok().map(|m| m.uid())
}

/// Unpredictable enough for a temporary file's name (`create_new` refuses a clash anyway).
pub(crate) fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        for (url, want) in [
            ("https://api.openai.com/v1", Some("https://api.openai.com")),
            (
                "HTTPS://API.OpenAI.com:443/v1",
                Some("https://api.openai.com"),
            ),
            (
                "http://api.example.com:443",
                Some("http://api.example.com:443"),
            ),
            ("http://localhost:11434/v1", Some("http://localhost:11434")),
            ("https://u:p@h.example/x", None),
            ("https://evil.example\\@api.openai.com/v1", None),
            ("https://evil.example%5C@api.openai.com/v1", None),
            ("https://api.openai.com\t/v1", None),
            ("https://evil.example@api.openai.com/v1", None),
            ("http://[::1]:8080/v1", Some("http://[::1]:8080")),
            ("ftp://h", None),
            ("https://", None),
            ("https://h:99999", None),
            ("not a url", None),
        ] {
            assert_eq!(origin(url).as_deref(), want, "{url}");
        }
    }

    #[test]
    fn only_https_or_this_machine_is_secure() {
        assert!(secure("https://api.openai.com"));
        assert!(secure("http://localhost:8080"));
        assert!(secure("http://127.0.0.1:1234"));
        assert!(secure("http://[::1]:1"));
        assert!(!secure("http://gateway.lan"));
        assert!(!secure("http://10.0.0.1:8080"));
        assert!(!secure("http://localhost.evil.example"));
    }

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_766_300_000), "2025-12-21");
        assert_eq!(date(951_782_400), "2000-02-29");
    }

    #[test]
    fn the_data_folder_of_an_environment() {
        let env = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(
            dir_in(&env(&[("HOME", "/h")])),
            Some("/h/.local/share/hae".into())
        );
        assert_eq!(
            dir_in(&env(&[("HOME", "/h"), ("XDG_DATA_HOME", "/x")])),
            Some("/x/hae".into())
        );
        assert_eq!(
            dir_in(&env(&[("HOME", "/h"), ("XDG_DATA_HOME", "rel")])),
            Some("/h/.local/share/hae".into())
        );
        assert_eq!(dir_in(&env(&[])), None);
    }

    #[test]
    fn this_process_has_a_user_id() {
        assert!(current_uid().is_some());
    }
}
