//! The host's settings verbs (SETTINGS-UI.md §6, §8, ST2): `settings/get`, `set`, `confirm`,
//! `undo`, `seen` and `file`. The secret, sign-in and skill verbs stay stubs (`not_yet`) until
//! ST7a to ST7d.
//!
//! **Who is a person.** Every verb that writes passes [`gate::settings_write`]: a paired
//! WebSocket a person reads with the trust screen, never stdio (so never ACP, `--stdio` or a
//! script), never an auto-responding connection. `[A3]`: holding the pairing token is the bar, so
//! nothing here trusts what the connection says beyond that; every class below must hold against
//! a program that acts as the page.
//!
//! **How a change set is decided** ([`plan`]), by structure rather than by names:
//!
//! 1. each change names a row of the table (`hae_config::settings`) or a whole entry of one of
//!    its maps, by segments (`[A1]`); its value passes the row's kind and `[A2]`
//!    (`Row::check`); a row the page does not offer yet is `never` (the audit's §4.1);
//! 2. the person's files are edited **in memory** and loaded, before and after, with the same
//!    options as every new chat (`Host::reload_options`), in a private folder of their own: an
//!    edit that does not load is refused, and nothing is written (D7);
//! 3. **every** row of the table is compared between the two loads (effective values, `[A9]`),
//!    not only the rows asked for: a change that loosens something else by side effect is
//!    caught (R10). The class of the set is the strictest class of any row that moved, with the
//!    guards ST0 left (`EnvKey` `[A5]`, `NoSignIn` `[A11]`, `PreTool` `[A9]`);
//! 4. an **invariant** is then checked on the two loads, independent of the table (§6.2, R13):
//!    the isolation is not turned off or widened, YOLO is not the start mode, no provider that
//!    holds a key (from the environment, the settings file, a header) gets a new destination, no
//!    key variable, key file or forge token variable changes, no forge host with a stored
//!    sign-in (or of kind GitHub) changes kind, network or certificate, an existing server does
//!    not get a new address or program, and no new `{env:}` or `{file:}` is read.
//!
//! A direct set is written at once; a confirmed one is answered with the host's own view and a
//! hash, and is written only by a `settings/confirm` on the same connection, with that hash,
//! 300 ms to 120 s later, single use, while the file is at the revision it was drawn from (R3).
//! Every write is in the settings log (`hae_config::settings_log`); an undo is a new change set
//! decided exactly as `settings/set` (`[A12]`, R11).
//!
//! `[A7]`: what `settings/get` served a connection, and its pending confirmation, live in
//! [`Memory`], owned by [`crate::Host`], keyed by the connection's id and dropped when the
//! connection closes.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hae_config::settings::{self as table, Guard, Kind, MAPS, MapDef, NOT_IN_PAGE, ROWS, Row};
use hae_config::settings_log::{self as log, Viewer};
use hae_config::write::{self, ABSENT, Change, Snapshot, WriteError};
use hae_config::{ConfigError, ConfigOrigin, LoadOptions, LoadedConfig};
use hae_protocol::visible;
use hae_protocol::wire::{
    Empty, RpcError, SettingClass, SettingMap, SettingOrigin, SettingRow, SettingsChangedParams,
    SettingsConfirmLine, SettingsConfirmParams, SettingsConfirmation, SettingsFile,
    SettingsFileFix, SettingsFileParams, SettingsFileState, SettingsGetParams, SettingsGetResult,
    SettingsRefusal, SettingsSaved, SettingsSeenParams, SettingsSetParams, SettingsSetResult,
    SettingsUndoParams, codes,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::Slots;
use crate::gate::{self, ConfirmCheck};

#[cfg(test)]
mod tests;

/// The terminal of `hae serve` (its `Notice`): a confirmed change is said there (§6.5).
pub type Terminal = Arc<dyn Fn(String) + Send + Sync>;

/// Recent changes served by `settings/get` (§8.2).
const RECENT: usize = 20;
/// A change set holds 1 to this many changes (§8.3).
const MAX_CHANGES: usize = 16;

/// The guard's sentence when a provider's key would come from this computer (`[A5]`).
const ENV_KEY: &str =
    "This computer provides this provider's key, so its address is changed in the settings file.";
/// `[A11]`: a host of kind GitHub.
const GITHUB: &str =
    "A GitHub host's kind, network and certificate are not changed from this page.";
/// An existing server's address or program (the invariant).
const SERVER_TARGET: &str =
    "A server's address or program is not changed in place: remove it and add it again.";
/// A server that a command or the registry added lives in the server list (`mcp.json`).
const MCP_LIST: &str =
    "This server was added from the registry or by a command; it is changed in Connections.";
/// The invariant's sentence for anything that reads a file or a variable into a value.
const READS: &str = "A value written here never names a file or a variable.";

/// A path served, and the `h` it was served with.
type ServedPaths = HashMap<Vec<String>, String>;

/// What one connection was served, and what it has pending.
#[derive(Debug, Default)]
pub struct Served {
    /// The paths of the rows and entries `settings/get` served, with the `h` of each. An entry
    /// changed whole is checked against the `h` served here (the page is shown its fields, not
    /// the entry).
    paths: ServedPaths,
    /// The maps it served (a new entry needs its map).
    maps: HashSet<Vec<String>>,
    /// The one confirmation drawn for it (R3: one per connection; a newer one replaces it).
    pending: Option<Pending>,
    /// Direct writes of the last minute (`[A8]` (c)).
    direct: VecDeque<Instant>,
    /// Confirmations drawn in the last minute (R3).
    confirms: VecDeque<Instant>,
}

/// A confirmation drawn and not yet used.
#[derive(Debug, Clone)]
struct Pending {
    id: String,
    hash: String,
    at: Instant,
    /// The file's revision it was drawn from.
    rev: String,
    what: Pend,
}

#[derive(Debug, Clone)]
enum Pend {
    /// A change set (`settings/set`, or `settings/undo` of `undoes`).
    Changes { reqs: Vec<Req>, undoes: Option<u64> },
    /// `settings/file { fix: private }`.
    Private,
}

/// Per connection: [`Served`]. One per host.
#[derive(Default)]
pub struct Memory {
    conns: Mutex<HashMap<String, Served>>,
    terminal: Mutex<Option<Terminal>>,
}

impl std::fmt::Debug for Memory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Memory")
            .field("conns", &self.len())
            .finish()
    }
}

impl Memory {
    /// The connection closed: what it was served goes with it.
    pub fn forget(&self, conn: &str) {
        self.lock().remove(conn);
    }

