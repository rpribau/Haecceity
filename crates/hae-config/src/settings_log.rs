//! ST1 (docs/design/SETTINGS-UI.md §6.5, `[A8]`, `[A12]`): the log of every change to the
//! person's settings, `<state_dir>/settings-log.jsonl`, the folder 0700 and the file 0600. This
//! module is its one writer. One JSON line per write, oldest first.
//!
//! What it never does: hold a secret's text (a value under a header, an environment, a key is
//! `{"set": true}`, and every string goes through the caller's scrub list), delete or edit a line
//! through any function but [`append`]'s rotation and [`mark_seen`]'s `seen` field, or rotate out
//! a weakening that no terminal surface (`tui`, `serve`) has shown yet (`[A8]` (b)).
//!
//! The types here are the minimal internal ones; the wire types of ST0 (`SettingsLogEntry`,
//! `SettingsLogChange`, `SettingsSurface`, `SettingClass`) mirror them and are built from them by
//! the host. Nothing here is a wire type, so ST1 depends on no contract file.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The newest entries kept (§6.5). A weakening no terminal surface has seen is kept beyond it.
pub const KEEP: usize = 500;

/// The file's name in the state folder.
pub const FILE: &str = "settings-log.jsonl";

/// What a secret value is logged as.
pub fn secret_mark() -> Value {
    serde_json::json!({"set": true})
}

/// The text a scrubbed secret is replaced by inside a logged string.
pub const HIDDEN: &str = "[hidden]";

/// `<state_dir>/settings-log.jsonl`.
pub fn log_file(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE)
}

/// Who made a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    Web,
    Tui,
    Cli,
}

/// Who has shown an entry to the person (`[A8]` (a)): the page's "Keep it" never silences the
/// terminal's line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Viewer {
    Web,
    Tui,
    Serve,
}

/// The class a change was written under. A `never` change is never written, so never logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Direct,
    Confirmed,
}

/// One key of an entry. `old` and `new` are `null` for "the file held none".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogChange {
    /// The text shown (`forge."git.example.com".allow_private` or the dotted form).
    pub key: String,
    /// The segments (`[A1]`), as the writer takes them.
    pub path: Vec<String>,
    pub old: Value,
    pub new: Value,
    /// A value was a secret (`{"set": true}`) or a secret was scrubbed out of it: the logged value
    /// is not the one written, so the entry cannot be undone (`[A12]`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// One line of the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub at_ms: u64,
    pub surface: Surface,
    pub class: Class,
    #[serde(default)]
    pub weakening: bool,
    pub changes: Vec<LogChange>,
    #[serde(default)]
    pub undoes: Option<u64>,
    /// The surfaces that showed this entry and were told "Keep it" (`settings/seen`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<Viewer>,
}

impl Entry {
    /// A weakening that `viewer` has not shown yet (§6.5 "Since you last looked").
    pub fn unseen_by(&self, viewer: Viewer) -> bool {
        self.weakening && !self.seen.contains(&viewer)
    }

    /// Kept beyond [`KEEP`]: a weakening no terminal surface has shown (`[A8]` (b)).
    fn pinned(&self) -> bool {
        self.weakening
            && !self
                .seen
                .iter()
                .any(|v| matches!(v, Viewer::Tui | Viewer::Serve))
    }

    /// The changes an undo writes: each key back to its old value (`None`: removed), and the
    /// value each key must still hold (`None`: absent) for the undo to be allowed. `None` when
    /// the entry cannot be undone: a value was a secret or was scrubbed (`[A12]`).
    ///
    /// These values come from a file a command may have changed where the isolation is not on:
    /// the caller checks them exactly as a new `settings/set` (R11: the kind, the `{env:`/`{file:`
    /// rule of ST-A, the class, the direction).
    pub fn undo(&self) -> Option<Vec<Undo>> {
        if self.changes.iter().any(|c| c.hidden) {
            return None;
        }
        let some = |v: &Value| (!v.is_null()).then(|| v.clone());
        Some(
            self.changes
                .iter()
                .map(|c| Undo {
                    path: c.path.clone(),
                    put: some(&c.old),
                    holds: some(&c.new),
                })
                .collect(),
        )
    }
}

