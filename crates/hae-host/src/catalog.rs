//! The catalog verbs of `hae serve` (`docs/design/V0.3.1.md` §4.5): `catalog/search`, `get`, `add`
//! and `remove`. A registry record is hostile text: it reaches the page escaped (MC1's `wire()`),
//! never the model, and nothing is written before the gate of [`crate::gate::catalog_add`] holds and
//! the record, fetched again, hashes as the one the person was shown. What is written is the entry
//! `catalog/get` showed: the same recipe (same hash), remote and variables.
//!
//! Where each catalog-added server came from is `<data_dir>/mcp-catalog.json` (0600, atomic):
//! `{"v": 1, "servers": {"<local_name>": {name, version, remote, recipe_hash, host, added_at}}}`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hae_config::LoadedConfig;
use hae_config::mcp_write::{self, McpFileError};
use hae_core::commands::mcp::user_servers;
use hae_core::mcp_catalog::{self as registry, Catalog, CatalogError};
use hae_core::web::WebStack;
use hae_protocol::visible;
use hae_protocol::wire::{
    CatalogAddParams, CatalogAddResult, CatalogAdded, CatalogGetParams, CatalogGetResult,
    CatalogRefusal, CatalogRemoveParams, CatalogRemoveResult, CatalogSearchParams,
    CatalogSearchResult, RpcError, codes,
};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::Slots;
use crate::gate::{self, Served};

/// The provenance file in the data folder.
pub const PROVENANCE_FILE: &str = "mcp-catalog.json";

fn invalid(message: impl Into<String>) -> RpcError {
    RpcError {
        code: codes::INVALID_PARAMS,
        message: message.into(),
        data: None,
    }
}

fn refused(reason: CatalogRefusal) -> RpcError {
    gate::catalog_error(reason, None)
}

fn refused_with(reason: CatalogRefusal, message: String) -> RpcError {
    gate::catalog_error(reason, Some(message))
}

fn bad_params(e: serde_json::Error) -> RpcError {
    invalid(format!("invalid params: {e}"))
}

fn internal(_: serde_json::Error) -> RpcError {
    RpcError {
        code: codes::INTERNAL_ERROR,
        message: "internal error".into(),
        data: None,
    }
}

/// `mcp_catalog.url`, or the official registry when it is unset. A url Haecceity does not read is refused
/// (T54-006), never replaced by the official registry: the person's search words go only where they chose.
fn catalog(loaded: &LoadedConfig) -> Result<Catalog, RpcError> {
    let url = loaded.config.mcp_catalog.url.as_deref();
    Catalog::new(url.unwrap_or(registry::DEFAULT_URL)).map_err(|e| {
        refused_with(
            CatalogRefusal::Registry,
            format!(
                "mcp_catalog.url is refused ({e}); no registry was asked. Fix it in your config"
            ),
        )
    })
}

/// Why `mcp_catalog.url` is refused, for `hae doctor`; `None` when it is unset or fine.
pub fn url_problem(loaded: &LoadedConfig) -> Option<String> {
    let url = loaded.config.mcp_catalog.url.as_deref()?;
    let e = Catalog::new(url).err()?;
    Some(format!(
        "mcp_catalog.url is refused ({e}); the catalog asks no registry until it is fixed (https, or http to 127.0.0.1 or [::1])"
    ))
}

/// The process's fetcher (`Host::web`); none is built here.
fn web(slots: &Slots) -> Result<Arc<WebStack>, RpcError> {
    slots.host().web().ok_or_else(|| {
        refused_with(
            CatalogRefusal::Registry,
            "the web engine did not start, so the registry cannot be read (see Settings › Server and data › Check the setup)"
                .into(),
        )
    })
}

fn registry_error(e: CatalogError) -> RpcError {
    match e {
        CatalogError::BadQuery => invalid(e.to_string()),
        CatalogError::NotAddable(_) => refused_with(CatalogRefusal::NotAddable, e.to_string()),
        CatalogError::BadVariable(_) => refused_with(CatalogRefusal::BadVariable, e.to_string()),
        // MC1 escapes every text that came from the registry.
        e => refused_with(CatalogRefusal::Registry, e.to_string()),
    }
}