    /// How many connections hold something (tests).
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Where a confirmed change is said (`hae serve`'s terminal).
    pub fn set_terminal(&self, terminal: Terminal) {
        *self.terminal.lock().unwrap_or_else(|e| e.into_inner()) = Some(terminal);
    }

    fn say(&self, line: String) {
        let terminal = self
            .terminal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(say) = terminal {
            say(line);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Served>> {
        self.conns.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with<T>(&self, conn: &str, f: impl FnOnce(&mut Served) -> T) -> T {
        f(self.lock().entry(conn.to_owned()).or_default())
    }
}

/// A -32023 error: `data.reason` and, when one key is at fault, `data.key` (§8.3).
pub fn refusal(reason: SettingsRefusal, message: &str, key: Option<&str>) -> RpcError {
    let mut data = json!({ "reason": reason });
    if let Some(key) = key {
        data["key"] = json!(visible(key));
    }
    RpcError {
        code: codes::SETTINGS_REFUSED,
        message: format!("settings: {message}"),
        data: Some(data),
    }
}

fn refuse(reason: SettingsRefusal, message: &str) -> RpcError {
    refusal(reason, message, None)
}

fn refuse_at(reason: SettingsRefusal, message: &str, path: &[String]) -> RpcError {
    refusal(reason, message, Some(&table::shown_key(path)))
}

fn never(path: &[String], why: &str) -> RpcError {
    refuse_at(SettingsRefusal::Never, why, path)
}

/// `bad_value` with its fixed `why` (§8.3): never serde's message, never the value.
fn bad_value(path: &[String], why: &str) -> RpcError {
    let key = table::shown_key(path);
    let mut e = refusal(
        SettingsRefusal::BadValue,
        &format!("{} takes {why}", visible(&key)),
        Some(&key),
    );
    if let Some(data) = e.data.as_mut() {
        data["why"] = json!(why);
    }
    e
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    // serde's message can quote what was sent; a fixed sentence instead (R5).
    serde_json::from_value(params).map_err(|_| RpcError {
        code: codes::INVALID_PARAMS,
        message: "invalid params".into(),
        data: None,
    })
}

fn to_value<T: Serialize>(value: T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|_| RpcError {
        code: codes::INTERNAL_ERROR,
        message: "internal error".into(),
        data: None,
    })
}

fn file_refused(message: &str) -> RpcError {
    refuse(SettingsRefusal::FileRefused, message)
}

/// The refusal of a writer error: the state's sentence (§7.4), never the file's text.
fn write_error(e: &WriteError) -> RpcError {
    match e {
        WriteError::Stale { key } => refusal(
            SettingsRefusal::Stale,
            "this was changed outside this page a moment ago",
            Some(key),
        ),
        WriteError::Parse { .. } | WriteError::NotAnObject { .. } => refuse(
            SettingsRefusal::FileInvalid,
            "your settings file cannot be read; nothing can be saved until it is fixed",
        ),
        WriteError::Symlink(_) => file_refused(
            "your settings file is a link to another file; Haecceity does not write through links",
        ),
        WriteError::Loose(_) => file_refused(
            "other accounts on this computer can change your settings file; Haecceity does not save to it while they can",
        ),
        WriteError::NotAFile(_) => file_refused("Haecceity has no settings file it can write"),
        WriteError::Reference(key) => refusal(
            SettingsRefusal::BadValue,
            "a value that does not name a file or a variable",
            Some(key),
        ),
        WriteError::Io { .. } => file_refused("your settings file cannot be written"),
    }
}

// ---- What a call knows ------------------------------------------------------------------------

/// The config and the folders one call works with.
struct Ctx {
    options: Option<LoadOptions>,
    loaded: LoadedConfig,
    load_error: Option<ConfigError>,
    user_dir: Option<PathBuf>,
    state: Option<PathBuf>,
    data: PathBuf,
    secrets: Vec<String>,
}

impl Ctx {
    fn new(slots: &Slots) -> Self {
        let host = slots.host();
        let options = host.reload_options().cloned();
        let (loaded, load_error) = match options.as_ref().map(hae_config::load) {
            Some(Ok(loaded)) => (loaded, None),
            Some(Err(e)) => (host.loaded().clone(), Some(e)),
            None => (host.loaded().clone(), None),
        };
        let user_dir = (loaded.user_dir.clone())
            .or_else(|| options.as_ref().and_then(|o| o.global_dir.clone()));
        let mut secrets = hae_core::commands::secrets_of(&loaded);
        secrets.extend(hae_core::commands::sign_in_secrets(host.data_dir()));
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        secrets.dedup();
        Self {
            options,
            loaded,
            load_error,
            user_dir,
            state: host.state_dir().map(Path::to_path_buf),
            data: host.data_dir().to_path_buf(),
            secrets,
        }
    }

    fn env(&self) -> &std::collections::BTreeMap<String, String> {
        static EMPTY: std::sync::OnceLock<std::collections::BTreeMap<String, String>> =
            std::sync::OnceLock::new();
        self.options
            .as_ref()
            .map_or_else(|| EMPTY.get_or_init(Default::default), |o| &o.env)
    }

    /// The folders a write needs, or why there is none.
    fn writable(&self) -> Result<(&Path, &Path, &LoadOptions), RpcError> {
        let options = self.options.as_ref().ok_or_else(|| {
            file_refused("this Haecceity does not read its settings again while it runs")
        })?;
        let user = (self.user_dir.as_deref()).ok_or_else(|| {
            file_refused("Haecceity has no settings file it can write on this computer")
        })?;
        let state = (self.state.as_deref())
            .ok_or_else(|| file_refused("Haecceity has no folder for the record of changes"))?;
        Ok((user, state, options))
    }
}

fn snapshot(ctx: &Ctx) -> Result<Snapshot, RpcError> {
    let (user, _, _) = ctx.writable()?;
    write::snapshot(user).map_err(|e| write_error(&e))
}

// ---- Values: effective, default, as shown -----------------------------------------------------

fn config_json(config: &hae_config::Config) -> Value {
    serde_json::to_value(config).unwrap_or(Value::Null)
}

/// The value at `path` (`null` when absent).
fn at<S: AsRef<str>>(value: &Value, path: &[S]) -> Value {
    path.iter()
        .try_fold(value, |v, s| v.as_object()?.get(s.as_ref()))
        .cloned()
        .unwrap_or(Value::Null)
}

fn exists<S: AsRef<str>>(value: &Value, path: &[S]) -> bool {
    path.iter()
        .try_fold(value, |v, s| v.as_object()?.get(s.as_ref()))
        .is_some_and(|v| !v.is_null())
}

/// Every path a pattern names in any of `values`: itself, or one per entry id under its `*`.
fn expand(pattern: &str, values: &[&Value]) -> Vec<Vec<String>> {
    let segs: Vec<&str> = pattern.split('.').collect();
    let Some(star) = segs.iter().position(|s| *s == "*") else {
        return vec![segs.iter().map(|s| (*s).to_owned()).collect()];
    };
    let mut ids = BTreeSet::new();
    for v in values {
        if let Value::Object(entries) = at(v, &segs[..star]) {
            ids.extend(entries.keys().cloned());
        }
    }
    ids.into_iter()
        .map(|id| {
            let mut path: Vec<String> = segs[..star].iter().map(|s| (*s).to_owned()).collect();
            path.push(id);
            path.extend(segs[star + 1..].iter().map(|s| (*s).to_owned()));
            path
        })
        .collect()
}

fn replace_all(value: &Value, f: &impl Fn(&str) -> String) -> Value {
    match value {
        Value::String(s) => Value::String(f(s)),
        Value::Array(a) => a.iter().map(|v| replace_all(v, f)).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (f(k), replace_all(v, f))).collect(),
        other => other.clone(),
    }
}

/// `scheme://host[:port]`, and `/…` when the address had more (a path or a query can carry a
/// token, S1's rule for servers).
fn url_shown(s: &str) -> String {
    let Some(i) = s.find("://") else {
        return "…".into();
    };
    let rest = &s[i + 3..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let more = if end < rest.len() && &rest[end..] != "/" {
        "/…"
    } else {
        ""
    };
    format!("{}://{host}{more}", &s[..i])
}

fn is_url(row: &Row) -> bool {
    row.pattern.ends_with("url")
}

/// The value of a row as it may leave the host (R6): a secret map as its names, a key as
/// whether it is set, an address as its origin, every known secret replaced, and (`effective`)
/// every `{env:}`/`{file:}` value put back as its placeholder.
fn shown(ctx: &Ctx, row: &Row, value: &Value, effective: bool) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    if matches!(row.kind, Kind::SecretMap(_))
        || log::secret_path(&row.segments().collect::<Vec<_>>())
    {
        return match value {
            Value::Object(o) => json!(o.keys().collect::<Vec<_>>()),
            _ => json!({ "set": true }),
        };
    }
    let mut v = value.clone();
    if effective {
        let pairs = &ctx.loaded.substitutions;
        v = replace_all(&v, &|s: &str| {
            pairs.iter().fold(s.to_owned(), |s, (value, placeholder)| {
                s.replace(value, placeholder)
            })
        });
    }
    let secrets = &ctx.secrets;
    v = replace_all(&v, &|s: &str| {
        secrets.iter().fold(s.to_owned(), |s, secret| {
            s.replace(secret.as_str(), log::HIDDEN)
        })
    });
    if is_url(row) {
        v = replace_all(&v, &|s: &str| url_shown(s));
    }
    v
}

/// The value as one line of a confirmation: words, never JSON.
fn words(ctx: &Ctx, row: Option<&Row>, value: Option<&Value>) -> String {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return "The default".into();
    };
    let v = match row {
        Some(row) => shown(ctx, row, value, false),
        None => value.clone(),
    };
    let text = match &v {
        Value::Bool(true) => "On".into(),
        Value::Bool(false) => "Off".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) if a.is_empty() => "None".into(),
        Value::Array(a) => a
            .iter()
            .map(|i| i.as_str().map_or_else(|| i.to_string(), str::to_owned))
            .collect::<Vec<_>>()
            .join(" "),
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| match v {
                Value::String(s) => format!("{k} = {s}"),
                v => format!("{k} = {v}"),
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::Null => "The default".into(),
    };
    let text: String = text.chars().take(400).collect();
    visible(&text)
}

/// A command, an address or a path is drawn in mono (§8.3).
fn mono(row: Option<&Row>) -> bool {
    row.is_some_and(|r| {
        matches!(r.kind, Kind::Words(_) | Kind::Path) || is_url(r) || r.pattern.ends_with("command")
    })
}

/// The host's own label of a row in a confirmation (P5): words for the rows the page can
/// confirm; the setting's name for any other.
fn label(path: &[String]) -> String {
    let Some(row) = table::row_for(path) else {
        return visible(&table::shown_key(path));
    };
    let text = match row.pattern {
        "tui.permission_mode" => "How a new chat starts",
        "mcp.*.type" => "What the server is",
        "mcp.*.command" => "The program",
        "mcp.*.cwd" => "The folder it starts in",
        "mcp.*.url" => "The address",
        "mcp.*.enabled" => "On",
        "forge.*.kind" => "Kind",
        "forge.*.allow_private" => "It is on my own network",
        "forge.*.ca_file" => "Its certificate",
        "web.enabled" => "Search the web and read pages",
        "web.allow_domains" => "Only these sites",
        "web.deny_domains" => "Never these sites",
        "team.publish" => "At the end of a session",
        "team.level" => "What is published",
        "team.chats.share" => "Sharing from a chat",
        "team.redact" => "Files never published",
        "team.redact_labels" => "Words never published",
        "extensions.project" => "Read this project's agents, commands and hooks",
        "verify.report" => "Say what was proved after each turn",
        "verify.trace" => "Keep a record of each chat's work",
        "verify.strict" => "Fail a run without a person when nothing was checked",
        "verify.protected" => "Files a turn must not change",
        "verify.ignore" => "Files that do not count",
        "verify.command" => "The check that proves the project works",
        "hooks.*.command" => "The hook's command",
        "hooks.*.event" => "When the hook runs",
        "hooks.*.enabled" => "The hook is on",
        "subagents.explore" => "Let the model hand a search to a helper",
        "subagents.parallel" => "Helpers at once",
        "subagents.batch" => "Several helpers in one request",
        "subagents.per_turn" => "Helpers in one turn",
        "subagents.tokens_per_turn" => "What helpers may spend in one turn",
        "subagents.seconds" => "How long one helper may run",
        "subagents.result_bytes" => "Longest result of a helper",
        "web.crawl.background" => "Read more pages in the background",
        "web.log" => "Keep a list of web requests",
        "mcp_catalog.url" => "The registry",
        _ => return visible(&table::shown_key(path)),
    };
    text.to_owned()
}

/// Where a key's value comes from (§10.1), and that file as shown.
fn origin(loaded: &LoadedConfig, path: &[String]) -> (SettingOrigin, Option<String>) {
    let Some(layer) = loaded.layer_of(&path.join(".")) else {
        return (SettingOrigin::Default, None);
    };
    let file = layer.path.as_deref();
    let is = |test: &dyn Fn(&Path) -> bool| file.is_some_and(test);
    let root = &loaded.project_root;
    let origin = match layer.origin {
        _ if is(&|p| {
            loaded
                .plugins
                .iter()
                .any(|plugin| p.starts_with(&plugin.dir))
        }) =>
        {
            SettingOrigin::Plugin
        }
        ConfigOrigin::Global if is(&|p| p.file_name() == Some("mcp.json".as_ref())) => {
            SettingOrigin::McpList
        }
        ConfigOrigin::Global => SettingOrigin::User,
        ConfigOrigin::EnvFile => SettingOrigin::HaeConfig,
        ConfigOrigin::Project
            if is(&|p| (hae_config::import::PROJECT_FILES.iter()).any(|f| p == root.join(f))) =>
        {
            SettingOrigin::Imported
        }
        ConfigOrigin::Project => SettingOrigin::Project,
        ConfigOrigin::EnvContent => SettingOrigin::HaeConfigContent,
        ConfigOrigin::Cli => SettingOrigin::CommandLine,
    };
    (origin, file.map(path_shown))
}

/// A path as shown in Details: the home folder as `~`.
fn path_shown(path: &Path) -> String {
    let text = path.display().to_string();
    let home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
    let text = match home {
        Some(h) if text.starts_with(&h) => format!("~{}", &text[h.len()..]),
        _ => text,
    };
    visible(&text)
}

// ---- Who holds what (the guards and the invariant) --------------------------------------------

/// The provider a row of `provider.*` or `providers.<id>.*` belongs to.
fn provider_of(path: &[String]) -> Option<String> {
    match path.first().map(String::as_str) {
        Some("provider") => Some(hae_config::DEFAULT_PROVIDER.to_owned()),
        Some("providers") => path.get(1).cloned(),
        _ => None,
    }
}

/// `[A5]`: this provider's key would come from this computer or the settings file (a literal
/// key, a key variable that is set, a dotenv file), or a header is sent with every request.
fn key_held(
    loaded: &LoadedConfig,
    env: &std::collections::BTreeMap<String, String>,
    id: &str,
) -> bool {
    let c = &loaded.config;
    let Some(p) = c.provider_config(id) else {
        return false;
    };
    let set = |name: &String| env.get(name).is_some_and(|v| !v.trim().is_empty());
    p.api_key.is_some()
        || p.api_key_env.iter().any(set)
        || !p.headers.is_empty()
        || (id == hae_config::DEFAULT_PROVIDER && c.provider.env_file.is_some())
}

/// `[A11]`: a host Haecceity holds a sign-in for: a stored one, or a set token variable.
fn signed_in(ctx: &Ctx, configs: &[&Value], host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let stored = std::fs::read_dir(ctx.data.join(hae_forge::auth::AUTH_DIR).join(&host))
        .is_ok_and(|mut d| d.next().is_some());
    let token = configs.iter().any(|c| {
        at(c, &["forge", host.as_str(), "token_env"])
            .as_str()
            .is_some_and(|name| ctx.env().get(name).is_some_and(|v| !v.trim().is_empty()))
    });
    stored || token
}

/// `[A11]`: `github.com`, or a host whose kind is GitHub on either side of the change.
fn github(configs: &[&Value], host: &str) -> bool {
    host.eq_ignore_ascii_case("github.com")
        || configs.iter().any(|c| {
            at(c, &["forge", host, "kind"])
                .as_str()
                .is_some_and(|k| k.eq_ignore_ascii_case("github"))
        })
}

// ---- A change set ------------------------------------------------------------------------------

/// One change as asked (the page's `SettingChange`, or an undo's).
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Req {
    path: Vec<String>,
    value: Option<Value>,
    h: String,
}

/// What a change set will do, as decided by the host.
#[derive(Debug, Clone)]
struct Plan {
    changes: Vec<Change>,
    class: SettingClass,
    weakening: bool,
    means: Vec<String>,
    title: String,
    lines: Vec<SettingsConfirmLine>,
    keys: Vec<String>,
}

/// What a path names: one row, or a whole entry of a map.
#[derive(Clone, Copy)]
enum Target {
    Row(&'static Row),
    Entry(&'static MapDef),
}

/// An id of a map's kind (`SettingIdKind`): a name, a host name, a model reference.
fn id_ok(map: &MapDef, id: &str) -> bool {
    use hae_protocol::wire::SettingIdKind as K;
    let printable = !id.is_empty() && !id.chars().any(|c| c.is_control() || c.is_whitespace());
    printable
        && match map.id {
            K::Name => {
                id.len() <= 32
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            }
            K::Host => {
                id.len() <= 253
                    && id.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']')
                    })
            }
            K::Model => id.len() <= 200 && !id.contains(['{', '}', '"']),
        }
}