/// One key of [`Entry::undo`].
#[derive(Debug, Clone, PartialEq)]
pub struct Undo {
    pub path: Vec<String>,
    /// The value to write back; `None` removes the key.
    pub put: Option<Value>,
    /// What the file must hold there now; else "This changed again since".
    pub holds: Option<Value>,
}

/// One change as a writer reports it, before redaction.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub path: Vec<String>,
    pub old: Option<Value>,
    pub new: Option<Value>,
}

/// An entry to append, before its id and time.
#[derive(Debug, Clone, PartialEq)]
pub struct NewEntry {
    pub surface: Surface,
    pub class: Class,
    pub weakening: bool,
    pub changes: Vec<Written>,
    pub undoes: Option<u64>,
}

/// Why the log was not read or written. Never holds a line's text.
#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error("{0} is a symbolic link or not a regular file; the settings log is not written")]
    NotAFile(PathBuf),
    #[error("{0} can be written by other users; the settings log is not written")]
    Loose(PathBuf),
    #[error("cannot write {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Appends `entry` under the folder's lock and returns its id (one more than the newest). Every
/// value is redacted ([`redact`]) with `secrets`, the caller's list of values never to keep (the
/// `/config` scrub's list, `hae_core::commands::config::secrets_of`). Keeps the newest [`KEEP`]
/// and every pinned weakening.
pub fn append(state_dir: &Path, entry: NewEntry, secrets: &[String]) -> Result<u64, LogError> {
    append_at(state_dir, entry, secrets, now_ms())
}

fn append_at(
    state_dir: &Path,
    entry: NewEntry,
    secrets: &[String],
    at_ms: u64,
) -> Result<u64, LogError> {
    let _lock = lock(state_dir)?;
    let mut entries = read_unlocked(state_dir)?;
    let id = entries.last().map_or(1, |e| e.id + 1);
    let changes = entry
        .changes
        .into_iter()
        .map(|w| {
            let (old, hid_old) = redact(&w.path, w.old.as_ref(), secrets);
            let (new, hid_new) = redact(&w.path, w.new.as_ref(), secrets);
            LogChange {
                key: w.path.join("."),
                path: w.path,
                old,
                new,
                hidden: hid_old || hid_new,
            }
        })
        .collect();
    entries.push(Entry {
        id,
        at_ms,
        surface: entry.surface,
        class: entry.class,
        weakening: entry.weakening,
        changes,
        undoes: entry.undoes,
        seen: Vec::new(),
    });
    rotate(&mut entries);
    write_unlocked(state_dir, &entries)?;
    Ok(id)
}

/// Every entry, oldest first. A missing file is empty; a line that does not parse is skipped
/// (the file is outside the page's reach, not outside a command's where the isolation is off).
pub fn read(state_dir: &Path) -> Result<Vec<Entry>, LogError> {
    read_unlocked(state_dir)
}

/// The newest `n`, newest first (Recent changes).
pub fn recent(state_dir: &Path, n: usize) -> Result<Vec<Entry>, LogError> {
    Ok(read(state_dir)?.into_iter().rev().take(n).collect())
}

/// Records that `viewer` showed `ids` and the person kept them (`settings/seen`). Changes no
/// other field; ids not in the log are ignored.
pub fn mark_seen(state_dir: &Path, ids: &[u64], viewer: Viewer) -> Result<(), LogError> {
    let _lock = lock(state_dir)?;
    let mut entries = read_unlocked(state_dir)?;
    let mut changed = false;
    for entry in entries.iter_mut().filter(|e| ids.contains(&e.id)) {
        if !entry.seen.contains(&viewer) {
            entry.seen.push(viewer);
            changed = true;
        }
    }
    if changed {
        rotate(&mut entries);
        write_unlocked(state_dir, &entries)?;
    }
    Ok(())
}

