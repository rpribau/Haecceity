//! The host's settings verbs (SETTINGS-UI.md §6, §8, ST2): `settings/get`, `set`, `confirm`,
//! `undo`, `seen` and `file`, and (ST7a) `secrets/set` and `secrets/remove`; [`signin`] has
//! ST7b's and ST7c's sign-ins; [`skill`] has `skills/install` (ST7d).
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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hae_config::keys::Secret;
use hae_config::settings::{self as table, Guard, Kind, MAPS, MapDef, NOT_IN_PAGE, ROWS, Row};
use hae_config::settings_log::{self as log, Viewer, url_shown};
use hae_config::write::{self, ABSENT, Change, Snapshot, WriteError};
use hae_config::{ConfigError, ConfigOrigin, LoadOptions, LoadedConfig, mcp_write, secrets};
use hae_protocol::wire::{
    Empty, RpcError, SecretRemoveParams, SecretSetParams, SecretSetResult, SettingClass,
    SettingMap, SettingOrigin, SettingRow, SettingsChangedParams, SettingsConfirmLine,
    SettingsConfirmParams, SettingsConfirmation, SettingsFile, SettingsFileFix, SettingsFileParams,
    SettingsFileState, SettingsGetParams, SettingsGetResult, SettingsRefusal, SettingsSaved,
    SettingsSeenParams, SettingsSetParams, SettingsSetResult, SettingsUndoParams, codes,
};
use hae_protocol::{PermissionAction, visible};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::Slots;
use crate::gate::{self, ConfirmCheck};

mod signin;
mod skill;
pub use signin::{signin_cancel, signin_out, signin_start, signin_status};
pub use skill::skill_install;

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
    "This computer provides this provider's key, so its address is not changed from this page.";
/// The same, for a key (or a header) the settings themselves hold.
const HELD_KEY: &str =
    "Your settings hold this provider's key, so its address is not changed from this page.";
/// T143-002: said on the confirmation of an address whose key would be a variable's.
const NO_VARIABLE_KEY: &str = "A key from this computer's variables is never sent to an address set \
    from this page. If it needs a key, save one for this address.";
/// T143-004: the confirmation of a key that changes the mode or sends.
const KEY_TAKEN: &str = "A key now changes the permission mode or sends your message. If you also press it for \
    something else, such as scrolling or Enter, it then does that without asking.";
/// F5: the agent new chats start in stays one a chat can start in.
const STARTS_IN: &str =
    "New chats start in this agent. Choose another one in How new chats work first.";
/// F9: a file of the person's own folder wins over the settings, so a save would change nothing.
const AGENT_FILE: &str =
    "Made as a file in your agents folder. This page shows it and does not change it.";
const COMMAND_FILE: &str =
    "Made as a file in your commands folder. This page shows it and does not change it.";
const SNIPPET: &str = "A saved prompt snippet. This page shows it and does not change it.";
/// The settings of the Claude plan that say where its login is sent (`setup::resolve_upstream`).
const CLAUDE_ROUTE: [&str; 3] = ["upstream_url", "upstream_proxy", "upstream_ca_file"];
const LOGIN_STAYS: &str = "Where the Claude login is sent is not changed from this page.";
/// `claude_config_dir` chooses which Claude login every chat on the plan uses (T141-004).
const LOGIN_DIR: &str = "claude_config_dir";
const LOGIN_DIR_STAYS: &str =
    "The folder the Claude login is read from is changed in your settings file, by hand.";
/// `claude_code` is no form of messages to the provider's address (T141-005).
const CLAUDE_PROGRAM: &str = "Claude Code is a different program, started on this computer with your Claude login, \
     that sends your messages to Anthropic. It is chosen in your settings file, by hand.";
/// A command's text may hold shell commands: the confirmation says so.
const SHELL_IN_TEXT: &str =
    "A part written as !`…` runs on this computer each time the command is run, with no question.";
/// A template that writes `` !$1`…` `` is refused when run (T141-003).
const SHELL_REFUSED: &str = "A shell part built out of an argument, such as !$1`…`, is refused: \
     the command is not run, so no part of it runs on this computer.";
/// What turning a hook back on does (the row's own sentence is about turning it off).
const HOOK_ON: &str = "This hook's command then runs on this computer again, with no question.";
/// `[A11]`: a host of kind GitHub.
const GITHUB: &str =
    "A GitHub host's kind, network and certificate are not changed from this page.";
/// An existing server's address or program (the invariant).
const SERVER_TARGET: &str =
    "A server's address or program is not changed in place: remove it and add it again.";
/// ST6m: a server both the settings file and the server list (`mcp.json`) define.
const MCP_TWICE: &str =
    "This server is defined twice on this computer, so Connections does not change it.";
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
    /// ST7b, ST7c: its sign-in, running or just over.
    signin: Option<signin::Flow>,
    /// ST7d: the skill plan it was shown, not yet installed (one: a newer one replaces it).
    skill: Option<skill::Planned>,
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
    /// ST7a, `secrets/set`: the change that writes the reference, and the value, which waits in
    /// memory only (`Secret` prints nothing).
    Secret {
        req: Req,
        id: String,
        secret: Arc<Secret>,
    },
    /// `settings/file { fix: private }`.
    Private,
}

/// Per connection: [`Served`]. One per host.
#[derive(Default)]
pub struct Memory {
    conns: Mutex<HashMap<String, Served>>,
    terminal: Mutex<Option<Terminal>>,
    /// Sign-ins started in the last minute, by any connection.
    signins: Mutex<VecDeque<Instant>>,
    signin_wait: Mutex<Option<std::time::Duration>>,
    /// The store's lock file is read and written whole: one install at a time.
    installing: Mutex<()>,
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

    pub(crate) fn say(&self, line: String) {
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

pub(crate) fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    // serde's message can quote what was sent; a fixed sentence instead (R5).
    serde_json::from_value(params).map_err(|_| RpcError {
        code: codes::INVALID_PARAMS,
        message: "invalid params".into(),
        data: None,
    })
}

pub(crate) fn to_value<T: Serialize>(value: T) -> Result<Value, RpcError> {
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
    /// ST6m: the servers of the person's server list (`mcp.json`); `None` when it cannot be read
    /// (a link, loose, not plain JSON): then nothing is routed there.
    listed: Option<BTreeSet<String>>,
    /// Servers both the settings file and the server list define: changed by neither here.
    doubled: BTreeSet<String>,
    /// The forge hosts a sign-in runs for now (`[A11]`).
    signing_in: Vec<String>,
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
        let listed = (user_dir.as_deref())
            .map(mcp_write::read_user_servers)
            .and_then(Result::ok)
            .map(|m| m.keys().cloned().collect::<BTreeSet<_>>());
        let doubled = match (&listed, user_dir.as_deref().map(write::snapshot)) {
            (Some(listed), Some(Ok(snap))) => (listed.iter())
                .filter(|n| snap.get(&["mcp", n.as_str()]).is_some())
                .cloned()
                .collect(),
            _ => BTreeSet::new(),
        };
        Self {
            options,
            loaded,
            load_error,
            user_dir,
            state: host.state_dir().map(Path::to_path_buf),
            data: host.data_dir().to_path_buf(),
            secrets,
            listed,
            doubled,
            signing_in: host.settings().signing_in(),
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
    doc_snapshot(user).map_err(|e| write_error(&e))
}

// ---- The server list (ST6m) -------------------------------------------------------------------

/// The person's settings files with the servers of their server list (`mcp.json`) laid over them,
/// whole entries, as the loader reads that file after them (SETTINGS-UI §7.1): every `h`, `mine`
/// and undo of a server path reads the file that holds it. `rev` covers all three files, so a
/// hand edit of the server list ends a confirmation drawn before it.
fn doc_snapshot(dir: &Path) -> Result<Snapshot, WriteError> {
    use sha2::Digest;
    let mut snap = write::snapshot(dir)?;
    let list = mcp_write::read_user_servers(dir);
    let text = match &list {
        Ok(m) => Value::Object(m.clone()).to_string(),
        Err(_) => "unreadable".to_owned(),
    };
    if let Ok(list) = list
        && !list.is_empty()
    {
        if !snap.value.is_object() {
            snap.value = json!({});
        }
        let root = snap.value.as_object_mut().expect("an object");
        let mcp = root.entry("mcp").or_insert_with(|| json!({}));
        if !mcp.is_object() {
            *mcp = json!({});
        }
        let mcp = mcp.as_object_mut().expect("an object");
        mcp.extend(list);
    }
    let both = format!("{}\0{text}", snap.rev);
    snap.rev = sha2::Sha256::digest(both.as_bytes())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(snap)
}

/// The server a change writes in the server list: one it holds, or a new whole entry (a server
/// added from this page goes there, §7.1). Anything else is the settings file's.
fn list_name<'a>(ctx: &Ctx, snap: &Snapshot, req: &'a Req) -> Option<&'a String> {
    let listed = ctx.listed.as_ref()?;
    let name = (req.path[0] == "mcp").then(|| req.path.get(1)).flatten()?;
    let new = req.path.len() == 2 && req.value.is_some() && snap.get(&req.path).is_none();
    (listed.contains(name) || new).then_some(name)
}

/// What a plan writes in the server list: one server's whole entry.
#[derive(Debug, Clone)]
struct ListWrite {
    name: String,
    /// The entry after (`None`: removed).
    entry: Option<Value>,
    /// [`write::h`] of the entry the plan was decided on (`absent` for a new one).
    expect: String,
    /// The value each change's path held before, for the log.
    old: Vec<Option<Value>>,
}

/// The settings files and the server list a candidate value stands for: the servers of `names`
/// go to the list, the rest stays.
fn split(value: &Value, names: &BTreeSet<String>) -> (Value, Value) {
    let mut settings = value.clone();
    let mut list = serde_json::Map::new();
    if let Some(mcp) = settings.get_mut("mcp").and_then(Value::as_object_mut) {
        for name in names {
            if let Some(entry) = mcp.remove(name) {
                list.insert(name.clone(), entry);
            }
        }
    }
    (settings, json!({ "mcp": list }))
}

/// A refusal of the server list's writer, in the page's words: never a value of the file.
fn list_error(path: &[String], e: &mcp_write::McpFileError) -> RpcError {
    use mcp_write::McpFileError as E;
    match e {
        E::Stale(_) => refusal(
            SettingsRefusal::Stale,
            "this was changed outside this page a moment ago",
            Some(&table::shown_key(path)),
        ),
        E::BadName(_) => bad_value(path, "a name of letters, digits, _ and -"),
        E::Defined(_) | E::InFile { .. } => bad_value(path, "a name no other server uses"),
        E::Literal(_) => bad_value(
            path,
            "values with no password or token in them (a secret is typed in What it needs to sign in)",
        ),
        E::Invalid(_) => bad_value(path, "a server Haecceity can start"),
        _ => file_refused("your list of servers cannot be written now"),
    }
}

