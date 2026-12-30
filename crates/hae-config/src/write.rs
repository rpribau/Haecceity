//! S2 (docs/design/UI-DESIGN-2.md §5.3.5): set one key in your own config file, editing its
//! JSONC text in place so comments, key order and formatting stay. Only the file this module
//! names in the user folder is ever written; which keys may be set is decided by the caller
//! (`hae_core`'s `/config set`, a closed allowlist). The write is atomic (a temporary
//! file renamed over the old one); a failed write leaves the file as it was.

use std::io::Write;
use std::path::{Path, PathBuf};

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstInputValue, CstRootNode};
use serde_json::Value;

/// Why a key was not written. The text never holds the file's content.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("{0} is a symbolic link; edit it yourself")]
    Symlink(PathBuf),
    #[error("{0} is not a regular file")]
    NotAFile(PathBuf),
    #[error("{0} can be written by other users; fix its permissions (chmod go-w) first")]
    Loose(PathBuf),
    #[error("{path} does not parse as JSONC ({message}); fix it first")]
    Parse { path: PathBuf, message: String },
    #[error("{path}: {at} is not an object; edit it yourself")]
    NotAnObject { path: PathBuf, at: String },
    #[error(
        "{0}: the value names a file or a variable ({{file:…}} or {{env:…}}), which would be read in \
         its place; it is not written"
    )]
    Reference(String),
    /// ST1: the file holds another value at `key` than the one the change was made against (a
    /// hand edit since the read). Nothing was written.
    #[error("{key} was changed in the file since it was read")]
    Stale { key: String },
    #[error("cannot write {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Your config file in `dir`: `hae.jsonc` when it exists (the loader applies it last),
/// else an existing `hae.json`, else a new `hae.jsonc`.
pub fn user_file(dir: &Path) -> PathBuf {
    let jsonc = dir.join("hae.jsonc");
    let json = dir.join("hae.json");
    if jsonc.symlink_metadata().is_err() && json.symlink_metadata().is_ok() {
        json
    } else {
        jsonc
    }
}

/// Sets `key` (its dotted path, as segments) to `value` in the JSONC file `path`, creating the
/// file (mode 0600, and its folder) when absent. Returns the value the file held there before.
/// Refuses a symbolic link, anything but a regular file, and a file other users may write.
/// T67-001 (SETTINGS-UI.md `[A2]`): a value written here is literal, so one that
/// [`names_a_reference`] is refused before the file or its folder is touched, for every key and
/// every caller.
/// ST1 (`[A19]`): the read, the edit and the rename hold the folder's lock ([`lock`]), so
/// `/config set`, the Team place and `hae setup` cannot interleave with [`apply`].
pub fn set_key(path: &Path, key: &[&str], value: &Value) -> Result<Option<Value>, WriteError> {
    if names_a_reference(value) {
        return Err(WriteError::Reference(key.join(".")));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let _lock = locked(dir)?;
    let file = read_checked(path)?;
    let (text, old) = edit(&file.text, key, value).map_err(|e| e.at(path))?;
    write_atomic(path, &text, file.mode)?;
    Ok(old)
}

/// One change of [`apply`]. The key is named by its segments (`[A1]`: a forge host or a model
/// id holds dots, so a dotted string cannot name it).
///
/// ST-A, T67-001 (`[A2]` and R12): [`apply`] refuses a `value` holding `{env:` or `{file:`
/// ([`names_a_reference`]) before any file is touched, so `settings/set`, `settings/undo` (the
/// values of [`crate::settings_log::Entry::undo`]) and `/config set` cannot write one. The one
/// reference the product writes, the host's own for a secret (ST7a), has its own path
/// ([`apply_secret`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub path: Vec<String>,
    /// `None` removes the key from the person's files: back to the default (D6).
    pub value: Option<Value>,
    /// The [`Snapshot::h`] of the key the change was made against; [`apply`] refuses the whole
    /// set when the file holds another value there now (`Stale`). `None` is not checked: a
    /// typed line of the terminal, which shows no value first. The page always sends one.
    pub h: Option<String>,
}

impl Change {
    pub fn set(path: &[&str], value: Value) -> Self {
        Self {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            value: Some(value),
            h: None,
        }
    }

    pub fn unset(path: &[&str]) -> Self {
        Self {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            value: None,
            h: None,
        }
    }

    /// The same change, checked against `h`.
    pub fn against(mut self, h: impl Into<String>) -> Self {
        self.h = Some(h.into());
        self
    }
}

/// What [`apply`] wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The value the person's files held at each change's key before, in the order of the
    /// changes (`None`: none).
    pub old: Vec<Option<Value>>,
    /// The [`Snapshot::rev`] after the write.
    pub rev: String,
}

/// The person's own settings files in a folder as they are now: `hae.json` then `hae.jsonc`
/// (the loader's order, the second wins), merged.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// A hash of both files' bytes: changes when either does, comments included.
    pub rev: String,
    /// Both files merged as the loader merges them, before `{env:}` and `{file:}`.
    pub value: Value,
}