/// Every pinned weakening, and the newest [`KEEP`] of the others (a pinned one is not counted in
/// the 500, `[A8]` (b)), in their order.
fn rotate(entries: &mut Vec<Entry>) {
    let mut others = entries.iter().filter(|e| !e.pinned()).count();
    entries.retain(|e| {
        if e.pinned() {
            return true;
        }
        others -= 1;
        others < KEEP
    });
}

/// A path at or under a secret's place in the schema: `headers` (a provider's, a server's),
/// `environment` (a server's), `env` (a language server's), `api_key` (a provider's). A name
/// test (`mcp_write::secretish`) is not used: it matches `max_tokens_per_turn`, `keybinds` and
/// `allow_private`. A secret elsewhere (a URL's user info) is caught only by the caller's list.
pub fn secret_path<S: AsRef<str>>(path: &[S]) -> bool {
    path.iter()
        .any(|s| matches!(s.as_ref(), "headers" | "environment" | "env" | "api_key"))
}

/// The value as logged, and whether it differs from the one given: `{"set": true}` at a secret's
/// place ([`secret_path`], at any depth of an object), every `secrets` value inside a string
/// replaced by [`HIDDEN`]. `None` is `null`.
pub fn redact<S: AsRef<str>>(
    path: &[S],
    value: Option<&Value>,
    secrets: &[String],
) -> (Value, bool) {
    let path: Vec<String> = path.iter().map(|s| s.as_ref().to_owned()).collect();
    match value {
        None => (Value::Null, false),
        Some(v) => {
            let mut hidden = false;
            let out = redact_at(&path, v, secrets, &mut hidden);
            (out, hidden)
        }
    }
}

/// `scheme://host[:port]`, and `/…` when the address had more (a path or a query can carry a
/// token, S1's rule for servers).
pub fn url_shown(s: &str) -> String {
    let Some((url, origin, host_only)) = url_parts(s) else {
        return "…".into();
    };
    let rest = &url[url::Position::BeforePath..];
    // T85-002: an `@` further on may be a password with `/` or `#` in it typed unencoded, whose
    // digits then read as a port: the host is shown, the port is not.
    if rest.contains('@') {
        return format!("{host_only}/…");
    }
    let more = if rest.is_empty() || rest == "/" {
        ""
    } else {
        "/…"
    };
    format!("{origin}{more}")
}

/// T81-005: the address as the parser that later connects reads it, never split by hand: the URL,
/// `scheme://host[:port]` and `scheme://host`. `None`: no host.
fn url_parts(s: &str) -> Option<(url::Url, String, String)> {
    let url = url::Url::parse(s).ok()?;
    let host = url.host_str().filter(|h| !h.is_empty())?;
    let host_only = format!("{}://{host}", url.scheme());
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    let origin = format!("{host_only}{port}");
    Some((url, origin, host_only))
}

/// T81-009: [`url_shown`] with the path kept, and whether a query or a fragment was left out.
/// Only for the confirmation of an address its own connection has just sent.
pub fn url_with_path(s: &str) -> (String, bool) {
    let Some((url, origin, _)) = url_parts(s) else {
        return ("…".into(), false);
    };
    let path = if url.path() == "/" { "" } else { url.path() };
    let more = url.query().is_some() || url.fragment().is_some();
    (format!("{origin}{path}"), more)
}

/// T68-002: a value under such a key is an address: shown and logged as its origin; user info,
/// path and query go.
pub fn address_key(key: &str) -> bool {
    key.ends_with("url") || key.ends_with("repository")
}

