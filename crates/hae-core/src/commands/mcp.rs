//! `/mcp`: the MCP servers with status, failure reason and tools; `/mcp reconnect|enable|disable
//! <server>` (MC3). The handler only checks and answers: the engine then applies the action as
//! the reply's follow-up `Op::McpRestart`, the same op a front end's `/mcp` screen sends. Nothing here
//! starts a server the engine has not started: a project server runs only after its approval
//! (`run.rs::start_mcp`), and an action on any other server is refused.
//!
//! The on/off choice is kept per project in `<data_dir>/mcp-state.json`, never in the user's
//! config, and applied over `mcp.<name>.enabled` when the next session starts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hae_config::McpServerConfig;
use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::{McpStatus, Op, visible};

use super::{Builtin, CommandCtx, Reply};

pub(crate) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "mcp",
        summary: "list MCP servers; reconnect, enable, disable or sign in to one",
        group: Group::Extensions,
        args: "[reconnect|enable|disable|login <server> | resources <server> [filter]]",
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str =
    "usage: /mcp [reconnect|enable|disable|login <server> | resources <server> [filter]]";

/// `(server, enabled)` of an action in `args`: `None` for the listing.
fn parse(args: &str) -> Result<Option<(&str, Option<bool>)>, String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    let enabled = match words.first() {
        None => return Ok(None),
        Some(&"list") if words.len() == 1 => return Ok(None),
        Some(&"reconnect") => None,
        Some(&"enable") => Some(true),
        Some(&"disable") => Some(false),
        Some(_) => return Err(USAGE.to_owned()),
    };
    match words.as_slice() {
        [_, server] => Ok(Some((server, enabled))),
        _ => Err(USAGE.to_owned()),
    }
}

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    if let ["login", server] = args.split_whitespace().collect::<Vec<_>>().as_slice() {
        return login(ctx, server);
    }
    let args = args.trim();
    if let Some(rest) = args.strip_prefix("resources ") {
        let rest = rest.trim();
        let (server, filter) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        return resources(ctx, server, filter.trim());
    }
    let Some((server, enabled)) = parse(args)? else {
        return Ok(list(ctx));
    };
    let shown = visible(server);
    if !ctx.loaded.config.mcp.contains_key(server) {
        return Err(format!("no MCP server {shown}"));
    }
    let running = crate::run::lock(&ctx.mcp).iter().any(|m| m.has(server));
    if !running {
        return Err(not_started(ctx, server));
    }
    let text = match enabled {
        None => format!("{shown}: reconnecting"),
        Some(true) => format!("{shown}: enabled (remembered for this project)"),
        Some(false) => format!("{shown}: disabled (remembered for this project)"),
    };
    // The state change is its own op (CMD-P0), the one a `/mcp` screen sends.
    Ok(Reply::plain(text).then(Op::McpRestart {
        server: server.to_owned(),
        enabled,
    }))
}

/// `/mcp resources <server> [filter]` (MP2): what the `@server:` list shows, from the last list the
/// server gave. The data is a [`hae_mcp::resources::Found`] and the server's name.
fn resources(ctx: &CommandCtx, server: &str, filter: &str) -> Result<Reply, String> {
    use hae_mcp::resources::{Found, State};
    let shown = visible(server);
    if !ctx.loaded.config.mcp.contains_key(server) {
        return Err(format!("no MCP server {shown}"));
    }
    let managers = crate::run::lock(&ctx.mcp);
    let Some(manager) = managers.iter().find(|m| m.has(server)) else {
        return Err(not_started(ctx, server));
    };
    if !matches!(
        manager.statuses().get(server),
        Some(McpStatus::Connected { .. })
    ) {
        return Err(format!("{shown}: not connected"));
    }
    let found = (manager.resources(server)).map_or(
        Found {
            state: State::Ready,
            total: 0,
            matches: 0,
            resources: Vec::new(),
        },
        |r| r.look(filter),
    );
    let mut lines: Vec<String> = (found.resources.iter())
        .map(|r| format!("{}  {}", r.name, r.uri))
        .collect();
    if found.matches > lines.len() {
        lines.push(format!(
            "The first {} of {}. Type part of the name to find the rest",
            lines.len(),
            found.matches
        ));
    }
    if lines.is_empty() {
        lines.push(match found.state {
            State::Loading => format!("Asking the server {shown} for its resources…"),
            State::Failed => format!("The server {shown} did not give its list of resources"),
            State::Ready if found.total == 0 => format!("The server {shown} has no resources"),
            State::Ready => format!("The server {shown} has none by that name"),
        });
    }
    let mut data = serde_json::json!(found);
    data["server"] = server.into();
    Ok(Reply::plain(lines.join("\n")).with_data(data))
}