impl Snapshot {
    /// What the person's files hold at `path`.
    pub fn get<S: AsRef<str>>(&self, path: &[S]) -> Option<&Value> {
        path.iter()
            .try_fold(&self.value, |v, s| v.as_object()?.get(s.as_ref()))
    }

    /// A short hash of the value the person's files hold at `path`, `absent` when none. A hand
    /// edit of another key leaves it; a hand edit of this one changes it.
    pub fn h<S: AsRef<str>>(&self, path: &[S]) -> String {
        h(self.get(path))
    }
}

/// [`Snapshot::h`] of a value.
pub fn h(value: Option<&Value>) -> String {
    use sha2::Digest;
    match value {
        None => ABSENT.to_owned(),
        Some(v) => short(&sha2::Sha256::digest(v.to_string().as_bytes())),
    }
}

/// The `h` of a key no file holds.
pub const ABSENT: &str = "absent";

fn short(digest: &[u8]) -> String {
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The two names of the person's settings file in a folder, in the loader's order.
const NAMES: [&str; 2] = ["hae.json", "hae.jsonc"];

/// Reads the person's settings files in `dir` (no lock: a write is a rename). Refuses as
/// [`apply`] would: a link, a non-file, a loose file, a file that does not parse or is not an
/// object.
pub fn snapshot(dir: &Path) -> Result<Snapshot, WriteError> {
    Ok(read_all(dir)?.1)
}

/// Several changes to the person's settings files in `dir`, all or nothing (ST1,
/// SETTINGS-UI §7.2): under the folder's lock, every file is checked, every `h` compared, every
/// edit made on the parsed text, the result parsed back and compared with what was asked; then
/// each changed file is written to a temporary file and renamed over the old one. A `Set` goes to
/// [`user_file`]; an `Unset` removes the key from both `hae.json` and `hae.jsonc` when both hold
/// it (else `hae.json` would still set it). Comments, key order, trailing commas and unknown keys
/// are kept; an `Unset` takes the property and its own comment on the same line, and leaves the
/// parent object, even empty. On any refusal no file is touched.
pub fn apply(dir: &Path, changes: &[Change]) -> Result<Applied, WriteError> {
    if let Some(change) = (changes.iter()).find(|c| c.value.as_ref().is_some_and(names_a_reference))
    {
        return Err(WriteError::Reference(change.path.join(".")));
    }
    apply_checked(dir, changes)
}

/// ST7a: [`apply`] of the one reference the product writes: the text the host composed around a
/// secret file's path (`crate::secrets::reference`), at one name of a server's headers or
/// variables. Anything else is refused as [`apply`] does.
pub fn apply_secret(dir: &Path, change: &Change) -> Result<Applied, WriteError> {
    let place = matches!(change.path.as_slice(),
        [mcp, _, map, _] if mcp == "mcp" && (map == "headers" || map == "environment"));
    let ours = match &change.value {
        Some(Value::String(text)) => crate::secrets::holds_reference(text),
        other => other.is_none(),
    };
    if !(place && ours) {
        return Err(WriteError::Reference(change.path.join(".")));
    }
    apply_checked(dir, std::slice::from_ref(change))
}

fn apply_checked(dir: &Path, changes: &[Change]) -> Result<Applied, WriteError> {
    let _lock = locked(dir)?;
    let (mut files, before) = read_all(dir)?;
    for change in changes {
        if let Some(expected) = &change.h
            && *expected != before.h(&change.path)
        {
            return Err(WriteError::Stale {
                key: change.path.join("."),
            });
        }
    }
    let primary = user_file(dir);
    let mut expected = before.value.clone();
    let mut old = Vec::with_capacity(changes.len());
    for change in changes {
        old.push(before.get(&change.path).cloned());
        let key: Vec<&str> = change.path.iter().map(String::as_str).collect();
        if key.is_empty() {
            return Err(WriteError::NotAnObject {
                path: primary.clone(),
                at: "the file".to_owned(),
            });
        }
        match &change.value {
            Some(value) => {
                let file = files.get_mut(&primary);
                let (text, _) = edit(&file.text, &key, value).map_err(|e| e.at(&primary))?;
                file.text = text;
                file.changed = true;
                put(&mut expected, &key, value.clone());
            }
            None => {
                for file in &mut files.0 {
                    let source = file.text.clone();
                    if let Some(text) = remove(&source, &key).map_err(|e| e.at(&file.path))? {
                        file.text = text;
                        file.changed = true;
                    }
                }
                take(&mut expected, &key);
            }
        }
    }
    // The files parse back to exactly what was asked, every other key included.
    let after = files.reparse()?;
    if after.value != expected {
        return Err(WriteError::Parse {
            path: primary,
            message: "the edit did not give the values asked for".to_owned(),
        });
    }
    for file in files.0.iter().filter(|f| f.changed) {
        write_atomic(&file.path, &file.text, file.mode)?;
    }
    Ok(Applied {
        old,
        rev: after.rev,
    })
}

/// The folder's lock, as [`crate::mcp_write::lock`] takes it: one lock for the settings file and
/// the server list of a folder. The folder is created (0700) when absent.
pub(crate) fn locked(dir: &Path) -> Result<std::fs::File, WriteError> {
    if dir.symlink_metadata().is_err() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(dir).map_err(|source| WriteError::Io {
            path: dir.to_owned(),
            source,
        })?;
    }
    crate::mcp_write::lock(dir).map_err(|source| WriteError::Io {
        path: dir.to_owned(),
        source,
    })
}

