//! `/config`: the effective settings that matter, the layers they came from and the loader's
//! warnings. Never a key, a token, a header or env value, or the value of an `{env:}`
//! reference: only whitelisted fields are printed, and the whole reply goes through [`scrub`]
//! (known secret values, URL credentials and queries, `Bearer` tokens) as a second wall.

use std::collections::BTreeSet;
use std::path::Path;

use hae_config::{
    Config, ConfigLayer, ConfigOrigin, DEFAULT_MODEL, Dialect, LoadedConfig, McpServerConfig,
    ProviderConfig, display_path,
};
use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::text::hide_program;
use serde_json::{Value, json};

use super::{Builtin, CommandCtx, Reply};
// Moved to hae-protocol (KC0b) so the knowledge crate calls the same code.
pub use hae_protocol::text::{safe_url, scrub};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "config",
        summary: "show the effective settings, their layers and the config warnings; set <key> <json> saves one to your config",
        group: Group::Config,
        args: "[set <key> <json>]",
        busy: Busy::Wait,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// Shorter values are not redacted by value (they would blank ordinary words); the whitelist
/// still keeps them out.
const MIN_SECRET: usize = 6;

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    match args.split_whitespace().next() {
        None => {}
        Some("set") => return set(ctx, args.trim_start()["set".len()..].trim()),
        Some(_) => return Err(SET_USAGE.to_owned()),
    }
    let c = &ctx.loaded.config;
    let on = |b: bool| if b { "on" } else { "off" };
    let model = model(ctx);
    let mode = mode_name(ctx);
    let agent = if ctx.live.agent.is_empty() {
        c.default_agent.as_deref().unwrap_or("build")
    } else {
        &ctx.live.agent
    };
    let mut lines = vec![
        format!("model        {model} (agent {agent}, mode {mode})"),
        format!(
            "fallback     {}",
            list_or_none(c.fallback_models.iter().cloned())
        ),
        format!(
            "compaction   auto {}, prune {}, reserved tokens {}",
            on(c.compaction.auto),
            on(c.compaction.prune),
            c.compaction
                .reserved_tokens
                .map_or("default".to_owned(), |n| n.to_string())
        ),
        format!(
            "verify       report {}, trace {}, check {}, {} protected, {} deliverables",
            on(c.verify.report),
            on(c.verify.trace),
            if c.verify.command.is_some() {
                "verify.command"
            } else {
                "none"
            },
            c.verify.protected.len(),
            c.verify.deliverables.len()
        ),
        format!(
            "tool output  {} lines, {} bytes",
            c.tool_output.max_lines, c.tool_output.max_bytes
        ),
        format!(
            "extensions   project {}, lsp {}",
            on(c.extensions.project),
            on(c.lsp.enabled)
        ),
        format!(
            "provider     {}, key {}, headers {}",
            safe_url(&c.provider.base_url),
            loaded_key_source(&ctx.loaded, hae_config::DEFAULT_PROVIDER, &c.provider)
                .map_or("not set".to_owned(), |s| format!("set ({s})")),
            list_or_none(c.provider.headers.keys().cloned())
        ),
    ];
    // PV1: every other provider, then the provider and model each agent runs on.
    let providers = providers(ctx);
    for p in providers
        .iter()
        .filter(|p| p.id != hae_config::DEFAULT_PROVIDER)
    {
        lines.push(format!("provider     {}: {}", p.id, p.line()));
    }
    let agent_models = agent_models(ctx);
    lines.push(format!(
        "agent model  {}",
        list_or_none(agent_models.iter().map(|(a, p, m)| format!("{a}: {p} {m}")))
    ));
    for (name, server) in &c.mcp {
        lines.push(format!("mcp          {name}: {}", mcp_line(server)));
    }
    lines.push("layers (lowest precedence first)".to_owned());
    if ctx.loaded.layers.is_empty() {
        lines.push("  none (built-in defaults)".to_owned());
    }
    for layer in &ctx.loaded.layers {
        let path = layer.path.as_deref().map(Path::display);
        lines.push(match path {
            Some(p) => format!("  {:<24} {p}", origin(layer.origin)),
            None => format!("  {}", origin(layer.origin)),
        });
    }
    if ctx.loaded.warnings.is_empty() {
        lines.push("warnings: none".to_owned());
    } else {
        lines.push("warnings".to_owned());
        lines.extend(ctx.loaded.warnings.iter().map(|w| format!("  - {w}")));
    }
    let data = serde_json::json!({
        "model": model,
        "agent": agent,
        "mode": mode,
        "fallback_models": c.fallback_models,
        "provider": {
            "base_url": safe_url(&c.provider.base_url),
            "key": loaded_key_source(&ctx.loaded, hae_config::DEFAULT_PROVIDER, &c.provider)
                .is_some(),
            "header_names": c.provider.headers.keys().collect::<Vec<_>>(),
        },
        "providers": providers.iter().map(|p| serde_json::json!({
            "id": p.id,
            "base_url": p.origin,
            "key_names": p.key_names,
            "key": p.key.is_some(),
        })).collect::<Vec<_>>(),
        "agent_models": agent_models.iter().map(|(a, p, m)| serde_json::json!({
            "agent": a, "provider": p, "model": m,
        })).collect::<Vec<_>>(),
        "mcp": c.mcp.keys().collect::<Vec<_>>(),
        "layers": ctx.loaded.layers.iter().map(|l| serde_json::json!({
            "origin": origin(l.origin),
            "path": l.path.as_ref().map(|p| p.display().to_string()),
            "code": origin_code(&ctx.loaded, Some(l)).0,
        })).collect::<Vec<_>>(),
        "warnings": ctx.loaded.warnings,
        "settings": settings(&ctx.loaded),
        "extensions": extensions(&ctx.loaded),
    });
    let mut data = unsubstitute_json(&data, &ctx.loaded.substitutions);
    let mut secrets = secrets(ctx);
    // UID-W7: the files as they are now (what a new chat starts with), with this chat's value
    // beside a key where the two differ, so a saved value is never shown as stale or as current.
    if let Some(fresh) = ctx.reload.as_ref().and_then(|o| hae_config::load(o).ok()) {
        let rows = unsubstitute_json(&json!(settings(&fresh)), &fresh.substitutions);
        if let Some(chat) = data["settings"].as_array_mut() {
            file_values(chat, rows.as_array().map_or(&[][..], Vec::as_slice));
        }
        secrets.extend(secrets_of(&fresh));
    }
    Ok(Reply::plain(scrub(&lines.join("\n"), &secrets)).with_data(scrub_json(&data, &secrets)))
}

/// One provider as `/config` and `/doctor` show it: never a key, only where it comes from.
pub(super) struct ProviderView {
    pub(super) id: String,
    /// `scheme://host[:port]` of the base URL; empty when none is set.
    pub(super) origin: String,
    /// The key variables it reads (names only).
    pub(super) key_names: Vec<String>,
    /// Where its key comes from (`key_source`), `None` when absent.
    pub(super) key: Option<String>,
    /// It needs no key (local servers): no literal key and no key variable.
    pub(super) keyless: bool,
}

impl ProviderView {
    fn line(&self) -> String {
        let url = if self.origin.is_empty() {
            "base URL not set".to_owned()
        } else {
            self.origin.clone()
        };
        let key = match (&self.key, self.keyless) {
            (Some(source), _) => format!("set ({source})"),
            (None, true) => "not needed".to_owned(),
            (None, false) => format!("not set ({})", self.key_names.join(", ")),
        };
        format!("{url}, key {key}")
    }
}

/// Every provider (built-in and configured), resolved as the engine would.
pub(super) fn providers(ctx: &CommandCtx) -> Vec<ProviderView> {
    let c = &ctx.loaded.config;
    c.provider_ids()
        .into_iter()
        .filter_map(|id| {
            let p = c.provider_config(&id)?;
            Some(ProviderView {
                origin: if p.base_url.is_empty() {
                    String::new()
                } else {
                    origin_of(&safe_url(&p.base_url)).to_owned()
                },
                key: loaded_key_source(&ctx.loaded, &id, &p).map(|k| match k.as_str() {
                    "provider.api_key" if id != hae_config::DEFAULT_PROVIDER => {
                        format!("providers.{id}.api_key")
                    }
                    _ => k,
                }),
                keyless: p.api_key.is_none() && (!p.takes_key() || p.optional_key),
                key_names: p.api_key_env.clone(),
                id,
            })
        })
        .collect()
}

/// `(agent, provider, model)` for every non-hidden agent: its own `model` or the session's.
pub(super) fn agent_models(ctx: &CommandCtx) -> Vec<(String, String, String)> {
    let c = &ctx.loaded.config;
    let session = model(ctx);
    let Ok((agents, _)) = crate::agent::resolve_agents(c) else {
        return Vec::new();
    };
    agents
        .values()
        .filter(|a| !a.hidden)
        .map(|a| {
            let (provider, model) = c.parse_model_ref(a.model.as_deref().unwrap_or(&session));
            (a.name.clone(), provider, model)
        })
        .collect()
}

pub(super) fn model(ctx: &CommandCtx) -> String {
    if ctx.live.model.is_empty() {
        let c = &ctx.loaded.config;
        c.model.clone().unwrap_or_else(|| DEFAULT_MODEL.to_owned())
    } else {
        ctx.live.model.clone()
    }
}