fn file_error(e: McpFileError) -> RpcError {
    let reason = match &e {
        McpFileError::BadName(_) => CatalogRefusal::BadName,
        McpFileError::Defined(_) | McpFileError::InFile { .. } => CatalogRefusal::NameTaken,
        McpFileError::Literal(_) => CatalogRefusal::BadVariable,
        McpFileError::Invalid(_) => CatalogRefusal::NotAddable,
        _ => CatalogRefusal::FileRefused,
    };
    refused_with(reason, e.to_string())
}

/// `[A17]`: the variables that already hold a credential or a setting of something else, upper case:
/// every provider's key variable (built-in and configured), every `forge.<host>.token_env`, the web
/// engine's key variables, and the TLS and proxy variables. `HAE_*` is refused by the gate as well.
pub fn refused_vars(loaded: &LoadedConfig) -> BTreeSet<String> {
    let c = &loaded.config;
    let mut names: BTreeSet<String> = loaded.key_names.clone();
    names.extend(loaded.env_used.iter().cloned());
    names.extend(c.provider_key_names());
    names.extend(hae_config::builtin_key_names());
    names.extend(c.forge.values().filter_map(|f| f.token_env.clone()));
    names.extend(c.web.sources.values().filter_map(|s| s.key_env.clone()));
    names.extend(c.web.server.key_env.clone());
    names.extend(
        [
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
            "HTTPS_PROXY",
            "HTTP_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
        ]
        .map(String::from),
    );
    names.into_iter().map(|n| n.to_ascii_uppercase()).collect()
}

fn pretty(entry: &Value) -> String {
    serde_json::to_string_pretty(entry).unwrap_or_default()
}

/// `catalog/search`: 3 to 64 characters, no credential in them (S19), addable entries first.
pub async fn search(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let p: CatalogSearchParams = serde_json::from_value(params).map_err(bad_params)?;
    let loaded = slots.host().current();
    gate::catalog_read(loaded.config.mcp_catalog.enabled, &slots.conn_info(conn)?)
        .map_err(refused)?;
    let query = p.query.trim();
    if !(3..=64).contains(&query.chars().count()) {
        return Err(invalid("the search must be 3 to 64 characters"));
    }
    let keys = hae_core::web::engine_config(&loaded, None).key_values;
    if hae_core::web_secrets::scan(query, &keys).is_some() {
        return Err(invalid(
            "refused: the search holds what looks like a key or token; it was not sent",
        ));
    }
    let stack = web(slots)?;
    let catalog = catalog(&loaded)?;
    let found = catalog
        .search(&stack.net, query)
        .await
        .map_err(registry_error)?;
    let mut entries: Vec<_> = found.recipes.iter().map(|r| r.summary()).collect();
    entries.sort_by_key(|e| !e.addable);
    serde_json::to_value(CatalogSearchResult {
        entries,
        hidden_local: found.hidden_local,
        source: visible(&catalog.source()),
        cached: found.cached,
    })
    .map_err(internal)
}