/// One of the person's settings files, read and checked.
struct File {
    path: PathBuf,
    /// Empty when the file does not exist.
    text: String,
    exists: bool,
    mode: u32,
    changed: bool,
}

/// Refuses a link, a non-file and a loose file; an absent file is empty.
fn read_checked(path: &Path) -> Result<File, WriteError> {
    let io = |source| WriteError::Io {
        path: path.to_owned(),
        source,
    };
    let meta = match path.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(WriteError::Symlink(path.to_owned()));
        }
        Ok(meta) if !meta.is_file() => return Err(WriteError::NotAFile(path.to_owned())),
        Ok(meta) if loose(&meta) => return Err(WriteError::Loose(path.to_owned())),
        Ok(meta) => Some(meta),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(e)),
    };
    let text = match meta {
        Some(_) => std::fs::read_to_string(path).map_err(io)?,
        None => String::new(),
    };
    Ok(File {
        path: path.to_owned(),
        text,
        exists: meta.is_some(),
        mode: meta.as_ref().map_or(0o600, file_mode),
        changed: false,
    })
}

/// Both names in a folder, in the loader's order, absent ones included (empty).
struct Files(Vec<File>);

fn read_all(dir: &Path) -> Result<(Files, Snapshot), WriteError> {
    let files = Files(
        NAMES
            .iter()
            .map(|name| read_checked(&dir.join(name)))
            .collect::<Result<_, _>>()?,
    );
    let snapshot = files.reparse()?;
    Ok((files, snapshot))
}

impl Files {
    fn get_mut(&mut self, path: &Path) -> &mut File {
        (self.0.iter_mut().find(|f| f.path == path)).expect("user_file is one of NAMES")
    }

    /// The texts as they stand: parsed, checked to be objects, merged, hashed.
    fn reparse(&self) -> Result<Snapshot, WriteError> {
        use sha2::Digest;
        let mut hasher = sha2::Sha256::new();
        let mut value = Value::Object(Default::default());
        for file in &self.0 {
            let name = file.path.file_name().map(|n| n.to_string_lossy());
            hasher.update(format!("{}\0", name.unwrap_or_default()).as_bytes());
            if !file.exists && !file.changed {
                hasher.update(b"absent\0");
                continue;
            }
            hasher.update(file.text.as_bytes());
            hasher.update(b"\0");
            if file.text.trim().is_empty() {
                continue;
            }
            let parsed =
                crate::parse_jsonc(&file.text, &file.path).map_err(|e| WriteError::Parse {
                    path: file.path.clone(),
                    message: parse_message(&e),
                })?;
            if !parsed.is_object() {
                return Err(WriteError::NotAnObject {
                    path: file.path.clone(),
                    at: "the file".to_owned(),
                });
            }
            crate::merge_values(&mut value, parsed);
        }
        Ok(Snapshot {
            rev: short(&hasher.finalize()),
            value,
        })
    }
}

/// The parser's message without the path the error repeats.
fn parse_message(e: &crate::ConfigError) -> String {
    match e {
        crate::ConfigError::Parse { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// `text` written to a fresh temporary file beside `path` (mode `mode`), synced, renamed over it.
/// Callers hold the folder's lock.
pub(crate) fn write_atomic(path: &Path, text: &str, mode: u32) -> Result<(), WriteError> {
    let io = |source| WriteError::Io {
        path: path.to_owned(),
        source,
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config"),
        std::process::id()
    ));
    // Under the lock no other writer uses this name; a leftover (or a planted link) goes, and
    // `create_new` never follows a link.
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
        let mut file = options.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(e));
    }
    Ok(())
}

/// `value` set at `key` in a parsed value, objects created on the way (the expected result).
fn put(root: &mut Value, key: &[&str], value: Value) {
    let Some((last, parents)) = key.split_last() else {
        return;
    };
    let mut at = root;
    for segment in parents {
        if !at.is_object() {
            *at = Value::Object(Default::default());
        }
        at = at
            .as_object_mut()
            .expect("an object")
            .entry(*segment)
            .or_insert_with(|| Value::Object(Default::default()));
    }
    if let Some(object) = at.as_object_mut() {
        object.insert((*last).to_owned(), value);
    }
}

/// `key` removed from a parsed value; the parents stay.
fn take(root: &mut Value, key: &[&str]) {
    let Some((last, parents)) = key.split_last() else {
        return;
    };
    let parent = parents
        .iter()
        .try_fold(root, |v, s| v.as_object_mut()?.get_mut(*s));
    if let Some(object) = parent.and_then(Value::as_object_mut) {
        object.remove(*last);
    }
}

/// Whether any string in `value` (an object's names too) holds `{env:` or `{file:`: the loader
/// would replace it by a variable or a file's content (`load.rs` `substitute`).
pub fn names_a_reference(value: &Value) -> bool {
    let named = |s: &str| s.contains("{env:") || s.contains("{file:");
    match value {
        Value::String(s) => named(s),
        Value::Array(items) => items.iter().any(names_a_reference),
        Value::Object(map) => map.iter().any(|(k, v)| named(k) || names_a_reference(v)),
        _ => false,
    }
}