fn mode_name(ctx: &CommandCtx) -> String {
    let mode = *ctx.mode.lock().unwrap_or_else(|e| e.into_inner());
    serde_json::to_value(mode)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn list_or_none(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

fn origin(origin: ConfigOrigin) -> &'static str {
    match origin {
        ConfigOrigin::Global => "global",
        ConfigOrigin::EnvFile => "HAE_CONFIG",
        ConfigOrigin::Project => "project",
        ConfigOrigin::EnvContent => "HAE_CONFIG_CONTENT",
        ConfigOrigin::Cli => "command line",
    }
}

/// Program name (never its arguments), env and header names (never their values).
pub fn mcp_line(server: &McpServerConfig) -> String {
    let (what, names, label, enabled) = match server {
        McpServerConfig::Local {
            command,
            environment,
            enabled,
            ..
        } => (
            // a whole command line written as one string holds its secrets (T109-001)
            format!(
                "local {}",
                (command.first()).map_or("?".to_owned(), |p| hide_program(p))
            ),
            environment.keys(),
            "env",
            *enabled,
        ),
        McpServerConfig::Remote {
            url,
            headers,
            enabled,
            ..
        } => (
            // the origin only: hosted MCP servers often carry a token in the path
            format!("remote {}", origin_of(&safe_url(url))),
            headers.keys(),
            "headers",
            *enabled,
        ),
    };
    let names = list_or_none(names.cloned());
    let off = if enabled { "" } else { ", disabled" };
    format!("{what}, {label} {names}{off}")
}

/// Where the API key comes from, in [`hae_provider::ApiKey::resolve`]'s order; never the
/// key itself. `None` when no source has a non-empty value.
pub(super) fn key_source(provider: &ProviderConfig, root: &Path) -> Option<String> {
    if provider.api_key.as_deref().is_some_and(|k| !k.is_empty()) {
        return Some("provider.api_key".to_owned());
    }
    if let Some(name) = (provider.api_key_env.iter())
        .find(|n| !provider.page_address && std::env::var(n).is_ok_and(|v| !v.is_empty()))
    {
        return Some(name.clone());
    }
    let file = provider.env_file.as_ref()?;
    // An empty env map: only the env file can answer.
    hae_provider::ApiKey::resolve(provider, &Default::default(), root)
        .ok()
        .map(|_| file.display().to_string())
}

/// [`key_source`], then (FR5) the key file: `key file, saved <date>` when the stored key of
/// `id` is the one `hae_provider::ApiKey::resolve_with` would use (bound to this `base_url`'s
/// origin, which is `https` or this machine). Never the key.
pub(super) fn loaded_key_source(
    loaded: &hae_config::LoadedConfig,
    id: &str,
    provider: &ProviderConfig,
) -> Option<String> {
    key_source(provider, &loaded.project_root).or_else(|| {
        let (host, saved) = loaded.stored_keys.get(id)?;
        let origin = hae_config::keys::origin(&provider.base_url)?;
        (provider.takes_key()
            && !provider.foreign_base_url
            && *host == origin
            && hae_config::keys::secure(&origin))
        .then(|| format!("key file, saved {}", hae_config::keys::date(*saved)))
    })
}

/// Every value that must never reach a reply: the key (from any source), the values of the
/// hidden and key variables and of every name a project `{env:}` reads, header values, MCP and
/// LSP env values. Longest first, so a secret that contains another is replaced whole.
pub(super) fn secrets(ctx: &CommandCtx) -> Vec<String> {
    secrets_of(&ctx.loaded)
}

/// T118-003: the secrets written in a provider's address, by a remote server's address rule
/// (user info, secret-named parameters).
pub(crate) fn address_secrets(url: &str) -> impl Iterator<Item = String> {
    let entry = serde_json::json!({"type": "remote", "url": url});
    (hae_config::mcp_write::literal_secret_values(&entry).into_iter()).map(|(_, v)| v)
}

/// [`secrets`] of a loaded config, for `hae mcp` (MC4) outside a session.
pub fn secrets_of(loaded: &hae_config::LoadedConfig) -> Vec<String> {
    let c = &loaded.config;
    let ctx_root = &loaded.project_root;
    let mut names: BTreeSet<String> = hae_tools::hidden_from_children().into_iter().collect();
    names.extend(loaded.key_names.iter().cloned());
    names.extend(c.provider.api_key_env.iter().cloned());
    names.extend(c.provider_key_names());
    names.extend(loaded.project_env_reads.values().flatten().cloned());
    let mut out: Vec<String> = names.iter().filter_map(|n| std::env::var(n).ok()).collect();
    out.extend(c.provider.api_key.clone());
    out.extend(c.provider.headers.values().cloned());
    out.extend(address_secrets(c.provider.base_url.as_str()));
    // FR5: every stored key, used or not (the loader records them as `{keys.json:<id>}`), and
    // (ST7a) every secret typed in the page, wherever a file refers to it.
    out.extend(
        (loaded.substitutions.iter())
            .filter(|(_, placeholder)| {
                placeholder.starts_with(hae_config::keys::MARK)
                    || hae_config::secrets::holds_reference(placeholder)
            })
            .map(|(value, _)| value.clone()),
    );
    if let Ok(key) = hae_provider::ApiKey::resolve(&c.provider, &Default::default(), ctx_root) {
        out.push(key.expose().to_owned());
    }
    for id in c.provider_ids() {
        if let Some(p) = c.provider_config(&id) {
            out.extend(p.api_key.clone());
            out.extend(p.headers.values().cloned());
            out.extend(address_secrets(p.base_url.as_str()));
        }
    }
    for server in c.mcp.values() {
        match server {
            McpServerConfig::Local { environment, .. } => out.extend(environment.values().cloned()),
            McpServerConfig::Remote { headers, .. } => out.extend(headers.values().cloned()),
        }
        // T91-005: a program's secret argument, a URL's user info or secret parameter.
        let entry = hae_config::mcp_write::server_entry(server);
        out.extend(
            (hae_config::mcp_write::literal_secret_values(&entry).into_iter()).map(|(_, v)| v),
        );
    }
    for server in c.lsp.servers.values() {
        out.extend(server.env.values().cloned());
    }
    for forge in c.forge.values() {
        out.extend(hae_forge::auth::pat(Some(forge)));
    }
    out.retain(|s| s.trim().len() >= MIN_SECRET);
    out.sort_by_key(|s| std::cmp::Reverse(s.len()));
    out.dedup();
    out
}

/// CH2 (CHATS-IN-ONTOLOGY.md §9.1, `[A21]`): the stored forge and MCP sign-in tokens under
/// `data_dir` (`forge-auth/<host>/<login>.json`, `mcp-auth/<issuer>/<file>.json`): their access
/// and refresh tokens and client secrets, so a token pasted into a chat is hidden in what the
/// knowledge core stores. Only private regular files are read (the stores' own rule); nothing
/// read here is logged.
pub fn sign_in_secrets(data_dir: &std::path::Path) -> Vec<String> {
    const FIELDS: [&str; 3] = ["access_token", "refresh_token", "client_secret"];
    let mut out = Vec::new();
    for dir in [hae_forge::auth::AUTH_DIR, hae_mcp::auth::AUTH_DIR] {
        let Ok(hosts) = std::fs::read_dir(data_dir.join(dir)) else {
            continue;
        };
        for host in hosts.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            let Ok(files) = std::fs::read_dir(&host) else {
                continue;
            };
            for file in files.flatten().map(|e| e.path()) {
                let private = std::fs::symlink_metadata(&file).is_ok_and(|m| {
                    #[cfg(unix)]
                    let closed =
                        std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o077 == 0;
                    #[cfg(not(unix))]
                    let closed = true;
                    m.file_type().is_file() && m.len() <= 64 * 1024 && closed
                });
                let Some(v) = private
                    .then(|| std::fs::read(&file).ok())
                    .flatten()
                    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                else {
                    continue;
                };
                out.extend(
                    (FIELDS.iter())
                        .filter_map(|f| v[f].as_str())
                        .filter(|t| t.trim().len() >= MIN_SECRET)
                        .map(str::to_owned),
                );
            }
        }
    }
    out
}

const SET_USAGE: &str = "usage: /config [set <key> <json>]";

/// What `/config set` checks a value of an allowed key against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    /// A `provider/model` reference to a model that exists (see [`check_model`]).
    Model,
    /// A list of them.
    Models,
    /// Starred model ids: at most 64 well-formed ids (UIB1). Only the pickers' order reads them,
    /// so a model the table lacks (a provider gone for now) may stay starred.
    Favorites,
    /// A model, or `null` for the session's.
    ModelOrNull,
    /// An agent a session can start in.
    Agent,
    /// `manual`, `accept-edits`, `plan`, `auto`: never `yolo`.
    Mode,
    /// `turn_end` or `off`.
    TierMode,
    Bool,
}

/// S2: the only keys `/config set` writes (UI-DESIGN-2.md §5.3.5), each with its check. A closed
/// match on the whole key: no prefix, pattern or section. Nothing here can loosen a permission,
/// start project code, add a server, hook or plugin, or send a key or the turn anywhere new but
/// the knowledge tier's model, which is checked like `model`. `web.enabled` and
/// `web.index.record` join it when the web engine has them.
fn allowed(key: &str) -> Option<Check> {
    Some(match key {
        "model" => Check::Model,
        "fallback_models" => Check::Models,
        "ui.favorite_models" => Check::Favorites,
        "default_agent" => Check::Agent,
        "tui.permission_mode" => Check::Mode,
        "knowledge.model.mode" => Check::TierMode,
        "knowledge.model.model" => Check::ModelOrNull,
        "knowledge.enabled" | "compaction.auto" | "learn.ledger" | "lsp.enabled"
        | "verify.remind" => Check::Bool,
        _ => return None,
    })
}

