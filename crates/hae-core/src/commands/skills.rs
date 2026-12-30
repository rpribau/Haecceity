//! `/skills [list]` and `/skills info <name>` (SK4): every skill with its source and status, the
//! rows of `hae extensions`, plus each installed skill's approval as the engine checked it
//! just before answering (`run.rs`, `Live::installed_approved`). In the TUI, `/skills` without
//! arguments also opens the trust screen filtered to skills (TR4); see `docs/design/notes/SK4.md`.
//! Readiness is checked against the built-in tools (MCP tools count when a skill is used).
//! `/skills reload` (SK5): the engine loads the config files again and swaps its skills before it
//! answers (`run.rs`, `Engine::reload_skills`); a reload approves nothing, see
//! `docs/design/notes/SKR.md`.

use hae_config::{BUILTIN_TOOLS, INSTALLED_STATUS, SkillInfo, display_path, readiness};
use hae_protocol::commands::{CommandDef, Group, normalize};
use hae_protocol::visible;

use super::{Builtin, CommandCtx, Reply};

pub(crate) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "skills",
        summary: "list the skills with their status; info <name> for one; reload",
        group: Group::Extensions,
        args: "[list|info <name>|reload]",
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /skills [list|info <name>|reload]";

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.as_slice() {
        [] | ["list"] => Ok(list(ctx)),
        ["info", name] => info(ctx, name),
        ["reload"] => match &ctx.live.skills_reload {
            Some(Ok(text)) => Ok(Reply::plain(text.clone()).with_data(list(ctx).data)),
            Some(Err(e)) => Err(e.clone()),
            None => Err("/skills reload needs a running engine".to_owned()),
        },
        _ => Err(USAGE.to_owned()),
    }
}

/// How the user and the model may use a skill.
fn invocation(skill: &SkillInfo) -> &'static str {
    match (skill.user_invocable(), skill.model_invocable()) {
        (true, true) => "/name and the model",
        (true, false) => "/name only (disable-model-invocation)",
        (false, true) => "the model only (user-invocable: false)",
        (false, false) => "nobody (user-invocable: false, disable-model-invocation)",
    }
}

/// The installed skill named `name`: its trust id and whether it is approved now.
fn installed<'a>(
    ctx: &'a CommandCtx,
    name: &str,
) -> Option<(&'a hae_config::InstalledSkill, bool)> {
    let skill = ctx
        .loaded
        .installed_skills
        .iter()
        .find(|i| normalize(&i.skill.name) == normalize(name))?;
    let approved = ctx
        .live
        .installed_approved
        .get(&skill.id)
        .copied()
        .unwrap_or(false);
    Some((skill, approved))
}

fn installed_status(approved: bool) -> String {
    match approved {
        true => "installed, approved".to_owned(),
        false => INSTALLED_STATUS.to_owned(),
    }
}

/// The status of a loaded skill: `ready`, or what it needs.
fn status(skill: &SkillInfo) -> String {
    match readiness(skill, BUILTIN_TOOLS) {
        Ok(()) => "ready".to_owned(),
        Err(needs) => needs,
    }
}

fn list(ctx: &CommandCtx) -> Reply {
    let root = &ctx.loaded.project_root;
    let mut rows: Vec<[String; 3]> = Vec::new();
    // S1: what each loaded skill still needs, by row.
    let mut needs: Vec<Option<String>> = Vec::new();
    for source in ctx.loaded.sources.iter().filter(|s| s.kind == "skill") {
        let path = source
            .path
            .as_ref()
            .map_or_else(|| format!("{:?}", source.origin), |p| display_path(p, root));
        let loaded = ctx
            .loaded
            .skills
            .iter()
            .find(|s| Some(&s.file) == source.path.as_ref());
        let state = match (source.status.as_str(), loaded) {
            ("ok", Some(skill)) => status(skill),
            (INSTALLED_STATUS, _) => installed(ctx, &source.name)
                .map_or_else(|| source.status.clone(), |(_, ok)| installed_status(ok)),
            (other, _) => other.to_owned(),
        };
        needs.push(
            loaded
                .and_then(|skill| readiness(skill, BUILTIN_TOOLS).err())
                .map(|n| visible(&n)),
        );
        rows.push([visible(&source.name), visible(&path), state]);
    }
    if rows.is_empty() {
        return Reply::plain(
            "no skills found (see https://github.com/rpribau/Haecceity/blob/main/docs/EXTENSIONS.md §5)",
        );
    }
    let width = |c: usize| rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0) + 2;
    let (w0, w1) = (width(0), width(1));
    let text: Vec<String> = rows
        .iter()
        .map(|[name, path, state]| format!("{name:<w0$}{path:<w1$}{state}"))
        .collect();
    let data: Vec<_> = rows
        .iter()
        .zip(&needs)
        .map(|([name, path, state], needs)| {
            serde_json::json!({"name": name, "path": path, "status": state, "needs": needs})
        })
        .collect();
    Reply::plain(text.join("\n")).with_data(serde_json::json!({ "skills": data }))
}

fn info(ctx: &CommandCtx, name: &str) -> Result<Reply, String> {
    let held = installed(ctx, name);
    let skill = ctx
        .loaded
        .skills
        .iter()
        .find(|s| normalize(&s.name) == normalize(name))
        .or(held.map(|(i, _)| &i.skill))
        .ok_or_else(|| format!("no skill {} (/skills lists them)", visible(name)))?;
    let mut lines = vec![
        format!("name: {}", skill.name),
        format!("description: {}", visible(&skill.description)),
        format!(
            "file: {}",
            visible(&display_path(&skill.file, &ctx.loaded.project_root))
        ),
    ];
    let mut optional = |label: &str, values: &[String]| {
        if !values.is_empty() {
            lines.push(format!("{label}: {}", visible(&values.join(", "))));
        }
    };
    optional("version", skill.version.as_slice());
    optional("authors", &skill.authors);
    optional("platforms", &skill.platforms);
    optional("tags", &skill.tags);
    if let Some(hint) = skill.argument_hint() {
        lines.push(format!("arguments: {}", visible(hint)));
    }
    lines.push(format!("invoked by: {}", invocation(skill)));
    match held {
        Some((installed, approved)) => {
            lines.push(format!(
                "installed from: {} ({})",
                visible(&installed.source),
                visible(&installed.trust_level)
            ));
            lines.push(format!("status: {}", installed_status(approved)));
        }
        None => lines.push(format!("status: {}", status(skill))),
    }
    Ok(Reply::plain(lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};

    #[test]
    fn usage_and_empty_list() {
        let c = ctx();
        assert_eq!(
            reply(&c, "/skills"),
            (
                "no skills found (see https://github.com/rpribau/Haecceity/blob/main/docs/EXTENSIONS.md §5)".to_owned(),
                false
            )
        );
        assert_eq!(reply(&c, "/skills nope"), (super::USAGE.to_owned(), true));
        assert_eq!(
            reply(&c, "/skills info x\u{1b}[31m"),
            (
                "no skill x\\u{1b}[31m (/skills lists them)".to_owned(),
                true
            )
        );
    }
}