#[derive(Debug)]
enum Edit {
    Parse(String),
    NotAnObject(String),
}

impl Edit {
    fn at(self, path: &Path) -> WriteError {
        match self {
            Edit::Parse(message) => WriteError::Parse {
                path: path.to_owned(),
                message,
            },
            Edit::NotAnObject(at) => WriteError::NotAnObject {
                path: path.to_owned(),
                at,
            },
        }
    }
}

/// The text with `key` removed, or `None` when the text holds no such key. The property goes
/// with its own comment on the same line (the CST removes them together); the parent stays.
fn remove(text: &str, key: &[&str]) -> Result<Option<String>, Edit> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let root = CstRootNode::parse(text, &ParseOptions::default())
        .map_err(|e| Edit::Parse(e.to_string()))?;
    let Some((last, parents)) = key.split_last() else {
        return Ok(None);
    };
    let Some(mut object) = root.object_value() else {
        return Err(Edit::NotAnObject("the file".to_owned()));
    };
    for segment in parents {
        match object.object_value(segment) {
            Some(inner) => object = inner,
            None => return Ok(None),
        }
    }
    let Some(prop) = object.get(last) else {
        return Ok(None);
    };
    prop.remove();
    Ok(Some(root.to_string()))
}

/// The text with `key` set to `value`, and the old value there. Pure, for the tests.
fn edit(text: &str, key: &[&str], value: &Value) -> Result<(String, Option<Value>), Edit> {
    let source = if text.trim().is_empty() { "{}\n" } else { text };
    let root = CstRootNode::parse(source, &ParseOptions::default())
        .map_err(|e| Edit::Parse(e.to_string()))?;
    let mut object = match root.value() {
        None => root.object_value_or_set(),
        Some(_) => root
            .object_value()
            .ok_or_else(|| Edit::NotAnObject("the file".to_owned()))?,
    };
    let Some((last, parents)) = key.split_last() else {
        return Err(Edit::NotAnObject("the file".to_owned()));
    };
    for (i, segment) in parents.iter().enumerate() {
        object = object
            .object_value_or_create(segment)
            .ok_or_else(|| Edit::NotAnObject(key[..=i].join(".")))?;
    }
    // By segments, not a JSON pointer: a model id holds `/` (`[A1]`).
    let at = |v: &Value| {
        key.iter()
            .try_fold(v, |v, s| v.as_object()?.get(*s))
            .cloned()
    };
    let old = crate::parse_jsonc(source, Path::new("edit"))
        .ok()
        .and_then(|v| at(&v));
    match object.get(last) {
        Some(prop) => prop.set_value(input(value)),
        None => {
            object.append(last, input(value));
        }
    }
    let out = root.to_string();
    // The edit parses back to the value asked for, or nothing is written.
    let check =
        crate::parse_jsonc(&out, Path::new("edit")).map_err(|e| Edit::Parse(e.to_string()))?;
    if at(&check).as_ref() != Some(value) {
        return Err(Edit::Parse(format!(
            "the edit did not set {}",
            key.join(".")
        )));
    }
    Ok((out, old))
}

fn input(value: &Value) -> CstInputValue {
    match value {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(*b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s.clone()),
        Value::Array(a) => CstInputValue::Array(a.iter().map(input).collect()),
        Value::Object(o) => {
            CstInputValue::Object(o.iter().map(|(k, v)| (k.clone(), input(v))).collect())
        }
    }
}

#[cfg(unix)]
pub(crate) fn loose(meta: &std::fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o022 != 0
}

#[cfg(not(unix))]
pub(crate) fn loose(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
pub(crate) fn file_mode(meta: &std::fs::Metadata) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777
}