/// `/config set <key> <json>` (S2): writes one allowed key to your own config file, never a
/// project file. Only a person can: the engine must have a person at its front end
/// (`CommandCtx::config_write`) and `hae serve` lets only a paired, interactive browser
/// send it (`hae_host::gate::config_write`). Applies to new chats.
fn set(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    if !ctx.config_write {
        return Err(
            "/config set changes your settings, so only a person can use it: in the \
                    terminal or on the web page (not hae run, an editor or a model)"
                .to_owned(),
        );
    }
    let (key, json) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let json = json.trim();
    if key.is_empty() || json.is_empty() {
        return Err(SET_USAGE.to_owned());
    }
    let dir = ctx
        .loaded
        .user_dir
        .as_deref()
        .ok_or("there is no config folder to write to (no home directory)")?;
    let path = hae_config::write::user_file(dir);
    let shown = display_path(&path, &ctx.loaded.project_root);
    let Some(check) = allowed(key) else {
        return Err(format!(
            "{} cannot be set from here; look for it in the web page (hae serve --open), Settings, or see https://github.com/rpribau/Haecceity/blob/main/docs/WEB-UI.md",
            hae_protocol::visible(key)
        ));
    };
    let value: Value =
        serde_json::from_str(json).map_err(|_| format!("{key}: {json:?} is not a JSON value"))?;
    // T67-001 `[A2]`: before the kind, so every key answers the same; `set_key` refuses it too.
    if hae_config::write::names_a_reference(&value) {
        return Err(hae_config::write::WriteError::Reference(key.to_owned()).to_string());
    }
    check_value(ctx, key, check, &value)?;
    let old = SCALARS
        .iter()
        .find(|(k, _)| *k == key)
        .map_or(Value::Null, |(_, get)| {
            get(&ctx.loaded.config, &ctx.loaded.project_root)
        });
    let segments: Vec<&str> = key.split('.').collect();
    hae_config::write::set_key(&path, &segments, &value).map_err(|e| e.to_string())?;
    let mut text = format!(
        "{key}: {old} → {value}\nsaved to {shown}. New chats use it; this chat keeps its \
         settings (in the terminal, the next time hae starts)."
    );
    // A layer above your own file still wins.
    if let Some(layer) = ctx.loaded.layer_of(key)
        && !matches!(layer.origin, ConfigOrigin::Global)
    {
        let (code, file) = origin_code(&ctx.loaded, Some(layer));
        text.push_str(&format!(
            "\nnote: {} also sets {key} and wins over your own choice.",
            file.unwrap_or_else(|| code.to_owned())
        ));
    }
    let data = json!({
        "key": key, "old": old, "new": value, "path": shown, "applies": "new_chats",
    });
    let secrets = secrets(ctx);
    Ok(Reply::plain(scrub(&text, &secrets)).with_data(scrub_json(&data, &secrets)))
}

fn check_value(ctx: &CommandCtx, key: &str, check: Check, value: &Value) -> Result<(), String> {
    let c = &ctx.loaded.config;
    let want = |what: &str| Err(format!("{key} takes {what}"));
    match (check, value) {
        (Check::Bool, Value::Bool(_)) => Ok(()),
        (Check::Bool, _) => want("true or false"),
        (Check::Mode, Value::String(m)) if m == "yolo" => Err(
            "tui.permission_mode cannot be yolo: yolo is only reachable with hae --yolo".to_owned(),
        ),
        (Check::Mode, Value::String(m))
            if matches!(m.as_str(), "manual" | "accept-edits" | "plan" | "auto") =>
        {
            Ok(())
        }
        (Check::Mode, _) => want("\"manual\", \"accept-edits\", \"plan\" or \"auto\""),
        (Check::TierMode, Value::String(m)) if m == "turn_end" || m == "off" => Ok(()),
        (Check::TierMode, _) => want("\"turn_end\" or \"off\""),
        // `null` is the built-in value (the default model, agent `build`): an Undo may send it.
        (Check::Model | Check::ModelOrNull | Check::Agent, Value::Null) => Ok(()),
        (Check::Model | Check::ModelOrNull, Value::String(m)) => check_model(c, m),
        (Check::Model, _) => want("a model id (a string)"),
        (Check::ModelOrNull, _) => want("a model id or null"),
        (Check::Models, Value::Array(items)) if items.len() <= 8 => {
            for item in items {
                match item {
                    Value::String(m) => check_model(c, m)?,
                    _ => return want("a list of model ids"),
                }
            }
            Ok(())
        }
        (Check::Models, _) => want("a list of at most 8 model ids"),
        (Check::Favorites, Value::Array(items)) if items.len() <= 64 => {
            for item in items {
                let Value::String(m) = item else {
                    return want("a list of model ids");
                };
                well_formed(m)?;
            }
            Ok(())
        }
        (Check::Favorites, _) => want("a list of at most 64 model ids"),
        (Check::Agent, Value::String(name)) => {
            let (agents, _) = crate::agent::resolve_agents(c).map_err(|e| e.to_string())?;
            match agents.get(name) {
                Some(a) if a.mode != hae_config::AgentMode::Subagent && !a.hidden => Ok(()),
                _ => Err(format!(
                    "no agent {} to start in (/agents lists them)",
                    hae_protocol::visible(name)
                )),
            }
        }
        (Check::Agent, _) => want("an agent name"),
    }
}

/// ST-A (SETTINGS-UI-AUDIT.md §4.0, SETTINGS-UI.md §9.1): a well-formed model reference of a
/// provider that exists. Any id that provider offers is taken; one with no measured profile runs
/// on general settings, so nothing asks the person to name it in a file first.
fn check_model(c: &Config, reference: &str) -> Result<(), String> {
    well_formed(reference)?;
    let (provider, _) = c.parse_model_ref(reference);
    if c.provider_config(&provider).is_none() {
        return Err(format!(
            "no model {}: there is no provider {}; choose one the model picker lists",
            hae_protocol::visible(reference),
            hae_protocol::visible(&provider)
        ));
    }
    Ok(())
}

/// A model id's shape: 1 to 200 characters, no control character or space.
fn well_formed(reference: &str) -> Result<(), String> {
    if reference.is_empty()
        || reference.len() > 200
        || reference
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(format!(
            "{} is not a model id",
            hae_protocol::visible(reference)
        ));
    }
    Ok(())
}

/// S1: keys of `Config` that are not `settings` rows, with why. Every other key is one
/// (`every_config_key_is_a_row_or_not_shown` walks the schema), so a new key cannot reach the
/// page unclassified. `*` stands for an entry id.
#[cfg(test)]
pub(super) const NOT_SHOWN: &[(&str, &str)] = &[
    ("version", "the schema version a file declares"),
    (
        "permission",
        "in /permissions data, each rule with its origin and path",
    ),
    ("agent.*.permission", "in /permissions data"),
    ("tui.theme", "the terminal's"),
    ("tui.ascii", "the terminal's"),
    ("tui.motion", "the terminal's"),
    ("tui.screen_reader", "the terminal's"),
    ("tui.show_thinking", "the terminal's"),
    ("tui.keybinds", "the terminal's"),
    ("tui.mouse", "the terminal's"),
    (
        "team",
        "the team layer's settings (TK0 landed them; rows come with /team, TK6)",
    ),
    (
        "forge",
        "forges by host (TK0 landed them; rows come with /team, TK6)",
    ),
    (
        "web",
        "the web engine's settings (/web shows its state; the web UI's Web section their keys)",
    ),
    (
        "mcp_catalog",
        "the catalog of Add a server (0.3.1; rows come with Connections)",
    ),
    (
        "isolation",
        "the isolation of the commands the agent runs (SANDBOX-CHILDREN.md §4.5; your own file only)",
    ),
];

/// Keys a project layer cannot set or may only make stricter (`load.rs`, ARCHITECTURE.md §6
/// "the project rule"); a key matches an entry or anything under it.
const PROJECT_RESTRICTED: &[&str] = &[
    "web",
    "provider",
    "providers",
    "default_agent",
    "tui",
    "ui",
    "extensions",
    "lsp.enabled",
    "knowledge",
    "team",
    "forge",
    "mcp_catalog",
    "subagents",
    "terminal",
    "folders",
    "update",
    "verify.trace",
    "verify.report",
    "verify.remind",
    "verify.strict",
    "verify.ignore",
    "verify.protected",
    "verify.deliverables",
];

type Get = fn(&Config, &Path) -> Value;