/// `catalog/get`: the recipe; with `remote` (and `vars`), also the entry `catalog/add` would write and
/// whether each variable is set here (never a value). Remembered for this connection.
pub async fn get(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let p: CatalogGetParams = serde_json::from_value(params).map_err(bad_params)?;
    let loaded = slots.host().current();
    gate::catalog_read(loaded.config.mcp_catalog.enabled, &slots.conn_info(conn)?)
        .map_err(refused)?;
    let preview = match (p.remote, p.vars) {
        (Some(remote), vars) => Some((remote, vars.unwrap_or_default())),
        (None, Some(_)) => return Err(invalid("vars needs remote")),
        (None, None) => None,
    };
    let stack = web(slots)?;
    let record = catalog(&loaded)?
        .get(&stack.net, &p.name, &p.version)
        .await
        .map_err(registry_error)?;
    let mut out = CatalogGetResult {
        recipe: record.recipe.wire(),
        recipe_hash: record.hash.clone(),
        set: BTreeMap::new(),
        entry: None,
        added: added(&slots.host().data, loaded.user_dir.as_deref(), &p.name),
    };
    let mut served = Served {
        at: Instant::now(),
        hash: record.hash.clone(),
        preview: None,
    };
    if let Some((remote, vars)) = &preview {
        let refused_names = refused_vars(&loaded);
        let shown = gate::catalog_vars(vars, &refused_names, registry::var_name_ok)
            .map_err(|(reason, why)| refused_with(reason, why))
            .and_then(|()| registry::entry(&record.recipe, *remote, vars).map_err(registry_error));
        let entry = match shown {
            Ok(entry) => entry,
            Err(e) => {
                // The recipe was shown, no entry: an earlier preview no longer counts.
                slots.remember_catalog(conn, &p.name, &p.version, served);
                return Err(e);
            }
        };
        out.entry = Some(pretty(&entry));
        out.set = vars
            .values()
            .filter(|v| !v.is_empty())
            .map(|v| {
                let set =
                    gate::catalog_var_allowed(v, &refused_names) && std::env::var_os(v).is_some();
                (v.clone(), set)
            })
            .collect();
        served.preview = preview;
    }
    slots.remember_catalog(conn, &p.name, &p.version, served);
    serde_json::to_value(out).map_err(internal)
}

/// `catalog/add`: the gate (§4.5, in its order), then the entry into `<config_dir>/mcp.json` through
/// the one writer, then the provenance line. On any refusal nothing is written.
pub async fn add(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let p: CatalogAddParams = serde_json::from_value(params).map_err(bad_params)?;
    // T54-007: the add takes the get's memory, so adds sent together with one get cannot all use it;
    // a refused add puts it back (a retry needs no new get).
    let served = slots.take_catalog(conn, &p.name, &p.version);
    let done = add_taken(slots, conn, &p, served.clone()).await;
    if let (Err(_), Some(served)) = (&done, served) {
        slots.restore_catalog(conn, &p.name, &p.version, served);
    }
    done
}