/// `/mcp login <server>` (MC6): the Authenticate action. Only a server this engine runs (a
/// project one only after its approval, with a sign-in of its own); the sign-in goes on in the
/// background and the server reconnects when it succeeds.
fn login(ctx: &CommandCtx, server: &str) -> Result<Reply, String> {
    let shown = visible(server);
    if !ctx.loaded.config.mcp.contains_key(server) {
        return Err(format!("no MCP server {shown}"));
    }
    let managers = crate::run::lock(&ctx.mcp);
    let Some(manager) = managers.iter().find(|m| m.has(server)) else {
        return Err(not_started(ctx, server));
    };
    manager
        .authenticate(server)
        .map_err(|e| visible(&e.to_string()))?;
    Ok(Reply::plain(format!(
        "{shown}: signing in; your browser opens (its address is also shown by /mcp). \
         Without a browser here, sign in from the web page (Settings › Connections › {shown}), or \
         with \"hae mcp login {shown} --no-browser\"."
    )))
}

/// Why an action on a configured server the engine does not run is refused.
pub(crate) fn not_started(ctx: &CommandCtx, server: &str) -> String {
    let shown = visible(server);
    if ctx.loaded.project_mcp_servers.contains(server) {
        format!(
            "{shown}: a project server that is not approved in this session; /mcp does not start it"
        )
    } else {
        format!("{shown}: MCP servers are not started in this session")
    }
}

/// One block per configured server: status (with the reason of a failure), tools, stderr.
fn list(ctx: &CommandCtx) -> Reply {
    let mut statuses = BTreeMap::new();
    let mut tools: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut offered = BTreeMap::new();
    let mut given = BTreeMap::new();
    for manager in crate::run::lock(&ctx.mcp).iter() {
        for (name, status) in manager.statuses() {
            tools.insert(name.clone(), manager.tool_names(&name));
            offered.insert(
                name.clone(),
                crate::mcp_prompt::offered(ctx, manager, &name),
            );
            let resources = (
                manager.resource_count(&name),
                manager.own_resource_tools(&name),
            );
            given.insert(name.clone(), resources);
            statuses.insert(name, status);
        }
    }
    let config = &ctx.loaded.config.mcp;
    if config.is_empty() {
        return Reply::plain("no MCP servers configured").with_data(serde_json::json!([]));
    }
    let mut lines = Vec::new();
    let mut data = Vec::new();
    let data_dir = hae_config::data_dir();
    let added = catalog_lines(data_dir.as_deref());
    let key = data_dir.as_deref().and_then(|d| catalog_key(d, false));
    let written = ctx.loaded.user_dir.as_deref().and_then(user_servers);
    for (name, server) in config {
        let project = ctx.loaded.project_mcp_servers.contains(name);
        let status = statuses.get(name);
        let state = match status {
            Some(McpStatus::Pending) => "pending approval (review it with /trust)".to_owned(),
            Some(McpStatus::Connecting) => "connecting".to_owned(),
            Some(McpStatus::Connected { tool_count }) => format!("connected, {tool_count} tools"),
            Some(McpStatus::Disabled) => "disabled".to_owned(),
            Some(McpStatus::Failed { error, .. }) => format!("failed: {error}"),
            Some(McpStatus::NeedsAuth { error }) => format!("needs sign-in: {error}"),
            None if project => "not started (project server, not approved)".to_owned(),
            None => "not started".to_owned(),
        };
        let kind = match server {
            McpServerConfig::Local { .. } => "local",
            McpServerConfig::Remote { .. } => "remote",
        };
        let origin = if project { ", project" } else { "" };
        lines.push(format!("{} ({kind}{origin}): {state}", visible(name)));
        if matches!(status, Some(McpStatus::NeedsAuth { .. })) {
            lines.push(format!("  Authenticate: /mcp login {}", visible(name)));
        }
        let names = tools.get(name).cloned().unwrap_or_default();
        if !names.is_empty() {
            lines.push(format!("  tools: {}", names.join(", ")));
        }
        // 0.3.2 MP1: its prompts, and why one is not among them.
        let (prompts, left_out) = offered.remove(name).unwrap_or_default();
        let prompts: Vec<String> = (prompts.iter())
            .map(|p| format!("/{name}:{}", p.name))
            .collect();
        if !prompts.is_empty() {
            lines.push(format!("  prompts: {}", prompts.join(", ")));
        }
        for (what, why) in &left_out {
            lines.push(format!("  not offered: {what} ({why})"));
        }
        // MP2: what `@server:` lists, and the tools of its own that stay (`[B20]`).
        let (resources, own) = given.remove(name).unwrap_or_default();
        if resources > 0 {
            lines.push(format!("  resources: {resources}"));
        }
        for tool in own {
            lines.push(format!(
                "  not offered: {tool} (the server has a tool of its own by that name)"
            ));
        }
        let stderr = match status {
            Some(McpStatus::Failed { stderr, .. }) => stderr.clone(),
            _ => Vec::new(),
        };
        for line in &stderr {
            lines.push(format!("  stderr | {line}"));
        }
        let (origin, path) =
            super::config::origin_code(&ctx.loaded, ctx.loaded.layer_of(&format!("mcp.{name}")));
        data.push(serde_json::json!({
            "server": name, "type": kind, "project": project,
            "status": status, "tools": names,
            "origin": origin, "path": path, "auth": auth(
                data_dir.as_deref(), &ctx.loaded.project_root,
                server, project, status,
            ),
            "catalog": if project { None } else { catalog_of(&added, key.as_deref(), name, written.as_ref().and_then(|w| w.get(name))) },
        }));
    }
    Reply::plain(lines.join("\n")).with_data(serde_json::Value::Array(data))
}