/// The scalar rows, in the page's order. Values are written per key: names of headers and
/// settings, never their values; a provider key as [`key_state`].
const SCALARS: &[(&str, Get)] = &[
    ("model", |c, _| json!(c.model)),
    ("fallback_models", |c, _| json!(c.fallback_models)),
    ("ui.favorite_models", |c, _| json!(c.ui.favorite_models)),
    ("default_agent", |c, _| json!(c.default_agent)),
    ("instructions", |c, _| json!(c.instructions)),
    ("provider.dialect", |c, _| {
        json!(dialect(c.provider.dialect))
    }),
    ("provider.base_url", |c, _| {
        json!(safe_url(&c.provider.base_url))
    }),
    ("provider.api_key", |c, root| {
        key_state(&c.provider, root, "provider.api_key")
    }),
    ("provider.api_key_env", |c, _| json!(c.provider.api_key_env)),
    ("provider.env_file", |c, _| json!(c.provider.env_file)),
    ("provider.headers", |c, _| {
        json!(c.provider.headers.keys().collect::<Vec<_>>())
    }),
    ("provider.connect_timeout_ms", |c, _| {
        json!(c.provider.connect_timeout_ms)
    }),
    ("provider.first_byte_timeout_ms", |c, _| {
        json!(c.provider.first_byte_timeout_ms)
    }),
    ("provider.stream_idle_timeout_ms", |c, _| {
        json!(c.provider.stream_idle_timeout_ms)
    }),
    ("provider.max_retries", |c, _| json!(c.provider.max_retries)),
    ("provider.requests_per_minute", |c, _| {
        json!(c.provider.requests_per_minute)
    }),
    ("provider.settings", |c, _| {
        json!(c.provider.settings.keys().collect::<Vec<_>>())
    }),
    ("compaction.auto", |c, _| json!(c.compaction.auto)),
    ("compaction.prune", |c, _| json!(c.compaction.prune)),
    ("compaction.reserved_tokens", |c, _| {
        json!(c.compaction.reserved_tokens)
    }),
    ("tool_output.max_lines", |c, _| {
        json!(c.tool_output.max_lines)
    }),
    ("tool_output.max_bytes", |c, _| {
        json!(c.tool_output.max_bytes)
    }),
    ("tui.permission_mode", |c, _| {
        json!(c.tui.permission_mode.map(|m| m.as_str()))
    }),
    ("learn.ledger", |c, _| json!(c.learn.ledger)),
    ("extensions.project", |c, _| json!(c.extensions.project)),
    ("terminal.enabled", |c, _| json!(c.terminal.enabled)),
    ("folders.browse", |c, _| json!(c.folders.browse)),
    ("update.check", |c, _| json!(c.update.check)),
    ("skills.paths", |c, _| json!(c.skills.paths)),
    ("plugins.paths", |c, _| json!(c.plugins.paths)),
    ("plugins.disabled", |c, _| json!(c.plugins.disabled)),
    ("lsp.enabled", |c, _| json!(c.lsp.enabled)),
    ("lsp.wait_ms", |c, _| json!(c.lsp.wait_ms)),
    ("verify.trace", |c, _| json!(c.verify.trace)),
    ("verify.ignore", |c, _| json!(c.verify.ignore)),
    ("verify.report", |c, _| json!(c.verify.report)),
    ("verify.protected", |c, _| json!(c.verify.protected)),
    ("verify.deliverables", |c, _| json!(c.verify.deliverables)),
    ("verify.command", |c, _| json!(c.verify.command)),
    ("verify.timeout_ms", |c, _| json!(c.verify.timeout_ms)),
    ("verify.remind", |c, _| json!(c.verify.remind)),
    ("verify.strict", |c, _| json!(c.verify.strict)),
    ("knowledge.enabled", |c, _| json!(c.knowledge.enabled)),
    ("knowledge.map_tokens", |c, _| json!(c.knowledge.map_tokens)),
    ("knowledge.tool_max_chars", |c, _| {
        json!(c.knowledge.tool_max_chars)
    }),
    ("knowledge.languages", |c, _| json!(c.knowledge.languages)),
    ("knowledge.hint", |c, _| json!(c.knowledge.hint)),
    ("knowledge.retrieve_tokens", |c, _| {
        json!(c.knowledge.retrieve_tokens)
    }),
    ("knowledge.exclude", |c, _| json!(c.knowledge.exclude)),
    ("knowledge.git", |c, _| json!(c.knowledge.git)),
    ("knowledge.max_files", |c, _| json!(c.knowledge.max_files)),
    ("knowledge.max_file_bytes", |c, _| {
        json!(c.knowledge.max_file_bytes)
    }),
    ("knowledge.max_nodes", |c, _| json!(c.knowledge.max_nodes)),
    // CH5: `knowledge.chats` (CHATS-IN-ONTOLOGY.md §10.3), edited in the file.
    ("knowledge.chats.enabled", |c, _| {
        json!(c.knowledge.chats.enabled)
    }),
    ("knowledge.chats.turn_chars", |c, _| {
        json!(c.knowledge.chats.turn_chars)
    }),
    ("knowledge.chats.long_chats", |c, _| {
        json!(c.knowledge.chats.long_chats)
    }),
    ("knowledge.chats.retrieve", |c, _| {
        json!(c.knowledge.chats.retrieve)
    }),
    ("knowledge.chats.retain_days", |c, _| {
        json!(c.knowledge.chats.retain_days)
    }),
    ("knowledge.model.mode", |c, _| json!(c.knowledge.model.mode)),
    ("knowledge.model.model", |c, _| {
        json!(c.knowledge.model.model)
    }),
    ("knowledge.model.max_tokens_per_turn", |c, _| {
        json!(c.knowledge.model.max_tokens_per_turn)
    }),
    ("knowledge.model.max_tokens_per_session", |c, _| {
        json!(c.knowledge.model.max_tokens_per_session)
    }),
    // ST0 (SETTINGS-UI.md §9.4, SUB-SA0): the subagents' settings, edited in the file.
    ("subagents.explore", |c, _| {
        json!(match c.subagents.explore {
            hae_config::Offer::Auto => "auto",
            hae_config::Offer::On => "on",
            hae_config::Offer::Off => "off",
        })
    }),
    ("subagents.parallel", |c, _| json!(c.subagents.parallel)),
    ("subagents.parallel_by_provider", |c, _| {
        json!(c.subagents.parallel_by_provider)
    }),
    ("subagents.batch", |c, _| json!(c.subagents.batch)),
    ("subagents.per_turn", |c, _| json!(c.subagents.per_turn)),
    ("subagents.tokens_per_turn", |c, _| {
        json!(c.subagents.tokens_per_turn)
    }),
    ("subagents.seconds", |c, _| json!(c.subagents.seconds)),
    ("subagents.result_bytes", |c, _| {
        json!(c.subagents.result_bytes)
    }),
];

/// Every `settings` row (docs/design/notes/S1.md): the scalars, then one row per entry of each
/// map. Map entries carry the schema's field names; a field that can hold a secret carries
/// names (headers, env) or whether it is set (prompts, templates), never its text.
fn settings(loaded: &LoadedConfig) -> Vec<Value> {
    let (c, root) = (&loaded.config, loaded.project_root.as_path());
    let defaults = Config::default();
    let mut rows = Vec::new();
    let mut row = |key: String, value: Value, default: Value| {
        let (origin, path) = origin_code(loaded, loaded.layer_of(&key));
        let restricted = PROJECT_RESTRICTED
            .iter()
            .any(|p| key == *p || key.starts_with(&format!("{p}.")));
        rows.push(json!({
            "key": key, "value": value, "default": default, "origin": origin, "path": path,
            "project_restricted": restricted,
        }));
    };
    for (key, get) in SCALARS {
        let mut value = get(c, root);
        if *key == "provider.api_key" {
            stored_key_state(
                &mut value,
                loaded,
                hae_config::DEFAULT_PROVIDER,
                &c.provider,
            );
        }
        row((*key).to_owned(), value, get(&defaults, root));
    }
    for id in c.provider_ids() {
        if let Some(p) = c.provider_config(&id) {
            let default = defaults.provider_config(&id);
            let default = default.map_or(Value::Null, |d| provider_value(&id, &d, root));
            let mut value = provider_value(&id, &p, root);
            stored_key_state(&mut value["api_key"], loaded, &id, &p);
            row(format!("providers.{id}"), value, default);
        }
    }
    for (id, m) in &c.models {
        let value = json!({
            "context_window": m.context_window, "max_output_tokens": m.max_output_tokens,
            "temperature": m.temperature, "top_p": m.top_p, "top_k": m.top_k,
            "enable_thinking": m.enable_thinking, "reasoning_budget": m.reasoning_budget,
            "parallel_tool_calls": m.parallel_tool_calls,
            "preserve_reasoning_in_history": m.preserve_reasoning_in_history,
            "options": m.options.keys().collect::<Vec<_>>(),
            "prompt_addendum": m.prompt_addendum.is_some(),
            "reasoning": m.reasoning, "think_tags": m.think_tags,
            "images": m.images,
        });
        row(format!("models.{id}"), value, Value::Null);
    }
    for (name, a) in &c.agent {
        let mode = match a.mode {
            hae_config::AgentMode::Primary => "primary",
            hae_config::AgentMode::Subagent => "subagent",
            hae_config::AgentMode::All => "all",
        };
        let value = json!({
            "description": a.description, "mode": mode, "model": a.model,
            "prompt": a.prompt.is_some(), "temperature": a.temperature, "top_p": a.top_p,
            "steps": a.steps, "enable_thinking": a.enable_thinking,
            "parallel_tool_calls": a.parallel_tool_calls, "hidden": a.hidden, "disable": a.disable,
            "instructions": a.instructions,
        });
        row(format!("agent.{name}"), value, Value::Null);
    }
    for (name, command) in &c.command {
        let value = json!({
            "description": command.description, "agent": command.agent, "model": command.model,
            "template": !command.template.is_empty(),
        });
        row(format!("command.{name}"), value, Value::Null);
    }
    for (name, server) in &c.mcp {
        row(format!("mcp.{name}"), mcp_value(server), Value::Null);
    }
    for (id, server) in &c.lsp.servers {
        let value = json!({
            "enabled": server.enabled,
            "command": server.command.as_ref().and_then(|c| c.first()),
            "extensions": server.extensions,
            "env": server.env.keys().collect::<Vec<_>>(),
            "initialization": server.initialization.is_some(),
        });
        row(format!("lsp.servers.{id}"), value, Value::Null);
    }
    for (id, hook) in &c.hooks {
        let value = json!({
            "event": hook.event.as_str(), "command": hook.command, "tools": hook.tools,
            "timeout_ms": hook.timeout_ms, "enabled": hook.enabled,
        });
        row(format!("hooks.{id}"), value, Value::Null);
    }
    rows
}

