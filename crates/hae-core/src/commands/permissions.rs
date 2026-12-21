//! `/permissions`: the permission mode, the built-in asks every mode keeps (the floor) and the
//! configured rules, project-layer rules marked `project`. Show only: no command adds a rule.

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::{PermissionMode, PermissionRule, Ruleset};

use super::{Builtin, CommandCtx, Reply};
use crate::permission::default_ruleset;
use crate::run::lock;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "permissions",
        summary: "show the permission mode and rules",
        group: Group::Modes,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let config = &ctx.loaded.config;
    let agent = ctx.live.agent.as_str();
    let agent_rules = config.agent.get(agent).map(|a| &a.permission.0);
    let trusted_agent = ctx.loaded.trusted_agent_permission.get(agent);
    let mut text = format!(
        "mode: {}\nbuilt-in rules (a project layer cannot loosen them):\n",
        lock(&ctx.mode).as_str()
    );
    let floor = default_ruleset();
    let global = rows(&config.permission.0.0, &ctx.loaded.trusted_permission);
    let empty = Ruleset::default();
    let agent_rows = rows(
        agent_rules.map_or(&[][..], |r| &r.0[..]),
        trusted_agent.unwrap_or(&empty),
    );
    for rule in &floor.0 {
        text.push_str(&line(rule, false));
    }
    for (title, rules) in [
        ("rules (last match wins)".to_owned(), &global),
        (format!("agent {agent} rules"), &agent_rows),
    ] {
        text.push_str(&format!("{title}:\n"));
        if rules.is_empty() {
            text.push_str("  none\n");
        }
        for (rule, project) in rules {
            text.push_str(&line(rule, *project));
        }
    }
    text.push_str("change the mode with /mode or shift+tab; rules live in the config");
    let json = |rules: &[(&PermissionRule, bool)], at: &str| {
        rules
            .iter()
            .map(|(r, project)| {
                let (origin, path) = rule_origin(ctx, r, at);
                serde_json::json!({ "rule": r, "project": project, "origin": origin, "path": path })
            })
            .collect::<Vec<_>>()
    };
    let start_mode = config.tui.permission_mode.unwrap_or(PermissionMode::Manual);
    Ok(Reply::plain(text).with_data(serde_json::json!({
        "mode": lock(&ctx.mode).as_str(),
        "start_mode": start_mode.as_str(),
        "floor": floor.0,
        "rules": json(&global, "permission"),
        "agent": agent,
        "agent_rules": json(&agent_rows, &format!("agent.{agent}.permission")),
    })))
}

/// S1: the layer that set `rule` under `at` (`permission`, `agent.<name>.permission`): its
/// own `permission.<key>.<pattern>` entry, else the last layer that set any `<key>` rule (a
/// `~` pattern is stored expanded), else the whole section's.
fn rule_origin(
    ctx: &CommandCtx,
    rule: &PermissionRule,
    at: &str,
) -> (&'static str, Option<String>) {
    let loaded = &ctx.loaded;
    let key = format!("{at}.{}", rule.permission);
    let exact = format!("{key}.{}", rule.pattern);
    let layer = [exact.as_str(), &key, at]
        .into_iter()
        .find_map(|k| loaded.key_layers.get(k))
        .and_then(|i| loaded.layers.get(*i))
        .or_else(|| loaded.layer_of(&key));
    super::config::origin_code(loaded, layer)
}

/// Each rule, and whether a project layer set it (it is absent from the non-project rules).
fn rows<'a>(rules: &'a [PermissionRule], trusted: &Ruleset) -> Vec<(&'a PermissionRule, bool)> {
    rules.iter().map(|r| (r, !trusted.0.contains(r))).collect()
}

fn line(rule: &PermissionRule, project: bool) -> String {
    let action = serde_json::to_value(rule.action).unwrap_or_default();
    let action = action.as_str().unwrap_or("?");
    let mark = if project { "  (project)" } else { "" };
    format!("  {} {}: {action}{mark}\n", rule.permission, rule.pattern)
}

#[cfg(test)]
mod tests {
    use hae_protocol::{PermissionAction, PermissionMode, PermissionRule, Ruleset};

    use super::super::test_support::{ctx, reply};
    use crate::run::lock;

    fn rule(permission: &str, pattern: &str, action: PermissionAction) -> PermissionRule {
        PermissionRule {
            permission: permission.into(),
            pattern: pattern.into(),
            action,
        }
    }

    #[test]
    fn shows_mode_floor_and_marks_project_rules() {
        let mut ctx = ctx();
        *lock(&ctx.mode) = PermissionMode::Plan;
        let mine = rule("bash", "git push*", PermissionAction::Ask);
        let theirs = rule("edit", "*", PermissionAction::Allow);
        ctx.loaded.config.permission.0 = Ruleset(vec![mine.clone(), theirs]);
        ctx.loaded.trusted_permission = Ruleset(vec![mine]);
        ctx.live.agent = "build".into();
        let (text, error) = reply(&ctx, "/permissions");
        assert!(!error);
        assert!(text.starts_with("mode: plan\nbuilt-in rules"), "{text}");
        assert!(text.contains("  project_code *: ask\n"), "{text}");
        assert!(
            text.contains(
                "rules (last match wins):\n  bash git push*: ask\n  edit *: allow  (project)\n"
            ),
            "{text}"
        );
        assert!(text.contains("agent build rules:\n  none\n"), "{text}");
    }
}
