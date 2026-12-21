//! `/plugins`: the plugins found, with version, what they add and their origin; project ones
//! marked.

use hae_config::ConfigOrigin;
use hae_protocol::commands::{Busy, CommandDef, Group};
use serde_json::json;

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "plugins",
        summary: "list the plugins and what each adds",
        group: Group::Extensions,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let plugins = &ctx.loaded.plugins;
    if plugins.is_empty() {
        return Ok(Reply::plain("no plugins").with_data(json!({ "plugins": [] })));
    }
    let mut text = String::new();
    let mut rows = Vec::new();
    for p in plugins {
        let project = p.origin == ConfigOrigin::Project;
        let disabled = ctx
            .loaded
            .sources
            .iter()
            .any(|s| s.kind == "plugin" && s.name == p.name && s.status == "disabled");
        let dir = hae_config::display_path(&p.dir, &ctx.loaded.project_root);
        let version = p
            .version
            .as_deref()
            .map(|v| format!(" {v}"))
            .unwrap_or_default();
        let adds = if p.kinds.is_empty() {
            "nothing".to_owned()
        } else {
            p.kinds.join(", ")
        };
        let mut line = format!("{}{version}  adds {adds}  {dir}", p.name);
        if disabled {
            line.push_str("  disabled");
        }
        if project {
            line.push_str(" [project]");
        }
        text.push_str(&line);
        text.push('\n');
        rows.push(json!({
            "name": p.name,
            "version": p.version,
            "kinds": p.kinds,
            "dir": dir,
            "disabled": disabled,
            "project": project,
        }));
    }
    Ok(Reply::plain(text.trim_end()).with_data(json!({ "plugins": rows })))
}

#[cfg(test)]
mod tests {
    use hae_config::{ConfigOrigin, PluginInfo};

    use super::super::test_support::{ctx, reply};

    #[test]
    fn lists_plugins_with_project_ones_marked() {
        let mut ctx = ctx();
        assert_eq!(reply(&ctx, "/plugins"), ("no plugins".into(), false));
        ctx.loaded.plugins = vec![
            PluginInfo {
                name: "lint".into(),
                version: Some("1.2.0".into()),
                dir: "/project/.hae/plugins/lint".into(),
                origin: ConfigOrigin::Project,
                kinds: vec!["hook", "command"],
            },
            PluginInfo {
                name: "notes".into(),
                version: None,
                dir: "/home/u/.config/hae/plugins/notes".into(),
                origin: ConfigOrigin::Global,
                kinds: vec![],
            },
        ];
        let (text, error) = reply(&ctx, "/plugins");
        assert!(!error);
        assert_eq!(
            text,
            "lint 1.2.0  adds hook, command  .hae/plugins/lint [project]\n\
             notes  adds nothing  /home/u/.config/hae/plugins/notes"
        );
    }
}