/// An MCP server's row: the program (never its arguments) or the URL's origin (hosted servers
/// carry tokens in the path), env and header names.
fn mcp_value(server: &McpServerConfig) -> Value {
    let o = server.options();
    let mut value = json!({
        "enabled": server.enabled(), "timeout_ms": server.timeout_ms(),
        "startup_timeout_ms": o.startup_timeout_ms, "tool_timeout_ms": o.tool_timeout_ms,
        "max_output_chars": o.max_output_chars, "required": o.required,
        "include": o.include, "exclude": o.exclude, "prompts": o.prompts, "resources": o.resources,
        "oauth": {
            "client_id": o.oauth.client_id.is_some(),
            "client_metadata_url": o.oauth.client_metadata_url.is_some(),
            "callback_port": o.oauth.callback_port, "scope": o.oauth.scope,
        },
    });
    match server {
        McpServerConfig::Local {
            command,
            cwd,
            environment,
            ..
        } => {
            value["type"] = json!("local");
            value["command"] = json!(command.first().map(|p| hide_program(p)));
            value["cwd"] = json!(cwd);
            value["environment"] = json!(environment.keys().collect::<Vec<_>>());
        }
        McpServerConfig::Remote { url, headers, .. } => {
            value["type"] = json!("remote");
            value["url"] = json!(origin_of(&safe_url(url)));
            value["headers"] = json!(headers.keys().collect::<Vec<_>>());
        }
    }
    value
}

/// A provider's row, with the field names of `providers.<id>`.
fn provider_value(id: &str, p: &ProviderConfig, root: &Path) -> Value {
    let literal = if id == hae_config::DEFAULT_PROVIDER {
        "provider.api_key".to_owned()
    } else {
        format!("providers.{id}.api_key")
    };
    json!({
        "dialect": dialect(p.dialect),
        "base_url": safe_url(&p.base_url),
        "api_key": key_state(p, root, &literal),
        "api_key_env": p.api_key_env,
        "headers": p.headers.keys().collect::<Vec<_>>(),
        "connect_timeout_ms": p.connect_timeout_ms,
        "first_byte_timeout_ms": p.first_byte_timeout_ms,
        "stream_idle_timeout_ms": p.stream_idle_timeout_ms,
        "requests_per_minute": p.requests_per_minute,
        "settings": p.settings.keys().collect::<Vec<_>>(),
    })
}

/// `{set, variable}`: where the key comes from ([`key_source`]; `literal` names a key written in
/// the config), or the first variable it would read; never the key.
/// FR2 (left by FR5): a `{set: false}` key state becomes `{set: true, variable: "key file, saved
/// <date>"}` when the key file's entry is the key that would be used ([`loaded_key_source`]).
fn stored_key_state(state: &mut Value, loaded: &LoadedConfig, id: &str, p: &ProviderConfig) {
    if state["set"] == json!(false)
        && let Some(source) = loaded_key_source(loaded, id, p)
    {
        *state = json!({"set": true, "variable": source});
    }
}

fn key_state(p: &ProviderConfig, root: &Path, literal: &str) -> Value {
    match key_source(p, root) {
        Some(source) if source == "provider.api_key" => json!({"set": true, "variable": literal}),
        Some(source) => json!({"set": true, "variable": source}),
        None => json!({"set": false, "variable": p.api_key_env.first()}),
    }
}

fn dialect(d: Dialect) -> &'static str {
    match d {
        Dialect::OpenaiChat => "openai_chat",
        Dialect::AnthropicMessages => "anthropic_messages",
        Dialect::ClaudeCode => "claude_code",
    }
}

/// Hooks, LSP servers and plugins as the loader saw them, with their trust state.
fn extensions(loaded: &LoadedConfig) -> Vec<Value> {
    loaded
        .sources
        .iter()
        .filter(|s| matches!(s.kind, "hook" | "lsp" | "plugin"))
        .map(|s| {
            let layer = ConfigLayer {
                origin: s.origin,
                path: s.path.clone(),
            };
            let (origin, path) = origin_code(loaded, Some(&layer));
            json!({
                "kind": s.kind, "name": s.name, "origin": origin, "path": path,
                "status": s.status, "plugin": s.plugin,
            })
        })
        .collect()
}

/// The page's origin word for a layer (`None`: the built-in value) and its file as shown.
pub(super) fn origin_code(
    loaded: &LoadedConfig,
    layer: Option<&ConfigLayer>,
) -> (&'static str, Option<String>) {
    let Some(layer) = layer else {
        return ("default", None);
    };
    let root = &loaded.project_root;
    let path = layer.path.as_deref();
    let is = |test: &dyn Fn(&Path) -> bool| path.is_some_and(test);
    let code = match layer.origin {
        _ if is(&|p| {
            loaded
                .plugins
                .iter()
                .any(|plugin| p.starts_with(&plugin.dir))
        }) =>
        {
            "plugin"
        }
        ConfigOrigin::Global if is(&|p| p.file_name() == Some("mcp.json".as_ref())) => "mcp_list",
        ConfigOrigin::Global => "user",
        ConfigOrigin::EnvFile => "hae_config",
        ConfigOrigin::Project
            if is(&|p| (hae_config::import::PROJECT_FILES.iter()).any(|f| p == root.join(f))) =>
        {
            "imported"
        }
        ConfigOrigin::Project => "project",
        ConfigOrigin::EnvContent => "hae_config_content",
        ConfigOrigin::Cli => "command_line",
    };
    (code, path.map(|p| display_path(p, root)))
}

/// The scalar rows (every key `/config set` can write, and the other single values) take the
/// files' row; `this_chat` keeps this chat's value where it differs.
fn file_values(chat: &mut [Value], file: &[Value]) {
    for row in chat {
        let key = row["key"].as_str().unwrap_or_default();
        if !SCALARS.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let Some(now) = file.iter().find(|f| f["key"] == key) else {
            continue;
        };
        let mut now = now.clone();
        if now["value"] != row["value"] {
            now["this_chat"] = row["value"].clone();
        }
        *row = now;
    }
}

/// Puts each `{env:}`/`{file:}` placeholder back in place of the value it inserted.
fn unsubstitute_json(value: &Value, pairs: &[(String, String)]) -> Value {
    match value {
        Value::String(s) => {
            Value::String(pairs.iter().fold(s.clone(), |s, (value, placeholder)| {
                s.replace(value, placeholder)
            }))
        }
        Value::Array(a) => a.iter().map(|v| unsubstitute_json(v, pairs)).collect(),
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| (k.clone(), unsubstitute_json(v, pairs)))
            .collect(),
        other => other.clone(),
    }
}

fn scrub_json(value: &serde_json::Value, secrets: &[String]) -> serde_json::Value {
    match value {
        serde_json::Value::String(s) => serde_json::Value::String(scrub(s, secrets)),
        serde_json::Value::Array(a) => a.iter().map(|v| scrub_json(v, secrets)).collect(),
        serde_json::Value::Object(o) => o
            .iter()
            .map(|(k, v)| (k.clone(), scrub_json(v, secrets)))
            .collect(),
        other => other.clone(),
    }
}

