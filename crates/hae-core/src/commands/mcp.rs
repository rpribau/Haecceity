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
        args: "[reconnect|enable|disable|login <server>]",
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /mcp [reconnect|enable|disable|login <server>]";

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
         Without a browser here, use \"hae mcp login {shown} --no-browser\" in a terminal."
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
    for manager in crate::run::lock(&ctx.mcp).iter() {
        for (name, status) in manager.statuses() {
            tools.insert(name.clone(), manager.tool_names(&name));
            statuses.insert(name, status);
        }
    }
    let config = &ctx.loaded.config.mcp;
    if config.is_empty() {
        return Reply::plain("no MCP servers configured").with_data(serde_json::json!([]));
    }
    let mut lines = Vec::new();
    let mut data = Vec::new();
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
                hae_config::data_dir().as_deref(), &ctx.loaded.project_root,
                server, project, status,
            ),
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
