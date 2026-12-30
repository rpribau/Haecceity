//! MC2 (docs/design/V0.3.1.md §4.4): the one writer of `<config_dir>/mcp.json`, the servers
//! `hae mcp add|import|remove` manage and the host's `catalog/add|remove` will. Moved out of the
//! binary so both go through the same checks:
//!
//! - a server name is `[A-Za-z0-9_-]+`; a value the secret rule flags must be an `{env:NAME}`
//!   reference (the rule is the one `hae mcp add` has had since MC4, moved, not changed);
//! - the file is refused when it is a symbolic link, not a regular file, writable by others
//!   (the user file only) or not plain JSON: it is never rewritten then, so nothing is lost;
//! - writers are serialised by an advisory lock on the folder (a lock file where folders cannot
//!   be locked), so two adding at once both land; the write goes to a fresh temporary file
//!   (`create_new`, never through a link) renamed over the old one, mode 0600 for the user file.
//!
//! Which caller may write is decided by the caller: the model cannot reach these functions (no
//! tool, no slash command calls them).

use std::io::Write;
use std::path::{Path, PathBuf};

use hae_protocol::visible;
use serde_json::{Map, Value};

use crate::{LoadedConfig, McpServerConfig};

/// Why `mcp.json` (or the project's `hae.json`) was not written. The text never holds a value
/// of the file or the entry.
#[derive(Debug, thiserror::Error)]
pub enum McpFileError {
    #[error("server name {0}: use letters, digits, `_` and `-`")]
    BadName(String),
    #[error("{0} is already defined (`hae mcp get {0}` shows where); remove it first")]
    Defined(String),
    #[error("{name} is already in {}", path.display())]
    InFile { name: String, path: PathBuf },
    #[error("{}: looks like a secret; write it as an {{env:NAME}} reference", .0.join(", "))]
    Literal(Vec<String>),
    #[error("invalid server: {0}")]
    Invalid(String),
    #[error("{} is a symbolic link; edit it yourself", .0.display())]
    Symlink(PathBuf),
    #[error("{} is not a regular file", .0.display())]
    NotAFile(PathBuf),
    #[error("{} can be written by other users; fix its permissions (chmod go-w) first", .0.display())]
    Loose(PathBuf),
    #[error(
        "{} is not plain JSON; edit it by hand (hae never rewrites a file with comments): {message}",
        path.display()
    )]
    NotJson { path: PathBuf, message: String },
    #[error("{} is not a JSON object", .0.display())]
    NotAnObject(PathBuf),
    #[error("{}: mcp is not an object", .0.display())]
    McpNotAnObject(PathBuf),
    #[error(
        "the project has a hae.jsonc; add the server there by hand (its comments are kept only \
         that way)"
    )]
    ProjectJsonc,
    #[error("this chat has no folder: add the server for you alone (--scope user)")]
    NoProject,
    /// ST6m: the entry is no longer what the caller decided on (a hand edit, another window).
    #[error("{0} changed in the server list a moment ago")]
    Stale(String),
    #[error("cannot write {}: {error}", path.display())]
    Io {
        path: PathBuf,
        error: std::io::Error,
    },
}

const SECRET_WORDS: &[&str] = &[
    "key", "token", "secret", "pass", "auth", "cred", "cookie", "session", "bearer", "private",
];

/// A name that says key, token, secret, password, auth… (any case).
pub fn secretish(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|w| name.contains(w))
}

/// ST7a: a reference to a secret file (`crate::secrets`) is the host's own form of one.
fn is_ref(value: &str) -> bool {
    value.contains("{env:") || crate::secrets::holds_reference(value)
}

/// Every value of `entry` (an `mcp.<name>` object) that looks like a secret in clear, named
/// (`header X`, `env Y`, `the URL's user info`, `URL parameter Z`, `argument --W`), never the
/// value: every header value, an env value or command flag whose name is [`secretish`], URL
/// credentials or such a query parameter, unless it holds an `{env:}` reference.
pub fn literal_secrets(entry: &Value) -> Vec<String> {
    let mut names: Vec<String> = (literal_secret_values(entry).into_iter())
        .map(|(what, _)| what)
        .collect();
    names.dedup();
    names
}

/// The entry [`literal_secret_values`] reads, of a server as the loader holds it.
pub fn server_entry(server: &crate::McpServerConfig) -> Value {
    match server {
        crate::McpServerConfig::Local {
            command,
            environment,
            ..
        } => serde_json::json!({"type": "local", "command": command, "environment": environment}),
        crate::McpServerConfig::Remote { url, headers, .. } => {
            serde_json::json!({"type": "remote", "url": url, "headers": headers})
        }
    }
}