/// T81-008: whether a local server would run a file of whatever folder Haecceity is in: a
/// program (or a `./` argument) by a relative path with no full folder, or a relative folder.
// T85-003: an argument with no `./` (`node server.js`) is not refused here: it is not told from a
// word, so `TrustContext::user_mcp` binds every server with no folder of its own to the project.
fn from_any_folder(entry: &Value) -> bool {
    let full = |s: &str| Path::new(s).is_absolute();
    if let Some(cwd) = entry["cwd"].as_str() {
        return !full(cwd);
    }
    let words = entry["command"].as_array();
    let mut words = words.into_iter().flatten().filter_map(Value::as_str);
    let program = words.next().unwrap_or_default();
    (program.contains('/') && !full(program))
        || words.any(|w| w.starts_with("./") || w.starts_with("../"))
}

/// After a write of the server list (T54B): a server the person added through a confirmation is
/// approved by it, as the registry's add is; a server they changed keeps its approval only when
/// it had one; a removed server's registry line goes.
fn after_list(slots: &Slots, ctx: &Ctx, l: &ListWrite, confirmed: bool) {
    let (Some(dir), Some(state)) = (ctx.user_dir.as_deref(), ctx.state.as_deref()) else {
        return;
    };
    if l.entry.is_none() {
        crate::catalog::forget_line(&ctx.data, dir, &l.name);
        return;
    }
    let file = hae_config::mcp_file(dir);
    let fresh = Ctx::new(slots);
    let Some(server) = fresh.loaded.config.mcp.get(&l.name) else {
        return;
    };
    let mut store = hae_core::TrustStore::user(Some(state));
    let approve = if l.expect == ABSENT {
        // A new entry is always confirmed (the map's add is): the confirm is the approval.
        confirmed
    } else if ctx.load_error.is_some() {
        // T81-002: `ctx.loaded` is then the start's config, not what the list held before.
        false
    } else {
        (ctx.loaded.config.mcp.get(&l.name)).is_some_and(|before| {
            store.approves(
                &hae_core::TrustContext::new(&ctx.loaded).user_mcp(&l.name, before, &file),
            )
        })
    };
    if approve {
        let item = hae_core::TrustContext::new(&fresh.loaded).user_mcp(&l.name, server, &file);
        if let Err(e) = store.remember(&item) {
            tracing::warn!(error = %e, "settings: the server's approval was not remembered");
        }
    }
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

fn is_url(row: &Row) -> bool {
    log::address_key(row.pattern)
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
    // A map of free names: a part under a secret's name, or an address with a login, leaves as
    // the log would keep it, and the page then does not edit the map.
    if matches!(row.kind, Kind::Map(_)) {
        v = log::redact(&row.segments().collect::<Vec<_>>(), Some(&v), secrets).0;
    }
    v
}

/// A value with no row of its own, such as a whole entry being removed (T141-001): each part is
/// shown by its row, and a secret's place without one only as set.
fn scrubbed(ctx: &Ctx, path: &[String], value: &Value) -> Value {
    if let Some(row) = table::row_for(path) {
        return shown(ctx, row, value, false);
    }
    match value {
        Value::Object(o) if !log::secret_path(path) => Value::Object(
            o.iter()
                .map(|(k, v)| {
                    let path: Vec<String> = path.iter().chain([k]).cloned().collect();
                    (k.clone(), scrubbed(ctx, &path, v))
                })
                .collect(),
        ),
        v => log::redact(path, Some(v), &ctx.secrets).0,
    }
}

/// The value as one line of a confirmation: words, never JSON. Never cut (T81-003): the confirm
/// approves what was drawn, and each row's own check bounds its value.
fn words(ctx: &Ctx, path: &[String], row: Option<&Row>, value: Option<&Value>) -> String {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return "The default".into();
    };
    let v = match row {
        Some(row) => shown(ctx, row, value, false),
        None => scrubbed(ctx, path, value),
    };
    if row.is_some_and(|r| r.kind == Kind::Rules) {
        return visible(&rules_words(&v));
    }
    let text = match &v {
        Value::Bool(true) => "On".into(),
        Value::Bool(false) => "Off".into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) if a.is_empty() => "None".into(),
        Value::Array(a) => a
            .iter()
            .map(|i| i.as_str().map_or_else(|| i.to_string(), str::to_owned))
            .map(word)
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
    visible(&text)
}

/// Permission rules as a person reads them: "Run a command: git push * → Ask first".
fn rules_words(value: &Value) -> String {
    let Ok(rules) = <hae_config::PermissionConfig as serde::Deserialize>::deserialize(value) else {
        return "Rules this page cannot say".into();
    };
    let lines: Vec<String> = (rules.0.0.iter())
        .map(|r| {
            let tool = match r.permission.as_str() {
                "bash" => "Run a command",
                "edit" => "Edit a file",
                "read" => "Read a file",
                "webfetch" => "Read a page",
                "*" => "Any tool",
                other => other,
            };
            let does = match r.action {
                PermissionAction::Allow => "Allow without asking",
                PermissionAction::Ask => "Ask first",
                PermissionAction::Deny => "Never allow",
            };
            match r.pattern.as_str() {
                "*" => format!("{tool} → {does}"),
                pattern => format!("{tool}: {pattern} → {does}"),
            }
        })
        .collect();
    if lines.is_empty() {
        "None".into()
    } else {
        lines.join("; ")
    }
}