/// S1: `needs_sign_in` when the server answered so, `signed_in` for a remote server with a
/// stored sign-in for its current OAuth settings (a project server's own, never yours), else
/// `none`. Never the token.
fn auth(
    data: Option<&Path>,
    root: &Path,
    server: &McpServerConfig,
    project: bool,
    status: Option<&McpStatus>,
) -> &'static str {
    if matches!(status, Some(McpStatus::NeedsAuth { .. })) {
        return "needs_sign_in";
    }
    let McpServerConfig::Remote { url, options, .. } = server else {
        return "none";
    };
    let store = if project {
        hae_mcp::auth::Auth::project(data, root)
    } else {
        hae_mcp::auth::Auth::user(data)
    };
    let resource = hae_mcp::auth::resource_of(url);
    match hae_mcp::auth::load_for(&store, &resource, &options.oauth) {
        Some((_, record)) if !record.needs_login => "signed_in",
        Some(_) => "needs_sign_in",
        None => "none",
    }
}

/// The largest provenance file read (T54-009: a planted multi-gigabyte file is refused, not read whole).
const PROVENANCE_MAX_BYTES: u64 = 64 * 1024;

/// The `servers` of `<data_dir>/mcp-catalog.json`, the provenance file `catalog/add` writes
/// (`hae-host/src/catalog.rs`, its only writer). A missing file, a link or a folder reads as none (the
/// host replaces a link and never follows it). A regular file that is larger than 64 KiB or not plain JSON
/// is an `Err`: the host refuses to write over it.
pub fn provenance_servers(
    data: &Path,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    use std::io::Read;
    let path = data.join("mcp-catalog.json");
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Ok(Default::default());
    }
    let mut text = String::new();
    std::fs::File::open(&path)
        .and_then(|f| f.take(PROVENANCE_MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > PROVENANCE_MAX_BYTES {
        return Err(format!("larger than {PROVENANCE_MAX_BYTES} bytes"));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("not JSON: {e}"))?;
    Ok(v.get("servers")
        .and_then(serde_json::Value::as_object)
        .cloned()
        .unwrap_or_default())
}

/// The servers of the provenance file, shown in `/mcp`; unreadable is none. Read only.
fn catalog_lines(data: Option<&Path>) -> serde_json::Map<String, serde_json::Value> {
    data.and_then(|d| provenance_servers(d).ok())
        .unwrap_or_default()
}

/// T54B: the file under the data folder that holds the key of the provenance lines' entry hashes:
/// 32 random bytes, 0600, a credential place no tool and no command naming it reaches
/// (`permission::credentials`).
pub const CATALOG_KEY: &str = "mcp-catalog.key";

/// The provenance key of data folder `data`; with `create`, made when there is none (the catalog's
/// add). `None` when there is none, or it is not a 32-byte regular file.
pub fn catalog_key(data: &Path, create: bool) -> Option<Vec<u8>> {
    use std::io::{Read, Write};
    let path = data.join(CATALOG_KEY);
    if create && std::fs::symlink_metadata(&path).is_err() {
        std::fs::create_dir_all(data).ok()?;
        let mut key = [0u8; 32];
        // shortcut: unix only, as the release is; use getrandom when Windows is built.
        std::fs::File::open("/dev/urandom")
            .and_then(|mut r| r.read_exact(&mut key))
            .ok()?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // Another writer first: its key is read below.
        if let Ok(mut file) = options.open(&path) {
            file.write_all(&key).and_then(|()| file.sync_all()).ok()?;
        }
    }
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (meta.file_type().is_file() && meta.len() == 32).then_some(())?;
    std::fs::read(&path).ok().filter(|k| k.len() == 32)
}

/// HMAC-SHA256 (RFC 2104) of `message` under a key of 64 bytes at most.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut block = [0u8; 64];
    block[..key.len()].copy_from_slice(key);
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let inner = Sha256::new()
        .chain_update(pad(0x36))
        .chain_update(message)
        .finalize();
    Sha256::new()
        .chain_update(pad(0x5c))
        .chain_update(inner)
        .finalize()
        .into()
}

