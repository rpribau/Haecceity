//! `/agents`: the primary agents and subagents, the current one marked, project ones marked.

use hae_config::{AgentMode, ConfigOrigin, LoadedConfig};
use hae_protocol::commands::{Busy, CommandDef, Group};
use serde_json::json;

use super::{Builtin, CommandCtx, Reply};
use crate::agent::{is_primary, resolve_agents};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "agents",
        summary: "list the agents (* is the current one)",
        group: Group::Extensions,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let (agents, _) = resolve_agents(&ctx.loaded.config).map_err(|e| format!("/agents: {e}"))?;
    let mut text = String::new();
    let mut rows = Vec::new();
    for agent in agents.values().filter(|a| !a.hidden) {
        let kind = match agent.mode {
            AgentMode::Primary => "primary",
            AgentMode::Subagent => "subagent",
            AgentMode::All => "primary, subagent",
        };
        let origin = origin(&ctx.loaded, "agent", &agent.name, "built-in");
        let current = agent.name == ctx.live.agent;
        let mark = if current { "*" } else { " " };
        let project = if origin == "project" {
            " [project]"
        } else {
            ""
        };
        let description = agent.description.as_deref().unwrap_or("");
        text.push_str(&format!(
            "{mark} {}  {kind}  {origin}{project}  {description}\n",
            agent.name
        ));
        rows.push(json!({
            "name": agent.name,
            "primary": is_primary(agent),
            "subagent": agent.mode != AgentMode::Primary,
            "origin": origin,
            "current": current,
            "description": agent.description,
        }));
    }
    Ok(Reply::plain(text.trim_end()).with_data(json!({ "agents": rows })))
}

/// Where the definition in effect of a `kind` item comes from: `project` (a project layer or
/// project plugin), `user` (any other layer), or `none` when no layer recorded it.
pub(super) fn origin(
    loaded: &LoadedConfig,
    kind: &str,
    name: &str,
    none: &'static str,
) -> &'static str {
    let in_effect = loaded.sources.iter().rev().find(|s| {
        s.kind == kind
            && s.name == name
            && !s.status.starts_with("shadowed")
            && !s.status.starts_with("ignored")
    });
    match in_effect {
        None => none,
        Some(s) if s.origin == ConfigOrigin::Project => "project",
        Some(_) => "user",
    }
}

#[cfg(test)]
mod tests {
    use hae_config::{ConfigOrigin, ItemSource};

    use super::super::test_support::{ctx, reply};

    #[test]
    fn lists_agents_with_the_current_one_and_project_ones_marked() {
        let mut ctx = ctx();
        ctx.live.agent = "build".into();
        ctx.loaded.config = serde_json::from_value(serde_json::json!({
            "agent": {
                "scout": {"mode": "subagent", "description": "reads code"},
                "off": {"disable": true},
            },
        }))
        .unwrap();
        ctx.loaded.sources.push(ItemSource {
            kind: "agent",
            name: "scout".into(),
            path: Some("/project/.hae/agents/scout.md".into()),
            origin: ConfigOrigin::Project,
            status: "ok".into(),
            plugin: None,
        });
        let (text, error) = reply(&ctx, "/agents");
        assert!(!error);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("* build  primary  built-in"), "{text}");
        // SUBAGENTS SA1: the built-in `explore` is listed like any subagent.
        assert!(
            lines[1].starts_with("  explore  subagent  built-in"),
            "{text}"
        );
        assert_eq!(lines[2], "  scout  subagent  project [project]  reads code");
        // hidden built-ins (learn) and disabled agents are not listed
        assert_eq!(lines.len(), 3, "{text}");
    }
}
