//! `/doctor`: offline checks, each `ok`/`warn`/`fail` with a one-line fix. No network: the
//! API check is `hae models`. The key is reported as present or absent only, and every
//! line goes through [`scrub`] (error texts of MCP and LSP servers included).

use hae_protocol::McpStatus;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::config::{agent_models, model, providers, scrub, secrets};
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "doctor",
        aliases: &["debug"],
        summary: "offline checks of the config, API key, model, MCP and LSP servers, instruction files",
        group: Group::Diagnostics,
        busy: Busy::Wait,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Ok,
    Warn,
    Fail,
}

struct Check {
    level: Level,
    what: String,
    detail: String,
    fix: Option<String>,
}

fn check(level: Level, what: &str, detail: impl Into<String>, fix: Option<&str>) -> Check {
    Check {
        level,
        what: what.to_owned(),
        detail: detail.into(),
        fix: fix.map(str::to_owned),
    }
}

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    use Level::*;
    let c = &ctx.loaded.config;
    let mut checks = Vec::new();

    let layers = ctx.loaded.layers.len();
    if ctx.loaded.warnings.is_empty() {
        checks.push(check(
            Ok,
            "config",
            format!("{layers} layers, no warnings"),
            None,
        ));
    }
    for warning in &ctx.loaded.warnings {
        let fix = "/config lists the layers";
        checks.push(check(Warn, "config", warning.clone(), Some(fix)));
    }

    // PV1: a key check for every provider in use (the session's model, the fallbacks and each
    // agent's model); present/absent and the variable names only.
    let model = model(ctx);
    let mut in_use: Vec<String> = std::iter::once(model.as_str())
        .chain(c.fallback_models.iter().map(String::as_str))
        .map(|m| c.parse_model_ref(m).0)
        .chain(agent_models(ctx).into_iter().map(|(_, p, _)| p))
        .collect();
    in_use.sort();
    in_use.dedup();
    for p in providers(ctx).iter().filter(|p| in_use.contains(&p.id)) {
        let nvidia = p.id == hae_config::DEFAULT_PROVIDER;
        let what = if nvidia {
            "api key".to_owned()
        } else {
            format!("api key {}", p.id)
        };
        let fix = format!(
            "save a key: web page, Settings › Providers and keys, or hae key set {}",
            p.id
        );
        checks.push(match &p.key {
            _ if p.origin.is_empty() => check(
                Fail,
                &format!("provider {}", p.id),
                "base URL not set",
                Some(&format!("set providers.{}.base_url", p.id)),
            ),
            Some(source) => check(Ok, &what, format!("present ({source})"), None),
            None if p.keyless => check(Ok, &what, format!("not needed ({})", p.origin), None),
            None if nvidia => check(
                Fail,
                &what,
                format!("absent (tried {})", p.key_names.join(", ")),
                Some(&fix),
            ),
            None => check(
                Fail,
                &what,
                format!("absent (tried {})", p.key_names.join(", ")),
                Some(&fix),
            ),
        });
    }

    // CS1: Claude Code installed and signed in on a subscription (`claude auth status`, offline).
    if in_use.iter().any(|p| p == hae_config::CLAUDE_SUBSCRIPTION)
        && let Some(config) = c.provider_config(hae_config::CLAUDE_SUBSCRIPTION)
    {
        let env = hae_config::legacy::process_env();
        let status = hae_provider::ClaudeCodeProvider::new(&config, &env, &[]).setup_status();
        let what = "claude code";
        checks.push(match status {
            s if s.logged_in => {
                let plan = if s.plan.is_empty() {
                    "subscription".to_owned()
                } else {
                    s.plan
                };
                check(Ok, what, format!("credentials: \u{2713} ({plan})"), None)
            }
            s => check(Fail, what, s.detail.clone(), Some(&s.detail)),
        });
    }

    // Any model id runs (PV0); a known one has its measured limits.
    let (provider, bare) = c.parse_model_ref(&model);
    let window = (hae_provider::model_info(&bare).or(hae_provider::model_info(&model)))
        .map(|info| info.context_window)
        .or_else(|| {
            (provider == hae_config::CLAUDE_SUBSCRIPTION)
                .then(|| hae_provider::claude_code::catalog::context_window(&bare))?
        });
    checks.push(match window {
        Some(window) => check(
            Ok,
            "model",
            format!("{model} (window {window} tokens)"),
            None,
        ),
        None => check(
            Warn,
            "model",
            format!("{model} on {provider} is not in the catalog; default limits apply"),
            Some("set models.<id>.context_window and max_output_tokens if they differ"),
        ),
    });

    for (name, server) in &c.mcp {
        let enabled = match server {
            hae_config::McpServerConfig::Local { enabled, .. }
            | hae_config::McpServerConfig::Remote { enabled, .. } => *enabled,
        };
        let what = format!("mcp {name}");
        // The live status first: `/mcp enable|disable` overrides the config's `enabled` (MC3).
        checks.push(match ctx.live.mcp.get(name) {
            None if !enabled => check(Ok, &what, "disabled", None),
            Some(McpStatus::Connected { tool_count }) => {
                check(Ok, &what, format!("connected, {tool_count} tools"), None)
            }
            Some(McpStatus::NeedsAuth { error }) => check(
                Fail,
                &what,
                format!("needs authorization: {error}"),
                Some("add its sign-in: web page, Settings › Connections, the server's name"),
            ),
            Some(McpStatus::Failed { error, .. }) => check(
                Fail,
                &what,
                format!("failed: {error}"),
                Some("check its command or URL; `hae extensions` shows its source"),
            ),
            Some(McpStatus::Disabled) => check(Ok, &what, "disabled", None),
            Some(McpStatus::Connecting) => check(Ok, &what, "connecting", None),
            Some(McpStatus::Pending) => check(
                Warn,
                &what,
                "pending: a project server not approved for its definition",
                Some("review and approve it with /trust (or /mcp)"),
            ),
            None => check(Ok, &what, "configured, not started yet", None),
        });
    }

    if c.lsp.enabled {
        let statuses = crate::lsp_statuses(c, &ctx.loaded.project_root);
        let ready = statuses
            .iter()
            .filter(|(_, s)| s.starts_with("enabled"))
            .count();
        checks.push(check(Ok, "lsp", format!("{ready} servers on PATH"), None));
        // Built-in servers that are not installed are normal; configured ones are reported.
        for (id, status) in statuses
            .iter()
            .filter(|(id, _)| c.lsp.servers.contains_key(id))
        {
            if status.starts_with("failed") || status.contains("not ") {
                let fix = "install it or set lsp.servers.<id>.command";
                checks.push(check(Warn, &format!("lsp {id}"), status.clone(), Some(fix)));
            }
        }
    } else {
        checks.push(check(
            Ok,
            "lsp",
            if ctx.loaded.no_project {
                "off: this chat has no folder"
            } else {
                "off (the web page turns it on: Settings › Code helpers)"
            },
            None,
        ));
    }

    let mut warnings = Vec::new();
    let files = crate::load_instructions(&ctx.loaded.project_root, &ctx.cwd, c, &mut warnings);
    checks.push(check(
        Ok,
        "instructions",
        format!("{} files loaded (/memory lists them)", files.len()),
        None,
    ));
    for warning in warnings {
        checks.push(check(
            Warn,
            "instructions",
            warning,
            Some("shorten or move the file"),
        ));
    }

    let secrets = secrets(ctx);
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for ch in &checks {
        let level = match ch.level {
            Ok => "ok",
            Warn => "warn",
            Fail => "fail",
        };
        let detail = scrub(&ch.detail, &secrets);
        lines.push(format!("{level:<5} {:<14} {detail}", ch.what));
        if let Some(fix) = &ch.fix {
            lines.push(format!("{:<20} fix: {fix}", ""));
        }
        rows.push(serde_json::json!({
            "level": level, "check": scrub(&ch.what, &secrets), "detail": detail, "fix": ch.fix,
        }));
    }
    let count = |l: Level| checks.iter().filter(|c| c.level == l).count();
    lines.push(format!(
        "{} ok, {} warn, {} fail",
        count(Ok),
        count(Warn),
        count(Fail)
    ));
    Result::Ok(Reply::plain(lines.join("\n")).with_data(serde_json::json!({ "checks": rows })))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};

    #[test]
    fn reports_a_missing_key_and_the_model() {
        let mut ctx = ctx();
        ctx.loaded.config.provider.api_key_env = vec!["HAE_DOCTOR_TEST_UNSET_KEY".into()];
        let (text, error) = reply(&ctx, "/debug");
        assert!(!error);
        assert!(
            text.contains("fail  api key        absent (tried HAE_DOCTOR_TEST_UNSET_KEY)"),
            "{text}"
        );
        assert!(text.contains("ok    model          nvidia/"), "{text}");
        assert!(text.ends_with("1 fail"), "{text}");
        // T99-010: Claude's models have their own table
        ctx.loaded.config.model = Some("claude-subscription/claude-sonnet-5-6".into());
        let (text, _) = reply(&ctx, "/doctor");
        assert!(!text.contains("not in the catalog"), "{text}");
    }
}