/// The map a row's `*` belongs to, and the index of its id.
fn map_of_row(row: &Row) -> Option<(&'static MapDef, usize)> {
    let star = row.segments().position(|s| s == "*")?;
    let prefix: Vec<&str> = row.segments().take(star).collect();
    MAPS.iter()
        .find(|m| m.key.split('.').eq(prefix.iter().copied()))
        .map(|m| (m, star))
}

/// Whether some row lies under `path` (a field object of an entry, `oauth`).
fn rows_under(path: &[String]) -> bool {
    ROWS.iter().any(|r| {
        let segs: Vec<&str> = r.segments().collect();
        segs.len() > path.len()
            && segs
                .iter()
                .zip(path)
                .all(|(p, s)| *p == "*" || *p == s.as_str())
    })
}

/// Checks one field (or object of fields) of an entry set whole: its row, the page, the kind.
fn check_fields(path: &[String], value: &Value) -> Result<(), RpcError> {
    let Value::Object(fields) = value else {
        return Err(bad_value(path, "an entry with its fields"));
    };
    for (name, v) in fields {
        let mut sub = path.to_vec();
        sub.push(name.clone());
        if let Some(row) = table::row_for(&sub) {
            if !row.page {
                return Err(never(&sub, NOT_IN_PAGE));
            }
            if !v.is_null() {
                row.check(v).map_err(|why| bad_value(&sub, &why))?;
            }
        } else if v.is_object() && rows_under(&sub) {
            check_fields(&sub, v)?;
        } else {
            return Err(refuse_at(
                SettingsRefusal::UnknownKey,
                "this version of Haecceity has no such setting",
                &sub,
            ));
        }
    }
    Ok(())
}