fn redact_at(path: &[String], value: &Value, secrets: &[String], hidden: &mut bool) -> Value {
    if secret_path(path) {
        *hidden = true;
        return secret_mark();
    }
    match value {
        Value::String(s) => {
            let mut out = s.clone();
            // A login inside an address, under any name (a proxy's): hidden whole, so no page
            // writes a cut address back over it.
            if url::Url::parse(&out)
                .is_ok_and(|u| !u.username().is_empty() || u.password().is_some())
                && !path.last().is_some_and(|k| address_key(k))
            {
                *hidden = true;
                out = HIDDEN.to_owned();
            }
            if path.last().is_some_and(|k| address_key(k)) {
                let shown = url_shown(&out);
                if shown != out {
                    *hidden = true;
                    out = shown;
                }
            }
            for secret in secrets.iter().filter(|s| !s.is_empty()) {
                if out.contains(secret.as_str()) {
                    out = out.replace(secret.as_str(), HIDDEN);
                    *hidden = true;
                }
            }
            Value::String(out)
        }
        Value::Array(a) => {
            let mut out: Vec<Value> = (a.iter())
                .map(|v| redact_at(path, v, secrets, hidden))
                .collect();
            // T81-006: what the server list's rule calls a secret of a program's words.
            if path.last().is_some_and(|k| k == "command") {
                let words: Vec<&str> = a.iter().map(|v| v.as_str().unwrap_or("")).collect();
                for (at, _, shown) in crate::mcp_write::secret_words(&words) {
                    *hidden = true;
                    out[at] = Value::String(shown);
                }
            }
            Value::Array(out)
        }
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| {
                let mut inner = path.to_vec();
                inner.push(k.clone());
                (k.clone(), redact_at(&inner, v, secrets, hidden))
            })
            .collect(),
        other => other.clone(),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> LogError + '_ {
    move |source| LogError::Io {
        path: path.to_owned(),
        source,
    }
}

/// The state folder's lock, created 0700 when absent.
fn lock(state_dir: &Path) -> Result<std::fs::File, LogError> {
    if state_dir.symlink_metadata().is_err() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(state_dir).map_err(io(state_dir))?;
    }
    crate::mcp_write::lock(state_dir).map_err(io(state_dir))
}

/// Refuses a link, a non-file, a loose file. `None`: no log yet.
fn checked(path: &Path) -> Result<Option<std::fs::Metadata>, LogError> {
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => Err(LogError::NotAFile(path.to_owned())),
        Ok(meta) if crate::write::loose(&meta) => Err(LogError::Loose(path.to_owned())),
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(path)(e)),
    }
}

fn read_unlocked(state_dir: &Path) -> Result<Vec<Entry>, LogError> {
    let path = log_file(state_dir);
    if checked(&path)?.is_none() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(io(&path))?;
    let mut entries: Vec<Entry> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    // Ids only grow: a line planted with a lower id than the one before it is dropped.
    let mut last = 0;
    entries.retain(|e| {
        let keep = e.id > last;
        last = last.max(e.id);
        keep
    });
    Ok(entries)
}