/// T54-004, T54B: what the provenance line keeps of the remote entry the catalog wrote under
/// `name`: an HMAC, under the data folder's [`catalog_key`], of the name, the address and the
/// header map as `mcp.json` holds them (`{env:}` unexpanded); `None` for anything else. A line
/// then names only an entry that is still exactly that one, and only a writer that read the key
/// can make one: the entry's text, which anyone can read in `mcp.json`, is not enough.
pub fn remote_entry_hash(key: &[u8], name: &str, entry: &serde_json::Value) -> Option<String> {
    (entry.get("type")?.as_str()? == "remote").then_some(())?;
    let headers: BTreeMap<String, String> = match entry.get("headers") {
        None => BTreeMap::new(),
        Some(h) => h
            .as_object()?
            .iter()
            .map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect::<Option<_>>()?,
    };
    let text = serde_json::json!([name, entry.get("url")?.as_str()?, headers]).to_string();
    Some(
        hmac_sha256(key, text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// The `mcp` object of `<config_dir>/mcp.json` as written; `None` when it cannot be read, empty when
/// the file or the key is absent.
pub fn user_servers(config_dir: &Path) -> Option<serde_json::Map<String, serde_json::Value>> {
    let text = match std::fs::read_to_string(hae_config::mcp_file(config_dir)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Default::default()),
        Err(_) => return None,
    };
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    match v.get("mcp") {
        None => Some(Default::default()),
        Some(m) => m.as_object().cloned(),
    }
}

/// MC4: `{name, version}` (the registry's, escaped) when the catalog added `name` and its entry in
/// `mcp.json` (`raw`) is still the one it wrote (`entry_hash`); the web page's Connections row shows it
/// and offers Remove.
fn catalog_of(
    lines: &serde_json::Map<String, serde_json::Value>,
    key: Option<&[u8]>,
    name: &str,
    raw: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    let line = lines.get(name)?;
    if line.get("entry_hash")?.as_str()? != remote_entry_hash(key?, name, raw?)? {
        return None;
    }
    Some(serde_json::json!({
        "name": visible(line.get("name")?.as_str()?),
        "version": visible(line.get("version")?.as_str()?),
    }))
}

/// `<data_dir>/mcp-state.json`: `{ "<project root>": { "<server>": true|false } }`.
pub fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("mcp-state.json")
}

/// The on/off choices remembered for `root`; an unreadable or malformed file is no choice.
pub fn load_state(path: &Path, root: &Path) -> BTreeMap<String, bool> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|all| all.get(root.to_string_lossy().as_ref()).cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Remember `server` on or off for `root` (tmp file + rename; other projects' entries kept).
pub fn save_state(path: &Path, root: &Path, server: &str, on: bool) -> std::io::Result<()> {
    let mut all = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let key = root.to_string_lossy().into_owned();
    let entry = &mut all[key];
    if !entry.is_object() {
        *entry = serde_json::json!({});
    }
    entry[server] = on.into();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all)?)?;
    std::fs::rename(tmp, path)
}