/// Step 1 of [`plan`] for one change: what it names, and that it may name it from the page.
fn target(ctx: &Ctx, req: &Req) -> Result<Target, RpcError> {
    let path = &req.path;
    let unknown = || {
        refuse_at(
            SettingsRefusal::UnknownKey,
            "this version of Haecceity has no such setting",
            path,
        )
    };
    let shape = (1..=8).contains(&path.len())
        && path
            .iter()
            .all(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control));
    if !shape {
        return Err(unknown());
    }
    let target = match (table::row_for(path), table::map_for(path)) {
        (Some(row), _) => Target::Row(row),
        (None, Some(map)) => Target::Entry(map),
        (None, None) => return Err(unknown()),
    };
    let (map, id_at) = match target {
        Target::Row(row) => match map_of_row(row) {
            Some((m, i)) => (Some(m), i),
            None => (None, 0),
        },
        Target::Entry(m) => (Some(m), path.len() - 1),
    };
    if let Some(map) = map
        && !id_ok(map, &path[id_at])
    {
        return Err(bad_value(path, "a name of letters, digits, _ and -"));
    }
    // A server the server list holds (the registry's, `hae mcp add`'s) is that file's.
    if path[0] == "mcp" && path.len() >= 2 {
        let name = &path[1];
        let listed = ctx.loaded.tool_mcp_servers.contains(name)
            || origin(&ctx.loaded, &path[..2]).0 == SettingOrigin::McpList;
        if listed {
            return Err(never(path, MCP_LIST));
        }
    }
    match target {
        Target::Row(row) => {
            if !row.page {
                return Err(never(path, NOT_IN_PAGE));
            }
            if let Some(v) = &req.value {
                let sub = path.len() > row.segments().count();
                match row.kind {
                    // One name of a map: its value, checked as the map would be.
                    Kind::Map(_) if sub => {
                        let mut one = serde_json::Map::new();
                        one.insert(path[path.len() - 1].clone(), v.clone());
                        row.check(&Value::Object(one))
                    }
                    _ => row.check(v),
                }
                .map_err(|why| bad_value(path, &why))?;
            }
        }
        Target::Entry(map) => {
            if !map.page {
                return Err(never(path, NOT_IN_PAGE));
            }
            if let Some(v) = &req.value {
                if write::names_a_reference(v) {
                    return Err(bad_value(path, READS));
                }
                check_fields(path, v)?;
            }
        }
    }
    Ok(target)
}

/// Sets or removes `path` in `value` (the in-memory edit of [`plan`]); `Err` when a parent on
/// the way is not an object.
fn edit(value: &mut Value, path: &[String], new: Option<&Value>) -> Result<(), ()> {
    if !value.is_object() {
        *value = json!({});
    }
    let (last, parents) = path.split_last().ok_or(())?;
    let mut here = value;
    for seg in parents {
        let obj = here.as_object_mut().ok_or(())?;
        if new.is_none() && !obj.contains_key(seg) {
            return Ok(());
        }
        here = obj.entry(seg.clone()).or_insert_with(|| json!({}));
        if !here.is_object() {
            return Err(());
        }
    }
    let obj = here.as_object_mut().ok_or(())?;
    match new {
        Some(v) => {
            obj.insert(last.clone(), v.clone());
        }
        None => {
            obj.remove(last);
        }
    }
    Ok(())
}

/// A private folder of the state folder that holds one candidate settings file while it loads.
struct CheckDir(PathBuf);

impl CheckDir {
    fn new(state: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(state)?;
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
        let name: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let dir = state.join(format!(".settings-check-{name}"));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for CheckDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Loads `value` as the person's settings file, with the server list beside it, with the
/// options of every new chat (D7: an edit is loaded before it is written).
fn load_candidate(
    options: &LoadOptions,
    user_dir: &Path,
    state: &Path,
    value: &Value,
) -> Result<LoadedConfig, ConfigError> {
    use std::os::unix::fs::OpenOptionsExt;
    let io = |e: std::io::Error| ConfigError::Io {
        path: PathBuf::from("settings check"),
        source: e,
    };
    let dir = CheckDir::new(state).map_err(io)?;
    let write = |name: &str, bytes: &[u8]| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dir.0.join(name))?;
        f.write_all(bytes)
    };
    write("hae.json", value.to_string().as_bytes()).map_err(io)?;
    let list = user_dir.join("mcp.json");
    if std::fs::symlink_metadata(&list).is_ok_and(|m| m.is_file()) {
        let bytes = std::fs::read(&list).map_err(io)?;
        write("mcp.json", &bytes).map_err(io)?;
    }
    let mut options = options.clone();
    options.global_dir = Some(dir.0.clone());
    hae_config::load(&options)
}

/// A fixed sentence for a load that failed: where, never the text of a file or a value.
fn load_problem(e: &ConfigError) -> String {
    match e {
        ConfigError::Invalid { at, .. } => {
            format!("a value Haecceity can load (at {})", visible(at))
        }
        _ => "settings Haecceity can load".into(),
    }
}

/// Decides a change set: steps 1 to 4 of the module's comment. `served`: the paths
/// `settings/get` served this connection (P6; an undo has none to check).
fn plan(
    ctx: &Ctx,
    snap: &Snapshot,
    reqs: &[Req],
    served: Option<(&ServedPaths, &HashSet<Vec<String>>)>,
) -> Result<Plan, RpcError> {
    let (user_dir, state, options) = ctx.writable()?;
    if reqs.is_empty() || reqs.len() > MAX_CHANGES {
        return Err(refuse(SettingsRefusal::BadValue, "send 1 to 16 changes"));
    }
    let mut targets = Vec::new();
    for req in reqs {
        targets.push(target(ctx, req)?);
    }
    for (i, a) in reqs.iter().enumerate() {
        for b in &reqs[i + 1..] {
            let n = a.path.len().min(b.path.len());
            if a.path[..n] == b.path[..n] {
                return Err(bad_value(&b.path, "one change per setting"));
            }
        }
    }
    if let Some((paths, maps)) = served {
        for req in reqs {
            let shown = (1..=req.path.len()).any(|n| paths.contains_key(&req.path[..n]));
            let new_entry =
                req.h == ABSENT && (1..req.path.len()).any(|n| maps.contains(&req.path[..n]));
            if !(shown || new_entry) {
                return Err(refuse_at(
                    SettingsRefusal::GetRequired,
                    "this was changed outside this page a moment ago",
                    &req.path,
                ));
            }
        }
    }
    let mut changes: Vec<Change> = reqs
        .iter()
        .map(|r| Change {
            path: r.path.clone(),
            value: r.value.clone(),
            h: Some(r.h.clone()),
        })
        .collect();
    // `[A5]` (c): a provider the page adds reads no key variable.
    let known = ctx.loaded.config.provider_ids();
    let mut added = BTreeSet::new();
    for req in reqs.iter().filter(|r| r.value.is_some()) {
        if req.path[0] == "providers"
            && let Some(id) = req.path.get(1)
            && !known.contains(id)
            && snap.get(&req.path[..2]).is_none()
        {
            added.insert(id.clone());
        }
    }
    for id in added {
        let path = vec!["providers".to_owned(), id, "api_key_env".to_owned()];
        if !changes.iter().any(|c| c.path == path) {
            changes.push(Change {
                h: Some(snap.h(&path)),
                path,
                value: Some(json!([])),
            });
        }
    }
    let mut after_value = snap.value.clone();
    for c in &changes {
        edit(&mut after_value, &c.path, c.value.as_ref())
            .map_err(|()| bad_value(&c.path, "a place your settings file can hold"))?;
    }
    let before = load_candidate(options, user_dir, state, &snap.value).ok();
    let after = load_candidate(options, user_dir, state, &after_value)
        .map_err(|e| bad_value(&reqs[0].path, &load_problem(&e)))?;
    let (class, weakening, means) = classify(ctx, snap, before.as_ref(), &after, reqs, &targets)?;
    invariant(ctx, before.as_ref().unwrap_or(&ctx.loaded), &after)?;
    let (title, lines) = view(ctx, snap, reqs);
    Ok(Plan {
        changes,
        class,
        weakening,
        means,
        title,
        lines,
        keys: reqs.iter().map(|r| table::shown_key(&r.path)).collect(),
    })
}