/// [`literal_secrets`] with each value (T91-005: the one rule for what the settings page refuses
/// and what closes a settings file to the model).
pub fn literal_secret_values(entry: &Value) -> Vec<(String, String)> {
    let pairs = |key: &str| -> Vec<(String, String)> {
        let Some(map) = entry.get(key).and_then(Value::as_object) else {
            return Vec::new();
        };
        map.iter()
            .map(|(k, v)| {
                let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                (k.clone(), v)
            })
            .collect()
    };
    let words = |key: &str| -> Vec<String> {
        let Some(words) = entry.get(key).and_then(Value::as_array) else {
            return Vec::new();
        };
        words
            .iter()
            .map(|w| w.as_str().map_or_else(|| w.to_string(), str::to_owned))
            .collect()
    };
    // As the loader reads it: a remote has a URL and headers, a local one a command and env.
    let remote = entry.get("type").and_then(Value::as_str) == Some("remote");
    let (target, env, headers) = if remote {
        let url = entry.get("url").and_then(Value::as_str).unwrap_or("");
        (vec![url.to_owned()], Vec::new(), pairs("headers"))
    } else {
        (words("command"), pairs("environment"), Vec::new())
    };
    let mut found = Vec::new();
    for (name, value) in &headers {
        if !is_ref(value) {
            found.push((format!("header {name}"), value.clone()));
        }
    }
    for (name, value) in &env {
        if secretish(name) && !is_ref(value) {
            found.push((format!("env {name}"), value.clone()));
        }
    }
    if let [url] = target.as_slice() {
        found.extend(address_secrets(url, remote));
        return found;
    }
    let words: Vec<&str> = target.iter().map(String::as_str).collect();
    for (at, name, shown) in secret_words(&words) {
        let word = words[at];
        if name == ADDRESS {
            found.extend(addresses(word).flat_map(|a| address_secrets(a, false)));
            continue;
        }
        // The value is what the word has where its shown form has the mark.
        let prefix = shown
            .strip_suffix(crate::settings_log::HIDDEN)
            .unwrap_or("");
        let value = match word.strip_prefix(prefix) {
            Some(value) => value,
            None => word.split_once(':').map_or(word, |(_, v)| v),
        };
        found.push((format!("argument {name}"), value.trim().to_owned()));
    }
    found
}

/// What [`secret_words`] calls a word with a key in an address.
const ADDRESS: &str = "address";

/// The `http(s)` addresses inside `word` (a word can be a shell's whole line, or `--url=…`).
fn addresses(word: &str) -> impl Iterator<Item = &str> {
    word.split(|c: char| c.is_whitespace() || "\"'`<>;".contains(c))
        .filter_map(|part| {
            let lower = part.to_ascii_lowercase();
            let at = [lower.find("http://"), lower.find("https://")];
            at.into_iter().flatten().min().map(|i| &part[i..])
        })
}

