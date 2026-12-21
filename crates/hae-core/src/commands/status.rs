//! `/status`: the session at a glance: id, agent, model, thinking level, mode, context, MCP
//! servers and LSP servers.

use hae_protocol::McpStatus;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Builtin, CommandCtx, Reply};
use crate::run::lock;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "status",
        summary: "show the session, model, mode, context and servers",
        group: Group::Session,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let live = &ctx.live;
    let thinking = hae_provider::profile::level_word(live.thinking, live.reasoning_budget);
    let mode = lock(&ctx.mode).as_str();
    let mcp_up = live
        .mcp
        .values()
        .filter(|s| matches!(s, McpStatus::Connected { .. }))
        .count();
    // PV1: the provider of the session's model reference (never its key).
    let (provider, _) = ctx.loaded.config.parse_model_ref(&live.model);
    let lsp = crate::lsp_statuses(&ctx.loaded.config, &ctx.loaded.project_root);
    let lsp_on = lsp.iter().filter(|(_, s)| s.starts_with("enabled")).count();
    let lines = [
        format!("session: {}", live.session_id),
        format!("agent: {}", live.agent),
        format!("provider: {provider}"),
        format!("model: {}", live.model),
        format!("thinking: {thinking}"),
        format!("mode: {mode}"),
        format!("context: {}", super::context::line(ctx)),
        format!("mcp: {mcp_up} connected of {}", live.mcp.len()),
        format!("lsp: {lsp_on} enabled of {}", lsp.len()),
    ];
    Ok(Reply::plain(lines.join("\n")).with_data(serde_json::json!({
        "session_id": live.session_id,
        "agent": live.agent,
        "provider": provider,
        "model": live.model,
        "thinking": thinking,
        "mode": mode,
        "usage": live.usage,
        "context_window": live.context_window,
        "mcp": live.mcp,
        "lsp": lsp.iter().map(|(id, s)| serde_json::json!({ "id": id, "status": s })).collect::<Vec<_>>(),
    })))
}

#[cfg(test)]
mod tests {
    use hae_protocol::McpStatus;

    use super::super::test_support::{ctx, reply};

    #[test]
    fn shows_the_session_at_a_glance() {
        let mut ctx = ctx();
        ctx.live.session_id = "ses_1".into();
        ctx.live.agent = "build".into();
        ctx.live.model = "nvidia/m".into();
        ctx.live.thinking = true;
        ctx.live
            .mcp
            .insert("fs".into(), McpStatus::Connected { tool_count: 2 });
        ctx.live.mcp.insert("web".into(), McpStatus::Connecting);
        let (text, error) = reply(&ctx, "/status");
        assert!(!error);
        let head: Vec<_> = text.lines().take(8).collect();
        assert_eq!(
            head,
            [
                "session: ses_1",
                "agent: build",
                "provider: nvidia",
                "model: nvidia/m",
                "thinking: high",
                "mode: manual",
                "context: no model step yet",
                "mcp: 1 connected of 2",
            ]
        );
        assert!(text.lines().nth(8).unwrap().starts_with("lsp: "), "{text}");
    }
}