/// Step 3: every row of the table between the two loads.
fn classify(
    ctx: &Ctx,
    snap: &Snapshot,
    before: Option<&LoadedConfig>,
    after: &LoadedConfig,
    reqs: &[Req],
    targets: &[Target],
) -> Result<(SettingClass, bool, Vec<String>), RpcError> {
    let a = config_json(&after.config);
    // A file that does not load now: only the rows asked for, from the file's own values.
    let Some(before) = before else {
        let mut class = SettingClass::Direct;
        let mut weak = false;
        let mut means = Vec::new();
        for (req, target) in reqs.iter().zip(targets) {
            let row = match target {
                Target::Row(row) => *row,
                Target::Entry(_) => {
                    return Err(refuse(
                        SettingsRefusal::FileInvalid,
                        "your settings file does not load; only one setting at a time can be put back to its default until it does",
                    ));
                }
            };
            let old = snap.get(&req.path).cloned().unwrap_or(Value::Null);
            let new = req.value.clone().unwrap_or(Value::Null);
            match row.class_of(&old, &new) {
                SettingClass::Direct => {}
                SettingClass::Never => return Err(never(&req.path, row.why)),
                SettingClass::Confirmed => {
                    class = SettingClass::Confirmed;
                    weak |= row.weakening;
                    means.push(row.why.to_owned());
                }
            }
        }
        return Ok((class, weak, means));
    };
    let b = config_json(&before.config);
    let mut class = SettingClass::Direct;
    let mut weak = false;
    let mut means: Vec<String> = Vec::new();
    let mut confirm = |why: &str, weakening: bool, means: &mut Vec<String>| {
        class = SettingClass::Confirmed;
        weak |= weakening;
        if !why.is_empty() && !means.iter().any(|m| m == why) {
            means.push(why.to_owned());
        }
    };
    let mut added_entries = BTreeSet::new();
    for row in ROWS {
        let star = row.segments().position(|s| s == "*");
        for path in expand(row.pattern, &[&b, &a]) {
            let (old, new) = (at(&b, &path), at(&a, &path));
            if old == new {
                continue;
            }
            if let Some(i) = star {
                let entry = &path[..=i];
                match (exists(&b, entry), exists(&a, entry)) {
                    // An entry that is gone runs nothing and receives nothing, but a hook before
                    // a tool was a guard the person built (`[A9]`).
                    (true, false) => {
                        let pre_tool = row.guard == Guard::PreTool
                            && at(&b, &[entry, &["event".to_owned()]].concat()) == "pre_tool";
                        if pre_tool {
                            confirm(row.why, row.weakening, &mut means);
                        }
                        continue;
                    }
                    (false, true) => {
                        added_entries.insert(entry.to_vec());
                    }
                    _ => {}
                }
            }
            let asked = reqs.iter().find(|r| r.path == path);
            let mut c = if row.kind == Kind::Rules {
                // Rules are decided from the file's own text, in its order (the loaded value
                // groups them by tool).
                match asked {
                    Some(r) => row.class_of(
                        &snap.get(&path).cloned().unwrap_or(Value::Null),
                        r.value.as_ref().unwrap_or(&Value::Null),
                    ),
                    None => SettingClass::Confirmed,
                }
            } else {
                row.class_of(&old, &new)
            };
            let mut why = row.why.to_owned();
            match row.guard {
                Guard::EnvKey if c != SettingClass::Direct => {
                    let id = provider_of(&path).unwrap_or_default();
                    if key_held(before, ctx.env(), &id) || key_held(after, ctx.env(), &id) {
                        c = SettingClass::Never;
                        why = ENV_KEY.to_owned();
                    }
                }
                Guard::NoSignIn if c != SettingClass::Direct => {
                    let host = &path[1];
                    if github(&[&b, &a], host) {
                        c = SettingClass::Never;
                        why = GITHUB.to_owned();
                    } else if signed_in(ctx, &[&b, &a], host) {
                        c = SettingClass::Never;
                        why = format!("Sign out of {} first.", visible(host));
                    }
                }
                Guard::PreTool => {
                    let event = &[&path[..path.len() - 1], &["event".to_owned()]].concat();
                    let pre_tool = at(&b, event) == "pre_tool" || at(&a, event) == "pre_tool";
                    if pre_tool && new != Value::Bool(true) && !new.is_null() {
                        c = SettingClass::Confirmed;
                    }
                }
                _ => {}
            }
            match c {
                SettingClass::Direct => {}
                SettingClass::Never => {
                    let why = if why.is_empty() { NOT_IN_PAGE } else { &why };
                    return Err(never(&path, why));
                }
                SettingClass::Confirmed => confirm(&why, row.weakening, &mut means),
            }
        }
    }
    for entry in &added_entries {
        if let Some(map) = table::map_for(entry)
            && map.add == SettingClass::Confirmed
        {
            confirm(
                "This adds something every later chat uses.",
                false,
                &mut means,
            );
        }
    }
    Ok((class, weak, means))
}

/// Step 4, R13: what no sequence of settings calls may do, checked on the loads, whatever the
/// rows say.
fn invariant(ctx: &Ctx, before: &LoadedConfig, after: &LoadedConfig) -> Result<(), RpcError> {
    let (b, a) = (config_json(&before.config), config_json(&after.config));
    let p = |s: &[&str]| s.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
    let strings = |v: Value| -> BTreeSet<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|i| i.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    // The isolation: never turned off, nothing more outside it (`[A4]`).
    let iso = p(&["isolation", "children"]);
    if at(&a, &iso) == "off" && at(&b, &iso) != "off" {
        return Err(never(&iso, table::row_for(&iso).map_or("", |r| r.why)));
    }
    let outside = p(&["isolation", "outside"]);
    if !strings(at(&a, &outside)).is_subset(&strings(at(&b, &outside))) {
        return Err(never(
            &outside,
            table::row_for(&outside).map_or("", |r| r.why),
        ));
    }
    // YOLO is never a start mode (R9).
    let mode = p(&["tui", "permission_mode"]);
    if at(&a, &mode) == "yolo" {
        return Err(never(
            &mode,
            "YOLO can only be turned on when Haecceity is started.",
        ));
    }
    // `[A5]`: a key or a variable already held never goes to a new destination.
    let ids: BTreeSet<String> = (before.config.provider_ids().into_iter())
        .chain(after.config.provider_ids())
        .collect();
    for id in ids {
        let Some(pa) = after.config.provider_config(&id) else {
            continue;
        };
        let pb = before.config.provider_config(&id);
        let key = if id == hae_config::DEFAULT_PROVIDER {
            p(&["provider", "base_url"])
        } else {
            p(&["providers", &id, "base_url"])
        };
        let moved = pb
            .as_ref()
            .is_none_or(|pb| pb.base_url != pa.base_url || pb.dialect != pa.dialect);
        let held = key_held(after, ctx.env(), &id) || key_held(before, ctx.env(), &id);
        if moved && held {
            return Err(never(&key, ENV_KEY));
        }
        if let Some(pb) = pb
            && (pb.api_key != pa.api_key || pb.api_key_env != pa.api_key_env)
        {
            let at = key[..key.len() - 1]
                .iter()
                .cloned()
                .chain(["api_key_env".to_owned()]);
            return Err(never(
                &at.collect::<Vec<_>>(),
                "The variables read for a key are changed in your settings file, by hand.",
            ));
        }
    }
    if before.config.provider.env_file != after.config.provider.env_file {
        return Err(never(
            &p(&["provider", "env_file"]),
            "A file read for a key is changed in your settings file, by hand.",
        ));
    }
    // `[A5]`, `[A11]`: forges.
    let hosts = expand("forge.*", &[&b, &a]);
    for host_path in hosts {
        let host = &host_path[1];
        let field = |v: &Value, f: &str| at(v, &[&host_path[..], &[f.to_owned()]].concat());
        if field(&b, "token_env") != field(&a, "token_env") {
            return Err(never(
                &[&host_path[..], &["token_env".to_owned()]].concat(),
                "A forge's token variable is named in your settings file, by hand.",
            ));
        }
        let loosened = field(&b, "kind") != field(&a, "kind")
            || (field(&a, "allow_private") == true && field(&b, "allow_private") != true)
            || (!field(&a, "ca_file").is_null() && field(&a, "ca_file") != field(&b, "ca_file"));
        if loosened {
            if github(&[&b, &a], host) {
                return Err(never(&host_path, GITHUB));
            }
            if signed_in(ctx, &[&b, &a], host) {
                return Err(never(
                    &host_path,
                    &format!("Sign out of {} first.", visible(host)),
                ));
            }
        }
    }
    // `[A5]`: the web engine's key variables, and the address its key goes to.
    let server_key = p(&["web", "server", "key_env"]);
    if at(&b, &server_key) != at(&a, &server_key) {
        return Err(never(
            &server_key,
            "A search server's key is a variable of this computer, named in your settings file by hand.",
        ));
    }
    let server_url = p(&["web", "server", "url"]);
    let key_set = at(&a, &server_key)
        .as_str()
        .is_some_and(|n| ctx.env().get(n).is_some_and(|v| !v.trim().is_empty()));
    if key_set && at(&b, &server_url) != at(&a, &server_url) {
        return Err(never(&server_url, ENV_KEY));
    }
    for source in expand("web.sources.*.key_env", &[&b, &a]) {
        if at(&b, &source) != at(&a, &source) {
            return Err(never(
                &source,
                "A source's key is a variable of this computer, named in your settings file by hand.",
            ));
        }
    }
    // An existing server, or language server, keeps its address and its program: its headers,
    // variables and sign-in were given to that one.
    for target in ["mcp.*.url", "mcp.*.command", "lsp.servers.*.command"] {
        for path in expand(target, &[&b]) {
            let entry = &path[..path.len() - 1];
            if exists(&a, entry) && at(&b, &path) != at(&a, &path) && !at(&b, &path).is_null() {
                return Err(never(&path, SERVER_TARGET));
            }
        }
    }
    // `[A2]`, R12: nothing new is read from a variable or a file.
    let files = |l: &LoadedConfig| -> BTreeSet<String> {
        (l.substitutions.iter())
            .filter(|(_, p)| p.starts_with("{file:"))
            .map(|(_, p)| p.clone())
            .collect()
    };
    if !after.env_used.is_subset(&before.env_used) || !files(after).is_subset(&files(before)) {
        return Err(refuse(SettingsRefusal::BadValue, READS));
    }
    Ok(())
}