/// One item of a list, quoted when the space between items would not tell where it ends.
fn word(text: String) -> String {
    let plain = !text.is_empty()
        && !text.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'));
    if plain {
        return text;
    }
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

const SERVER_URL: &str = "mcp.*.url";
const MORE_NOT_SHOWN: &str = " (and a part that is not shown)";
/// The longest address a confirmation draws (the row's own limit).
const MAX_ADDRESS: usize = 2048;

/// T81-009 (owner's decision, SETTINGS-UI R5): the confirmation of a server's address, for the
/// connection that typed it, keeps the path, so two servers of one host differ. User info, query
/// and fragment stay hidden; every other place keeps [`url_shown`].
fn address_to_confirm(ctx: &Ctx, address: &str) -> String {
    let (mut text, more) = log::url_with_path(address);
    for secret in &ctx.secrets {
        text = text.replace(secret.as_str(), log::HIDDEN);
    }
    if let Some((at, _)) = text.char_indices().nth(MAX_ADDRESS) {
        text = format!("{}… (cut)", &text[..at]);
    }
    if more {
        text.push_str(MORE_NOT_SHOWN);
    }
    visible(&text)
}

/// A provider's confirmation shows the port also when an `@` follows the host, which
/// [`url_shown`] leaves out (T85-002, for what is stored and listed): this line is drawn to the
/// connection that typed the address.
fn with_port(shown: String, address: &str) -> String {
    let port = url::Url::parse(address).ok().and_then(|u| u.port());
    let after_at = address
        .split_once("://")
        .is_some_and(|(_, a)| a.contains('@'));
    match (port, shown.strip_suffix("/…")) {
        (Some(p), Some(host)) if after_at && !host.ends_with(&format!(":{p}")) => {
            format!("{host}:{p}/…")
        }
        _ => shown,
    }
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
        let name = |what: &str| format!("The {what} {}", visible(&path[path.len() - 1]));
        return match table::map_for(path).map(|m| m.key) {
            Some("hooks") => name("hook"),
            Some("agent") => name("agent"),
            Some("command") => name("command"),
            Some("lsp.servers") => name("language server"),
            Some("mcp") => name("server"),
            Some("forge") => name("forge"),
            Some("models") => name("model"),
            Some("providers") => name("provider"),
            Some("web.sources") => name("search source"),
            _ => visible(&table::shown_key(path)),
        };
    };
    let text = match row.pattern {
        "tui.permission_mode" => "How a new chat starts",
        "mcp.*.type" => "What the server is",
        "mcp.*.command" => "The program",
        "mcp.*.cwd" => "The folder it starts in",
        "mcp.*.url" => "The address",
        "mcp.*.enabled" => "On",
        "mcp.*.required" => "Stop the chat when it cannot start",
        "mcp.*.startup_timeout_ms" => "Wait to start",
        "mcp.*.tool_timeout_ms" => "Wait for a tool",
        "mcp.*.timeout_ms" => "Wait for the server",
        "mcp.*.include" => "Tools it offers",
        "mcp.*.exclude" => "Tools it does not offer",
        "mcp.*.max_output_chars" => "Longest answer of one of its tools",
        "mcp.*.prompts" => "Prompts",
        "mcp.*.resources" => "Resources",
        "mcp.*.headers" => "Headers it sends",
        "mcp.*.environment" => "Variables it gets",
        "mcp.*.oauth.client_id" => "Sign-in: its client id",
        "mcp.*.oauth.client_metadata_url" => "Sign-in: its client document",
        "mcp.*.oauth.callback_port" => "Sign-in: the port it listens on",
        "mcp.*.oauth.scope" => "Sign-in: what it asks for",
        "forge.*.kind" => "Kind",
        "forge.*.allow_private" => "It is on my own network",
        "forge.*.ca_file" => "Its certificate",
        "forge.*.client_id" => "Its sign-in app",
        "web.enabled" => "Search the web and read pages",
        "web.allow_domains" => "Only these sites",
        "web.deny_domains" => "Never these sites",
        "team.publish" => "At the end of a session",
        "team.level" => "What is published",
        "team.chats.share" => "Sharing from a chat",
        "team.redact" => "Files never published",
        "team.redact_labels" => "Words never published",
        "extensions.project" => "Read this project's agents, commands and hooks",
        "terminal.enabled" => "Terminals in the page",
        "folders.browse" => "Folders in the page",
        "update.check" => "Tell me when a new version is out",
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
        "mcp_catalog.enabled" => "Look for servers in the registry",
        "model" => "Model for new chats",
        "fallback_models" => "If the model is not available",
        "ui.favorite_models" => "Favourite models",
        "default_agent" => "How new chats work",
        "models.*.context_window" => "Its window",
        "models.*.max_output_tokens" => "Its longest answer",
        "models.*.temperature" | "agent.*.temperature" => "Temperature",
        "models.*.top_p" | "agent.*.top_p" => "Top P",
        "models.*.top_k" => "Top K",
        "models.*.enable_thinking" | "agent.*.enable_thinking" => "Thinking",
        "models.*.reasoning_budget" => "Room for thinking",
        "models.*.parallel_tool_calls" | "agent.*.parallel_tool_calls" => "Several tools at once",
        "models.*.preserve_reasoning_in_history" => "Keep its thinking in the chat",
        "models.*.options" => "Extra fields of each request to this model",
        "models.*.prompt_addendum" => "Text added to the instructions on this model",
        "models.*.reasoning" => "How its thinking is asked for",
        "models.*.think_tags" => "Its thinking comes in think tags",
        "models.*.images" => "It reads pictures",
        "provider.dialect" | "providers.*.dialect" => "The form of the messages",
        "provider.base_url" | "providers.*.base_url" => "The provider's address",
        "providers.*.api_key_env" => "Keys it needs",
        "provider.connect_timeout_ms" | "providers.*.connect_timeout_ms" => "Wait to connect",
        "provider.first_byte_timeout_ms" | "providers.*.first_byte_timeout_ms" => {
            "Wait for the answer to start"
        }
        "provider.stream_idle_timeout_ms" | "providers.*.stream_idle_timeout_ms" => {
            "Longest pause inside an answer"
        }
        "provider.max_retries" => "Tries after a failure",
        "provider.requests_per_minute" | "providers.*.requests_per_minute" => "Requests a minute",
        "provider.settings" | "providers.*.settings" => "Settings of each request to this provider",
        "permission" => "Your rules",
        "agent.*.permission" => "The agent's rules",
        "verify.remind" => "Remind the model to check",
        "verify.deliverables" => "Files that must exist at the end",
        "verify.timeout_ms" => "How long the check may run",
        "isolation.children" => "Keep the agent's commands away from your keys",
        "isolation.outside" => "Started outside the isolation",
        "lsp.enabled" => "Check the code after each edit",
        "lsp.wait_ms" => "Longest wait for the check",
        "lsp.servers.*.enabled" => "The language server is on",
        "lsp.servers.*.command" => "The language server's program",
        "lsp.servers.*.extensions" => "Files it checks",
        "hooks.*.tools" => "The hook's tools",
        "hooks.*.timeout_ms" => "Longest the hook may run",
        "skills.paths" => "More skill folders",
        "plugins.paths" => "More plugin folders",
        "plugins.disabled" => "Plugins turned off",
        "agent.*.description" => "What the agent is for",
        "agent.*.mode" => "Where the agent can be used",
        "agent.*.model" => "The agent's model",
        "agent.*.prompt" => "The agent's instructions",
        "agent.*.steps" => "Most steps in one turn",
        "agent.*.hidden" => "Hidden from the lists",
        "agent.*.disable" => "Turned off",
        "agent.*.instructions" => "Reads your instruction files",
        "command.*.template" => "The command's text",
        "command.*.description" => "What the command is for",
        "command.*.agent" => "The command's agent",
        "command.*.model" => "The command's model",
        "subagents.parallel_by_provider" => "Helpers at once, per provider",
        "web.fetch.timeout_s" => "Longest wait for a page",
        "web.cache.max_mb" => "Space for the cache",
        "web.index.record" => "Remember the pages it read",
        "web.index.max_gb" => "Space for remembered pages",
        "web.limits.searches_per_turn" => "Searches in one turn",
        "web.limits.searches_per_session" => "Searches in one chat",
        "web.limits.fetches_per_turn" => "Pages read in one turn",
        "web.crawl.pages_per_day" => "Pages read in the background in a day",
        "web.crawl.pages_per_host_per_day" => "Pages of one site in a day",
        "web.server.url" => "Your own search server",
        "web.lang" => "Language asked for",
        "web.sources.*.enabled" => "The search source is on",
        "instructions" => "More instruction files",
        "compaction.auto" => "Shorten long chats by itself",
        "compaction.prune" => "Drop old tool results first",
        "compaction.reserved_tokens" => "Room kept for the answer",
        "tool_output.max_lines" => "Longest tool result kept in the chat",
        "tool_output.max_bytes" => "Largest tool result kept in the chat",
        "learn.ledger" => "Learn from calls that failed",
        "knowledge.enabled" => "The map of this project",
        "knowledge.map_tokens" => "Map at the start of a chat",
        "knowledge.max_files" => "Most files read",
        "knowledge.max_file_bytes" => "Largest file read",
        "knowledge.max_nodes" => "Most things on the map",
        "knowledge.languages" => "Languages read",
        "knowledge.exclude" => "Folders left out",
        "knowledge.git" => "Read the history of changes",
        "knowledge.hint" => "Point the model to the map",
        "knowledge.tool_max_chars" => "Longest answer of the knowledge tool",
        "knowledge.retrieve_tokens" => "Map hits on your message",
        "knowledge.model.mode" => "Describe each turn on the map",
        "knowledge.model.model" => "The model that describes them",
        "knowledge.model.max_tokens_per_turn" => "What describing may spend in one turn",
        "knowledge.model.max_tokens_per_session" => "What describing may spend in one chat",
        "knowledge.chats.enabled" => "Chats on the map",
        "knowledge.chats.turn_chars" => "Text of a chat kept on the map",
        "knowledge.chats.long_chats" => "Chats that keep the longer text",
        "knowledge.chats.retrieve" => "Say when a chat changed it",
        "knowledge.chats.retain_days" => "Empty the text of older chats",
        "team.sync_minutes" => "Look for news every",
        "team.idle_minutes" => "A session ends after",
        "team.directives_tokens" => "Room for the team's directions",
        "team.directives_unattended" => "The team's directions in runs without a person",
        "team.stalled_days" => "A card is stalled after",
        "team.detail_days" => "Details are kept for",
        "team.max_clone_mib" => "Largest team repository",
        "team.max_packets_per_day" => "Most packets in a day",
        "tui.theme" => "Theme of the terminal",
        "tui.ascii" => "Plain characters",
        "tui.motion" => "Motion",
        "tui.screen_reader" => "Screen reader",
        "tui.show_thinking" => "Show the model's thinking open",
        "tui.keybinds" => "Keys of the terminal",
        "tui.mouse" => "The mouse wheel scrolls",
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

/// Where a held key comes from, as the page says it: this computer's variable, else the settings.
fn key_words(
    loaded: &LoadedConfig,
    env: &std::collections::BTreeMap<String, String>,
    id: &str,
) -> &'static str {
    let set = |name: &String| env.get(name).is_some_and(|v| !v.trim().is_empty());
    let computer = (loaded.config.provider_config(id))
        .is_some_and(|p| p.api_key.is_none() && p.api_key_env.iter().any(set));
    if computer { ENV_KEY } else { HELD_KEY }
}

/// The spellings of `host` the `[A11]` guard treats as that host (T69-001): itself in lower
/// case, without a trailing dot, without a port.
fn spellings(host: &str) -> Vec<String> {
    let host = host.to_ascii_lowercase();
    let bare = |h: &str| h.trim_end_matches('.').to_owned();
    let mut all = vec![host.clone(), bare(&host)];
    if let Some((name, port)) = host.rsplit_once(':')
        && !name.ends_with(':')
        && port.bytes().all(|b| b.is_ascii_digit())
    {
        all.extend([name.to_owned(), bare(name)]);
    }
    all.dedup();
    all
}

/// `[A11]`: a host Haecceity holds a sign-in for: a stored one (under any of its spellings), one
/// that is being made now, or a set token variable.
fn signed_in(ctx: &Ctx, configs: &[&Value], host: &str) -> bool {
    let stored = spellings(host).iter().any(|h| {
        std::fs::read_dir(ctx.data.join(hae_forge::auth::AUTH_DIR).join(h))
            .is_ok_and(|mut d| d.next().is_some())
            || ctx.signing_in.contains(h)
    });
    let host = host.to_ascii_lowercase();
    let token = configs.iter().any(|c| {
        at(c, &["forge", host.as_str(), "token_env"])
            .as_str()
            .is_some_and(|name| ctx.env().get(name).is_some_and(|v| !v.trim().is_empty()))
    });
    stored || token
}

/// `[A11]`: `github.com`, or a host whose kind is GitHub on either side of the change.
fn github(configs: &[&Value], host: &str) -> bool {
    spellings(host).iter().any(|h| h == "github.com")
        || configs.iter().any(|c| {
            at(c, &["forge", host, "kind"])
                .as_str()
                .is_some_and(|k| k.eq_ignore_ascii_case("github"))
        })
}

/// F9: why the page does not change this agent or command (`path` under `agent` or `command`):
/// it is a markdown file of the person's folder, or a saved snippet.
fn file_made(loaded: &LoadedConfig, path: &[String]) -> Option<&'static str> {
    let kind = path.first()?.as_str();
    let name = path.get(1)?;
    let why = match kind {
        "agent" => AGENT_FILE,
        "command" if loaded.config.command.get(name).is_some_and(|c| c.snippet) => {
            return Some(SNIPPET);
        }
        "command" => COMMAND_FILE,
        _ => return None,
    };
    (loaded.sources.iter())
        .any(|s| {
            s.kind == kind
                && s.name == *name
                && s.origin == ConfigOrigin::Global
                && s.plugin.is_none()
                && (s.path.as_deref()).is_some_and(|p| p.extension().is_some_and(|e| e == "md"))
        })
        .then_some(why)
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
    /// T143-002: `(id, origin)` of each address this write brings in, marked before it is written.
    marks: Vec<(String, String)>,
    changes: Vec<Change>,
    class: SettingClass,
    weakening: bool,
    means: Vec<String>,
    title: String,
    lines: Vec<SettingsConfirmLine>,
    keys: Vec<String>,
    /// ST6m: written in the server list, not the settings file.
    list: Option<ListWrite>,
    /// ST7a: one name of a server's headers or variables, whose value is the host's reference.
    secret: bool,
}

