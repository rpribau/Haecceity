//! `/tools`: the built-in tools, the engine's own tools and when they are offered, and the MCP
//! servers with their tool counts; project servers marked.

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::{McpStatus, keys};
use hae_tools::ToolRegistry;
use serde_json::json;

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "tools",
        summary: "list the tools the model can be offered",
        group: Group::Extensions,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// Tools the engine adds per request (`run.rs::build_request`), and when.
const ENGINE_TOOLS: &[(&str, &str)] = &[
    (
        keys::ASK_USER,
        "ask the user a question (TUI, or plan mode)",
    ),
    (keys::EXIT_PLAN, "present the plan (plan mode)"),
    (
        crate::knowledge::NAME,
        "look things up in the project's knowledge map (when the map was in the prompt at start)",
    ),
    (
        crate::session_search::NAME,
        "search past sessions (when another saved session exists)",
    ),
    (keys::SKILL, "load a skill (when skills are installed)"),
    (
        keys::TASK,
        "delegate to a subagent (when the agent has subagents)",
    ),
    (keys::WEB_SEARCH, "search the web (while /web is on)"),
    (keys::WEBFETCH, "read a page of the web (while /web is on)"),
];

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let mut text = String::from("built-in\n");
    let mut builtin = Vec::new();
    for def in ToolRegistry::with_builtins().definitions(&|_| true) {
        let summary = def.description.lines().next().unwrap_or("").trim();
        text.push_str(&format!("  {}  {summary}\n", def.name));
        builtin.push(json!({ "name": def.name, "summary": summary }));
    }
    text.push_str("engine\n");
    for (name, when) in ENGINE_TOOLS {
        text.push_str(&format!("  {name}  {when}\n"));
    }
    let mut mcp = Vec::new();
    if !ctx.live.mcp.is_empty() {
        text.push_str("mcp (/mcp for details)\n");
    }
    for (server, status) in &ctx.live.mcp {
        let state = match status {
            McpStatus::Connected { tool_count } => format!("{tool_count} tools"),
            McpStatus::Connecting => "connecting".to_owned(),
            McpStatus::Pending => "pending approval (/trust)".to_owned(),
            McpStatus::Disabled => "disabled".to_owned(),
            McpStatus::Failed { .. } => "failed".to_owned(),
            McpStatus::NeedsAuth { .. } => "needs authorization".to_owned(),
        };
        let project = ctx.loaded.project_mcp_servers.contains(server);
        let mark = if project { " [project]" } else { "" };
        text.push_str(&format!("  {server}  {state}{mark}\n"));
        mcp.push(json!({ "server": server, "status": state, "project": project }));
    }
    let engine: Vec<_> = ENGINE_TOOLS
        .iter()
        .map(|(n, w)| json!({ "name": n, "when": w }))
        .collect();
    Ok(Reply::plain(text.trim_end())
        .with_data(json!({ "builtin": builtin, "engine": engine, "mcp": mcp })))
}

#[cfg(test)]
mod tests {
    use hae_protocol::McpStatus;

    use super::super::test_support::{ctx, reply};

    #[test]
    fn lists_builtin_engine_and_mcp_tools() {
        let mut ctx = ctx();
        ctx.live
            .mcp
            .insert("fs".into(), McpStatus::Connected { tool_count: 3 });
        ctx.live.mcp.insert(
            "web".into(),
            McpStatus::Failed {
                error: "boom".into(),
                cause: Default::default(),
                stderr: Vec::new(),
            },
        );
        ctx.loaded.project_mcp_servers.insert("fs".into());
        let (text, error) = reply(&ctx, "/tools");
        assert!(!error);
        for line in [
            "  read  ",
            "  edit  ",
            "  bash  ",
            "  task  delegate",
            "  web_search  search the web",
            "  webfetch  read a page",
            "  knowledge  look things up in the project's knowledge map",
        ] {
            assert!(text.contains(line), "{line:?} in {text}");
        }
        assert!(text.ends_with("mcp (/mcp for details)\n  fs  3 tools [project]\n  web  failed"));
    }
}
