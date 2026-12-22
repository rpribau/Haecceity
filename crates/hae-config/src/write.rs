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
pub fn set_key(path: &Path, key: &[&str], value: &Value) -> Result<Option<Value>, WriteError> {
    let io = |source| WriteError::Io {
        path: path.to_owned(),
        source,
    };
    let existing = match path.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(WriteError::Symlink(path.to_owned()));
        }
        Ok(meta) if !meta.is_file() => return Err(WriteError::NotAFile(path.to_owned())),
        Ok(meta) => {
            if loose(&meta) {
                return Err(WriteError::Loose(path.to_owned()));
            }
            Some(meta)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(e)),
    };
    let text = match existing {
        Some(_) => std::fs::read_to_string(path).map_err(io)?,
        None => String::new(),
    };
    let (text, old) = edit(&text, key, value).map_err(|e| match e {
        Edit::Parse(message) => WriteError::Parse {
            path: path.to_owned(),
            message,
        },
        Edit::NotAnObject(at) => WriteError::NotAnObject {
            path: path.to_owned(),
            at,
        },
    })?;
    let dir = path.parent().unwrap_or(Path::new("."));
    if existing.is_none() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(dir).map_err(io)?;
    }
    let mode = existing.as_ref().map_or(0o600, file_mode);
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config"),
        std::process::id()
    ));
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
    Ok(old)
}

#[derive(Debug)]
enum Edit {
    Parse(String),
    NotAnObject(String),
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
    let pointer = format!("/{}", key.join("/"));
    let old = crate::parse_jsonc(source, Path::new("edit"))
        .ok()
        .and_then(|v| v.pointer(&pointer).cloned());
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
    if check.pointer(&pointer) != Some(value) {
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
}