/// The secrets an address carries: its user info and its secret-named query parameters.
fn address_secrets(url: &str, remote: bool) -> Vec<(String, String)> {
    let mut found = Vec::new();
    // T81-005: as the parser that connects reads it (`https:/u:p@h` has user info), and an
    // address it cannot read with an `@` in it (a password with `/` or `#`).
    let user_info = match url::Url::parse(url) {
        Ok(u) => u.has_host() && (!u.username().is_empty() || u.password().is_some()),
        Err(_) => remote && url.contains('@'),
    };
    let after = url.find("://").map_or(url, |i| &url[i + 3..]);
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    if (user_info || (url.contains("://") && authority.contains('@'))) && !is_ref(authority) {
        let mut values: Vec<String> = match url::Url::parse(url) {
            Ok(u) => [
                Some(u.username().to_owned()),
                u.password().map(str::to_owned),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Err(_) => Vec::new(),
        };
        // As written too: the user info whole and each of its parts (`user:password`).
        if let Some((info, _)) = authority.rsplit_once('@') {
            values.push(info.to_owned());
            if let Some((user, password)) = info.split_once(':') {
                values.extend([user.to_owned(), password.to_owned()]);
            }
        }
        values.retain(|v| !v.is_empty());
        for value in values {
            found.push(("the URL's user info".to_owned(), value));
        }
    }
    if url.contains("://")
        && let Some(query) = url.split_once('?').map(|(_, q)| q)
    {
        for part in query.split(['&', '#']) {
            let (k, v) = part.split_once('=').unwrap_or((part, ""));
            if secretish(k) && !is_ref(v) {
                found.push((format!("URL parameter {k}"), v.to_owned()));
            }
        }
    }
    found
}

/// The words of a program that are secrets: by a flag (`--token <value>`, `--api-key=<value>`),
/// as a variable given to it (`NAME=<value>`, `-e NAME=<value>`, `env NAME=<value>`: the rule of
/// `environment`) or as a header (`--header "Name: <value>"`, the rule of `headers`). Each as the
/// word's index, what to call it, and the word with the value hidden (T85-005).
pub(crate) fn secret_words(words: &[&str]) -> Vec<(usize, String, String)> {
    const HIDDEN: &str = crate::settings_log::HIDDEN;
    // `NAME=value` with a secretish name.
    let pair = |word: &str| -> Option<String> {
        let (name, value) = word.split_once('=')?;
        let variable = !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        (variable && secretish(name) && !value.is_empty() && !is_ref(value))
            .then(|| name.to_owned())
    };
    // `Name: value`; a `host:port` is none.
    let header = |word: &str| -> Option<String> {
        let (name, value) = word.split_once(':')?;
        let value = value.trim();
        let named = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        (named && !value.is_empty() && !value.chars().all(|c| c.is_ascii_digit()) && !is_ref(value))
            .then(|| name.to_owned())
    };
    let is_header_flag = |f: &str| f == "header" || f == "H";
    let mut found = Vec::new();
    for (i, word) in words.iter().enumerate() {
        // T89-012: an address inside a word is read as a server's `url` is.
        let keyed: Vec<&str> = (addresses(word))
            .filter(|a| !address_secrets(a, false).is_empty())
            .collect();
        if !keyed.is_empty() {
            let shown = keyed.iter().fold((*word).to_owned(), |w, a| {
                w.replace(a, &crate::settings_log::url_shown(a))
            });
            found.push((i, ADDRESS.to_owned(), shown));
            continue;
        }
        let Some(flag) = word.strip_prefix('-').map(|f| f.trim_start_matches('-')) else {
            if let Some(name) = pair(word) {
                found.push((i, name.clone(), format!("{name}={HIDDEN}")));
            }
            continue;
        };
        let dashes = &word[..word.len() - flag.len()];
        match flag.split_once('=') {
            Some((name, value)) if secretish(name) && !is_ref(value) => {
                found.push((i, format!("--{name}"), format!("--{name}={HIDDEN}")));
            }
            Some((name, value)) => {
                if let Some(inner) = pair(value) {
                    let shown = format!("{dashes}{name}={inner}={HIDDEN}");
                    found.push((i, inner, shown));
                } else if is_header_flag(name)
                    && let Some(inner) = header(value)
                {
                    let shown = format!("{dashes}{name}={inner}: {HIDDEN}");
                    found.push((i, format!("--header {inner}"), shown));
                }
            }
            None => {
                let Some(value) = words.get(i + 1).filter(|v| !v.starts_with('-')) else {
                    continue;
                };
                if secretish(flag) && !is_ref(value) {
                    found.push((i + 1, format!("--{flag}"), HIDDEN.to_owned()));
                } else if is_header_flag(flag)
                    && let Some(name) = header(value)
                {
                    let shown = format!("{name}: {HIDDEN}");
                    found.push((i + 1, format!("--header {name}"), shown));
                }
            }
        }
    }
    found
}

/// Adds the server `name` to `<config_dir>/mcp.json` and returns the file's path. Refuses a
/// name outside `[A-Za-z0-9_-]+`, a name any layer of `loaded` defines, an entry the loader
/// would not accept, a value the secret rule wants as `{env:}`, and a file that is a link, not
/// a regular file, writable by others or not plain JSON.
pub fn add_user_server(
    config_dir: &Path,
    loaded: &LoadedConfig,
    name: &str,
    entry: &Value,
) -> Result<PathBuf, McpFileError> {
    check_name(name)?;
    if loaded.config.mcp.contains_key(name) {
        return Err(McpFileError::Defined(name.to_owned()));
    }
    add_user_servers(config_dir, &[(name.to_owned(), entry.clone())], false)
}

/// Adds several servers to `<config_dir>/mcp.json` in one write (`hae mcp add` and `import`);
/// all or none. Which names a layer may already define is the caller's to decide (import lets
/// the user's server shadow a project's, T45-008); a name already in the file is refused.
/// `literal` lets values the secret rule flags be stored in clear (`--literal`, 0600 file).
pub fn add_user_servers(
    config_dir: &Path,
    servers: &[(String, Value)],
    literal: bool,
) -> Result<PathBuf, McpFileError> {
    for (name, entry) in servers {
        check_entry(name, entry, literal)?;
    }
    let path = crate::mcp_file(config_dir);
    update(&path, Kind::User, |file, mcp| {
        insert(file, mcp, servers)?;
        Ok(true)
    })?;
    Ok(path)
}

/// Adds `name` to the project's plain `hae.json` (`hae mcp add --scope project`): never a
/// literal secret (the file is shared with the repository), never when the project has a
/// `hae.jsonc`, and with the same link and parse checks (a group-writable project file is not
/// refused: who may write the repository is not this writer's question).
pub fn add_project_server(
    project_root: &Path,
    name: &str,
    entry: &Value,
) -> Result<PathBuf, McpFileError> {
    if crate::places::is_no_project(project_root) {
        return Err(McpFileError::NoProject);
    }
    check_entry(name, entry, false)?;
    let path = project_root.join("hae.json");
    update(&path, Kind::Project, |file, mcp| {
        if project_root.join("hae.jsonc").exists() {
            return Err(McpFileError::ProjectJsonc);
        }
        insert(file, mcp, &[(name.to_owned(), entry.clone())])?;
        Ok(true)
    })?;
    Ok(path)
}

/// Removes `name` from `<config_dir>/mcp.json`: `true` when it was there. A missing file is
/// `false` (nothing is created); a file the checks refuse is an error and stays as it was.
pub fn remove_user_server(config_dir: &Path, name: &str) -> Result<bool, McpFileError> {
    let path = crate::mcp_file(config_dir);
    if path.symlink_metadata().is_err() && !config_dir.is_dir() {
        return Ok(false);
    }
    update(&path, Kind::User, |_, mcp| Ok(mcp.remove(name).is_some()))
}

/// The servers of `<config_dir>/mcp.json` as they are now (no lock: a write is a rename), with the
/// same refusals as a write (a link, not a file, loose, not plain JSON); a missing file is empty.
pub fn read_user_servers(config_dir: &Path) -> Result<Map<String, Value>, McpFileError> {
    let path = crate::mcp_file(config_dir);
    match path.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => return Err(McpFileError::Symlink(path)),
        Ok(meta) if !meta.is_file() => return Err(McpFileError::NotAFile(path)),
        Ok(meta) if crate::write::loose(&meta) => return Err(McpFileError::Loose(path)),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(McpFileError::Io { path, error }),
    }
    let text = std::fs::read_to_string(&path).map_err(|error| McpFileError::Io {
        path: path.clone(),
        error,
    })?;
    let doc = serde_json::from_str::<Value>(&text).map_err(|e| McpFileError::NotJson {
        path: path.clone(),
        message: e.to_string(),
    })?;
    match doc.get("mcp") {
        None => Ok(Map::new()),
        Some(Value::Object(mcp)) => Ok(mcp.clone()),
        Some(_) => Err(McpFileError::McpNotAnObject(path)),
    }
}