/// Apply the remembered choices of `root` over `mcp.<name>.enabled`.
pub fn apply_state(mcp: &mut BTreeMap<String, McpServerConfig>, path: &Path, root: &Path) {
    for (name, on) in load_state(path, root) {
        if let Some(server) = mcp.get_mut(&name) {
            server.set_enabled(on);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};
    use super::*;

    #[test]
    fn parses_actions() {
        assert_eq!(parse(""), Ok(None));
        assert_eq!(parse("list"), Ok(None));
        assert_eq!(parse("reconnect docs"), Ok(Some(("docs", None))));
        assert_eq!(parse("enable docs"), Ok(Some(("docs", Some(true)))));
        assert_eq!(parse("disable  docs "), Ok(Some(("docs", Some(false)))));
        assert!(parse("disable").is_err());
        assert!(parse("restart docs").is_err());
        assert!(parse("enable a b").is_err());
    }

    #[test]
    fn lists_and_refuses_servers_it_does_not_run() {
        let mut ctx = ctx();
        assert_eq!(reply(&ctx, "/mcp").0, "no MCP servers configured");
        let server: McpServerConfig =
            serde_json::from_value(serde_json::json!({"type": "local", "command": ["x"]})).unwrap();
        ctx.loaded.config.mcp.insert("docs".into(), server.clone());
        ctx.loaded.config.mcp.insert("proj".into(), server);
        ctx.loaded.project_mcp_servers.insert("proj".into());
        assert_eq!(
            reply(&ctx, "/mcp").0,
            "docs (local): not started\nproj (local, project): not started (project server, not approved)"
        );
        assert_eq!(
            reply(&ctx, "/mcp enable proj"),
            (
                "proj: a project server that is not approved in this session; /mcp does not start it"
                    .to_owned(),
                true
            )
        );
        assert!(reply(&ctx, "/mcp reconnect nope").1);
        assert_eq!(reply(&ctx, "/mcp bogus").0, USAGE);
    }

    /// MC4, T54-004: the provenance file names a server only while its entry is the one the catalog
    /// wrote (the line's `entry_hash`: a same-host forgery or an edited entry names nothing); a
    /// local server and a malformed file name nothing; hostile text is escaped.
    #[test]
    fn catalog_provenance_of_a_listed_server() {
        let data = tempfile::tempdir().unwrap();
        let remote = |url: &str| serde_json::json!({"type": "remote", "url": url});
        let key = catalog_key(data.path(), true).unwrap();
        assert_eq!(catalog_key(data.path(), true).unwrap(), key, "made once");
        let hash =
            remote_entry_hash(&key, "weather", &remote("https://MCP.example.org/w")).unwrap();
        // T54B: the plain digest of the entry's text, which anyone can compute, is not it.
        let plain: String = <sha2::Sha256 as sha2::Digest>::digest(
            serde_json::json!(["https://MCP.example.org/w", {}])
                .to_string()
                .as_bytes(),
        )
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
        assert_ne!(hash, plain);
        assert!(catalog_lines(Some(data.path())).is_empty());
        std::fs::write(data.path().join("mcp-catalog.json"), "not json").unwrap();
        assert!(catalog_lines(Some(data.path())).is_empty());
        std::fs::write(
            data.path().join("mcp-catalog.json"),
            serde_json::json!({"v": 1, "servers": {
                "weather": {"name": "org.example/weather", "version": "1.0.0\u{1b}[2J",
                    "remote": 0, "recipe_hash": "h", "host": "mcp.example.org", "added_at": 1,
                    "entry_hash": hash},
                "files": {"name": "org.example/files", "version": "1.0.0",
                    "remote": 0, "recipe_hash": "h", "host": "mcp.example.org", "added_at": 1},
            }})
            .to_string(),
        )
        .unwrap();
        let lines = catalog_lines(Some(data.path()));
        let local = serde_json::json!({"type": "local", "command": ["x"]});
        let k = Some(key.as_slice());
        let shown = catalog_of(
            &lines,
            k,
            "weather",
            Some(&remote("https://MCP.example.org/w")),
        )
        .unwrap();
        assert_eq!(shown["name"], "org.example/weather");
        assert!(!shown["version"].as_str().unwrap().contains('\u{1b}'));
        assert_eq!(
            catalog_of(
                &lines,
                k,
                "weather",
                Some(&remote("https://other.example/w"))
            ),
            None
        );
        // The same host, another path: a forged line for a hand-added entry (T54-004).
        assert_eq!(
            catalog_of(
                &lines,
                k,
                "weather",
                Some(&remote("https://mcp.example.org/other"))
            ),
            None
        );
        assert_eq!(catalog_of(&lines, k, "files", Some(&local)), None);
        assert_eq!(
            catalog_of(
                &lines,
                k,
                "absent",
                Some(&remote("https://mcp.example.org/"))
            ),
            None
        );
        // Another key (a copied file, another machine) or none: the line names nothing.
        let other = [7u8; 32];
        let w = Some(&remote("https://MCP.example.org/w"));
        assert_eq!(catalog_of(&lines, Some(&other), "weather", w), None);
        assert_eq!(catalog_of(&lines, None, "weather", w), None);
    }

    /// RFC 4231 test case 2.
    #[test]
    fn hmac_sha256_matches_rfc_4231() {
        let mac: String = hmac_sha256(b"Jefe", b"what do ya want for nothing?")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            mac,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    /// T54-009: `/mcp` reads the provenance file as the host does: a link, a folder or a file over 64 KiB
    /// names nothing, and a malformed one names nothing.
    #[cfg(unix)]
    #[test]
    fn catalog_provenance_never_follows_a_link_or_reads_a_huge_file() {
        let data = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let line = serde_json::json!({"servers": {"weather": {"name": "x", "version": "1",
            "remote": 0, "recipe_hash": "h", "host": "h", "added_at": 1, "entry_hash": "e"}}});
        let path = data.path().join("mcp-catalog.json");
        let planted = elsewhere.path().join("planted.json");
        std::fs::write(&planted, line.to_string()).unwrap();
        std::os::unix::fs::symlink(&planted, &path).unwrap();
        assert!(catalog_lines(Some(data.path())).is_empty(), "a link");
        std::fs::remove_file(&path).unwrap();
        let pad = " ".repeat(70 * 1024);
        std::fs::write(&path, format!("{}{pad}", line)).unwrap();
        assert!(catalog_lines(Some(data.path())).is_empty(), "70 KiB");
        std::fs::write(&path, line.to_string()).unwrap();
        assert!(catalog_lines(Some(data.path())).contains_key("weather"));
    }

    /// S1: the sign-in state from a planted token file (named as `hae_mcp::auth` names
    /// it); the token itself is never read into the reply.
    #[cfg(unix)]
    #[test]
    fn auth_state_from_a_planted_sign_in() {
        use sha2::{Digest, Sha256};
        let data = tempfile::tempdir().unwrap();
        let root = Path::new("/project");
        let url = "https://mcp.example.com/mcp";
        let server: McpServerConfig =
            serde_json::from_value(serde_json::json!({"type": "remote", "url": url})).unwrap();
        let local: McpServerConfig =
            serde_json::from_value(serde_json::json!({"type": "local", "command": ["x"]})).unwrap();
        let plant = |needs_login: bool| {
            let name: String = Sha256::digest(format!("user\0{url}").as_bytes())
                .iter()
                .take(12)
                .map(|b| format!("{b:02x}"))
                .collect();
            let dir = data.path().join("mcp-auth").join("issuer");
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(format!("{name}.json"));
            let record = serde_json::json!({
                "owner": "user", "resource": url, "issuer": "https://auth", "server": "docs",
                "client_id": "c", "registration": "dynamic", "token_endpoint": "https://auth/t",
                "access_token": "oauth-PLANTED-TOKEN-0123", "needs_login": needs_login,
                "oauth_key": hae_mcp::auth::oauth_key(&Default::default()),
            });
            std::fs::write(&file, record.to_string()).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        };
        let state = |server, project| auth(Some(data.path()), root, server, project, None);
        assert_eq!(state(&server, false), "none");
        plant(false);
        assert_eq!(state(&server, false), "signed_in");
        // A project server never sees your sign-in; a local one has none.
        assert_eq!(state(&server, true), "none");
        assert_eq!(state(&local, false), "none");
        plant(true);
        assert_eq!(state(&server, false), "needs_sign_in");
        let refused = McpStatus::NeedsAuth {
            error: "401".into(),
        };
        assert_eq!(
            auth(None, root, &local, false, Some(&refused)),
            "needs_sign_in"
        );
    }

    #[test]
    fn state_is_per_project_and_survives() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_path(dir.path());
        let (a, b) = (Path::new("/a"), Path::new("/b"));
        assert!(load_state(&path, a).is_empty());
        save_state(&path, a, "docs", false).unwrap();
        save_state(&path, b, "docs", true).unwrap();
        save_state(&path, a, "web", true).unwrap();
        assert_eq!(
            load_state(&path, a),
            BTreeMap::from([("docs".into(), false), ("web".into(), true)])
        );
        assert_eq!(
            load_state(&path, b),
            BTreeMap::from([("docs".into(), true)])
        );
        std::fs::write(&path, "not json").unwrap();
        assert!(load_state(&path, a).is_empty());
    }
}