/// What a path names: one row, or a whole entry of a map.
#[derive(Clone, Copy)]
enum Target {
    Row(&'static Row),
    Entry(&'static MapDef),
}

/// An id of a map's kind (`SettingIdKind`): a name, a host name, a model reference.
/// T68-003: a forge host is decided as the loader and `hae-forge` name it (`to_ascii_lowercase`), so a
/// second spelling is never written past the guards of the first.
fn fold_host(path: &mut [String]) {
    if path.len() >= 2 && path[0] == "forge" {
        path[1] = path[1].to_ascii_lowercase();
    }
}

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
            // T68-003: in lower case, as the loader names forge hosts, so no second spelling of
            // a host waits in the file past its guard.
            K::Host => {
                id.len() <= 253
                    && id.bytes().all(|b| {
                        b.is_ascii_lowercase()
                            || b.is_ascii_digit()
                            || matches!(b, b'.' | b'-' | b':' | b'[' | b']')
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

/// A row no change of the page is taken for, a removal included: `never`, with no direction
/// that tightens (the isolation has one).
fn read_only(row: &Row) -> bool {
    row.class == SettingClass::Never && row.dir == table::Dir::None
}

/// `providers.<id>.api_key_env: []`: the provider takes no key. The one value of that row a new
/// entry may carry, since it names no variable.
fn no_key(path: &[String], value: &Value) -> bool {
    path.len() == 3 && path[0] == "providers" && path[2] == "api_key_env" && *value == json!([])
}

/// What a whole new provider must be, over the rows' own checks.
fn new_provider(known: &BTreeSet<String>, path: &[String], value: &Value) -> Result<(), RpcError> {
    let id = &path[1];
    // A built-in's name in another case would read as that provider in the list, and a key meant
    // for it would be typed for this address.
    let builtin = hae_config::BUILTIN_PROVIDERS.iter().any(|b| b.id == id);
    if !builtin && known.iter().any(|k| k.eq_ignore_ascii_case(id)) {
        return Err(bad_value(path, "a name no other provider uses"));
    }
    let field = |f: &str| value.get(f).and_then(Value::as_str);
    if !builtin
        && field("base_url")
            .and_then(hae_config::keys::origin)
            .is_none()
    {
        return Err(bad_value(
            path,
            "an http or https address with no user name or password",
        ));
    }
    // The Claude plan's own form starts a program: only the built-in provider has it.
    if !builtin && field("dialect") == Some("claude_code") {
        return Err(bad_value(
            path,
            "the OpenAI-compatible or the Anthropic form",
        ));
    }
    Ok(())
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
            if read_only(row) && !no_key(&sub, v) {
                return Err(never(&sub, row.why));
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
    // ST6m: a server of the server list is written there (`list_name`); one defined in both files
    // by hand is neither's to change here.
    if path[0] == "mcp" && path.len() >= 2 && ctx.doubled.contains(&path[1]) {
        return Err(never(path, MCP_TWICE));
    }
    if let Some(why) = file_made(&ctx.loaded, path) {
        return Err(never(path, why));
    }
    match target {
        Target::Row(row) => {
            if !row.page {
                return Err(never(path, NOT_IN_PAGE));
            }
            if read_only(row) {
                return Err(never(path, row.why));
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
    list: Option<&Value>,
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
    // T81-001: the rest of the config folder (plugins, agents, commands, …) is what the next chat
    // loads too, so a server or anything else it brings exists for the check. Links, never copies;
    // the folder's removal does not follow them.
    match std::fs::read_dir(user_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(io)?;
                let name = entry.file_name();
                let ours = [
                    "hae.json",
                    "hae.jsonc",
                    "sentinel.json",
                    "sentinel.jsonc",
                    "mcp.json",
                ];
                if !ours.iter().any(|n| name == *n) {
                    std::os::unix::fs::symlink(
                        std::path::absolute(entry.path()).map_err(io)?,
                        dir.0.join(name),
                    )
                    .map_err(io)?;
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io(e)),
    }
    write("hae.json", value.to_string().as_bytes()).map_err(io)?;
    // ST6m: the server list as the plan would leave it, or (when it cannot be read) as it is.
    let file = user_dir.join("mcp.json");
    match list {
        Some(list) => write("mcp.json", list.to_string().as_bytes()).map_err(io)?,
        None if std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) => {
            let bytes = std::fs::read(&file).map_err(io)?;
            write("mcp.json", &bytes).map_err(io)?;
        }
        None => {}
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
/// ST6d: every `forge.<host>.ca_file` value the changes write (as a field, or in a whole entry)
/// and whether it names a copy of [`hae_config::forge_ca`] for that host. A page never points the
/// key at a file it did not choose here: a copy is named for its bytes, so a new certificate is a
/// new value and the `[A11]` guard of [`classify`] and [`invariant`] sees it.
fn certificates_of(
    user_dir: &Path,
    reqs: &[Req],
) -> Vec<(
    Vec<String>,
    Result<hae_config::forge_ca::Checked, hae_config::forge_ca::CaError>,
)> {
    let mut found = Vec::new();
    for r in reqs
        .iter()
        .filter(|r| r.path[0] == "forge" && r.path.len() >= 2)
    {
        let value = match (r.path.len(), r.value.as_ref()) {
            (3, Some(v)) if r.path[2] == "ca_file" => v,
            (2, Some(v)) => match v.get("ca_file") {
                Some(v) if !v.is_null() => v,
                _ => continue,
            },
            _ => continue,
        };
        let checked = value
            .as_str()
            .map_or(Err(hae_config::forge_ca::CaError::NotACopy), |p| {
                hae_config::forge_ca::verify(user_dir, &r.path[1], Path::new(p))
            });
        found.push((r.path.clone(), checked));
    }
    found
}

/// ST6d: a `forge.<host>.ca_file` value that is a certificate's text (the file the person chose,
/// read by the browser) becomes the path of the host's copy (`hae_config::forge_ca`), after the
/// `[A11]` guard: no copy is made for a GitHub host or one Haecceity holds a sign-in for.
fn certificates(ctx: &Ctx, snap: &Snapshot, reqs: Vec<Req>) -> Result<Vec<Req>, RpcError> {
    let (user_dir, _, _) = ctx.writable()?;
    reqs.into_iter()
        .map(|mut r| {
            let is_ca = r.path.len() == 3 && r.path[0] == "forge" && r.path[2] == "ca_file";
            let Some(pem) = r.value.as_ref().and_then(Value::as_str).filter(|_| is_ca) else {
                return Ok(r);
            };
            if !pem.trim_start().starts_with("-----BEGIN") {
                return Ok(r);
            }
            let host = r.path[1].clone();
            let configs = [&snap.value, &config_json(&ctx.loaded.config)];
            if github(&configs, &host) {
                return Err(never(&r.path, GITHUB));
            }
            if signed_in(ctx, &configs, &host) {
                return Err(never(
                    &r.path,
                    &format!("Sign out of {} first.", visible(&host)),
                ));
            }
            let (copy, _) = hae_config::forge_ca::store(user_dir, &host, pem.as_bytes())
                .map_err(|e| bad_value(&r.path, &e.to_string()))?;
            r.value = Some(Value::String(copy.display().to_string()));
            Ok(r)
        })
        .collect()
}

fn plan(
    ctx: &Ctx,
    snap: &Snapshot,
    reqs: &[Req],
    served: Option<(&ServedPaths, &HashSet<Vec<String>>)>,
) -> Result<Plan, RpcError> {
    plan_with(ctx, snap, reqs, served, false)
}

/// [`plan`]; `secret`: `reqs` is the one change [`secret_plan`] made, not the page's.
fn plan_with(
    ctx: &Ctx,
    snap: &Snapshot,
    reqs: &[Req],
    served: Option<(&ServedPaths, &HashSet<Vec<String>>)>,
    secret: bool,
) -> Result<Plan, RpcError> {
    let (user_dir, state, options) = ctx.writable()?;
    if reqs.is_empty() || reqs.len() > MAX_CHANGES {
        return Err(refuse(SettingsRefusal::BadValue, "send 1 to 16 changes"));
    }
    if !secret {
        for req in reqs {
            target(ctx, req)?;
        }
    }
    for (path, checked) in certificates_of(user_dir, reqs) {
        if let Err(e) = checked {
            return Err(bad_value(&path, &e.to_string()));
        }
    }
    for (i, a) in reqs.iter().enumerate() {
        for b in &reqs[i + 1..] {
            let n = a.path.len().min(b.path.len());
            if a.path[..n] == b.path[..n] {
                return Err(bad_value(&b.path, "one change per setting"));
            }
        }
    }
    // ST6m: a change set writes one file: the server list's for one server, or the settings file.
    let listed: Vec<Option<&String>> = reqs.iter().map(|r| list_name(ctx, snap, r)).collect();
    let list: Option<String> = listed.first().copied().flatten().cloned();
    if let Some(i) = listed
        .iter()
        .position(|n| n.map(String::as_str) != list.as_deref())
    {
        return Err(bad_value(
            &reqs[i].path,
            "one server at a time, with nothing else",
        ));
    }
    if let Some(name) = &list
        && !ctx.listed.as_ref().is_some_and(|l| l.contains(name))
        && ctx
            .loaded
            .config
            .mcp
            .keys()
            .any(|k| gate::names_clash(k, name))
    {
        return Err(bad_value(&reqs[0].path, "a name no other server uses"));
    }
    if list.is_some() {
        for req in reqs {
            if req.h != snap.h(&req.path) {
                return Err(write_error(&WriteError::Stale {
                    key: table::shown_key(&req.path),
                }));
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
    let changes: Vec<Change> = reqs
        .iter()
        .map(|r| Change {
            path: r.path.clone(),
            value: r.value.clone(),
            h: Some(r.h.clone()),
        })
        .collect();
    // `[A5]`: what a provider added here may be. It names no variable (none written, or `[]`).
    let mut known = ctx.loaded.config.provider_ids();
    for req in reqs {
        if req.path[0] == "providers"
            && req.path.len() == 2
            && let Some(value) = &req.value
            && snap.get(&req.path).is_none()
        {
            new_provider(&known, &req.path, value)?;
            // T143-005: the next new entry of this set is checked against this one too.
            known.insert(req.path[1].clone());
        }
    }
    let mut after_value = snap.value.clone();
    for c in &changes {
        edit(&mut after_value, &c.path, c.value.as_ref())
            .map_err(|()| bad_value(&c.path, "a place your settings file can hold"))?;
    }
    let names: BTreeSet<String> = (ctx.listed.iter().flatten())
        .chain(&list)
        .cloned()
        .collect();
    let candidate = |options: &LoadOptions, value: &Value| match ctx.listed {
        Some(_) => {
            let (settings, list) = split(value, &names);
            load_candidate(options, user_dir, state, &settings, Some(&list))
        }
        None => load_candidate(options, user_dir, state, value, None),
    };
    // The two loads a write is decided on, and whether "before" had to lose values to load.
    // T81-002: "before" is what the files hold now, never the config of the start: with a file that
    // does not load, the files without the values that stop it.
    let loads = |options: &LoadOptions| -> Result<(LoadedConfig, LoadedConfig, bool), RpcError> {
        let after = candidate(options, &after_value)
            .map_err(|e| bad_value(&reqs[0].path, &load_problem(&e)))?;
        let mut loadable = snap.value.clone();
        let mut broken = false;
        let before = loop {
            match candidate(options, &loadable) {
                Ok(loaded) => break loaded,
                Err(e) if strip(&mut loadable, &e, |v| candidate(options, v).is_ok()) => {
                    broken = true
                }
                Err(_) => {
                    return Err(refuse(
                        SettingsRefusal::FileInvalid,
                        "your settings file does not load; put it right by hand",
                    ));
                }
            }
        };
        if broken {
            keeps_written_servers(&snap.value, &after_value)?;
        }
        Ok((before, after, broken))
    };
    let (before, after, _) = loads(options)?;
    // T85-001: a layer above the person's files can set the very key a write changes, and both
    // loads then read alike. So the write is decided a second time without those layers, and the
    // stricter answer stands.
    let masked = (before.layers.iter().chain(&after.layers))
        .any(|layer| !layer.origin.is_the_persons_files());
    let alone = if masked {
        let no_project = CheckDir::new(state)
            .and_then(|d| std::fs::create_dir(d.0.join(".git")).map(|()| d))
            .map_err(|_| file_refused("your settings file cannot be checked now"))?;
        Some(loads(&options.persons_files_only(no_project.0.clone()))?)
    } else {
        None
    };
    if secret {
        let alone = alone.as_ref().map(|(before, _, _)| before);
        secret_goes_to_its_own_server(&reqs[0].path, &before, alone)?;
    }
    // T81-004: a field of a server nothing defines is an add, and an add is the whole entry, with
    // the server list's checks. So is an add while that list cannot be read.
    for req in reqs
        .iter()
        .filter(|r| r.path[0] == "mcp" && r.value.is_some())
    {
        let Some(name) = req.path.get(1) else {
            continue;
        };
        let held = snap.get(&req.path[..2]).is_some() || before.config.mcp.contains_key(name);
        if !held && req.path.len() > 2 {
            return Err(bad_value(&req.path, "a new server as the whole entry"));
        }
        if !held && ctx.listed.is_none() {
            return Err(file_refused("your list of servers cannot be read now"));
        }
    }
    // F7: a field of a provider nothing defines would make one the page cannot show.
    for req in reqs
        .iter()
        .filter(|r| r.path[0] == "providers" && r.path.len() > 2 && r.value.is_some())
    {
        if !before.config.provider_ids().contains(&req.path[1])
            && snap.get(&req.path[..2]).is_none()
        {
            return Err(bad_value(&req.path, "a provider this computer has"));
        }
    }
    let list = match list {
        Some(name) => {
            let entry_path = ["mcp".to_owned(), name.clone()];
            let entry = at(&after_value, &entry_path);
            let entry = (!entry.is_null()).then_some(entry);
            if let Some(entry) = &entry {
                mcp_write::check_user_entry(&name, snap.get(&entry_path), entry)
                    .map_err(|e| list_error(&entry_path, &e))?;
                // An add: a held server's program never changes (`invariant`), and it can still
                // be turned off.
                if snap.get(&entry_path).is_none() && from_any_folder(entry) {
                    return Err(bad_value(
                        &entry_path,
                        "a program named by its full path, by a name alone, or with the full path \
                         of the folder it starts in",
                    ));
                }
            }
            Some(ListWrite {
                expect: snap.h(&entry_path),
                old: changes.iter().map(|c| snap.get(&c.path).cloned()).collect(),
                name,
                entry,
            })
        }
        None => None,
    };
    let (mut class, mut weakening, mut means) = classify(ctx, snap, &before, &after, reqs)?;
    invariant(ctx, snap, &before, &after)?;
    if let Some((before, after, _)) = &alone {
        let (other, weak, why) = classify(ctx, snap, before, after, reqs)?;
        invariant(ctx, snap, before, after)?;
        if other == SettingClass::Confirmed {
            class = other;
        }
        weakening |= weak;
        for why in why {
            if !means.contains(&why) {
                means.push(why);
            }
        }
    }
    let mut marks = new_addresses(&before, &after);
    if let Some((before, after, _)) = &alone {
        marks.extend(new_addresses(before, after));
    }
    marks.sort();
    marks.dedup();
    let takes_variable = |id: &str| {
        if id == hae_config::marks::WEB_SERVER {
            return after.config.web.server.key_env.is_some();
        }
        (after.config.provider_config(id))
            .is_some_and(|p| !p.api_key_env.is_empty() || p.env_file.is_some())
    };
    if marks.iter().any(|(id, _)| takes_variable(id)) {
        means.push(NO_VARIABLE_KEY.to_owned());
    }
    let (title, mut lines) = view(ctx, snap, reqs);
    // ST6d: what a person compares before trusting a certificate (§9.6).
    for (_, checked) in certificates_of(user_dir, reqs) {
        let Ok(checked) = checked else { continue };
        let n = checked.fingerprints.len();
        lines.push(SettingsConfirmLine {
            label: "Certificates in the file".into(),
            before: None,
            after: format!("{n} certificate{}", if n == 1 { "" } else { "s" }),
            mono: false,
        });
        for fp in checked.fingerprints {
            lines.push(SettingsConfirmLine {
                label: "The certificate's fingerprint (SHA-256)".into(),
                before: None,
                after: fp,
                mono: true,
            });
        }
        means.push(
            "Compare the fingerprint with the one your administrator gave you. If they differ, \
             do not confirm."
                .into(),
        );
    }
    Ok(Plan {
        marks,
        changes,
        class,
        weakening,
        means,
        title,
        lines,
        keys: reqs.iter().map(|r| table::shown_key(&r.path)).collect(),
        list,
        secret,
    })
}

/// T143-002: the origins a change brings to a provider or the search server, the built-in
/// address apart: `(id, origin)`.
fn new_addresses(before: &LoadedConfig, after: &LoadedConfig) -> Vec<(String, String)> {
    let origin = |url: &str| hae_config::keys::origin(url);
    let mut found = Vec::new();
    for id in after.config.provider_ids() {
        let Some(new) = (after.config.provider_config(&id)).and_then(|p| origin(&p.base_url))
        else {
            continue;
        };
        let old = (before.config.provider_config(&id)).and_then(|p| origin(&p.base_url));
        let own = (hae_config::BUILTIN_PROVIDERS.iter())
            .find(|b| b.id == id)
            .and_then(|b| origin(b.base_url));
        if old.as_ref() != Some(&new) && own.as_ref() != Some(&new) {
            found.push((id, new));
        }
    }
    let web = |l: &LoadedConfig| l.config.web.server.url.as_deref().and_then(origin);
    if let Some(new) = web(after)
        && web(before).as_ref() != Some(&new)
    {
        found.push((hae_config::marks::WEB_SERVER.to_owned(), new));
    }
    found
}

/// Takes out of `value` what a load error names (a key, or the strings of a `{file:}` that cannot
/// be read); `false` when that removes nothing, so a caller's loop ends.
fn strip(value: &mut Value, error: &ConfigError, loads: impl Fn(&Value) -> bool) -> bool {
    // The path of the key `at` names, when the value holds it.
    fn at_key(value: &Value, at: &str) -> Option<Vec<String>> {
        let object = value.as_object()?;
        // An id may hold dots (a host name), so the longest key that fits.
        let key = (object.keys())
            .filter(|k| {
                at.strip_prefix(k.as_str())
                    .is_some_and(|r| r.is_empty() || r.starts_with('.'))
            })
            .max_by_key(|k| k.len())?;
        let deeper =
            (at[key.len()..].strip_prefix('.')).and_then(|rest| at_key(&object[key], rest));
        let mut path = vec![key.clone()];
        path.extend(deeper.unwrap_or_default());
        Some(path)
    }
    fn holding(value: &mut Value, text: &str) -> bool {
        let Some(object) = value.as_object_mut() else {
            return false;
        };
        let len = object.len();
        object.retain(|_, v| !v.to_string().contains(text) || v.is_object());
        let mut removed = object.len() != len;
        for v in object.values_mut() {
            removed |= holding(v, text);
        }
        removed
    }
    match error {
        ConfigError::Invalid { at, .. } => {
            let Some(path) = at_key(value, at) else {
                return false;
            };
            // T85-006: a list loses its wrong items alone, so "before" still holds the good ones.
            if let Some(items) = path
                .iter()
                .try_fold(&*value, |v, k| v.get(k))
                .and_then(Value::as_array)
            {
                let good: Vec<Value> = (items.iter().filter(|i| i.is_string()).cloned()).collect();
                if !good.is_empty() && good.len() < items.len() {
                    return edit(value, &path, Some(&Value::Array(good))).is_ok();
                }
            }
            // The loader may name a whole entry (a server), or a good field of it, for one bad
            // field: take out one field alone wherever on the path that is enough, so the rest of
            // the entry stays an existing one.
            for depth in (1..=path.len()).rev() {
                let fields: Vec<String> = (path[..depth].iter())
                    .try_fold(&*value, |v, k| v.get(k))
                    .and_then(Value::as_object)
                    .map(|o| o.keys().cloned().collect())
                    .unwrap_or_default();
                for field in fields {
                    let mut less = value.clone();
                    let mut one = path[..depth].to_vec();
                    one.push(field);
                    if edit(&mut less, &one, None).is_ok() && loads(&less) {
                        *value = less;
                        return true;
                    }
                }
            }
            edit(value, &path, None).is_ok()
        }
        ConfigError::Substitution { placeholder, .. } => holding(value, placeholder),
        _ => false,
    }
}

/// T81-002: a file that does not load may lose a whole server to [`strip`], so every server it
/// writes is also held to its own text: its kind, the address, the program and (of a relative
/// program) the folder of an entry that stays are those written.
fn keeps_written_servers(before: &Value, after: &Value) -> Result<(), RpcError> {
    let Some(servers) = before.get("mcp").and_then(Value::as_object) else {
        return Ok(());
    };
    for (name, old) in servers {
        let new = at(after, &["mcp", name]);
        if new.is_null() {
            continue;
        }
        let relative = old["command"][0]
            .as_str()
            .is_some_and(|c| !Path::new(c).is_absolute());
        for field in ["type", "url", "command", "cwd"] {
            let held = !old[field].is_null() || (field == "cwd" && relative);
            if held && old[field] != new[field] {
                let path = ["mcp", name, field].map(str::to_owned);
                return Err(never(&path, SERVER_TARGET));
            }
        }
    }
    Ok(())
}

/// A built-in provider or agent is there already: its first field in a file adds nothing.
fn is_built_in(map: &str, id: &str) -> bool {
    match map {
        "providers" => hae_config::BUILTIN_PROVIDERS.iter().any(|b| b.id == id),
        "agent" => hae_core::builtin_agents().iter().any(|a| a.name == id),
        _ => false,
    }
}

/// Step 3: every row of the table between the two loads.
fn classify(
    ctx: &Ctx,
    snap: &Snapshot,
    before: &LoadedConfig,
    after: &LoadedConfig,
    reqs: &[Req],
) -> Result<(SettingClass, bool, Vec<String>), RpcError> {
    let a = config_json(&after.config);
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
    let agent_default =
        serde_json::to_value(hae_config::AgentConfig::default()).unwrap_or_default();
    for row in ROWS {
        let star = row.segments().position(|s| s == "*");
        for path in expand(row.pattern, &[&b, &a]) {
            let (old, new) = (at(&b, &path), at(&a, &path));
            if row.same(&old, &new) {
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
                        // ST6a: a field of a new entry that no change names and that loads empty
                        // (`options: {}`) is the entry's default, not something asked for.
                        // A built-in agent's new entry: its other fields are what it had.
                        let empty = new.is_null()
                            || new.as_object().is_some_and(serde_json::Map::is_empty)
                            || new.as_array().is_some_and(Vec::is_empty)
                            || (row.pattern.starts_with("agent.*.")
                                && is_built_in("agent", &path[i])
                                && at(&agent_default, &path[i + 1..]) == new);
                        // T143-007: a whole entry names only the fields its value holds.
                        let named = |r: &Req| {
                            path.starts_with(&r.path)
                                && (r.path == path
                                    || (r.value.as_ref())
                                        .is_some_and(|v| !at(v, &path[r.path.len()..]).is_null()))
                        };
                        if (empty && !reqs.iter().any(named)) || no_key(&path, &new) {
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            let asked = reqs.iter().find(|r| r.path == path);
            // T143-003: an agent's rules come after its built-in ones and your general ones.
            let prior: Vec<_> = if row.pattern == "agent.*.permission" {
                let general = |l: &LoadedConfig| l.config.permission.0.0.clone();
                let mut prior = hae_core::builtin_rules(&path[1]);
                prior.extend(general(before));
                prior.extend(general(after));
                prior
            } else {
                Vec::new()
            };
            let mut c = if row.kind == Kind::Rules {
                // Rules are decided from the file's own text, in its order (the loaded value
                // groups them by tool).
                match asked {
                    Some(r) => {
                        let old = snap.get(&path).cloned().unwrap_or(Value::Null);
                        let new = r.value.as_ref().unwrap_or(&Value::Null);
                        for why in hae_config::settings::loosened_by_order(&old, new) {
                            if !means.contains(&why) {
                                means.push(why);
                            }
                        }
                        row.class_after(&prior, &old, new)
                    }
                    None => SettingClass::Confirmed,
                }
            } else {
                row.class_after(&prior, &old, &new)
            };
            let mut why = row.why.to_owned();
            match row.guard {
                Guard::EnvKey if c != SettingClass::Direct => {
                    let id = provider_of(&path).unwrap_or_default();
                    if key_held(before, ctx.env(), &id) || key_held(after, ctx.env(), &id) {
                        c = SettingClass::Never;
                        why = key_words(after, ctx.env(), &id).to_owned();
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
                    if new != Value::Bool(false) {
                        why = HOOK_ON.to_owned();
                    }
                }
                _ => {}
            }
            if row.pattern == "tui.keybinds" && takes_a_key(&old, &new) {
                confirm(KEY_TAKEN, true, &mut means);
            }
            if row.pattern == "command.*.template"
                && let Some(template) = new.as_str()
            {
                // T141-003: judged as `hae_core` expands it, from the template as written.
                for (holds, sentence) in [
                    (template.contains("!`"), SHELL_IN_TEXT),
                    (hae_core::shell_made_by_argument(template), SHELL_REFUSED),
                ] {
                    if holds && !means.iter().any(|m| m == sentence) {
                        means.push(sentence.to_owned());
                    }
                }
            }
            match c {
                SettingClass::Direct => {}
                SettingClass::Never => {
                    let why = if why.is_empty() { NOT_IN_PAGE } else { &why };
                    return Err(never(&path, why));
                }
                SettingClass::Confirmed => {
                    confirm(&why, row.weakening, &mut means);
                    // F11: rules are written as a whole block; a list being there may hold comments.
                    if row.kind == Kind::Rules && snap.get(&path).is_some() {
                        confirm(
                            "Comments written inside your list of rules are not kept.",
                            false,
                            &mut means,
                        );
                    }
                }
            }
        }
    }
    for entry in &added_entries {
        if let Some(map) = table::map_for(entry)
            && map.add == SettingClass::Confirmed
            && !is_built_in(map.key, &entry[entry.len() - 1])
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

/// T143-004: whether a new `tui.keybinds` gives the mode cycle or a send a key it did not have.
/// An ask's keys are fixed, so no binding approves one.
fn takes_a_key(old: &Value, new: &Value) -> bool {
    [
        ("mode_cycle", "shift+tab"),
        ("input_submit", "enter"),
        ("input_steer", "ctrl+s,ctrl+enter"),
    ]
    .iter()
    .any(|(action, default)| {
        let keys = |map: &Value| -> Vec<String> {
            let spec = map.get(action).and_then(Value::as_str).unwrap_or(default);
            spec.split(',')
                .map(|k| k.trim().to_ascii_lowercase())
                .collect()
        };
        let had = keys(old);
        keys(new)
            .iter()
            .any(|k| !k.is_empty() && k != "none" && !had.contains(k))
    })
}

/// Step 4, R13: what no sequence of settings calls may do, checked on the loads, whatever the
/// rows say.
/// Each item `isolation.outside` starts with no policy, by `(kind, name)`, with its definition.
fn starts_outside(loaded: &LoadedConfig) -> BTreeMap<(&'static str, String), Value> {
    let c = &loaded.config;
    let mut found = BTreeMap::new();
    let mut add = |kind: &'static str, defs: Value, project: &BTreeSet<String>| {
        let Value::Object(defs) = defs else { return };
        for name in c.isolation.outside_of(kind, defs.keys(), project) {
            let mut def = defs[&name].clone();
            if let Some(def) = def.as_object_mut() {
                def.remove("enabled");
            }
            found.insert((kind, name), def);
        }
    };
    let json = |v: serde_json::Result<Value>| v.unwrap_or_default();
    add(
        "mcp",
        json(serde_json::to_value(&c.mcp)),
        &loaded.project_mcp_servers,
    );
    add(
        "lsp",
        json(serde_json::to_value(&c.lsp.servers)),
        &loaded.project_lsp_servers,
    );
    add(
        "hook",
        json(serde_json::to_value(&c.hooks)),
        &loaded.project_hooks,
    );
    found
}

fn invariant(
    ctx: &Ctx,
    snap: &Snapshot,
    before: &LoadedConfig,
    after: &LoadedConfig,
) -> Result<(), RpcError> {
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
    // T84-001: a listed name is only a name. Whatever starts outside afterwards is the very
    // definition that started outside before (`enabled` apart): removed and added again, changed,
    // or new, it is `never`.
    let before_outside = starts_outside(before);
    if let Some((kind, name)) = (starts_outside(after).into_iter())
        .find(|(item, def)| before_outside.get(item) != Some(def))
        .map(|(item, _)| item)
    {
        return Err(never(
            &outside,
            &format!(
                "{kind}:{} runs outside the isolation, so what it starts is changed in your settings file, by hand.",
                visible(&name)
            ),
        ));
    }
    // F5: one switch must not stop every new chat.
    let starts = |loaded: &LoadedConfig| {
        hae_core::resolve_agents(&loaded.config).is_ok_and(|(agents, _)| {
            hae_core::new_chat_agent(&agents, loaded.config.default_agent.as_deref()).is_some()
        })
    };
    if !starts(after) && starts(before) {
        let path = p(&["default_agent"]);
        return Err(if at(&a, &path) == at(&b, &path) {
            never(&path, STARTS_IN)
        } else {
            bad_value(&path, "an agent a chat can start in")
        });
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
        let claude = |d| d == hae_config::Dialect::ClaudeCode;
        if pb.as_ref().map(|pb| pb.dialect) != Some(pa.dialect)
            && (claude(pa.dialect) || pb.as_ref().is_some_and(|pb| claude(pb.dialect)))
        {
            let path = [&key[..key.len() - 1], &["dialect".to_owned()]].concat();
            return Err(never(&path, CLAUDE_PROGRAM));
        }
        let held = key_held(after, ctx.env(), &id) || key_held(before, ctx.env(), &id);
        if moved && held {
            return Err(never(&key, key_words(after, ctx.env(), &id)));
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
    // `[A5]`, the Claude plan's login: its gateway, proxy and certificate stay as written.
    let routes = expand("providers.*.settings", &[&b, &a]);
    for path in routes.into_iter().chain([p(&["provider", "settings"])]) {
        let (old, new) = (at(&b, &path), at(&a, &path));
        if CLAUDE_ROUTE.iter().any(|k| old.get(k) != new.get(k)) {
            return Err(never(&path, LOGIN_STAYS));
        }
        if old.get(LOGIN_DIR) != new.get(LOGIN_DIR) {
            return Err(never(&path, LOGIN_DIR_STAYS));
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
            // T143-002: the token variable is set per process, so a later `hae` may hold it.
            if !field(&b, "token_env").is_null() {
                return Err(never(
                    &host_path,
                    "This forge's token comes from a variable, so how it is reached is changed in your settings file, by hand.",
                ));
            }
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
    // T68-001: a relative program runs from the server's folder, so the folder is part of it.
    for path in expand("mcp.*.command", &[&b]) {
        let entry = &path[..path.len() - 1];
        let cwd = [entry, &["cwd".to_owned()][..]].concat();
        let relative = at(&b, &path)
            .get(0)
            .and_then(Value::as_str)
            .is_some_and(|c| !std::path::Path::new(c).is_absolute());
        if relative && exists(&a, entry) && at(&b, &cwd) != at(&a, &cwd) {
            return Err(never(&cwd, SERVER_TARGET));
        }
    }
    // `[A2]`, R12: nothing new is read from a variable or a file.
    let files = |l: &LoadedConfig| -> BTreeSet<String> {
        (l.substitutions.iter())
            .filter(|(_, p)| p.starts_with("{file:"))
            .map(|(_, p)| p.clone())
            .collect()
    };
    // ST7a: `substitutions` names one place per value, so of two secrets with the same value the
    // second shows only once the first is replaced; one the files refer to already is not new.
    let written = secrets::ids(&ctx.data, &snap.value);
    let held = files(before);
    let new_file = files(after).into_iter().any(|p| {
        let ids = secrets::ids(&ctx.data, &Value::String(p.clone()));
        !held.contains(&p) && (ids.is_empty() || !ids.is_subset(&written))
    });
    if !after.env_used.is_subset(&before.env_used) || new_file {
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
        let before = snap.get(path).map(|v| words(ctx, path, row, Some(v)));
        let after = match value {
            Some(v) => match v.as_str() {
                Some(url) if row.is_some_and(|r| r.pattern == SERVER_URL) => {
                    address_to_confirm(ctx, url)
                }
                Some(url) if row.is_some_and(|r| r.pattern.ends_with("base_url")) => {
                    with_port(words(ctx, path, row, Some(v)), url)
                }
                _ => words(ctx, path, row, Some(v)),
            },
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
    // ST6m: a new server, by what it is.
    let new_server = reqs.iter().find(|r| {
        r.path.len() == 2 && r.path[0] == "mcp" && r.value.is_some() && snap.get(&r.path).is_none()
    });
    if let Some(r) = new_server {
        let name = visible(&r.path[1]);
        let program = r.value.as_ref().and_then(|v| v.get("type")) == Some(&json!("local"));
        lines.retain(|l| l.label != label(&["mcp".into(), r.path[1].clone(), "type".into()]));
        let title = if program {
            format!("Add a program as the server {name}?")
        } else {
            format!("Add the server {name}?")
        };
        return (title, lines);
    }
    // F10: a new entry added whole, by what it is.
    let new_entry = reqs.iter().find_map(|r| {
        let map = table::map_for(&r.path)?;
        let name = r.path.last()?;
        let title = match map.key {
            "providers" => format!("Add the provider {}?", visible(name)),
            "hooks" => format!("Add the hook {}?", visible(name)),
            "agent" => format!("Add the agent {}?", visible(name)),
            "command" => format!("Add the command /{}?", visible(name)),
            "lsp.servers" => format!("Add the language server {}?", visible(name)),
            _ => return None,
        };
        (r.value.is_some() && snap.get(&r.path).is_none()).then_some(title)
    });
    if let Some(title) = new_entry {
        return (title, lines);
    }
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

pub(crate) fn random_id() -> Result<String, RpcError> {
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
    if let Some(why) = file_made(&ctx.loaded, path) {
        return (SettingClass::Never, Some(why.to_owned()));
    }
    match row.guard {
        Guard::EnvKey => {
            let id = provider_of(path).unwrap_or_default();
            if key_held(&ctx.loaded, ctx.env(), &id) {
                let why = key_words(&ctx.loaded, ctx.env(), &id);
                return (SettingClass::Never, Some(why.to_owned()));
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

/// ST7a: the names of a secret map that hold no value now: empty, or made from a variable or a
/// secret file that is not there (`Bearer {env:TOKEN}` with no `TOKEN`).
fn unset(ctx: &Ctx, path: &[String], map: &Value) -> Vec<String> {
    let written = ctx.loaded.written.get(&path[..path.len() - 1].join("."));
    (map.as_object().into_iter().flatten())
        .filter(|(_, v)| {
            let v = v.as_str().unwrap_or_default();
            let pieces = written.and_then(|w| w.get(v));
            v.trim().is_empty()
                || pieces.is_some_and(|p| p.iter().any(|piece| piece.value().is_empty()))
        })
        .map(|(name, _)| name.clone())
        .collect()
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
                unset: matches!(row.kind, Kind::SecretMap(_))
                    .then(|| unset(ctx, &path, &at(&effective, &path))),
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

/// The changes that would undo `entry`, when no value of it was hidden and every key still holds
/// what it wrote.
fn undo_reqs(entry: &log::Entry, snap: &Snapshot) -> Result<Vec<Req>, &'static str> {
    let undo = entry
        .undo()
        .ok_or("a secret is not kept, so this cannot be undone; add it again")?;
    if !undo.iter().all(|u| snap.get(&u.path) == u.holds.as_ref()) {
        return Err("this changed again since; nothing was undone");
    }
    Ok((undo.into_iter())
        .map(|mut u| {
            fold_host(&mut u.path);
            Req {
                h: snap.h(&u.path),
                path: u.path,
                value: u.put,
            }
        })
        .collect())
}

/// T81-007: Undo is offered when `settings/undo` would take it: the same decision, so a removal of
/// something the page may not write back is not offered as undoable.
fn can_undo(ctx: &Ctx, entry: &log::Entry, snap: Option<&Snapshot>) -> bool {
    snap.is_some_and(|snap| {
        undo_reqs(entry, snap).is_ok_and(|reqs| plan(ctx, snap, &reqs, None).is_ok())
    })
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
            // T81-011: whatever stops the load, never a value of it.
            if let Some(error) = &ctx.load_error {
                file.state = SettingsFileState::InvalidValue;
                file.problem = Some(match error {
                    ConfigError::Invalid { at, .. } => {
                        format!("at {}: not a value this setting takes", visible(at))
                    }
                    other => crate::start_notice::problem(other),
                });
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
        Some(dir) => doc_snapshot(dir),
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
    let served = |e: &log::Entry| table::log_entry(e, can_undo(&ctx, e, snap.as_ref()));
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
        sign_ins: signin::sign_ins(&ctx),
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
        .map(|mut c| {
            fold_host(&mut c.path);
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
    let reqs = certificates(&ctx, &snap, reqs)?;
    let plan = plan(&ctx, &snap, &reqs, Some((&paths, &maps)))?;
    to_value(decide(
        slots,
        conn,
        &ctx,
        &snap,
        plan,
        Pend::Changes { reqs, undoes: None },
    )?)
}

/// A decided plan: written when direct, drawn as a confirmation when not.
fn decide(
    slots: &Slots,
    conn: &str,
    ctx: &Ctx,
    snap: &Snapshot,
    plan: Plan,
    what: Pend,
) -> Result<SettingsSetResult, RpcError> {
    let memory = slots.host().settings();
    let now = Instant::now();
    let undoes = match &what {
        Pend::Changes { undoes, .. } => *undoes,
        Pend::Secret { .. } | Pend::Private => None,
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
        let saved = match &what {
            Pend::Secret { id, secret, .. } => write_secret(slots, conn, ctx, &plan, id, secret)?,
            _ => write_plan(slots, conn, ctx, &plan, undoes)?,
        };
        return Ok(SettingsSetResult {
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
    Ok(SettingsSetResult {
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
    // T143-002: marked first; a mark that cannot be made refuses the write.
    for (id, origin) in &plan.marks {
        hae_config::marks::add(user_dir, id, origin)
            .map_err(|_| file_refused("your settings file cannot be written now"))?;
    }
    let old = match &plan.list {
        Some(l) => {
            let entry_path = ["mcp".to_owned(), l.name.clone()];
            let held =
                mcp_write::replace_user_server(user_dir, &l.name, l.entry.as_ref(), &l.expect)
                    .map_err(|e| list_error(&entry_path, &e))?;
            if plan.secret
                && let (Some(old), Some(new)) = (&held, &l.entry)
            {
                crate::catalog::follow_line(&ctx.data, user_dir, &l.name, old, new);
            }
            after_list(slots, ctx, l, plan.class == SettingClass::Confirmed);
            l.old.clone()
        }
        None => {
            let applied = match plan.changes.as_slice() {
                [change] if plan.secret => write::apply_secret(user_dir, change),
                changes => write::apply(user_dir, changes),
            };
            applied.map_err(|e| write_error(&e))?.old
        }
    };
    // ST7a: a secret the files no longer refer to (replaced, removed, its server removed) goes,
    // after the write (`[A15]`).
    let held: Value = old.iter().flatten().cloned().collect();
    if !secrets::forget(&ctx.data, user_dir, &held) {
        tracing::warn!("settings: a secret no longer used stays in the secret folder");
    }
    let rev = doc_snapshot(user_dir).map(|s| s.rev).unwrap_or_default();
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
            changes: (plan.changes.iter().zip(&old))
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
    // T90-003: a key just written in a file closes it to the model at once (and one moved out
    // opens it again).
    if fresh.load_error.is_none() {
        hae_core::note_secret_files(&fresh.loaded);
    }
    let snap = doc_snapshot(user_dir).ok();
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
            rev: rev.clone(),
            entry: (entry > 0).then_some(entry),
            keys: plan.keys.clone(),
        },
    );
    if plan.class == SettingClass::Confirmed {
        slots.host().settings().say(terminal_line(plan));
    }
    Ok(SettingsSaved { entry, rev, rows })
}

/// The line in the terminal of `hae serve` (§6.5): what changed, from where, when. Built from
/// the view, which holds no secret (R5).
fn terminal_line(plan: &Plan) -> String {
    let server_address = label(&["mcp", "x", "url"].map(str::to_owned));
    let what: Vec<String> = (plan.lines.iter())
        .map(|l| {
            // T81-009: the path is for the confirmation only.
            let after = if l.label == server_address {
                // T85-002: without the sentence the sheet adds, which is no part of an address.
                url_shown(l.after.split(MORE_NOT_SHOWN).next().unwrap_or_default())
            } else {
                l.after.clone()
            };
            match &l.before {
                Some(b) => format!("{} {after} (was {b})", l.label),
                None => format!("{} {after}", l.label),
            }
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
    // The line is only a note of a change already confirmed; a cut one says so.
    match line.char_indices().nth(600) {
        Some((at, _)) => visible(&format!("{}… (cut)", &line[..at])),
        None => visible(&line),
    }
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
        Pend::Secret { req, id, secret } => {
            let snap = snapshot(&ctx)?;
            let plan = secret_plan(&ctx, &snap, &req)?;
            if view_hash(&plan, &snap.rev, None) != pending.hash {
                return Err(refuse(
                    SettingsRefusal::Changed,
                    "your settings changed while this was open; nothing was changed",
                ));
            }
            let plan = Plan {
                class: SettingClass::Confirmed,
                ..plan
            };
            let saved = write_secret(slots, conn, &ctx, &plan, &id, &secret)?;
            to_value(SettingsSetResult {
                saved: Some(saved),
                confirm: None,
            })
        }
        Pend::Private => {
            make_private(&ctx)?;
            let (user_dir, _, _) = ctx.writable()?;
            let rev = doc_snapshot(user_dir).map(|s| s.rev).unwrap_or_default();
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
    let reqs = undo_reqs(entry, &snap).map_err(nothing)?;
    let plan = plan(&ctx, &snap, &reqs, None)?;
    to_value(decide(
        slots,
        conn,
        &ctx,
        &snap,
        plan,
        Pend::Changes {
            reqs,
            undoes: Some(p.entry),
        },
    )?)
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
        marks: Vec::new(),
        changes: Vec::new(),
        list: None,
        secret: false,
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
    to_value(decide(slots, conn, &ctx, &snap, plan, Pend::Private)?)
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

// ---- Secrets (ST7a) ----------------------------------------------------------------------------

/// The longest value kept (characters).
const MAX_SECRET: usize = 8192;
/// A header that decides where a request goes or where it ends is no place for a secret.
const FRAMING: [&str; 8] = [
    "host",
    "connection",
    "content-length",
    "content-type",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
];
const NOT_YOURS: &str =
    "This server is not one of your own list, so nothing you type here is given to it.";
const ELSEWHERE: &str = "Another settings file changes what this server is, so its secrets are not \
                         changed here.";

/// The path of one name in a server's headers or variables, checked: the server is one entry of
/// the person's own files and of the kind that has them (`[A15]`: servers only).
fn secret_path(
    ctx: &Ctx,
    snap: &Snapshot,
    path: &[String],
    name: &str,
) -> Result<Vec<String>, RpcError> {
    let [section, server, field] = path else {
        return Err(refuse(
            SettingsRefusal::UnknownKey,
            "this version of Haecceity has no such setting",
        ));
    };
    let header = field == "headers";
    if section != "mcp" || !(header || field == "environment") {
        return Err(never(path, NOT_IN_PAGE));
    }
    if ctx.doubled.contains(server) {
        return Err(never(path, MCP_TWICE));
    }
    let Some(entry) = snap.get(&path[..2]).filter(|e| e.is_object()) else {
        return Err(never(path, NOT_YOURS));
    };
    if (entry["type"] == "remote") != header {
        return Err(bad_value(
            path,
            "headers of an address, or variables of a program",
        ));
    }
    let word = |ok: fn(u8) -> bool| (1..=128).contains(&name.len()) && name.bytes().all(ok);
    let ok = if header {
        word(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
            && !FRAMING.contains(&name.to_ascii_lowercase().as_str())
    } else {
        word(|b| b.is_ascii_alphanumeric() || b == b'_') && !name.as_bytes()[0].is_ascii_digit()
    };
    if !ok {
        return Err(bad_value(
            path,
            if header {
                "the name of a header that can carry a secret"
            } else {
                "a name of letters, digits and _"
            },
        ));
    }
    let held = entry[field].as_object();
    // A header's name has no case: never the same one twice.
    let same = |k: &&String| {
        if header {
            k.eq_ignore_ascii_case(name)
        } else {
            *k == name
        }
    };
    let known = held.and_then(|m| m.keys().find(same));
    if known.is_none() && held.is_some_and(|m| m.len() >= if header { 16 } else { 32 }) {
        return Err(bad_value(path, "no more names"));
    }
    let name = known.cloned().unwrap_or_else(|| name.to_owned());
    Ok([path, &[name]].concat())
}

/// The words before the value a server wants (`Bearer `), kept in the settings: those the entry has
/// before its reference, or `Bearer ` for an `Authorization` typed as one word.
fn secret_prefix(name: &str, old: Option<&str>, secret: &str) -> String {
    let scheme = |s: &str| {
        s.strip_suffix(' ')
            .is_some_and(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric()))
    };
    let written = old
        .and_then(|o| o.split_once('{'))
        .filter(|(before, rest)| scheme(before) && rest.find('}') == Some(rest.len() - 1));
    if let Some((before, _)) = written {
        return before.to_owned();
    }
    if !name.eq_ignore_ascii_case("authorization") || secret.contains(' ') {
        return String::new();
    }
    // A value written by hand: `Token abc`.
    old.and_then(|o| o.split_once(' '))
        .map(|(word, _)| format!("{word} "))
        .filter(|w| scheme(w))
        .unwrap_or_else(|| "Bearer ".to_owned())
}

/// T81, T85: what is typed for a server is given to the server the person's own files define, and
/// to no other layer's idea of it; and nothing outside the isolation gets a new value from here.
fn secret_goes_to_its_own_server(
    path: &[String],
    before: &LoadedConfig,
    alone: Option<&LoadedConfig>,
) -> Result<(), RpcError> {
    let server = path[1].as_str();
    let what = |l: &LoadedConfig| {
        let config = config_json(&l.config);
        ["type", "url", "command", "cwd", "oauth"].map(|f| at(&config, &["mcp", server, f]))
    };
    if before.project_mcp_servers.contains(server)
        || alone.is_some_and(|alone| what(alone) != what(before))
    {
        return Err(never(path, ELSEWHERE));
    }
    let item = ("mcp", server.to_owned());
    if [Some(before), alone]
        .into_iter()
        .flatten()
        .any(|l| starts_outside(l).contains_key(&item))
    {
        return Err(never(
            path,
            "This server runs outside the isolation, so nothing you type here is given to it.",
        ));
    }
    Ok(())
}

/// Decides `req`, the one change of a secret verb: [`plan`]'s checks, `[A16]`'s class and the view.
/// A name the server has is direct; a new one is confirmed, and so is a variable that decides what
/// code a program runs, whether new or not.
fn secret_plan(ctx: &Ctx, snap: &Snapshot, req: &Req) -> Result<Plan, RpcError> {
    let mut plan = plan_with(ctx, snap, std::slice::from_ref(req), None, true)?;
    let (server, name) = (visible(&req.path[1]), visible(&req.path[3]));
    let header = req.path[2] == "headers";
    let new = snap.get(&req.path).is_none();
    let code = !header && hae_core::loads_code(&req.path[3]);
    if req.value.is_none() {
        plan.class = SettingClass::Direct;
        return Ok(plan);
    }
    if new || code {
        plan.class = SettingClass::Confirmed;
    }
    let what = if header { "header" } else { "variable" };
    plan.title = if new {
        format!("Give {server} a new {what}?")
    } else {
        format!("Replace a {what} of {server}?")
    };
    plan.lines = vec![SettingsConfirmLine {
        label: format!("The {what}"),
        before: None,
        after: name,
        mono: true,
    }];
    plan.means = vec![
        if header {
            format!("{server} is sent this header with every request, in every new chat.")
        } else {
            format!(
                "{server} starts with this variable in every new chat. A variable's name can \
                 change how a program runs (for example NODE_OPTIONS), so Haecceity asks."
            )
        },
        "Its value is what you typed. It is kept as a secret and never shown again.".to_owned(),
    ];
    Ok(plan)
}

/// Writes the secret's own file, then the reference ([`write_plan`]); a reference that is not
/// written takes the file with it.
fn write_secret(
    slots: &Slots,
    conn: &str,
    ctx: &Ctx,
    plan: &Plan,
    id: &str,
    secret: &Secret,
) -> Result<SettingsSaved, RpcError> {
    let host = slots.host();
    secrets::save(
        &ctx.data,
        &crate::setup::project(host).each_ref().map(PathBuf::as_path),
        id,
        secret,
    )
    .map_err(|e| file_refused(&e.to_string()))?;
    write_plan(slots, conn, ctx, plan, None).inspect_err(|_| {
        secrets::delete(&ctx.data, id);
    })
}

fn secret_result(r: SettingsSetResult) -> Result<Value, RpcError> {
    to_value(SecretSetResult {
        saved: r.saved.is_some(),
        entry: r.saved.map(|s| s.entry).filter(|e| *e > 0),
        confirm: r.confirm,
    })
}

/// `secrets/set` (§8.5, `[A15]`, `[A16]`): the value goes to a file of its own
/// (`hae_config::secrets`) and the settings get a reference to it. No reply, record or line of the
/// terminal holds the value.
pub async fn secret_set(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let SecretSetParams { path, name, secret } = parse(params)?;
    // Trimmed: a paste brings its line break.
    let mut secret = Secret::new(secret.trim().to_owned());
    let ctx = Ctx::new(slots);
    let snap = snapshot(&ctx)?;
    let path = secret_path(&ctx, &snap, &path, &name)?;
    let old = snap.get(&path).and_then(Value::as_str);
    let mut prefix = String::new();
    if path[2] == "headers" {
        prefix = secret_prefix(&path[3], old, secret.expose());
        // The word typed again before the value: once is enough.
        let typed = secret.expose();
        if (typed.get(..prefix.len())).is_some_and(|t| t.eq_ignore_ascii_case(&prefix)) {
            secret = Secret::new(typed[prefix.len()..].trim_start().to_owned());
        }
    }
    let text = secret.expose();
    let ok = (1..=MAX_SECRET).contains(&text.chars().count())
        && !text.chars().any(char::is_control)
        && (path[2] != "headers" || text.is_ascii());
    if !ok {
        return Err(bad_value(
            &path[..3],
            "a value of one line, of 1 to 8192 letters, digits and signs",
        ));
    }
    let id = secrets::new_id();
    let reference = secrets::reference(&ctx.data, &id).ok_or_else(|| {
        file_refused("the folder Haecceity keeps secrets in has a name it cannot use")
    })?;
    let req = Req {
        h: snap.h(&path),
        value: Some(Value::String(format!("{prefix}{reference}"))),
        path,
    };
    let plan = secret_plan(&ctx, &snap, &req)?;
    let secret = Arc::new(secret);
    let what = Pend::Secret { req, id, secret };
    secret_result(decide(slots, conn, &ctx, &snap, plan, what)?)
}

/// `secrets/remove`: the reference is written out first, then the file is deleted (`[A15]`).
pub async fn secret_remove(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let p: SecretRemoveParams = parse(params)?;
    let ctx = Ctx::new(slots);
    let snap = snapshot(&ctx)?;
    let path = secret_path(&ctx, &snap, &p.path, &p.name)?;
    if snap.get(&path).is_none() {
        return Err(bad_value(&path[..3], "a name this server has"));
    }
    let req = Req {
        h: snap.h(&path),
        value: None,
        path,
    };
    let plan = secret_plan(&ctx, &snap, &req)?;
    let reqs = vec![req];
    let what = Pend::Changes { reqs, undoes: None };
    secret_result(decide(slots, conn, &ctx, &snap, plan, what)?)
}

fn not_yet() -> Result<Value, RpcError> {
    Err(refuse(
        SettingsRefusal::NotYet,
        "this version of Haecceity cannot do this from the page yet",
    ))
}