fn write_unlocked(state_dir: &Path, entries: &[Entry]) -> Result<(), LogError> {
    let path = log_file(state_dir);
    checked(&path)?;
    let mut text = String::new();
    for entry in entries {
        text.push_str(&serde_json::to_string(entry).expect("an entry serialises"));
        text.push('\n');
    }
    let tmp = state_dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(&path)(e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn path(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| (*s).to_owned()).collect()
    }

    fn entry(p: &[&str], old: Option<Value>, new: Option<Value>, weakening: bool) -> NewEntry {
        NewEntry {
            surface: Surface::Web,
            class: if weakening {
                Class::Confirmed
            } else {
                Class::Direct
            },
            weakening,
            changes: vec![Written {
                path: path(p),
                old,
                new,
            }],
            undoes: None,
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_log_is_private_and_ids_grow() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state/hae");
        let a = append(
            &state,
            entry(&["model"], None, Some(json!("a/b")), false),
            &[],
        )
        .unwrap();
        let b = append(
            &state,
            entry(&["model"], Some(json!("a/b")), None, false),
            &[],
        )
        .unwrap();
        assert_eq!((a, b), (1, 2));
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&state), 0o700);
        assert_eq!(mode(&log_file(&state)), 0o600);
        let all = read(&state).unwrap();
        assert_eq!(all[1].changes[0].old, json!("a/b"));
        assert_eq!(all[1].changes[0].new, Value::Null);
        assert_eq!(recent(&state, 1).unwrap()[0].id, 2);
        // Only the log is left in the folder.
        let names: Vec<_> = std::fs::read_dir(&state)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names, [FILE]);
    }

    #[test]
    fn the_log_never_holds_a_planted_secret() {
        let tmp = tempfile::tempdir().unwrap();
        let secret = "sk-planted-0123456789abcdef".to_owned();
        let changes = vec![
            Written {
                path: path(&["mcp", "docs", "headers"]),
                old: None,
                new: Some(json!({"Authorization": format!("Bearer {secret}")})),
            },
            Written {
                path: path(&["mcp", "docs"]),
                old: None,
                new: Some(json!({"type": "local", "command": ["x"],
                    "environment": {"TOKEN": secret}})),
            },
            Written {
                path: path(&["providers", "p", "api_key"]),
                old: Some(json!(secret)),
                new: None,
            },
            Written {
                // A value with no secret's name holds it: the caller's scrub list catches it.
                path: path(&["hooks", "fmt", "command"]),
                old: None,
                new: Some(json!(format!("curl -d {secret} x"))),
            },
        ];
        let id = append(
            tmp.path(),
            NewEntry {
                surface: Surface::Web,
                class: Class::Confirmed,
                weakening: true,
                changes,
                undoes: None,
            },
            std::slice::from_ref(&secret),
        )
        .unwrap();
        let text = std::fs::read_to_string(log_file(tmp.path())).unwrap();
        assert!(!text.contains(&secret), "{text}");
        let all = read(tmp.path()).unwrap();
        let e = &all[0];
        assert_eq!(e.id, id);
        assert_eq!(e.changes[0].new, secret_mark());
        assert_eq!(e.changes[1].new["environment"], secret_mark());
        assert_eq!(e.changes[1].new["command"], json!(["x"]));
        assert_eq!(e.changes[2].old, secret_mark());
        assert_eq!(e.changes[3].new, json!("curl -d [hidden] x"));
        assert!(e.changes.iter().all(|c| c.hidden));
        // `[A12]`: a value the log does not hold whole cannot be put back.
        assert_eq!(e.undo(), None);
    }

    #[test]
    fn the_log_keeps_the_newest_500() {
        let tmp = tempfile::tempdir().unwrap();
        // A weakening first, then more than 500 harmless saves (`[A8]` (b)).
        append(
            tmp.path(),
            entry(&["hooks", "x", "command"], None, Some(json!("x")), true),
            &[],
        )
        .unwrap();
        for i in 0..(KEEP as u64 + 20) {
            append(
                tmp.path(),
                entry(
                    &["compaction", "auto"],
                    None,
                    Some(json!(i % 2 == 0)),
                    false,
                ),
                &[],
            )
            .unwrap();
        }
        let all = read(tmp.path()).unwrap();
        assert_eq!(all.len(), KEEP + 1);
        assert_eq!(all[0].id, 1, "the weakening is never rotated out");
        assert!(all[0].weakening);
        assert_eq!(all.last().unwrap().id, KEEP as u64 + 21);
        assert_eq!(all[1].id, 22);

        // The page's "Keep it" does not unpin it; a terminal's does, and it then rotates out.
        mark_seen(tmp.path(), &[1], Viewer::Web).unwrap();
        let all = read(tmp.path()).unwrap();
        assert_eq!(all[0].id, 1);
        assert!(all[0].unseen_by(Viewer::Tui) && !all[0].unseen_by(Viewer::Web));
        mark_seen(tmp.path(), &[1], Viewer::Serve).unwrap();
        let all = read(tmp.path()).unwrap();
        assert_eq!(all.len(), KEEP);
        assert_eq!(all[0].id, 22);
    }

    #[test]
    fn mark_seen_changes_only_seen_and_ignores_unknown_ids() {
        let tmp = tempfile::tempdir().unwrap();
        append(
            tmp.path(),
            entry(&["isolation", "children"], None, Some(json!("on")), true),
            &[],
        )
        .unwrap();
        let before = read(tmp.path()).unwrap();
        mark_seen(tmp.path(), &[7, 1], Viewer::Tui).unwrap();
        mark_seen(tmp.path(), &[1], Viewer::Tui).unwrap();
        let mut after = read(tmp.path()).unwrap();
        assert_eq!(after[0].seen, [Viewer::Tui]);
        after[0].seen.clear();
        assert_eq!(after, before);
    }

    #[test]
    fn undo_gives_the_old_values_and_what_must_still_hold() {
        let e = Entry {
            id: 3,
            at_ms: 0,
            surface: Surface::Tui,
            class: Class::Direct,
            weakening: false,
            changes: vec![
                LogChange {
                    key: "model".into(),
                    path: path(&["model"]),
                    old: json!("a/b"),
                    new: json!("c/d"),
                    hidden: false,
                },
                LogChange {
                    key: "lsp.enabled".into(),
                    path: path(&["lsp", "enabled"]),
                    old: Value::Null,
                    new: json!(true),
                    hidden: false,
                },
            ],
            undoes: None,
            seen: Vec::new(),
        };
        assert_eq!(
            e.undo().unwrap(),
            [
                Undo {
                    path: path(&["model"]),
                    put: Some(json!("a/b")),
                    holds: Some(json!("c/d")),
                },
                Undo {
                    path: path(&["lsp", "enabled"]),
                    put: None,
                    holds: Some(json!(true)),
                },
            ]
        );
    }

    #[test]
    fn a_planted_or_broken_line_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        append(
            tmp.path(),
            entry(&["model"], None, Some(json!("a")), false),
            &[],
        )
        .unwrap();
        let file = log_file(tmp.path());
        let mut text = std::fs::read_to_string(&file).unwrap();
        text.push_str("not json\n");
        // An id that does not grow (a line planted to shadow an earlier one).
        let first = format!("{}\n", text.lines().next().unwrap());
        text.push_str(&first);
        std::fs::write(&file, text).unwrap();
        let all = read(tmp.path()).unwrap();
        assert_eq!(all.len(), 1);
        let id = append(
            tmp.path(),
            entry(&["model"], None, Some(json!("b")), false),
            &[],
        )
        .unwrap();
        assert_eq!(id, 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_or_loose_log_is_not_written() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("elsewhere");
        std::fs::write(&target, "").unwrap();
        let state = tmp.path().join("state");
        std::fs::create_dir(&state).unwrap();
        std::os::unix::fs::symlink(&target, log_file(&state)).unwrap();
        let e = || entry(&["model"], None, Some(json!("a")), false);
        assert!(matches!(
            append(&state, e(), &[]),
            Err(LogError::NotAFile(_))
        ));
        assert_eq!(std::fs::read(&target).unwrap(), b"");
        std::fs::remove_file(log_file(&state)).unwrap();
        append(&state, e(), &[]).unwrap();
        std::fs::set_permissions(log_file(&state), std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(matches!(append(&state, e(), &[]), Err(LogError::Loose(_))));
    }

    #[test]
    fn secret_paths() {
        for p in [
            &["mcp", "x", "headers"][..],
            &["mcp", "x", "environment", "A"],
            &["lsp", "servers", "r", "env"],
            &["provider", "api_key"],
        ] {
            assert!(secret_path(p), "{p:?}");
        }
        for p in [
            &["model"][..],
            &["mcp", "x", "url"],
            &["hooks", "f", "command"],
            &["forge", "h", "token_env"],
            &["forge", "h", "allow_private"],
            &["knowledge", "model", "max_tokens_per_turn"],
            &["tui", "keybinds"],
        ] {
            assert!(!secret_path(p), "{p:?}");
        }
    }
}
