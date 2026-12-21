//! `/hooks`: the configured hooks with their event, tools and origin; project ones marked.
//! The hook's command is not shown: a `{env:}` value may be in it.

use hae_protocol::commands::{Busy, CommandDef, Group};
use serde_json::json;

use super::agents::origin;
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "hooks",
        summary: "list the hooks and the events they run on",
        group: Group::Extensions,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let hooks = &ctx.loaded.config.hooks;
    if hooks.is_empty() {
        return Ok(Reply::plain("no hooks configured").with_data(json!({ "hooks": [] })));
    }
    let mut text = String::new();
    let mut rows = Vec::new();
    for (id, hook) in hooks {
        let origin = origin(&ctx.loaded, "hook", id, "user");
        let project = ctx.loaded.project_hooks.contains(id) || origin == "project";
        let tools = hook.tools.as_ref().map(|t| t.join(", "));
        let mut line = format!("{id}  {}", hook.event.as_str());
        if let Some(tools) = &tools {
            line.push_str(&format!(" ({tools})"));
        }
        line.push_str(&format!("  {origin}"));
        if !hook.enabled {
            line.push_str("  disabled");
        }
        if project {
            line.push_str(" [project]");
        }
        text.push_str(&line);
        text.push('\n');
        rows.push(json!({
            "id": id,
            "event": hook.event.as_str(),
            "tools": hook.tools,
            "enabled": hook.enabled,
            "origin": origin,
            "project": project,
        }));
    }
    Ok(Reply::plain(text.trim_end()).with_data(json!({ "hooks": rows })))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};

    #[test]
    fn lists_hooks_without_their_command() {
        let mut ctx = ctx();
        assert_eq!(reply(&ctx, "/hooks"), ("no hooks configured".into(), false));
        ctx.loaded.config = serde_json::from_value(serde_json::json!({
            "hooks": {
                "fmt": {"event": "post_tool", "command": "fmt SECRET", "tools": ["edit", "write"]},
                "log": {"event": "turn_end", "command": "x", "enabled": false},
            },
        }))
        .unwrap();
        ctx.loaded.project_hooks.insert("fmt".into());
        let (text, error) = reply(&ctx, "/hooks");
        assert!(!error);
        assert_eq!(
            text,
            "fmt  post_tool (edit, write)  user [project]\nlog  turn_end  user  disabled"
        );
        assert!(!text.contains("SECRET"));
    }
}