/// The host's view of a change set (D4, P5): its title and one line per value written.
fn view(ctx: &Ctx, snap: &Snapshot, reqs: &[Req]) -> (String, Vec<SettingsConfirmLine>) {
    let mut lines = Vec::new();
    let mut leaves: Vec<(Vec<String>, Option<Value>)> = Vec::new();
    fn walk(path: Vec<String>, v: &Value, out: &mut Vec<(Vec<String>, Option<Value>)>) {
        match v {
            Value::Object(o) if table::row_for(&path).is_none() => {
                for (k, v) in o {
                    let mut p = path.clone();
                    p.push(k.clone());
                    walk(p, v, out);
                }
            }
            v => out.push((path, Some(v.clone()))),
        }
    }
    for req in reqs {
        match &req.value {
            Some(v) => walk(req.path.clone(), v, &mut leaves),
            None => leaves.push((req.path.clone(), None)),
        }
    }
    for (path, value) in &leaves {
        let row = table::row_for(path);
        let before = snap.get(path).map(|v| words(ctx, row, Some(v)));
        let after = match value {
            Some(v) => words(ctx, row, Some(v)),
            None if table::map_for(path).is_some() => "Removed".into(),
            None => "The default".into(),
        };
        lines.push(SettingsConfirmLine {
            label: label(path),
            before,
            after,
            mono: mono(row),
        });
    }
    let new_forge = reqs
        .iter()
        .find(|r| r.path[0] == "forge" && r.path.len() >= 2 && snap.get(&r.path[..2]).is_none())
        .map(|r| r.path[1].clone());
    let title = match (new_forge, lines.as_slice()) {
        (Some(host), _) => format!("Add your own Gitea at {}?", visible(&host)),
        (None, [one]) => format!("Change “{}”?", one.label),
        _ => format!("Change these {} settings?", lines.len()),
    };
    (title, lines)
}