async fn add_taken(
    slots: &Slots,
    conn: &str,
    p: &CatalogAddParams,
    served: Option<Served>,
) -> Result<Value, RpcError> {
    let loaded = slots.host().current();
    let info = slots.conn_info(conn)?;
    gate::catalog_add(
        loaded.config.mcp_catalog.enabled,
        &info,
        served.as_ref(),
        p.remote,
        &p.vars,
        &p.recipe_hash,
        Instant::now(),
    )
    .map_err(refused)?;
    let served = served.expect("the gate passed");
    // 4: the record again (or from the fetcher's 15-minute cache), hashing as the one shown.
    let stack = web(slots)?;
    let record = catalog(&loaded)?
        .get(&stack.net, &p.name, &p.version)
        .await
        .map_err(registry_error)?;
    gate::catalog_fresh(&served, &record.hash).map_err(refused)?;
    // 5: the remote is addable, and its host resolves to public addresses now.
    let remote = record
        .recipe
        .remotes
        .iter()
        .find(|r| r.index == p.remote)
        .ok_or_else(|| refused_with(CatalogRefusal::NotAddable, "no such remote".into()))?;
    if !remote.addable {
        return Err(refused_with(
            CatalogRefusal::NotAddable,
            format!(
                "not addable: {}",
                visible(remote.why_not.as_deref().unwrap_or("this remote"))
            ),
        ));
    }
    let url = hae_core::Url::parse(&remote.url).map_err(|_| {
        refused_with(
            CatalogRefusal::NotAddable,
            "its address does not parse".into(),
        )
    })?;
    stack.net.resolves_public(&url).await.map_err(|e| {
        refused_with(
            CatalogRefusal::NotAddable,
            visible(&format!("its address is refused now: {e}")),
        )
    })?;
    // 6: the name and the variables.
    gate::catalog_local_name(&p.local_name, |n| {
        loaded.config.mcp.keys().any(|k| gate::names_clash(k, n))
    })
    .map_err(refused)?;
    gate::catalog_vars(&p.vars, &refused_vars(&loaded), registry::var_name_ok)
        .map_err(|(reason, why)| refused_with(reason, why))?;
    let entry = registry::entry(&record.recipe, p.remote, &p.vars).map_err(registry_error)?;
    // 7: the writer's own checks (a link, a loose file, not plain JSON, a name in the file).
    let dir = loaded.user_dir.clone().ok_or_else(|| {
        refused_with(
            CatalogRefusal::FileRefused,
            "there is no config folder (no home directory)".into(),
        )
    })?;
    let file =
        mcp_write::add_user_server(&dir, &loaded, &p.local_name, &entry).map_err(file_error)?;
    let line = Line {
        name: record.recipe.name.clone(),
        version: record.recipe.version.clone(),
        remote: p.remote,
        recipe_hash: record.hash.clone(),
        host: remote.host.clone(),
        entry_hash: hae_core::commands::mcp::catalog_key(&slots.host().data, true)
            .and_then(|key| hae_core::commands::mcp::remote_entry_hash(&key, &p.local_name, &entry))
            .ok_or_else(|| {
                let _ = mcp_write::remove_user_server(&dir, &p.local_name);
                refused_with(
                    CatalogRefusal::FileRefused,
                    format!(
                        "cannot make {} in the data folder; nothing added",
                        hae_core::commands::mcp::CATALOG_KEY
                    ),
                )
            })?,
        added_at: now_ms(),
    };
    if let Err(e) = record_line(&slots.host().data, &dir, &p.local_name, Some(&line)) {
        // Without its provenance line the server could not be removed from the page: undo the add.
        let _ = mcp_write::remove_user_server(&dir, &p.local_name);
        return Err(refused_with(
            CatalogRefusal::FileRefused,
            format!(
                "cannot write {}: {e}",
                provenance_path(&slots.host().data).display()
            ),
        ));
    }
    // T54B: the page's gate is the person, so the add is also their approval of this
    // definition (an `mcp.json` server starts only once approved). Without it the server asks at
    // the next start: the add stands.
    let approved = slots.host().current();
    if let Some(server) = approved.config.mcp.get(&p.local_name) {
        let item = hae_core::TrustContext::new(&approved).user_mcp(&p.local_name, server, &file);
        if let Err(e) = hae_core::TrustStore::user(slots.host().state_dir()).remember(&item) {
            tracing::warn!(error = %e, "catalog_add: the approval was not remembered");
        }
    }
    tracing::info!(
        connection_id = %conn,
        name = %visible(&line.name),
        version = %visible(&line.version),
        local_name = %p.local_name,
        host = %visible(&line.host),
        "catalog_add"
    );
    serde_json::to_value(CatalogAddResult {
        file: file.display().to_string(),
        local_name: p.local_name.clone(),
        entry: pretty(&entry),
    })
    .map_err(internal)
}

/// `catalog/remove`: only a server the provenance file lists **and** whose entry in `mcp.json` is still
/// exactly the one the catalog wrote (`[A20]`, T54-004: the line keeps `entry_hash`, so a forged line or an
/// entry edited since names nothing).
pub async fn remove(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let p: CatalogRemoveParams = serde_json::from_value(params).map_err(bad_params)?;
    let loaded = slots.host().current();
    gate::catalog_remove(loaded.config.mcp_catalog.enabled, &slots.conn_info(conn)?)
        .map_err(refused)?;
    let dir = loaded.user_dir.clone().ok_or_else(|| {
        refused_with(
            CatalogRefusal::FileRefused,
            "there is no config folder (no home directory)".into(),
        )
    })?;
    let data = &slots.host().data;
    let name = visible(&p.local_name);
    let not_ours = || {
        refused_with(
            CatalogRefusal::BadName,
            format!(
                "{name} was not added from the catalog; open it by its name in Settings › Connections and use Remove there"
            ),
        )
    };
    let lines = read_lines(data, &dir);
    let line = lines.get(&p.local_name).ok_or_else(not_ours)?;
    let file = hae_config::mcp_file(&dir);
    let held = user_servers(&dir).and_then(|m| m.get(&p.local_name).cloned());
    let written = held
        .clone()
        .zip(hae_core::commands::mcp::catalog_key(data, false))
        .and_then(|(e, key)| hae_core::commands::mcp::remote_entry_hash(&key, &p.local_name, &e))
        .is_some_and(|h| h == line.entry_hash);
    if !written {
        return Err(not_ours());
    }
    let removed = mcp_write::remove_user_server(&dir, &p.local_name).map_err(file_error)?;
    if let Err(e) = record_line(data, &dir, &p.local_name, None) {
        tracing::warn!(error = %e, "the provenance line of a removed server stays");
    }
    // ST7a: its secrets go with it.
    if !hae_config::secrets::forget(data, &dir, &held.unwrap_or_default()) {
        tracing::warn!("a secret of a removed server stays in the secret folder");
    }
    tracing::info!(connection_id = %conn, local_name = %p.local_name, "catalog_remove");
    serde_json::to_value(CatalogRemoveResult {
        removed,
        file: file.display().to_string(),
    })
    .map_err(internal)
}