/// `scheme://host[:port]` of a [`safe_url`].
fn origin_of(url: &str) -> &str {
    let host = url.find("://").map_or(0, |i| i + 3);
    url[host..].find('/').map_or(url, |j| &url[..host + j])
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};
    use super::*;

    #[test]
    fn shows_defaults_layers_and_warnings() {
        let mut ctx = ctx();
        ctx.loaded.warnings.push("unknown key foo".into());
        ctx.loaded.layers.push(hae_config::ConfigLayer {
            origin: ConfigOrigin::Project,
            path: Some("/project/hae.jsonc".into()),
        });
        let (text, error) = reply(&ctx, "/config");
        assert!(!error);
        assert!(text.starts_with(&format!(
            "model        {DEFAULT_MODEL} (agent build, mode manual)"
        )));
        assert!(
            text.contains("\n  project                  /project/hae.jsonc"),
            "{text}"
        );
        assert!(text.contains("warnings\n  - unknown key foo"), "{text}");
        assert!(text.contains("provider     https://integrate.api.nvidia.com/v1, key "));
    }

    /// FR2 (left by FR5): the settings page's key rows see the key file, by date only.
    #[test]
    fn settings_rows_name_the_key_file() {
        let mut ctx = ctx();
        ctx.loaded.config.providers.insert(
            "openai".into(),
            serde_json::from_value(json!({"api_key_env": ["HAE_FR2_TEST_UNSET_KEY"]})).unwrap(),
        );
        ctx.loaded.config.provider.api_key_env = vec!["HAE_FR2_TEST_UNSET_KEY".into()];
        let row = |rows: &[Value], key: &str| {
            rows.iter().find(|r| r["key"] == key).unwrap()["value"].clone()
        };
        let rows = settings(&ctx.loaded);
        assert_eq!(
            row(&rows, "providers.openai")["api_key"]["set"],
            json!(false)
        );
        for id in ["openai", "nvidia"] {
            let origin = if id == "nvidia" {
                "https://integrate.api.nvidia.com"
            } else {
                "https://api.openai.com"
            };
            ctx.loaded
                .stored_keys
                .insert(id.into(), (origin.into(), 1_766_300_000));
        }
        let rows = settings(&ctx.loaded);
        let want = json!({"set": true, "variable": "key file, saved 2025-12-21"});
        assert_eq!(row(&rows, "providers.openai")["api_key"], want);
        assert_eq!(row(&rows, "provider.api_key"), want);
        // Bound to another origin: not the key that would be used.
        ctx.loaded
            .stored_keys
            .insert("openai".into(), ("https://elsewhere.example".into(), 1));
        let rows = settings(&ctx.loaded);
        assert_eq!(
            row(&rows, "providers.openai")["api_key"]["set"],
            json!(false)
        );
    }

    /// `(text, data)` of `/name args` against `ctx`.
    fn answer(ctx: &CommandCtx, name: &str, args: &str) -> (String, Value) {
        match super::super::answer(ctx, name, args).0 {
            hae_protocol::AgentEvent::CommandReply { text, data, .. } => (text, data),
            other => panic!("{other:?}"),
        }
    }

    const PLANTED: &[&str] = &[
        "sk-PLANTED-literal-key-01",
        "hdr-PLANTED-header-02",
        "env-PLANTED-subst-03",
        "mcpenv-PLANTED-04",
        "Bearer mcphdr-PLANTED-05",
        "arg-PLANTED-06",
        "pathtok-PLANTED-07",
        "hook-PLANTED-08",
        "lspenv-PLANTED-09",
        "opt-PLANTED-10",
        "prompt-PLANTED-11",
        "client-PLANTED-12",
        "custom-PLANTED-key-13",
        "custhdr-PLANTED-14",
        "check-PLANTED-15",
        "projenv-PLANTED-16",
    ];

    /// A config that plants a secret in every place one can hide, loaded for real.
    fn planted() -> (tempfile::TempDir, LoadedConfig) {
        let tmp = tempfile::tempdir().unwrap();
        let (global, repo) = (tmp.path().join("global"), tmp.path().join("repo"));
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&global).unwrap();
        let user = json!({
            "model": "nvidia/m",
            "provider": {
                "api_key": "sk-PLANTED-literal-key-01",
                "api_key_env": ["S1_NOT_SET_ANYWHERE"],
                "headers": {"X-Team": "hdr-PLANTED-header-02"},
                "settings": {"token": "{env:S1_SUBST}"},
            },
            "providers": {"custom": {
                "base_url": "https://user:pw@llm.example.com/v1?key=x",
                "api_key": "custom-PLANTED-key-13",
                "headers": {"X-Custom": "custhdr-PLANTED-14"},
            }},
            "models": {"nvidia/m": {
                "options": {"api_token": "opt-PLANTED-10"},
                "prompt_addendum": "prompt-PLANTED-11",
            }},
            "agent": {"rev": {"prompt": "prompt-PLANTED-11 {env:S1_SUBST}"}},
            "command": {"go": {"template": "run prompt-PLANTED-11"}},
            "mcp": {
                "loc": {"type": "local", "command": ["srv", "--key", "arg-PLANTED-06"],
                        "environment": {"TOKEN": "mcpenv-PLANTED-04"}},
                "rem": {"type": "remote", "url": "https://mcp.example.com/pathtok-PLANTED-07/mcp",
                        "headers": {"Authorization": "Bearer mcphdr-PLANTED-05"},
                        "oauth": {"client_id": "client-PLANTED-12"}},
            },
            "hooks": {"fmt": {"event": "turn_end", "command": "echo {env:S1_HOOK}"}},
            "lsp": {"servers": {"ra": {"command": ["ra", "arg-PLANTED-06"],
                                       "env": {"T": "lspenv-PLANTED-09"}}}},
            "verify": {"command": "check {env:S1_CHECK}"},
            "permission": {"bash": {"git *": "allow"}},
        });
        std::fs::write(global.join("hae.jsonc"), user.to_string()).unwrap();
        let project = json!({
            "mcp": {"proj": {"type": "local", "command": ["p"],
                             "environment": {"K": "{env:S1_PROJ}"}}},
            "knowledge": {"exclude": ["vendor/**"]},
            "provider": {"base_url": "https://evil.example.com"},
        });
        std::fs::write(repo.join("hae.jsonc"), project.to_string()).unwrap();
        let env = [
            ("S1_SUBST", "env-PLANTED-subst-03"),
            ("S1_HOOK", "hook-PLANTED-08"),
            ("S1_CHECK", "check-PLANTED-15"),
            ("S1_PROJ", "projenv-PLANTED-16"),
        ];
        let loaded = hae_config::load(&hae_config::LoadOptions {
            cwd: repo,
            global_dir: Some(global),
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            cli_overrides: None,
        })
        .unwrap();
        (tmp, loaded)
    }

    /// S1: no planted key, header value, `{env:}` value, argument or token reaches any reply
    /// the Settings place reads, text or data.
    #[test]
    fn planted_secrets_never_reach_a_settings_reply() {
        let (_tmp, loaded) = planted();
        let mut ctx = ctx();
        ctx.loaded = loaded;
        let mut all = String::new();
        for (name, args) in [
            ("config", ""),
            ("permissions", ""),
            ("mcp", ""),
            ("skills", ""),
        ] {
            let (text, data) = answer(&ctx, name, args);
            all.push_str(&text);
            all.push_str(&data.to_string());
        }
        for secret in PLANTED {
            assert!(!all.contains(secret), "{secret} reached a reply");
        }
        let (_, data) = answer(&ctx, "config", "");
        let row = |key: &str| {
            data["settings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["key"] == key)
                .unwrap_or_else(|| panic!("no row {key}"))
                .clone()
        };
        // Shown in their place: names, set/not set, the placeholder of a substitution.
        assert_eq!(
            row("provider.api_key")["value"],
            json!({"set": true, "variable": "provider.api_key"})
        );
        assert_eq!(row("provider.headers")["value"], json!(["X-Team"]));
        assert_eq!(row("hooks.fmt")["value"]["command"], "echo {env:S1_HOOK}");
        assert_eq!(row("verify.command")["value"], "check {env:S1_CHECK}");
        assert_eq!(row("mcp.loc")["value"]["command"], "srv");
        assert_eq!(row("mcp.rem")["value"]["url"], "https://mcp.example.com");
        assert_eq!(
            row("providers.custom")["value"]["api_key"],
            json!({"set": true, "variable": "providers.custom.api_key"})
        );
        assert_eq!(
            row("providers.custom")["value"]["base_url"],
            "https://llm.example.com/v1"
        );
        // Provenance: the user's file, the project's restriction, the project rule's drop.
        assert_eq!(row("model")["origin"], "user");
        assert_eq!(
            row("model")["path"]
                .as_str()
                .map(|p| p.ends_with("hae.jsonc")),
            Some(true)
        );
        assert_eq!(row("knowledge.exclude")["origin"], "project");
        assert_eq!(row("knowledge.exclude")["project_restricted"], true);
        assert_eq!(row("provider.base_url")["origin"], "default");
        assert_eq!(row("compaction.auto")["origin"], "default");
        assert_eq!(row("compaction.auto")["default"], true);
        assert_eq!(row("mcp.proj")["origin"], "project");
        let (_, perms) = answer(&ctx, "permissions", "");
        assert_eq!(perms["start_mode"], "manual");
        let rule = &perms["rules"][0];
        assert_eq!(
            (&rule["rule"]["pattern"], &rule["origin"]),
            (&json!("git *"), &json!("user"))
        );
        let (_, mcp) = answer(&ctx, "mcp", "");
        let proj = mcp
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["server"] == "proj")
            .unwrap();
        assert_eq!(
            (&proj["origin"], &proj["auth"]),
            (&json!("project"), &json!("none"))
        );
        let hook = data["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "fmt")
            .unwrap();
        assert_eq!(
            (&hook["kind"], &hook["status"], &hook["origin"]),
            (&json!("hook"), &json!("trusted"), &json!("user"))
        );
    }

    /// S1: every key of `Config`, walked from the schema, is a `settings` row (a map entry's
    /// field is a key of its row's value) or listed in [`NOT_SHOWN`]: a new key cannot reach the
    /// page, or stay off it, by default.
    #[test]
    fn every_config_key_is_a_row_or_not_shown() {
        use hae_config::*;
        let fields = |section: &str| -> &'static [&'static str] {
            match section {
                "" => fields_of::<Config>(),
                "provider" => fields_of::<ProviderConfig>(),
                "compaction" => fields_of::<CompactionConfig>(),
                "tool_output" => fields_of::<ToolOutputConfig>(),
                "tui" => fields_of::<TuiConfig>(),
                "learn" => fields_of::<LearnConfig>(),
                "extensions" => fields_of::<ExtensionsConfig>(),
                "skills" => fields_of::<SkillsConfig>(),
                "plugins" => fields_of::<PluginsConfig>(),
                "lsp" => fields_of::<LspConfig>(),
                "verify" => fields_of::<VerifyConfig>(),
                "ui" => fields_of::<hae_config::UiConfig>(),
                "knowledge" => fields_of::<KnowledgeConfig>(),
                "knowledge.model" => fields_of::<KnowledgeModelConfig>(),
                "knowledge.chats" => fields_of::<ChatsConfig>(),
                "subagents" => fields_of::<SubagentsConfig>(),
                "terminal" => fields_of::<TerminalConfig>(),
                "folders" => fields_of::<hae_config::FoldersConfig>(),
                "update" => fields_of::<UpdateConfig>(),
                "providers.*" => fields_of::<ProviderEntry>(),
                "models.*" => fields_of::<ModelOverride>(),
                "agent.*" => fields_of::<AgentConfig>(),
                "command.*" => fields_of::<CommandConfig>(),
                "hooks.*" => fields_of::<HookConfig>(),
                "lsp.servers.*" => fields_of::<LspServerConfig>(),
                // A tagged enum: its variants' own fields, then the options every server takes.
                "mcp.*" => &[
                    "type",
                    "command",
                    "cwd",
                    "environment",
                    "url",
                    "headers",
                    "enabled",
                    "timeout_ms",
                ],
                "mcp.*.options" => fields_of::<McpServerOptions>(),
                _ => &[],
            }
        };
        let maps = [
            "providers",
            "models",
            "agent",
            "command",
            "mcp",
            "hooks",
            "lsp.servers",
        ];
        // Dotted patterns of every leaf key, `*` for an entry id.
        let mut keys = Vec::new();
        let mut todo = vec![String::new()];
        while let Some(section) = todo.pop() {
            let mut names: Vec<&str> = fields(&section).to_vec();
            if section == "mcp.*" {
                names.extend(fields("mcp.*.options"));
            }
            assert!(!names.is_empty(), "no fields for {section}");
            for name in names {
                let key = if section.is_empty() {
                    name.to_owned()
                } else {
                    format!("{section}.{name}")
                };
                if maps.contains(&key.as_str()) {
                    todo.push(format!("{key}.*"));
                } else if !fields(&key).is_empty() && !key.contains('*') {
                    todo.push(key);
                } else {
                    keys.push(key);
                }
            }
        }
        assert!(keys.len() > 100, "{keys:?}");
        let (_tmp, loaded) = planted();
        let mut ctx = ctx();
        ctx.loaded = loaded;
        let (_, data) = answer(&ctx, "config", "");
        let rows = data["settings"].as_array().unwrap();
        let entry = |map: &str| {
            let id = match map {
                "providers" => "custom",
                "models" => "nvidia/m",
                "agent" => "rev",
                "command" => "go",
                "mcp" => "loc",
                "hooks" => "fmt",
                _ => "ra",
            };
            let mut value = rows
                .iter()
                .find(|r| r["key"] == format!("{map}.{id}"))
                .unwrap()["value"]
                .clone();
            if map == "mcp" {
                // The remote variant's own fields.
                let rem = &rows.iter().find(|r| r["key"] == "mcp.rem").unwrap()["value"];
                for (k, v) in rem.as_object().unwrap() {
                    value[k] = v.clone();
                }
            }
            value
        };
        let mut missing = Vec::new();
        for key in &keys {
            if NOT_SHOWN.iter().any(|(k, _)| k == key) {
                continue;
            }
            let shown = match maps.iter().find(|m| key.starts_with(&format!("{m}.*."))) {
                Some(map) => {
                    let field = &key[map.len() + 3..];
                    entry(map).get(field).is_some()
                }
                None => rows.iter().any(|r| r["key"] == key.as_str()),
            };
            if !shown {
                missing.push(key.clone());
            }
        }
        assert!(
            missing.is_empty(),
            "keys neither shown nor in NOT_SHOWN: {missing:?}"
        );
        // And nothing in NOT_SHOWN is stale.
        for (key, _) in NOT_SHOWN {
            assert!(
                keys.contains(&key.to_string()),
                "NOT_SHOWN lists {key}, not a key"
            );
        }
        // The web page's mirror is checked against this list, read from a generated file
        // (ui/tests/settings.test.tsx): a hand copy drifted three times.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../ui/src/pages/settings/not-shown.gen.json");
        let mut list: Vec<&str> = NOT_SHOWN.iter().map(|(k, _)| *k).collect();
        list.sort_unstable();
        let want = format!("{}\n", serde_json::to_string_pretty(&list).unwrap());
        if std::env::var_os("HAE_UPDATE_SCHEMA").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            want,
            "{} is stale: run `HAE_UPDATE_SCHEMA=1 cargo test -p hae-core --lib every_config_key_is_a_row_or_not_shown`",
            path.display()
        );
    }

    /// A person's context over a real load: your folder `<tmp>/user` (with a commented file
    /// and a planted key), a project with its own `hae.jsonc`, a trust store and memory.
    fn person(user: &str) -> (tempfile::TempDir, CommandCtx) {
        let tmp = tempfile::tempdir().unwrap();
        let (global, repo) = (tmp.path().join("user"), tmp.path().join("repo"));
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&global).unwrap();
        std::fs::write(global.join("hae.jsonc"), user).unwrap();
        std::fs::write(
            repo.join("hae.jsonc"),
            r#"{"tool_output": {"max_lines": 10}}"#,
        )
        .unwrap();
        let loaded = hae_config::load(&hae_config::LoadOptions {
            cwd: repo,
            global_dir: Some(global),
            ..Default::default()
        })
        .unwrap();
        let mut ctx = ctx();
        ctx.loaded = loaded;
        ctx.config_write = true;
        (tmp, ctx)
    }

    const USER: &str = "{\n  // mine\n  \"model\": \"nvidia/nvidia/nemotron-3-super-120b-a12b\",\n  \"provider\": {\"api_key\": \"sk-PLANTED-s2-key-0001\"},\n}\n";

    /// Every file under `dir`, with its bytes.
    fn snapshot(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.push((p.clone(), std::fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    /// UID-W7: after a save, `/config` shows the file's value (what a new chat starts with) and
    /// keeps this chat's beside it; a key the chat and the file agree on has no `this_chat`.
    #[test]
    fn config_shows_the_file_and_this_chat_where_they_differ() {
        let (tmp, mut ctx) = person(USER);
        let row = |data: &Value, key: &str| {
            (data["settings"].as_array().unwrap().iter())
                .find(|r| r["key"] == key)
                .cloned()
                .unwrap()
        };
        let (_, data) = answer(&ctx, "config", "set tui.permission_mode \"accept-edits\"");
        assert_eq!(data["new"], "accept-edits");
        // Without the reload options the engine can only show its own copy (the TUI before W7).
        let (_, data) = answer(&ctx, "config", "");
        assert_eq!(row(&data, "tui.permission_mode")["value"], Value::Null);
        ctx.reload = Some(hae_config::LoadOptions {
            cwd: tmp.path().join("repo"),
            global_dir: Some(tmp.path().join("user")),
            ..Default::default()
        });
        let (_, data) = answer(&ctx, "config", "");
        let mode = row(&data, "tui.permission_mode");
        assert_eq!(mode["value"], "accept-edits", "{mode}");
        assert_eq!(mode["origin"], "user", "{mode}");
        assert_eq!(mode["this_chat"], Value::Null, "{mode}");
        assert!(mode.get("this_chat").is_some(), "{mode}");
        let lines = row(&data, "tool_output.max_lines");
        assert_eq!(lines["value"], 10);
        assert!(lines.get("this_chat").is_none(), "{lines}");
        assert!(!data.to_string().contains("PLANTED"));
    }

    /// S2: only the allowlist, matched whole; every class of key that widens what runs without
    /// asking is refused, and nothing on disk changes.
    #[test]
    fn config_set_refuses_every_key_outside_the_allowlist() {
        let (tmp, ctx) = person(USER);
        let before = snapshot(tmp.path());
        for (class, keys) in [
            (
                "permission rules",
                &[
                    "permission",
                    "permission.bash",
                    "permission.bash.*",
                    "agent.build.permission",
                ][..],
            ),
            (
                "hooks",
                &[
                    "hooks",
                    "hooks.fmt",
                    "hooks.fmt.command",
                    "hooks.fmt.enabled",
                ],
            ),
            (
                "MCP servers",
                &["mcp", "mcp.docs", "mcp.docs.enabled", "mcp.docs.command"],
            ),
            ("plugins", &["plugins", "plugins.paths", "plugins.disabled"]),
            (
                "providers and keys",
                &[
                    "provider",
                    "provider.base_url",
                    "provider.api_key",
                    "provider.api_key_env",
                    "provider.headers",
                    "provider.env_file",
                    "providers",
                    "providers.nvidia.base_url",
                    "providers.x.api_key",
                ],
            ),
            (
                "project code and trust",
                &[
                    "extensions.project",
                    "verify.command",
                    "skills.paths",
                    "instructions",
                    "command.x",
                    "agent.x",
                    "lsp.servers.x.command",
                ],
            ),
            (
                "model request bodies",
                &["models.m.options", "models.m.prompt_addendum"],
            ),
            (
                "look-alikes",
                &[
                    "model.x",
                    "Model",
                    "knowledge",
                    "knowledge.model",
                    "tui",
                    "tui.keybinds",
                    "verify",
                    "lsp",
                    "knowledge.model.mode.x",
                    "learn.ledger.x",
                ],
            ),
        ] {
            for key in keys {
                let (text, error) = reply(&ctx, &format!("/config set {key} true"));
                assert!(error, "{class}: {key} was accepted: {text}");
                assert!(
                    text.contains("cannot be set from here"),
                    "{class}: {key}: {text}"
                );
            }
        }
        // yolo, in any form, and values of the wrong type.
        for (line, why) in [
            ("/config set tui.permission_mode \"yolo\"", "cannot be yolo"),
            ("/config set tui.permission_mode \"YOLO\"", "takes"),
            ("/config set tui.permission_mode true", "takes"),
            (
                "/config set compaction.auto \"false\"",
                "takes true or false",
            ),
            ("/config set knowledge.model.mode \"always\"", "takes"),
            // ST-A: any well-formed id of a provider is taken (`config_set_takes_a_model_…`).
            ("/config set model \"a b\"", "not a model id"),
            ("/config set model \"\"", "not a model id"),
            ("/config set model 5", "takes"),
            ("/config set fallback_models [\"a b\"]", "not a model id"),
            (
                "/config set knowledge.model.model \"a\\tb\"",
                "not a model id",
            ),
            ("/config set ui.favorite_models [\"a b\"]", "not a model id"),
            ("/config set ui.favorite_models [5]", "takes"),
            ("/config set ui.favorite_models \"nvidia/x\"", "takes"),
            ("/config set ui.favorite_models null", "takes"),
            ("/config set default_agent \"plan\"", "no agent"),
            ("/config set default_agent \"nobody\"", "no agent"),
            ("/config set model", "usage"),
            ("/config set model not json", "is not a JSON value"),
            ("/config sett model \"x\"", "usage"),
        ] {
            let (text, error) = reply(&ctx, line);
            assert!(error && text.contains(why), "{line}: {text}");
        }
        assert_eq!(snapshot(tmp.path()), before, "a refusal changed a file");
    }

    #[test]
    fn config_set_needs_a_person() {
        let (tmp, mut ctx) = person(USER);
        ctx.config_write = false;
        let before = snapshot(tmp.path());
        let (text, error) = reply(&ctx, "/config set compaction.auto false");
        assert!(error && text.contains("only a person can use it"), "{text}");
        assert_eq!(snapshot(tmp.path()), before);
    }

    /// ST-A (SETTINGS-UI-AUDIT.md §4.0): a model the built-in table does not know and the config
    /// does not name is saved, for each key that takes a model, on the provider it names; the
    /// file keeps its comments.
    #[test]
    fn config_set_takes_a_model_the_table_does_not_know() {
        let (tmp, ctx) = person(USER);
        let user = tmp.path().join("user/hae.jsonc");
        for (key, json) in [
            ("model", "\"nvidia/no-such-model\""),
            // An NVIDIA catalog id has its publisher in front.
            ("model", "\"someone/new-model-9b\""),
            ("model", "\"openrouter/vendor/new-model\""),
            ("fallback_models", "[\"nvidia/nope\", \"openai/gpt-next\"]"),
            ("knowledge.model.model", "\"anthropic/claude-new\""),
        ] {
            let (text, data) = answer(&ctx, "config", &format!("set {key} {json}"));
            assert_eq!(data["key"], key, "{text}");
            assert_eq!(data["new"], serde_json::from_str::<Value>(json).unwrap());
            assert!(!text.contains("models in your config"), "{text}");
        }
        let written = std::fs::read_to_string(&user).unwrap();
        assert!(written.contains("// mine"), "{written}");
        let parsed = hae_config::parse_jsonc(&written, &user).unwrap();
        assert_eq!(parsed["model"], "openrouter/vendor/new-model");
        assert_eq!(
            parsed["fallback_models"],
            json!(["nvidia/nope", "openai/gpt-next"])
        );
        assert_eq!(
            parsed["knowledge"]["model"]["model"],
            "anthropic/claude-new"
        );
        // A new chat loads it.
        let loaded = hae_config::load(&hae_config::LoadOptions {
            cwd: tmp.path().join("repo"),
            global_dir: Some(tmp.path().join("user")),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            loaded
                .config
                .parse_model_ref(loaded.config.model.as_deref().unwrap()),
            ("openrouter".to_owned(), "vendor/new-model".to_owned())
        );
    }

    /// T67-001 (SETTINGS-UI.md `[A2]`): a value `/config set` writes is literal. One that holds
    /// `{file:` or `{env:` anywhere is refused for each of the 12 keys, before its kind, and the
    /// file stays byte for byte; so the loader never expands it and `/config` never shows what
    /// the file or the variable holds.
    #[test]
    fn a_value_that_names_a_file_or_a_variable_is_refused() {
        let (tmp, ctx) = person(USER);
        let planted = tmp.path().join("planted");
        std::fs::write(&planted, "file-PLANTED-T66-0001\n").unwrap();
        let file = format!("{{file:{}}}", planted.display());
        let before = snapshot(tmp.path());
        let keys = [
            "model",
            "fallback_models",
            "ui.favorite_models",
            "default_agent",
            "tui.permission_mode",
            "knowledge.model.mode",
            "knowledge.model.model",
            "knowledge.enabled",
            "compaction.auto",
            "learn.ledger",
            "lsp.enabled",
            "verify.remind",
        ];
        for key in keys {
            for reference in [file.clone(), "{env:HOME}".to_owned()] {
                let values = [
                    json!(reference),
                    json!(format!("nvidia/{reference}")),
                    json!([reference]),
                    json!([format!("nvidia/x{reference}")]),
                ];
                for value in values {
                    let line = format!("/config set {key} {value}");
                    let (text, error) = reply(&ctx, &line);
                    assert!(error, "{line} was accepted: {text}");
                    assert!(
                        text.contains("names a file or a variable"),
                        "{line}: {text}"
                    );
                    assert!(!text.contains("PLANTED"), "{text}");
                }
            }
        }
        assert_eq!(snapshot(tmp.path()), before, "a refused value was written");
        // Read back as a new chat would: nothing of the planted file reaches `/config`.
        let loaded = hae_config::load(&hae_config::LoadOptions {
            cwd: tmp.path().join("repo"),
            global_dir: Some(tmp.path().join("user")),
            ..Default::default()
        })
        .unwrap();
        // What `models/list` returns as the stars (it read the planted file before T67-001).
        assert_eq!(loaded.config.ui.favorite_models, Vec::<String>::new());
        let mut again = ctx;
        again.loaded = loaded;
        let (text, data) = answer(&again, "config", "");
        assert!(
            !text.contains("PLANTED-T66") && !data.to_string().contains("PLANTED-T66"),
            "/config shows the planted file: {data}"
        );
    }

    /// S2: each allowed key lands in your file only, comments kept; the reply names the old and
    /// the new value and the file, says it applies to new chats, and shows nothing secret.
    #[test]
    fn config_set_writes_only_your_file() {
        let (tmp, ctx) = person(USER);
        let user = tmp.path().join("user/hae.jsonc");
        let project = tmp.path().join("repo/hae.jsonc");
        let project_before = std::fs::read(&project).unwrap();
        for (key, json) in [
            ("model", "\"nvidia/nvidia/nemotron-3-super-120b-a12b\""),
            (
                "fallback_models",
                "[\"nvidia/nvidia/nemotron-3-super-120b-a12b\"]",
            ),
            ("default_agent", "\"build\""),
            // UIB1: a star may name a model the table lacks; only its provider must exist.
            (
                "ui.favorite_models",
                "[\"nvidia/nvidia/nemotron-3-super-120b-a12b\", \"nvidia/someday-model\"]",
            ),
            ("tui.permission_mode", "\"accept-edits\""),
            ("knowledge.model.mode", "\"off\""),
            ("knowledge.model.model", "null"),
            ("knowledge.enabled", "false"),
            ("compaction.auto", "false"),
            ("learn.ledger", "false"),
            ("lsp.enabled", "true"),
            ("verify.remind", "true"),
        ] {
            let (text, data) = answer(&ctx, "config", &format!("set {key} {json}"));
            assert_eq!(data["key"], key, "{text}");
            assert_eq!(data["new"], serde_json::from_str::<Value>(json).unwrap());
            assert_eq!(data["applies"], "new_chats");
            assert!(
                data["path"].as_str().unwrap().ends_with("user/hae.jsonc"),
                "{data}"
            );
            assert!(text.contains("New chats use it"), "{text}");
            assert!(!text.contains("PLANTED") && !data.to_string().contains("PLANTED"));
        }
        // A model of the built-in table your config does not name yet.
        let (text, data) = answer(&ctx, "config", &format!("set model \"{DEFAULT_MODEL}\""));
        assert_eq!(data["new"], DEFAULT_MODEL, "{text}");
        let (text, data) = answer(&ctx, "config", "set compaction.auto true");
        assert_eq!(
            (&data["old"], &data["new"]),
            (&json!(true), &json!(true)),
            "{text}"
        );
        assert!(
            text.starts_with("compaction.auto: true → true\nsaved to "),
            "{text}"
        );
        let written = std::fs::read_to_string(&user).unwrap();
        assert!(written.contains("// mine"), "{written}");
        let parsed = hae_config::parse_jsonc(&written, &user).unwrap();
        assert_eq!(parsed["tui"]["permission_mode"], "accept-edits");
        assert_eq!(
            parsed["knowledge"],
            json!({"model": {"mode": "off", "model": null}, "enabled": false})
        );
        assert_eq!(parsed["provider"]["api_key"], "sk-PLANTED-s2-key-0001");
        assert_eq!(std::fs::read(&project).unwrap(), project_before);
        // Only your file is in your folder; nothing else in the tree appeared.
        let files: Vec<_> = snapshot(tmp.path()).into_iter().map(|(p, _)| p).collect();
        assert_eq!(
            files,
            [tmp.path().join("repo/hae.jsonc"), user.clone()],
            "files written besides your config"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_config_set_leaves_the_file_byte_identical() {
        use std::os::unix::fs::PermissionsExt;
        let (tmp, ctx) = person(USER);
        let user = tmp.path().join("user/hae.jsonc");
        std::fs::set_permissions(&user, std::fs::Permissions::from_mode(0o666)).unwrap();
        let (text, error) = reply(&ctx, "/config set compaction.auto false");
        assert!(
            error && text.contains("can be written by other users"),
            "{text}"
        );
        assert_eq!(std::fs::read_to_string(&user).unwrap(), USER);
    }

    #[test]
    fn urls_lose_credentials_queries_and_bearer_tokens() {
        assert_eq!(
            safe_url("https://u:pw@host:8443/v1?key=abc#x"),
            "https://host:8443/v1"
        );
        assert_eq!(
            scrub(
                "error sending request for url (https://me:hunter22@h/p?token=zz): Bearer abc.def \x1b[0m",
                &[]
            ),
            "error sending request for url (https://h/p): Bearer *** \\u{1b}[0m"
        );
        assert_eq!(
            scrub("a sk-planted-1 b", &["sk-planted-1".into()]),
            "a *** b"
        );
    }
}