/// The checks an entry of the person's server list passes before it is written (the name, the
/// loader's shape, the secret rule): the host's settings verbs check before they draw a
/// confirmation.
pub fn check_user_entry(
    name: &str,
    old: Option<&Value>,
    entry: &Value,
) -> Result<(), McpFileError> {
    // T81-012: the secret rule is for what a change writes. A secret the person stored stays
    // while the server's kind, address and program are the ones held (ST7a: beside another
    // variable or header that changes).
    let Some(old) = old.filter(|old| {
        ["type", "url", "command"]
            .iter()
            .all(|k| old.get(k) == entry.get(k))
    }) else {
        return check_entry(name, entry, false);
    };
    check_entry(name, entry, true)?;
    let mut changed = serde_json::json!({ "type": entry.get("type") });
    for map in ["environment", "headers"] {
        let pairs = entry.get(map).and_then(Value::as_object);
        changed[map] = (pairs.into_iter().flatten())
            .filter(|(k, v)| old.get(map).and_then(|m| m.get(*k)) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<Map<_, _>>()
            .into();
    }
    match literal_secrets(&changed) {
        secrets if secrets.is_empty() => Ok(()),
        secrets => Err(McpFileError::Literal(secrets)),
    }
}

/// ST6m (SETTINGS-UI §7.1, §9.4): the host's settings verbs put the whole entry `name` of
/// `<config_dir>/mcp.json` (`Some`), or remove it (`None`), under the folder's lock, only when the
/// file holds what the caller decided on: `expect` is [`crate::write::h`] of the entry the caller
/// read (`absent` for none), else [`McpFileError::Stale`] and nothing is written. A new entry
/// passes [`check_user_entry`] against the entry held (no new secret in clear). Returns the entry
/// the file held.
pub fn replace_user_server(
    config_dir: &Path,
    name: &str,
    entry: Option<&Value>,
    expect: &str,
) -> Result<Option<Value>, McpFileError> {
    check_name(name)?;
    if let Some(entry) = entry {
        check_entry(name, entry, true)?;
    }
    let path = crate::mcp_file(config_dir);
    if entry.is_none() && path.symlink_metadata().is_err() {
        return if expect == crate::write::ABSENT {
            Ok(None)
        } else {
            Err(McpFileError::Stale(name.to_owned()))
        };
    }
    let mut old = None;
    update(&path, Kind::User, |_, mcp| {
        if crate::write::h(mcp.get(name)) != expect {
            return Err(McpFileError::Stale(name.to_owned()));
        }
        if let Some(e) = entry {
            check_user_entry(name, mcp.get(name), e)?;
        }
        old = match entry {
            Some(e) => mcp.insert(name.to_owned(), e.clone()),
            None => mcp.remove(name),
        };
        Ok(old.is_some() || entry.is_some())
    })?;
    Ok(old)
}

fn check_name(name: &str) -> Result<(), McpFileError> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
    {
        return Err(McpFileError::BadName(visible(name)));
    }
    Ok(())
}