// ---- The provenance file ----

/// One server the catalog added.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    name: String,
    version: String,
    remote: u32,
    recipe_hash: String,
    host: String,
    /// `hae_core::commands::mcp::entry_hash` of the entry written (T54-004).
    entry_hash: String,
    added_at: u64,
}

impl Line {
    fn json(&self) -> Value {
        json!({
            "name": self.name, "version": self.version, "remote": self.remote,
            "recipe_hash": self.recipe_hash, "host": self.host, "entry_hash": self.entry_hash,
            "added_at": self.added_at,
        })
    }

    fn parse(v: &Value) -> Option<Line> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        Some(Line {
            name: s("name")?,
            version: s("version")?,
            remote: u32::try_from(v.get("remote")?.as_u64()?).ok()?,
            recipe_hash: s("recipe_hash")?,
            host: s("host")?,
            entry_hash: s("entry_hash")?,
            added_at: v.get("added_at")?.as_u64()?,
        })
    }
}

/// One writer of the provenance file per process; across processes the config folder's lock does.
static PROVENANCE: Mutex<()> = Mutex::new(());

fn provenance_path(data: &Path) -> PathBuf {
    data.join(PROVENANCE_FILE)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The lines of the file, and whether one was dropped because its entry is gone from `mcp.json`. A file that
/// is not plain JSON or too large is an `Err`: a writer must not overwrite it (T54-009). A link or a missing
/// file reads as none.
fn read_unlocked(data: &Path, config_dir: &Path) -> Result<(BTreeMap<String, Line>, bool), String> {
    let mut lines: BTreeMap<String, Line> = hae_core::commands::mcp::provenance_servers(data)?
        .iter()
        .filter_map(|(k, v)| Line::parse(v).map(|l| (k.clone(), l)))
        .collect();
    let before = lines.len();
    if let Some(servers) = user_servers(config_dir) {
        lines.retain(|k, _| servers.contains_key(k));
    }
    let dropped = lines.len() != before;
    Ok((lines, dropped))
}

/// The lines for the page and the checks. One whose entry has left `mcp.json` is dropped from the file
/// too; an unreadable file reads as none and is not written.
fn read_lines(data: &Path, config_dir: &Path) -> BTreeMap<String, Line> {
    match read_unlocked(data, config_dir) {
        Ok((lines, dropped)) => {
            if dropped && let Err(e) = change_lines(data, config_dir, |_| {}) {
                tracing::warn!(error = %e, "the provenance file was not tidied");
            }
            lines
        }
        Err(e) => {
            tracing::warn!(error = %e, "the provenance file is not read");
            BTreeMap::new()
        }
    }
}

/// ST6m: a server removed from Settings no longer has a registry line (a warning when it stays).
pub(crate) fn forget_line(data: &Path, config_dir: &Path, local_name: &str) {
    if let Err(e) = record_line(data, config_dir, local_name, None) {
        tracing::warn!(error = %e, "the provenance line of a removed server stays");
    }
}

/// ST7a: the registry's line follows an entry whose secret the person set or removed in Settings, only
/// when it named the entry held before (`old`): the server is still the one added from the registry.
pub(crate) fn follow_line(
    data: &Path,
    config_dir: &Path,
    local_name: &str,
    old: &Value,
    new: &Value,
) {
    let hash = |entry: &Value| {
        hae_core::commands::mcp::catalog_key(data, false)
            .and_then(|key| hae_core::commands::mcp::remote_entry_hash(&key, local_name, entry))
    };
    let (Some(old), Some(new)) = (hash(old), hash(new)) else {
        return;
    };
    let ours =
        |lines: &BTreeMap<String, Line>| lines.get(local_name).is_some_and(|l| l.entry_hash == old);
    if !ours(&read_lines(data, config_dir)) {
        return;
    }
    if let Err(e) = change_lines(data, config_dir, |lines| {
        if ours(lines)
            && let Some(line) = lines.get_mut(local_name)
        {
            line.entry_hash = new;
        }
    }) {
        tracing::warn!(error = %e, "the provenance line of a changed server stays as it was");
    }
}

/// Sets (`Some`) or removes (`None`) the line of `local_name`.
fn record_line(
    data: &Path,
    config_dir: &Path,
    local_name: &str,
    line: Option<&Line>,
) -> std::io::Result<()> {
    change_lines(data, config_dir, |lines| match line {
        Some(l) => {
            lines.insert(local_name.to_owned(), l.clone());
        }
        None => {
            lines.remove(local_name);
        }
    })
}

/// Reads the lines, lets `change` edit them and writes the file. The read, the change and the rename run
/// under the process's mutex and the config folder's lock (the lock `mcp.json`'s writer takes), so two
/// `hae` processes do not lose each other's line.
fn change_lines(
    data: &Path,
    config_dir: &Path,
    change: impl FnOnce(&mut BTreeMap<String, Line>),
) -> std::io::Result<()> {
    let _guard = PROVENANCE.lock().unwrap_or_else(|e| e.into_inner());
    let _folder = mcp_write::lock(config_dir)?;
    let (mut lines, _) = read_unlocked(data, config_dir)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    change(&mut lines);
    write_unlocked(data, &lines)
}

/// Atomically: a fresh temporary (0600) in the same folder, synced, renamed over the file (a link at
/// the file's path is replaced, never followed).
fn write_unlocked(data: &Path, lines: &BTreeMap<String, Line>) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(data)?;
    let servers: serde_json::Map<String, Value> =
        lines.iter().map(|(k, l)| (k.clone(), l.json())).collect();
    let text = serde_json::to_string_pretty(&json!({ "v": 1, "servers": servers }))?;
    let tmp = data.join(format!(".{PROVENANCE_FILE}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let result = (|| {
        let mut f = options.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        std::fs::rename(&tmp, provenance_path(data))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// `added` of `catalog/get`: the first server the catalog added from the registry name `name`.
fn added(data: &Path, config_dir: Option<&Path>, name: &str) -> Option<CatalogAdded> {
    let lines = read_lines(data, config_dir?);
    lines
        .iter()
        .find(|(_, l)| l.name == name)
        .map(|(k, l)| CatalogAdded {
            local_name: visible(k),
            version: visible(&l.version),
            recipe_hash: l.recipe_hash.clone(),
            added_at_ms: l.added_at,
        })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// T54-009: a provenance write waits for the config folder's lock, the one another `hae` process holds
    /// while it writes `mcp.json` (here a second open file of the same lock).
    #[test]
    fn a_provenance_write_waits_for_the_folder_lock() {
        let dir = tempfile::tempdir().unwrap();
        let (data, config) = (dir.path().join("data"), dir.path().join("config"));
        std::fs::create_dir_all(&config).unwrap();
        let line = Line {
            name: "test.fixture/plain".into(),
            version: "1.0.0".into(),
            remote: 0,
            recipe_hash: "h".into(),
            host: "docs.fixture.test".into(),
            entry_hash: "e".into(),
            added_at: 1,
        };
        let other_process = mcp_write::lock(&config).unwrap();
        let (d, c) = (data.clone(), config.clone());
        let writer = std::thread::spawn(move || record_line(&d, &c, "plain", Some(&line)));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(
            !writer.is_finished(),
            "the provenance write did not wait for the folder lock"
        );
        drop(other_process);
        writer.join().unwrap().unwrap();
        let text = std::fs::read_to_string(provenance_path(&data)).unwrap();
        assert!(text.contains("\"plain\""), "{text}");
    }
}