/// SHA-256, hex, of the view and the changes it binds (R3).
fn view_hash(plan: &Plan, rev: &str, undoes: Option<u64>) -> String {
    use sha2::Digest;
    let changes: Vec<Value> = (plan.changes.iter())
        .map(|c| json!({"path": c.path, "value": c.value, "h": c.h}))
        .collect();
    let bound = json!({
        "title": plan.title, "lines": plan.lines, "means": plan.means,
        "weakening": plan.weakening, "changes": changes, "rev": rev, "undoes": undoes,
    });
    sha2::Sha256::digest(bound.to_string().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn random_id() -> Result<String, RpcError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| RpcError {
        code: codes::INTERNAL_ERROR,
        message: "internal error".into(),
        data: None,
    })?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

// ---- Rows ---------------------------------------------------------------------------------------

/// The class served for a row: its own, `never` where the page does not offer it or a guard
/// holds now, with the sentence (R2: the page shows it; the host decides each change again).
fn served_class(
    ctx: &Ctx,
    row: &Row,
    path: &[String],
    configs: &[&Value],
) -> (SettingClass, Option<String>) {
    if !row.page {
        return (SettingClass::Never, Some(NOT_IN_PAGE.to_owned()));
    }
    match row.guard {
        Guard::EnvKey => {
            let id = provider_of(path).unwrap_or_default();
            if key_held(&ctx.loaded, ctx.env(), &id) {
                return (SettingClass::Never, Some(ENV_KEY.to_owned()));
            }
        }
        Guard::NoSignIn => {
            let host = &path[1];
            if github(configs, host) {
                return (SettingClass::Never, Some(GITHUB.to_owned()));
            }
            if signed_in(ctx, configs, host) {
                return (
                    SettingClass::Never,
                    Some(format!("Sign out of {} first.", visible(host))),
                );
            }
        }
        _ => {}
    }
    let why = (row.class == SettingClass::Never).then(|| row.why.to_owned());
    (row.class, why)
}

/// The rows of the table as they are now, entries of maps included; `only`: the rows at or
/// under these paths.
fn rows(ctx: &Ctx, snap: Option<&Snapshot>, only: Option<&[Vec<String>]>) -> Vec<SettingRow> {
    let effective = config_json(&ctx.loaded.config);
    let defaults = config_json(&hae_config::Config::default());
    let empty = Value::Null;
    let mine_all = snap.map_or(&empty, |s| &s.value);
    let mut out = Vec::new();
    for row in ROWS {
        for path in expand(row.pattern, &[&effective, mine_all]) {
            if let Some(only) = only {
                let near = only.iter().any(|o| {
                    let n = o.len().min(path.len());
                    o[..n] == path[..n]
                });
                if !near {
                    continue;
                }
            }
            let (origin, origin_shown) = origin(&ctx.loaded, &path);
            let (class, why) = served_class(ctx, row, &path, &[&effective]);
            let mine = snap
                .and_then(|s| s.get(&path))
                .map(|v| shown(ctx, row, v, false));
            out.push(SettingRow {
                key: table::shown_key(&path),
                pattern: row.pattern.to_owned(),
                kind: row.kind.wire(),
                class,
                applies: row.applies,
                value: shown(ctx, row, &at(&effective, &path), true),
                default: shown(ctx, row, &at(&defaults, &path), true),
                mine,
                h: snap.map_or_else(|| ABSENT.to_owned(), |s| s.h(&path)),
                origin,
                origin_shown,
                project: row.project,
                this_chat: None,
                page: row.page,
                why,
                path,
            });
        }
    }
    out
}

fn maps(ctx: &Ctx, snap: Option<&Snapshot>) -> Vec<SettingMap> {
    let effective = config_json(&ctx.loaded.config);
    MAPS.iter()
        .map(|m| {
            let path: Vec<String> = m.key.split('.').map(str::to_owned).collect();
            let mut ids = BTreeSet::new();
            for v in [Some(&effective), snap.map(|s| &s.value)]
                .into_iter()
                .flatten()
            {
                if let Value::Object(o) = at(v, &path) {
                    ids.extend(o.keys().cloned());
                }
            }
            SettingMap {
                key: m.key.to_owned(),
                ids: ids.into_iter().collect(),
                fields: m.fields(),
                id: m.id,
                add: m.add,
                page: m.page,
                path,
            }
        })
        .collect()
}

/// An entry is undoable when no value was hidden and every key still holds its new value.
fn can_undo(entry: &log::Entry, snap: Option<&Snapshot>) -> bool {
    let (Some(undo), Some(snap)) = (entry.undo(), snap) else {
        return false;
    };
    undo.iter().all(|u| snap.get(&u.path) == u.holds.as_ref())
}

/// §7.4: the state of the person's file, and where it does not load (a position and a fixed
/// reason, never the file's text).
fn file_state(ctx: &Ctx, snap: &Result<Snapshot, WriteError>) -> SettingsFile {
    let shown = (ctx.user_dir.as_deref())
        .map(|d| path_shown(&write::user_file(d)))
        .unwrap_or_default();
    let mut file = SettingsFile {
        state: SettingsFileState::Ok,
        shown,
        rev: String::new(),
        problem: None,
        backup_ms: None,
    };
    let Some(dir) = ctx.user_dir.as_deref() else {
        file.state = SettingsFileState::NoHome;
        return file;
    };
    match snap {
        Ok(s) => {
            file.rev = s.rev.clone();
            let present = ["hae.json", "hae.jsonc"]
                .iter()
                .any(|n| std::fs::symlink_metadata(dir.join(n)).is_ok());
            if !present {
                file.state = SettingsFileState::Absent;
            }
            if let Some(ConfigError::Invalid { at, .. }) = &ctx.load_error {
                file.state = SettingsFileState::InvalidValue;
                file.problem = Some(format!(
                    "at {}: not a value this setting takes",
                    visible(at)
                ));
            }
        }
        Err(e) => {
            file.state = match e {
                WriteError::Symlink(_) => SettingsFileState::Link,
                WriteError::Loose(_) => SettingsFileState::Loose,
                WriteError::Parse { .. } | WriteError::NotAnObject { .. } => {
                    SettingsFileState::Invalid
                }
                _ => SettingsFileState::NotAFile,
            };
            if let WriteError::Parse { message, .. } = e {
                file.problem = Some(position(message));
            }
        }
    }
    file
}

/// "line 14, column 3" out of a parser's message, or a fixed sentence: never the file's text.
fn position(message: &str) -> String {
    let number = |word: &str| -> Option<u64> {
        let at = message.find(word)? + word.len();
        let digits: String = message[at..]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    };
    match (number("line"), number("column")) {
        (Some(l), Some(c)) => format!("line {l}, column {c}: the file does not parse"),
        (Some(l), None) => format!("line {l}: the file does not parse"),
        _ => "the file does not parse".into(),
    }
}

// ---- The verbs ----------------------------------------------------------------------------------

/// `settings/get`.
pub async fn get(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_read(&info).map_err(gate::settings_error)?;
    let _: SettingsGetParams = parse(params)?;
    let ctx = Ctx::new(slots);
    let snap = match ctx.user_dir.as_deref() {
        Some(dir) => write::snapshot(dir),
        None => Err(WriteError::NotAFile(PathBuf::new())),
    };
    let file = file_state(&ctx, &snap);
    let snap = snap.ok();
    let rows = rows(&ctx, snap.as_ref(), None);
    let maps = maps(&ctx, snap.as_ref());
    let entries = ctx
        .state
        .as_deref()
        .and_then(|s| log::read(s).ok())
        .unwrap_or_default();
    let served = |e: &log::Entry| table::log_entry(e, can_undo(e, snap.as_ref()));
    let recent = entries.iter().rev().take(RECENT).map(served).collect();
    let since = (entries.iter().rev())
        .filter(|e| e.unseen_by(Viewer::Web))
        .map(served)
        .collect();
    let notes = (ctx.loaded.warnings.iter()).map(|w| visible(w)).collect();
    let host = slots.host();
    host.settings().with(conn, |s| {
        s.paths = rows.iter().map(|r| (r.path.clone(), r.h.clone())).collect();
        for r in &rows {
            if let Some((_, star)) = table::row_for(&r.path).and_then(map_of_row) {
                let entry = r.path[..=star].to_vec();
                let h = snap
                    .as_ref()
                    .map_or_else(|| ABSENT.to_owned(), |s| s.h(&entry));
                s.paths.insert(entry, h);
            }
        }
        s.maps = maps.iter().map(|m| m.path.clone()).collect();
    });
    to_value(SettingsGetResult {
        file,
        rows,
        maps,
        recent,
        since,
        notes,
    })
}

/// `settings/set`.
pub async fn set(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let p: SettingsSetParams = parse(params)?;
    let ctx = Ctx::new(slots);
    let snap = snapshot(&ctx)?;
    let memory = slots.host().settings();
    let (paths, maps) = memory.with(conn, |s| (s.paths.clone(), s.maps.clone()));
    let reqs: Vec<Req> = (p.changes.into_iter())
        .map(|c| {
            // A whole entry is checked against what this connection was served of it.
            let entry = table::row_for(&c.path).is_none() && table::map_for(&c.path).is_some();
            let h = match paths.get(&c.path) {
                Some(h) if entry => h.clone(),
                _ => c.h,
            };
            Req {
                path: c.path,
                value: c.value,
                h,
            }
        })
        .collect();
    let plan = plan(&ctx, &snap, &reqs, Some((&paths, &maps)))?;
    decide(
        slots,
        conn,
        &ctx,
        &snap,
        plan,
        Pend::Changes { reqs, undoes: None },
    )
}

/// A decided plan: written when direct, drawn as a confirmation when not.
fn decide(
    slots: &Slots,
    conn: &str,
    ctx: &Ctx,
    snap: &Snapshot,
    plan: Plan,
    what: Pend,
) -> Result<Value, RpcError> {
    let memory = slots.host().settings();
    let now = Instant::now();
    let undoes = match &what {
        Pend::Changes { undoes, .. } => *undoes,
        Pend::Private => None,
    };
    if plan.class == SettingClass::Direct {
        let ok = memory.with(conn, |s| {
            let ok = gate::settings_rate(&mut s.direct, gate::SETTINGS_DIRECT_PER_MINUTE, now);
            if ok {
                s.direct.push_back(now);
            }
            ok
        });
        if !ok {
            return Err(refuse(
                SettingsRefusal::TooMany,
                "too many changes at once; wait a moment",
            ));
        }
        let saved = write_plan(slots, conn, ctx, &plan, undoes)?;
        return to_value(SettingsSetResult {
            saved: Some(saved),
            confirm: None,
        });
    }
    let ok = memory.with(conn, |s| {
        let ok = gate::settings_rate(&mut s.confirms, gate::SETTINGS_CONFIRMS_PER_MINUTE, now);
        if ok {
            s.confirms.push_back(now);
        }
        ok
    });
    if !ok {
        return Err(refuse(
            SettingsRefusal::TooMany,
            "too many changes at once; wait a moment",
        ));
    }
    let id = random_id()?;
    let hash = view_hash(&plan, &snap.rev, undoes);
    let confirmation = SettingsConfirmation {
        id: id.clone(),
        hash: hash.clone(),
        title: plan.title.clone(),
        lines: plan.lines.clone(),
        means: plan.means.clone(),
        weakening: plan.weakening,
        expires_ms: now_ms() + gate::SETTINGS_TTL.as_millis() as u64,
    };
    memory.with(conn, |s| {
        s.pending = Some(Pending {
            id,
            hash,
            at: now,
            rev: snap.rev.clone(),
            what,
        });
    });
    to_value(SettingsSetResult {
        saved: None,
        confirm: Some(confirmation),
    })
}

/// Writes a plan, records it, tells the other windows and, for a confirmed one, the terminal.
fn write_plan(
    slots: &Slots,
    conn: &str,
    ctx: &Ctx,
    plan: &Plan,
    undoes: Option<u64>,
) -> Result<SettingsSaved, RpcError> {
    let (user_dir, state, _) = ctx.writable()?;
    // Every write is recorded: a log that cannot be written refuses the write first.
    log::read(state).map_err(|_| file_refused("the record of changes cannot be written"))?;
    let applied = write::apply(user_dir, &plan.changes).map_err(|e| write_error(&e))?;
    let class = match plan.class {
        SettingClass::Confirmed => log::Class::Confirmed,
        _ => log::Class::Direct,
    };
    let entry = log::append(
        state,
        log::NewEntry {
            surface: log::Surface::Web,
            class,
            weakening: plan.weakening,
            changes: (plan.changes.iter().zip(&applied.old))
                .map(|(c, old)| log::Written {
                    path: c.path.clone(),
                    old: old.clone(),
                    new: c.value.clone(),
                })
                .collect(),
            undoes,
        },
        &ctx.secrets,
    )
    .unwrap_or_else(|e| {
        tracing::warn!(error = %e, "settings: the change was written but not recorded");
        0
    });
    let fresh = Ctx::new(slots);
    let snap = write::snapshot(user_dir).ok();
    let paths: Vec<Vec<String>> = plan.changes.iter().map(|c| c.path.clone()).collect();
    let rows = rows(&fresh, snap.as_ref(), Some(&paths));
    slots.host().settings().with(conn, |s| {
        s.paths
            .extend(rows.iter().map(|r| (r.path.clone(), r.h.clone())));
        if let Some(snap) = &snap {
            for path in &paths {
                s.paths.insert(path.clone(), snap.h(path));
            }
        }
    });
    slots.settings_changed(
        conn,
        SettingsChangedParams {
            rev: applied.rev.clone(),
            entry: (entry > 0).then_some(entry),
            keys: plan.keys.clone(),
        },
    );
    if plan.class == SettingClass::Confirmed {
        slots.host().settings().say(terminal_line(plan));
    }
    Ok(SettingsSaved {
        entry,
        rev: applied.rev,
        rows,
    })
}

/// The line in the terminal of `hae serve` (§6.5): what changed, from where, when. Built from
/// the view, which holds no secret (R5).
fn terminal_line(plan: &Plan) -> String {
    let what: Vec<String> = (plan.lines.iter())
        .map(|l| match &l.before {
            Some(b) => format!("{} {} (was {})", l.label, l.after, b),
            None => format!("{} {}", l.label, l.after),
        })
        .collect();
    let time = chrono::Local::now().format("%H:%M");
    let weak = if plan.weakening {
        " (it loosens a protection)"
    } else {
        ""
    };
    let line = format!(
        "settings: {}, confirmed on the web page, {time}{weak}",
        what.join("; ")
    );
    visible(&line.chars().take(600).collect::<String>())
}

/// `settings/confirm`.
pub async fn confirm(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let p: SettingsConfirmParams = parse(params)?;
    let ctx = Ctx::new(slots);
    let (user_dir, _, _) = ctx.writable()?;
    let memory = slots.host().settings();
    let now = Instant::now();
    // Single use: taken under the lock, so a confirm sent twice finds nothing the second time.
    let pending = memory.with(conn, |s| s.pending.take());
    let rev_now = match pending.as_ref().map(|p| &p.what) {
        Some(Pend::Private) => loose_rev(user_dir),
        _ => snapshot(&ctx).map(|s| s.rev).unwrap_or_default(),
    };
    let check = gate::settings_confirm(
        pending
            .as_ref()
            .map(|p| (p.id.as_str(), p.hash.as_str(), p.at, p.rev.as_str())),
        &p.id,
        &p.hash,
        &rev_now,
        now,
    );
    let pending = match (check, pending) {
        (ConfirmCheck::Ok, Some(pending)) => pending,
        (ConfirmCheck::TooSoon, Some(pending)) => {
            memory.with(conn, |s| {
                s.pending.get_or_insert(pending);
            });
            return Err(refuse(
                SettingsRefusal::TooSoon,
                "read it first: available in a moment",
            ));
        }
        (ConfirmCheck::Expired, _) => {
            return Err(refuse(
                SettingsRefusal::Expired,
                "this confirmation is older than two minutes; nothing was changed",
            ));
        }
        (ConfirmCheck::Changed | ConfirmCheck::OtherHash, _) => {
            return Err(refuse(
                SettingsRefusal::Changed,
                "your settings changed while this was open; nothing was changed",
            ));
        }
        (_, pending) => {
            // Another id: the one pending stays for its own confirm.
            if let Some(pending) = pending {
                memory.with(conn, |s| {
                    s.pending.get_or_insert(pending);
                });
            }
            return Err(refuse(
                SettingsRefusal::Expired,
                "this confirmation was used already",
            ));
        }
    };
    match pending.what {
        Pend::Changes { reqs, undoes } => {
            let snap = snapshot(&ctx)?;
            // Decided again on the file as it is: the same view, or nothing is written.
            let plan = plan(&ctx, &snap, &reqs, None)?;
            if view_hash(&plan, &snap.rev, undoes) != pending.hash {
                return Err(refuse(
                    SettingsRefusal::Changed,
                    "your settings changed while this was open; nothing was changed",
                ));
            }
            let plan = Plan {
                class: SettingClass::Confirmed,
                ..plan
            };
            let saved = write_plan(slots, conn, &ctx, &plan, undoes)?;
            to_value(SettingsSetResult {
                saved: Some(saved),
                confirm: None,
            })
        }
        Pend::Private => {
            make_private(&ctx)?;
            let (user_dir, _, _) = ctx.writable()?;
            let rev = write::snapshot(user_dir).map(|s| s.rev).unwrap_or_default();
            slots.host().settings().say(
                "settings: your settings file was made private to you, confirmed on the web page"
                    .to_owned(),
            );
            slots.settings_changed(
                conn,
                SettingsChangedParams {
                    rev: rev.clone(),
                    entry: None,
                    keys: Vec::new(),
                },
            );
            to_value(SettingsSetResult {
                saved: Some(SettingsSaved {
                    entry: 0,
                    rev,
                    rows: Vec::new(),
                }),
                confirm: None,
            })
        }
    }
}

/// `settings/undo` (`[A12]`, R11): the entry's old values, decided as a new `settings/set`.
pub async fn undo(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let p: SettingsUndoParams = parse(params)?;
    let ctx = Ctx::new(slots);
    let snap = snapshot(&ctx)?;
    let (_, state, _) = ctx.writable()?;
    let nothing = |m: &str| refuse(SettingsRefusal::NothingToUndo, m);
    let entries =
        log::read(state).map_err(|_| file_refused("the record of changes cannot be read"))?;
    let entry = (entries.iter().find(|e| e.id == p.entry))
        .ok_or_else(|| nothing("this changed again since; nothing was undone"))?;
    let undo = entry
        .undo()
        .ok_or_else(|| nothing("a secret is not kept, so this cannot be undone; add it again"))?;
    if !undo.iter().all(|u| snap.get(&u.path) == u.holds.as_ref()) {
        return Err(nothing("this changed again since; nothing was undone"));
    }
    let reqs: Vec<Req> = undo
        .into_iter()
        .map(|u| Req {
            h: snap.h(&u.path),
            path: u.path,
            value: u.put,
        })
        .collect();
    let plan = plan(&ctx, &snap, &reqs, None)?;
    decide(
        slots,
        conn,
        &ctx,
        &snap,
        plan,
        Pend::Changes {
            reqs,
            undoes: Some(p.entry),
        },
    )
}

/// `settings/seen` (`[A8]` (a)): "Keep it" for these weakenings, on the page's surface only.
pub async fn seen(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let p: SettingsSeenParams = parse(params)?;
    let ctx = Ctx::new(slots);
    let state = (ctx.state.as_deref())
        .ok_or_else(|| file_refused("Haecceity has no folder for the record of changes"))?;
    if p.entries.len() > 500 {
        return Err(refuse(SettingsRefusal::BadValue, "at most 500 entries"));
    }
    log::mark_seen(state, &p.entries, Viewer::Web)
        .map_err(|_| file_refused("the record of changes cannot be written"))?;
    to_value(Empty {})
}

/// `settings/file` (§7.4, the mock's P7): `private` is drawn as a confirmation; the two
/// restores are the second step's (`[A13]`).
pub async fn file(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let p: SettingsFileParams = parse(params)?;
    match p.fix {
        SettingsFileFix::Private => {}
        SettingsFileFix::LastGood | SettingsFileFix::Empty => return not_yet(),
    }
    let ctx = Ctx::new(slots);
    let (user_dir, _, _) = ctx.writable()?;
    match write::snapshot(user_dir) {
        Err(WriteError::Loose(_)) => {}
        _ => return Err(file_refused("your settings file is private to you already")),
    }
    let rev = loose_rev(user_dir);
    let plan = Plan {
        changes: Vec::new(),
        class: SettingClass::Confirmed,
        weakening: false,
        means: vec![
            "Only your account can then change your settings file, and Haecceity saves to it again. If another account may have changed it, look at it first.".to_owned(),
        ],
        title: "Make your settings file private to you?".to_owned(),
        lines: vec![SettingsConfirmLine {
            label: "Who can change your settings file".to_owned(),
            before: Some("Other accounts on this computer too".to_owned()),
            after: "Only you".to_owned(),
            mono: false,
        }],
        keys: Vec::new(),
    };
    let snap = Snapshot {
        rev,
        value: Value::Null,
    };
    decide(slots, conn, &ctx, &snap, plan, Pend::Private)
}

/// A revision of a loose file (its bytes), so a confirm sees a change made since.
fn loose_rev(dir: &Path) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    for name in ["hae.json", "hae.jsonc"] {
        h.update(name);
        h.update(std::fs::read(dir.join(name)).unwrap_or_default());
    }
    h.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 0600 on each of the person's files that others may write; never through a link.
fn make_private(ctx: &Ctx) -> Result<(), RpcError> {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _, _) = ctx.writable()?;
    for name in ["hae.json", "hae.jsonc"] {
        let path = dir.join(name);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            return Err(file_refused(
                "your settings file is a link; Haecceity does not change it",
            ));
        }
        if meta.permissions().mode() & 0o022 != 0 {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|_| file_refused("your settings file cannot be changed"))?;
        }
    }
    Ok(())
}

fn not_yet() -> Result<Value, RpcError> {
    Err(refusal(
        SettingsRefusal::NotYet,
        "this version of Haecceity cannot do this from the page yet",
        None,
    ))
}

/// Stub signature of the verbs later packages fill: `(slots, conn, params)`.
macro_rules! stubs {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        pub async fn $name(_slots: &Slots, _conn: &str, _params: Value) -> Result<Value, RpcError> {
            not_yet()
        }
    )*};
}

stubs!(
    /// `secrets/set` (ST7a).
    secret_set,
    /// `secrets/remove` (ST7a).
    secret_remove,
    /// `signin/start` (ST7b, ST7c).
    signin_start,
    /// `signin/status` (ST7b, ST7c).
    signin_status,
    /// `signin/cancel` (ST7b, ST7c).
    signin_cancel,
    /// `skills/install` (ST7d).
    skill_install,
);
