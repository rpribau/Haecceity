//! `/help [name|group]`: every command of the catalog, by group, then the custom commands.

use hae_protocol::commands::{self as cmd, Busy, Class, CommandDef, Group};
use serde_json::json;

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "help",
        summary: "list the commands (/help <name or group> for some)",
        group: Group::Session,
        args: "[name|group]",
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let filter = cmd::normalize(args);
    let matches = |name: &str, aliases: &[&str], group: &str| {
        filter.is_empty()
            || group == filter
            || std::iter::once(name)
                .chain(aliases.iter().copied())
                .any(|n| cmd::normalize(n).starts_with(&filter))
    };
    let mut builtins: Vec<&CommandDef> = ctx
        .builtins
        .iter()
        .filter(|d| !d.hidden && matches(d.name, d.aliases, &group_name(d.group)))
        .collect();
    builtins.sort_by_key(|d| (d.group, d.name));
    let custom: Vec<(&String, &str, bool)> = ctx
        .loaded
        .config
        .command
        .iter()
        // a user file replacing a `Prompt` built-in is listed here too; one shadowed is not
        .filter(|(name, _)| cmd::find(&ctx.builtins, name).is_none_or(|d| d.class == Class::Prompt))
        .filter(|(name, _)| matches(name, &[], "custom"))
        .map(|(name, c)| {
            let summary = c.description.as_deref().unwrap_or("custom command");
            (name, summary, ctx.loaded.project_commands.contains(name))
        })
        .collect();
    if builtins.is_empty() && custom.is_empty() {
        return Err(format!("no command matches {args}"));
    }
    let mut text = String::new();
    let mut group = None;
    for d in &builtins {
        if group != Some(d.group) {
            group = Some(d.group);
            text.push_str(&format!("{}\n", group_name(d.group)));
        }
        let args = if d.args.is_empty() {
            String::new()
        } else {
            format!(" {}", d.args)
        };
        let mut line = format!("  /{}{args}  {}", d.name, d.summary);
        // an alias the summary already names (`(also /models)`) is not repeated
        let aliases: Vec<String> = (d.aliases.iter().map(|a| format!("/{a}")))
            .filter(|a| !d.summary.contains(a.as_str()))
            .collect();
        if !aliases.is_empty() {
            line.push_str(&format!(" (also {})", aliases.join(", ")));
        }
        if !d.surfaces.headless {
            line.push_str(" [tui]");
        }
        text.push_str(&line);
        text.push('\n');
    }
    if !custom.is_empty() {
        text.push_str("custom\n");
        for (name, summary, project) in &custom {
            let mark = if *project { " [project]" } else { "" };
            text.push_str(&format!("  /{name}  {summary}{mark}\n"));
        }
    }
    let data = json!({
        "builtins": builtins,
        "custom": custom
            .iter()
            .map(|(name, summary, project)| json!({"name": name, "summary": summary, "project": project}))
            .collect::<Vec<_>>(),
    });
    Ok(Reply::plain(text.trim_end()).with_data(data))
}

/// `session`, `extensions`, …: the group's serde name.
fn group_name(group: Group) -> String {
    serde_json::to_value(group)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};
    use hae_protocol::commands::{CommandDef, Surfaces};

    #[test]
    fn lists_groups_aliases_tui_marks_and_custom_commands() {
        let mut ctx = ctx();
        ctx.builtins.push(CommandDef {
            name: "exit",
            aliases: &["bye"],
            summary: "quit hae",
            surfaces: Surfaces::TUI,
            ..CommandDef::DEFAULT
        });
        ctx.builtins.push(CommandDef {
            name: "secret",
            summary: "hidden",
            hidden: true,
            ..CommandDef::DEFAULT
        });
        for (name, description) in [("fmt", None), ("log", Some("show the log"))] {
            ctx.loaded.config.command.insert(
                name.into(),
                serde_json::from_value(
                    serde_json::json!({"template": "t", "description": description}),
                )
                .unwrap(),
            );
        }
        ctx.loaded.project_commands.insert("log".into());
        let (text, error) = reply(&ctx, "/help");
        assert!(!error);
        assert!(text.starts_with("session\n"), "{text}");
        assert!(
            text.contains("  /exit  quit hae (also /bye) [tui]"),
            "{text}"
        );
        assert!(
            text.contains("  /help [name|group]  list the commands"),
            "{text}"
        );
        assert!(
            text.contains("memory\n  /init [focus]  create or update AGENTS.md")
                && text.contains("from the project's files\n  /knowledge [open <name> |")
                && text.contains("status, reject, rebuild, purge\n  /learn  write lessons"),
            "{text}"
        );
        assert!(
            text.ends_with("custom\n  /fmt  custom command\n  /log  show the log [project]"),
            "{text}"
        );
        assert!(!text.contains("secret"), "{text}");
        // a filter by name prefix, alias or group
        assert_eq!(reply(&ctx, "/help vers").0.lines().count(), 2);
        assert!(reply(&ctx, "/help bye").0.contains("/exit"));
        assert!(reply(&ctx, "/help custom").0.starts_with("custom\n"));
        assert_eq!(
            reply(&ctx, "/help nothing"),
            ("no command matches nothing".to_owned(), true)
        );
    }
}