fn check_entry(name: &str, entry: &Value, literal: bool) -> Result<(), McpFileError> {
    check_name(name)?;
    serde_json::from_value::<McpServerConfig>(entry.clone()).map_err(|e| {
        // serde quotes the value, which may be a command line or a URL (T109-001).
        let e = hae_protocol::text::hide_credentials(&e.to_string());
        McpFileError::Invalid(visible(&e))
    })?;
    let secrets = literal_secrets(entry);
    if !literal && !secrets.is_empty() {
        return Err(McpFileError::Literal(secrets));
    }
    Ok(())
}

fn insert(
    path: &Path,
    mcp: &mut Map<String, Value>,
    servers: &[(String, Value)],
) -> Result<(), McpFileError> {
    if let Some((name, _)) = servers.iter().find(|(n, _)| mcp.contains_key(n)) {
        return Err(McpFileError::InFile {
            name: name.clone(),
            path: path.to_owned(),
        });
    }
    for (name, entry) in servers {
        mcp.insert(name.clone(), entry.clone());
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `<config_dir>/mcp.json`: refused when loose, written 0600.
    User,
    /// The project's `hae.json`: keeps its mode (new: the umask's).
    Project,
}

/// Under the folder's lock: checks `path`, reads its `mcp` object (a missing file is `{}`),
/// lets `change` edit it and, when it answers `true`, writes the file atomically. Every refusal
/// happens before the write, so the file is either the old one or the new one.
fn update(
    path: &Path,
    kind: Kind,
    change: impl FnOnce(&Path, &mut Map<String, Value>) -> Result<bool, McpFileError>,
) -> Result<bool, McpFileError> {
    let io = |p: &Path| {
        let p = p.to_owned();
        move |error| McpFileError::Io { path: p, error }
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    if !dir.is_dir() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(dir).map_err(io(dir))?;
    }
    let _lock = lock(dir).map_err(io(dir))?;
    let existing = match path.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(McpFileError::Symlink(path.to_owned()));
        }
        Ok(meta) if !meta.is_file() => return Err(McpFileError::NotAFile(path.to_owned())),
        Ok(meta) => {
            if kind == Kind::User && crate::write::loose(&meta) {
                return Err(McpFileError::Loose(path.to_owned()));
            }
            Some(meta)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(io(path)(e)),
    };
    let mut doc = match existing {
        Some(_) => {
            let text = std::fs::read_to_string(path).map_err(io(path))?;
            serde_json::from_str::<Value>(&text).map_err(|e| McpFileError::NotJson {
                path: path.to_owned(),
                message: e.to_string(),
            })?
        }
        None => Value::Object(Map::new()),
    };
    let Some(root) = doc.as_object_mut() else {
        return Err(McpFileError::NotAnObject(path.to_owned()));
    };
    let mcp = root
        .entry("mcp")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(mcp) = mcp.as_object_mut() else {
        return Err(McpFileError::McpNotAnObject(path.to_owned()));
    };
    if !change(path, mcp)? {
        return Ok(false);
    }
    let mut text = serde_json::to_string_pretty(&doc).expect("a JSON value serialises");
    text.push('\n');
    let mode = match (kind, &existing) {
        (Kind::User, _) => 0o600,
        (Kind::Project, Some(meta)) => crate::write::file_mode(meta),
        (Kind::Project, None) => 0o666,
    };
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mcp.json"),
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
        return Err(io(path)(e));
    }
    Ok(true)
}