#[cfg(not(unix))]
pub(crate) fn file_mode(_: &std::fs::Metadata) -> u32 {
    0o600
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const COMMENTED: &str = r#"{
  // the model I use
  "model": "nvidia/a", /* inline */
  "knowledge": {
    "enabled": true, // keep
    "model": { "mode": "turn_end" },
  },
  "fallback_models": ["x",],
}
"#;

    /// T67-001: the writer itself refuses a value the loader would expand, wherever it hides,
    /// for any key, and leaves the file (or its absence) as it was.
    #[test]
    fn a_value_that_names_a_file_or_a_variable_is_never_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hae.jsonc");
        std::fs::write(&file, COMMENTED).unwrap();
        let absent = dir.path().join("new/hae.jsonc");
        for value in [
            json!("{file:/etc/hosts}"),
            json!("a{env:HOME}b"),
            json!(["ok", "{file:~/.ssh/id_rsa}"]),
            json!({"x": {"y": ["{env:PATH}"]}}),
            json!({"{file:k}": 1}),
        ] {
            for key in [&["model"][..], &["team", "repository"], &["web", "lang"]] {
                let e = set_key(&file, key, &value).unwrap_err();
                assert!(matches!(e, WriteError::Reference(_)), "{value}: {e}");
                assert!(e.to_string().contains("names a file or a variable"), "{e}");
                assert!(set_key(&absent, key, &value).is_err());
            }
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), COMMENTED);
        assert!(!absent.parent().unwrap().exists());
        // A brace that is not a reference stays writable.
        set_key(&file, &["model"], &json!("nvidia/{x}")).unwrap();
        assert!(!names_a_reference(&json!([
            "{env", "file:", "{envx:A}", 3, null
        ])));
        // And through `apply`, a set among others: nothing is written.
        let before = std::fs::read_to_string(&file).unwrap();
        let e = apply(
            dir.path(),
            &[
                Change::set(&["lsp", "enabled"], json!(true)),
                Change::set(&["ui", "favorite_models"], json!(["{file:/etc/hosts}"])),
            ],
        )
        .unwrap_err();
        assert!(
            matches!(e, WriteError::Reference(ref k) if k == "ui.favorite_models"),
            "{e}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        assert!(
            apply(
                &dir.path().join("none"),
                &[Change::set(&["m"], json!("{env:X}"))]
            )
            .is_err()
        );
        assert!(!dir.path().join("none").exists());
    }

    /// ST1's first test (SETTINGS-UI §7.2, `[A13]`, audit finding 27 (b)): the JSONC library in
    /// use (`jsonc_parser::cst`) keeps every comment, the order and the trailing commas through
    /// every operation the writer makes: set an existing key, add a key and its parents, remove a
    /// key (its own same-line comment goes with it), remove the last key of an object (the
    /// object stays), and several of them on one document.
    #[test]
    fn the_jsonc_library_keeps_comments_through_every_operation() {
        let comments = [
            "// the model I use",
            "/* inline */",
            "// keep",
            "// my lines",
            "/* block\n     over lines */",
            "// last",
        ];
        let text = r#"{
  // the model I use
  "model": "nvidia/a", /* inline */
  "knowledge": {
    "enabled": true, // keep
    "model": { "mode": "turn_end" },
  },
  // my lines
  "lsp": { "enabled": true, "wait_ms": 10 },
  /* block
     over lines */
  "fallback_models": ["x",],
  "unknown_key": {"kept": 1}, // last
}
"#;
        let has_all = |out: &str, but: &[&str]| {
            for c in comments.iter().filter(|c| !but.contains(c)) {
                assert!(out.contains(c), "lost {c:?}:\n{out}");
            }
        };
        // Set an existing key.
        let (out, _) = edit(text, &["lsp", "wait_ms"], &json!(20)).unwrap();
        has_all(&out, &[]);
        // Add a key and its parents.
        let (out, _) = edit(&out, &["compaction", "auto"], &json!(false)).unwrap();
        has_all(&out, &[]);
        // Remove a key whose comment is on its line: that comment goes, every other stays.
        let out = remove(&out, &["knowledge", "enabled"]).unwrap().unwrap();
        has_all(&out, &["// keep"]);
        assert!(!out.contains("// keep"), "{out}");
        // Remove the last key of an object: the object stays, empty.
        let out = remove(&out, &["knowledge", "model", "mode"])
            .unwrap()
            .unwrap();
        has_all(&out, &["// keep"]);
        // Remove a key whose comment is on the line above: that comment is not its own.
        let out = remove(&out, &["model"]).unwrap().unwrap();
        has_all(&out, &["// keep", "/* inline */"]);
        let parsed = crate::parse_jsonc(&out, Path::new("t")).unwrap();
        assert_eq!(
            parsed,
            json!({
                "knowledge": {"model": {}},
                "lsp": {"enabled": true, "wait_ms": 20},
                "fallback_models": ["x"],
                "unknown_key": {"kept": 1},
                "compaction": {"auto": false},
            })
        );
        // Order kept: the keys are in the file's order.
        let order: Vec<_> = parsed.as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            order,
            [
                "knowledge",
                "lsp",
                "fallback_models",
                "unknown_key",
                "compaction"
            ]
        );
        assert!(out.contains(r#"["x",]"#), "trailing comma kept: {out}");
        // A key that is not there: no edit.
        assert_eq!(remove(&out, &["model"]).unwrap(), None);
        assert_eq!(remove(&out, &["lsp", "wait_ms", "deeper"]).unwrap(), None);
        assert_eq!(remove("", &["model"]).unwrap(), None);
    }

    #[test]
    fn edits_keep_comments_order_and_trailing_commas() {
        let (out, old) = edit(COMMENTED, &["model"], &json!("nvidia/b")).unwrap();
        assert_eq!(old, Some(json!("nvidia/a")));
        assert_eq!(out, COMMENTED.replace("nvidia/a", "nvidia/b"));
        let (out, old) = edit(COMMENTED, &["knowledge", "model", "mode"], &json!("off")).unwrap();
        assert_eq!(old, Some(json!("turn_end")));
        assert_eq!(
            out,
            COMMENTED.replace(r#""mode": "turn_end""#, r#""mode": "off""#)
        );
        let (out, _) = edit(COMMENTED, &["fallback_models"], &json!(["y", "z"])).unwrap();
        assert!(out.contains("// the model I use") && out.contains("/* inline */"));
        assert!(out.contains("// keep"), "{out}");
        let parsed = crate::parse_jsonc(&out, Path::new("t")).unwrap();
        assert_eq!(parsed["fallback_models"], json!(["y", "z"]));
        assert_eq!(parsed["model"], "nvidia/a");
    }

    #[test]
    fn adds_missing_keys_and_parents_after_the_existing_ones() {
        let (out, old) = edit(COMMENTED, &["compaction", "auto"], &json!(false)).unwrap();
        assert_eq!(old, None);
        assert!(out.starts_with(&COMMENTED[..COMMENTED.rfind('}').unwrap() - 1]));
        let parsed = crate::parse_jsonc(&out, Path::new("t")).unwrap();
        assert_eq!(parsed["compaction"]["auto"], false);
        assert_eq!(parsed["knowledge"]["enabled"], true);
        let (out, _) = edit("", &["learn", "ledger"], &json!(false)).unwrap();
        assert_eq!(
            crate::parse_jsonc(&out, Path::new("t")).unwrap(),
            json!({"learn": {"ledger": false}})
        );
    }

    #[test]
    fn refuses_what_it_cannot_edit_in_place() {
        assert!(matches!(
            edit("[1]", &["model"], &json!("a")),
            Err(Edit::NotAnObject(_))
        ));
        assert!(matches!(
            edit(r#"{"knowledge": 1}"#, &["knowledge", "enabled"], &json!(true)),
            Err(Edit::NotAnObject(at)) if at == "knowledge"
        ));
        assert!(matches!(
            edit("{ nope", &["model"], &json!("a")),
            Err(Edit::Parse(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn writes_atomically_and_refuses_links_and_loose_files() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("hae");
        let path = user_file(&dir);
        assert_eq!(path, dir.join("hae.jsonc"));
        assert_eq!(
            set_key(&path, &["model"], &json!("nvidia/a")).unwrap(),
            None
        );
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::write(&path, COMMENTED).unwrap();
        assert_eq!(
            set_key(&path, &["model"], &json!("nvidia/b")).unwrap(),
            Some(json!("nvidia/a"))
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            COMMENTED.replace("nvidia/a", "nvidia/b")
        );
        // Nothing but the file is left in the folder.
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names, ["hae.jsonc"]);

        // Refusals leave the file byte-identical.
        let before = std::fs::read(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o664)).unwrap();
        assert!(matches!(
            set_key(&path, &["model"], &json!("c")),
            Err(WriteError::Loose(_))
        ));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&path, "{ broken").unwrap();
        assert!(matches!(
            set_key(&path, &["model"], &json!("c")),
            Err(WriteError::Parse { .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"{ broken");
        std::fs::write(&path, &before).unwrap();

        let target = tmp.path().join("elsewhere.jsonc");
        std::fs::write(&target, "{}").unwrap();
        let linked = tmp.path().join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(&target, linked.join("hae.jsonc")).unwrap();
        let link = user_file(&linked);
        assert!(matches!(
            set_key(&link, &["model"], &json!("c")),
            Err(WriteError::Symlink(_))
        ));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{}");

        // A `hae.json` alone is the one edited.
        let json_only = tmp.path().join("json-only");
        std::fs::create_dir_all(&json_only).unwrap();
        std::fs::write(json_only.join("hae.json"), "{}").unwrap();
        assert_eq!(user_file(&json_only), json_only.join("hae.json"));
    }

    fn bytes_of(dir: &Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| {
                let bytes = std::fs::read(e.path()).unwrap_or_default();
                (e.file_name(), bytes)
            })
            .collect();
        all.sort();
        all
    }

    #[test]
    fn several_keys_are_written_together_or_not_at_all() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("hae");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("hae.jsonc"), COMMENTED).unwrap();
        let applied = apply(
            &dir,
            &[
                Change::set(
                    &["models", "meta/llama-3.1-70b", "enable_thinking"],
                    json!(true),
                ),
                Change::set(
                    &["models", "meta/llama-3.1-70b", "reasoning_budget"],
                    json!(4096),
                ),
                Change::unset(&["model"]),
            ],
        )
        .unwrap();
        assert_eq!(applied.old, [None, None, Some(json!("nvidia/a"))]);
        let snap = snapshot(&dir).unwrap();
        assert_eq!(snap.rev, applied.rev);
        assert_eq!(
            snap.get(&["models", "meta/llama-3.1-70b", "reasoning_budget"]),
            Some(&json!(4096))
        );
        assert_eq!(snap.get(&["model"]), None);
        let text = std::fs::read_to_string(dir.join("hae.jsonc")).unwrap();
        assert!(
            text.contains("// the model I use") && text.contains("// keep"),
            "{text}"
        );

        // One change that cannot be made (a parent that is not an object): nothing is written.
        let before = bytes_of(&dir);
        let err = apply(
            &dir,
            &[
                Change::set(&["lsp", "enabled"], json!(true)),
                Change::set(&["fallback_models", "x"], json!(1)),
            ],
        );
        assert!(
            matches!(err, Err(WriteError::NotAnObject { .. })),
            "{err:?}"
        );
        assert_eq!(bytes_of(&dir), before);
    }

    #[test]
    fn unset_keeps_every_comment_but_the_keys_own() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("hae.jsonc"), COMMENTED).unwrap();
        apply(tmp.path(), &[Change::unset(&["knowledge", "enabled"])]).unwrap();
        let text = std::fs::read_to_string(tmp.path().join("hae.jsonc")).unwrap();
        assert!(!text.contains("// keep"), "{text}");
        for c in ["// the model I use", "/* inline */"] {
            assert!(text.contains(c), "{text}");
        }
        // The parent stays, even empty.
        apply(tmp.path(), &[Change::unset(&["knowledge", "model"])]).unwrap();
        let snap = snapshot(tmp.path()).unwrap();
        assert_eq!(snap.get(&["knowledge"]), Some(&json!({})));
        // A key no file holds: nothing to remove, the file is unchanged.
        let before = bytes_of(tmp.path());
        let applied = apply(tmp.path(), &[Change::unset(&["tui", "theme"])]).unwrap();
        assert_eq!(applied.old, [None]);
        assert_eq!(bytes_of(tmp.path()), before);
    }

    #[test]
    fn unset_reaches_hae_json_and_hae_jsonc() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(
            dir.join("hae.json"),
            r#"{"model": "a/b", "lsp": {"enabled": true}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("hae.jsonc"),
            "{\n  // mine\n  \"model\": \"c/d\"\n}\n",
        )
        .unwrap();
        let snap = snapshot(dir).unwrap();
        assert_eq!(snap.get(&["model"]), Some(&json!("c/d")), "hae.jsonc wins");
        assert_eq!(snap.get(&["lsp", "enabled"]), Some(&json!(true)));
        let applied = apply(dir, &[Change::unset(&["model"])]).unwrap();
        assert_eq!(applied.old, [Some(json!("c/d"))]);
        let snap = snapshot(dir).unwrap();
        assert_eq!(snap.get(&["model"]), None, "removed from both");
        assert!(
            std::fs::read_to_string(dir.join("hae.jsonc"))
                .unwrap()
                .contains("// mine")
        );
        // A set goes to hae.jsonc, the file the loader applies last.
        apply(dir, &[Change::set(&["lsp", "enabled"], json!(false))]).unwrap();
        assert_eq!(
            crate::parse_jsonc(&std::fs::read_to_string(dir.join("hae.json")).unwrap(), dir)
                .unwrap()["lsp"]["enabled"],
            true
        );
        assert_eq!(
            snapshot(dir).unwrap().get(&["lsp", "enabled"]),
            Some(&json!(false))
        );
    }

    #[test]
    fn a_hand_edit_of_the_same_key_refuses_the_write() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("hae.jsonc");
        std::fs::write(&file, COMMENTED).unwrap();
        let seen = snapshot(tmp.path()).unwrap();
        assert_eq!(seen.h(&["tui", "theme"]), ABSENT);
        // The person saves in an editor.
        std::fs::write(&file, COMMENTED.replace("nvidia/a", "nvidia/hand")).unwrap();
        let before = bytes_of(tmp.path());
        let err = apply(
            tmp.path(),
            &[
                Change::set(&["lsp", "enabled"], json!(true)).against(seen.h(&["lsp", "enabled"])),
                Change::set(&["model"], json!("nvidia/page")).against(seen.h(&["model"])),
            ],
        );
        assert!(
            matches!(&err, Err(WriteError::Stale { key }) if key == "model"),
            "{err:?}"
        );
        assert_eq!(bytes_of(tmp.path()), before, "nothing is lost");
        // A key added by hand where the page saw none is a change of that key too.
        let seen = snapshot(tmp.path()).unwrap();
        std::fs::write(
            &file,
            COMMENTED.replace("{\n", "{\n  \"tui\": {\"theme\": \"dark\"},\n"),
        )
        .unwrap();
        assert!(matches!(
            apply(
                tmp.path(),
                &[Change::unset(&["tui", "theme"]).against(seen.h(&["tui", "theme"]))]
            ),
            Err(WriteError::Stale { .. })
        ));
    }

    #[test]
    fn a_hand_edit_of_another_key_does_not() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("hae.jsonc");
        std::fs::write(&file, COMMENTED).unwrap();
        let seen = snapshot(tmp.path()).unwrap();
        // Another key and a comment, edited by hand.
        let hand = COMMENTED
            .replace("nvidia/a", "nvidia/hand")
            .replace("// keep", "// keep it");
        std::fs::write(&file, &hand).unwrap();
        let now = snapshot(tmp.path()).unwrap();
        assert_ne!(now.rev, seen.rev, "rev follows every byte");
        assert_eq!(
            now.h(&["knowledge", "enabled"]),
            seen.h(&["knowledge", "enabled"])
        );
        apply(
            tmp.path(),
            &[Change::set(&["knowledge", "enabled"], json!(false))
                .against(seen.h(&["knowledge", "enabled"]))],
        )
        .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            text,
            hand.replace(r#""enabled": true"#, r#""enabled": false"#)
        );
    }

    #[test]
    fn two_processes_do_not_interleave() {
        // Each writer reads, changes one key and writes under the lock; without it some of the
        // keys are lost to a read made before another's rename.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_owned();
        std::fs::write(dir.join("hae.jsonc"), COMMENTED).unwrap();
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    for j in 0..5 {
                        let key = format!("k{i}_{j}");
                        if j % 2 == 0 {
                            apply(&dir, &[Change::set(&["agent", &key], json!(j))]).unwrap();
                        } else {
                            set_key(&user_file(&dir), &["agent", &key], &json!(j)).unwrap();
                        }
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let snap = snapshot(&dir).unwrap();
        let agents = snap.get(&["agent"]).unwrap().as_object().unwrap();
        assert_eq!(agents.len(), 40, "{agents:?}");
        let text = std::fs::read_to_string(dir.join("hae.jsonc")).unwrap();
        assert!(text.contains("// the model I use"));
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_write_leaves_every_file_byte_identical() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        // A project file planted beside the person's folder: no change of any kind reaches it.
        let project = root.join("project");
        std::fs::create_dir_all(project.join(".hae")).unwrap();
        std::fs::write(project.join("hae.jsonc"), r#"{"model": "project/x"}"#).unwrap();
        let project_before = bytes_of(&project);
        let changes = [
            Change::set(&["model"], json!("nvidia/b")),
            Change::unset(&["lsp", "enabled"]),
        ];
        let target = root.join("target.jsonc");
        std::fs::write(&target, r#"{"model": "t"}"#).unwrap();

        // A link.
        let linked = root.join("linked");
        std::fs::create_dir(&linked).unwrap();
        std::os::unix::fs::symlink(&target, linked.join("hae.jsonc")).unwrap();
        assert!(matches!(
            apply(&linked, &changes),
            Err(WriteError::Symlink(_))
        ));
        // A link as the other name, beside a good file: refused whole.
        let half = root.join("half");
        std::fs::create_dir(&half).unwrap();
        std::fs::write(half.join("hae.jsonc"), "{}").unwrap();
        std::os::unix::fs::symlink(&target, half.join("hae.json")).unwrap();
        let half_before = bytes_of(&half);
        assert!(matches!(
            apply(&half, &changes),
            Err(WriteError::Symlink(_))
        ));
        assert_eq!(bytes_of(&half), half_before);
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"model": "t"}"#);

        // A loose file.
        let loose_dir = root.join("loose");
        std::fs::create_dir(&loose_dir).unwrap();
        std::fs::write(loose_dir.join("hae.jsonc"), COMMENTED).unwrap();
        std::fs::set_permissions(
            loose_dir.join("hae.jsonc"),
            std::fs::Permissions::from_mode(0o666),
        )
        .unwrap();
        let before = bytes_of(&loose_dir);
        assert!(matches!(
            apply(&loose_dir, &changes),
            Err(WriteError::Loose(_))
        ));
        assert_eq!(bytes_of(&loose_dir), before);

        // A broken file, and a broken other name.
        let broken = root.join("broken");
        std::fs::create_dir(&broken).unwrap();
        std::fs::write(broken.join("hae.jsonc"), "{ broken").unwrap();
        let before = bytes_of(&broken);
        assert!(matches!(
            apply(&broken, &changes),
            Err(WriteError::Parse { .. })
        ));
        assert!(matches!(snapshot(&broken), Err(WriteError::Parse { .. })));
        assert_eq!(bytes_of(&broken), before);
        std::fs::write(broken.join("hae.jsonc"), "{}").unwrap();
        std::fs::write(broken.join("hae.json"), "[1]").unwrap();
        let before = bytes_of(&broken);
        assert!(matches!(
            apply(&broken, &changes),
            Err(WriteError::NotAnObject { .. })
        ));
        assert_eq!(bytes_of(&broken), before);

        // A folder that is a file.
        let not_dir = root.join("not-a-dir");
        std::fs::write(&not_dir, "x").unwrap();
        assert!(apply(&not_dir, &changes).is_err());
        assert_eq!(std::fs::read(&not_dir).unwrap(), b"x");

        assert_eq!(bytes_of(&project), project_before);
    }

    #[test]
    fn the_hash_follows_the_value_not_the_text() {
        let a = json!({"a": 1, "b": [1, 2]});
        assert_eq!(h(Some(&a)), h(Some(&json!({"a": 1, "b": [1, 2]}))));
        assert_ne!(h(Some(&a)), h(Some(&json!({"a": 1, "b": [2, 1]}))));
        assert_ne!(h(Some(&json!(null))), h(None));
        assert_eq!(h(None), ABSENT);
        assert_eq!(h(Some(&json!(true))).len(), 16);
        // A new folder: every key is absent, and apply creates the file 0600.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("new/hae");
        let snap = snapshot(&dir).unwrap();
        assert_eq!(snap.h(&["model"]), ABSENT);
        apply(
            &dir,
            &[
                Change::set(&["forge", "git.example.com", "allow_private"], json!(true))
                    .against(ABSENT),
            ],
        )
        .unwrap();
        let snap = snapshot(&dir).unwrap();
        // `[A1]`: a dotted id is one segment.
        assert_eq!(
            snap.value,
            json!({"forge": {"git.example.com": {"allow_private": true}}})
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("hae.jsonc"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