/// An exclusive advisory lock held while the value lives: the folder itself on unix (no file
/// is left behind), a `.mcp.lock` file in it elsewhere.
pub fn lock(dir: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    let file = std::fs::File::open(dir)?;
    #[cfg(not(unix))]
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".mcp.lock"))?;
    file.lock()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn remote(url: &str, headers: Value) -> Value {
        json!({"type": "remote", "url": url, "headers": headers})
    }

    fn local(command: &[&str], env: Value) -> Value {
        json!({"type": "local", "command": command, "environment": env})
    }

    fn plain() -> Value {
        remote(
            "https://x.example/mcp",
            json!({"Authorization": "Bearer {env:X_TOKEN}"}),
        )
    }

    fn read(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// ST6m: a whole entry put or removed only when the file holds what the caller read; never a
    /// secret in clear; the file stays 0600 and is read back with the same refusals.
    #[test]
    fn replace_checks_what_the_caller_read() {
        use crate::write::{ABSENT, h};
        let dir = tempfile::tempdir().unwrap();
        let entry = json!({"type": "remote", "url": "https://w.example/mcp"});
        assert!(matches!(
            replace_user_server(dir.path(), "w", Some(&entry), "0000000000000000"),
            Err(McpFileError::Stale(_))
        ));
        assert!(!crate::mcp_file(dir.path()).exists());
        assert_eq!(
            replace_user_server(dir.path(), "w", Some(&entry), ABSENT).unwrap(),
            None
        );
        let servers = read_user_servers(dir.path()).unwrap();
        assert_eq!(servers["w"], entry);
        assert!(matches!(
            replace_user_server(dir.path(), "w", Some(&entry), ABSENT),
            Err(McpFileError::Stale(_))
        ));
        let secret = local(&["srv", "--token", "abc"], json!({}));
        assert!(matches!(
            replace_user_server(dir.path(), "s", Some(&secret), ABSENT),
            Err(McpFileError::Literal(_))
        ));
        let old = replace_user_server(dir.path(), "w", None, &h(Some(&entry))).unwrap();
        assert_eq!(old, Some(entry));
        assert!(read_user_servers(dir.path()).unwrap().is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = crate::mcp_file(dir.path());
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
            assert!(matches!(
                read_user_servers(dir.path()),
                Err(McpFileError::Loose(_))
            ));
        }
    }

    #[test]
    fn finds_literal_secrets_and_accepts_references() {
        let url = "https://x/mcp";
        assert_eq!(
            literal_secrets(&remote(url, json!({"Authorization": "Bearer abc"}))),
            ["header Authorization"]
        );
        assert!(
            literal_secrets(&remote(url, json!({"Authorization": "Bearer {env:T}"}))).is_empty()
        );
        assert_eq!(
            literal_secrets(&remote("https://u:p@x/mcp?api_key=1&q=2", json!({}))),
            ["the URL's user info", "URL parameter api_key"]
        );
        assert_eq!(
            literal_secrets(&local(
                &["npx", "srv", "--token", "abc", "--port", "1"],
                json!({})
            )),
            ["argument --token"]
        );
        assert_eq!(
            literal_secrets(&local(
                &["srv", "--api-key=abc"],
                json!({"GITHUB_TOKEN": "x"})
            )),
            ["env GITHUB_TOKEN", "argument --api-key"]
        );
        assert!(
            literal_secrets(&local(&["srv", "--api-key={env:K}"], json!({"DEBUG": "1"})))
                .is_empty()
        );
        // A key the loader ignores for the type is not read either.
        assert!(literal_secrets(&local(&["srv"], json!({}))).is_empty());
        assert!(secretish("X-Api-KEY") && secretish("session_id") && !secretish("DEBUG"));
    }

    #[test]
    fn adds_removes_and_keeps_the_rest_of_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("hae");
        let loaded = LoadedConfig::default();
        // A long name works, as it does today (the 32 limit is the catalog's).
        let long = "a".repeat(40);
        let path = add_user_server(&dir, &loaded, &long, &plain()).unwrap();
        assert_eq!(path, dir.join("mcp.json"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let mut doc = read(&path);
        doc["other"] = json!(1);
        std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
        add_user_server(&dir, &loaded, "b", &local(&["srv"], json!({}))).unwrap();
        let doc = read(&path);
        assert_eq!(doc["other"], 1);
        assert_eq!(doc["mcp"][&long], plain());
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("}\n"));

        assert!(matches!(
            add_user_server(&dir, &loaded, "b", &plain()),
            Err(McpFileError::InFile { name, .. }) if name == "b"
        ));
        assert!(remove_user_server(&dir, "b").unwrap());
        assert!(!remove_user_server(&dir, "b").unwrap());
        let doc = read(&path);
        assert_eq!(doc["mcp"].as_object().unwrap().len(), 1);
        assert_eq!(doc["other"], 1);
        // Only the file is left in the folder: no temporary, no lock file.
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(names, ["mcp.json"]);
        // Removing from a folder that does not exist creates nothing.
        let none = tmp.path().join("none");
        assert!(!remove_user_server(&none, "b").unwrap());
        assert!(!none.exists());
    }

    #[test]
    fn refuses_bad_names_defined_names_invalid_entries_and_literals() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("hae");
        let mut loaded = LoadedConfig::default();
        loaded.config.mcp.insert(
            "mine".into(),
            serde_json::from_value(local(&["x"], json!({}))).unwrap(),
        );
        for bad in ["", "a b", "a.b", "../x", "é", "a\u{1b}[2J"] {
            let err = add_user_server(&dir, &loaded, bad, &plain()).unwrap_err();
            assert!(matches!(err, McpFileError::BadName(_)), "{bad:?}: {err}");
            assert!(!err.to_string().contains('\u{1b}'), "{err}");
        }
        assert!(matches!(
            add_user_server(&dir, &loaded, "mine", &plain()),
            Err(McpFileError::Defined(_))
        ));
        assert!(matches!(
            add_user_server(&dir, &loaded, "x", &json!({"type": "nope"})),
            Err(McpFileError::Invalid(_))
        ));
        let secret = remote(
            "https://x/mcp",
            json!({"Authorization": "Bearer planted-value-1"}),
        );
        let err = add_user_server(&dir, &loaded, "x", &secret).unwrap_err();
        assert!(matches!(&err, McpFileError::Literal(w) if w == &["header Authorization"]));
        assert!(!err.to_string().contains("planted-value-1"), "{err}");
        // `--literal` (the CLI only) stores it.
        add_user_servers(&dir, &[("x".into(), secret.clone())], true).unwrap();
        // Nothing of the refused ones was written; a batch is all or none.
        let bad_batch = [("y".into(), plain()), ("x".into(), plain())];
        assert!(matches!(
            add_user_servers(&dir, &bad_batch, false),
            Err(McpFileError::InFile { .. })
        ));
        let doc = read(&dir.join("mcp.json"));
        assert_eq!(
            doc["mcp"].as_object().unwrap().keys().collect::<Vec<_>>(),
            ["x"]
        );
    }

    /// Every refusal of the file leaves it byte for byte as it was.
    #[cfg(unix)]
    #[test]
    fn refuses_links_loose_and_corrupt_files_and_never_loses_them() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("hae");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mcp.json");
        let loaded = LoadedConfig::default();
        let set = |text: &str, mode: u32| {
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        type Check = fn(&McpFileError) -> bool;
        let cases: [(&str, u32, Check); 5] = [
            ("{ broken", 0o600, |e| {
                matches!(e, McpFileError::NotJson { .. })
            }),
            ("// comment\n{}", 0o600, |e| {
                matches!(e, McpFileError::NotJson { .. })
            }),
            ("[1]", 0o600, |e| matches!(e, McpFileError::NotAnObject(_))),
            (r#"{"mcp": 1}"#, 0o600, |e| {
                matches!(e, McpFileError::McpNotAnObject(_))
            }),
            (r#"{"mcp": {}}"#, 0o666, |e| {
                matches!(e, McpFileError::Loose(_))
            }),
        ];
        for (text, mode, expected) in cases {
            set(text, mode);
            let err = add_user_server(&dir, &loaded, "a", &plain()).unwrap_err();
            assert!(expected(&err), "{text}: {err}");
            let err = remove_user_server(&dir, "a").unwrap_err();
            assert!(expected(&err), "{text}: {err}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        std::fs::remove_file(&path).unwrap();

        // A link at the path: refused, its target untouched.
        let target = tmp.path().join("elsewhere.json");
        std::fs::write(&target, r#"{"mcp": {"a": 1}}"#).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(matches!(
            add_user_server(&dir, &loaded, "b", &plain()),
            Err(McpFileError::Symlink(_))
        ));
        assert!(matches!(
            remove_user_server(&dir, "a"),
            Err(McpFileError::Symlink(_))
        ));
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            r#"{"mcp": {"a": 1}}"#
        );
        assert!(path.symlink_metadata().unwrap().file_type().is_symlink());
        std::fs::remove_file(&path).unwrap();

        // A folder at the path.
        std::fs::create_dir(&path).unwrap();
        assert!(matches!(
            add_user_server(&dir, &loaded, "b", &plain()),
            Err(McpFileError::NotAFile(_))
        ));
        std::fs::remove_dir(&path).unwrap();

        // A link planted at the temporary name is replaced, never written through.
        let victim = tmp.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        let tmp_name = dir.join(format!(".mcp.json.{}.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &tmp_name).unwrap();
        add_user_server(&dir, &loaded, "b", &plain()).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        assert!(!tmp_name.exists() && tmp_name.symlink_metadata().is_err());
        assert_eq!(read(&path)["mcp"]["b"], plain());
    }

    /// A folder the writer may not write: an error, the file as it was, nothing left behind.
    #[cfg(unix)]
    #[test]
    fn a_read_only_folder_is_an_error_and_the_file_stays() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("hae");
        let loaded = LoadedConfig::default();
        let path = add_user_server(&dir, &loaded, "a", &plain()).unwrap();
        let before = std::fs::read(&path).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let added = add_user_server(&dir, &loaded, "b", &plain());
        let removed = remove_user_server(&dir, "a");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(added, Err(McpFileError::Io { .. })), "{added:?}");
        assert!(
            matches!(removed, Err(McpFileError::Io { .. })),
            "{removed:?}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // A config folder that cannot be created.
        let locked = tmp.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
        let err = add_user_server(&locked.join("hae"), &loaded, "a", &plain());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(err, Err(McpFileError::Io { .. })), "{err:?}");
    }

    /// Writers in parallel (threads with their own descriptors, as processes would be) each
    /// land: the lock serialises the read-change-write.
    #[test]
    fn concurrent_writers_all_land() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("hae");
        std::fs::create_dir_all(&dir).unwrap();
        let names: Vec<String> = (0..16).map(|i| format!("s{i}")).collect();
        std::thread::scope(|scope| {
            for name in &names {
                let dir = &dir;
                scope.spawn(move || {
                    add_user_server(dir, &LoadedConfig::default(), name, &plain()).unwrap();
                });
            }
        });
        let doc = read(&dir.join("mcp.json"));
        let mut got: Vec<_> = doc["mcp"].as_object().unwrap().keys().cloned().collect();
        got.sort();
        let mut want = names.clone();
        want.sort();
        assert_eq!(got, want);
        std::thread::scope(|scope| {
            for name in names.iter().step_by(2) {
                let dir = &dir;
                scope.spawn(move || assert!(remove_user_server(dir, name).unwrap()));
            }
        });
        assert_eq!(
            read(&dir.join("mcp.json"))["mcp"]
                .as_object()
                .unwrap()
                .len(),
            8
        );
    }

    #[test]
    fn the_project_file_refuses_literals_and_a_jsonc() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let secret = local(&["srv"], json!({"API_KEY": "planted"}));
        assert!(matches!(
            add_project_server(root, "p", &secret),
            Err(McpFileError::Literal(_))
        ));
        assert!(!root.join("hae.json").exists());
        std::fs::write(root.join("hae.json"), r#"{"model": "m"}"#).unwrap();
        let path = add_project_server(root, "p", &local(&["srv"], json!({}))).unwrap();
        let doc = read(&path);
        assert_eq!(doc["model"], "m");
        assert_eq!(doc["mcp"]["p"]["command"], json!(["srv"]));
        std::fs::write(root.join("hae.jsonc"), "{}").unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            add_project_server(root, "q", &local(&["srv"], json!({}))),
            Err(McpFileError::ProjectJsonc)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
