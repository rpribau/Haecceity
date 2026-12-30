//! `/pwd`: where hae works. The example command of the recipe in
//! `docs/design/notes/CMD-P0.md`: one file, one line in `BUILTINS`.

use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "pwd",
        summary: "show the project root and the working directory",
        group: Group::Diagnostics,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    if ctx.loaded.no_project {
        let cwd = ctx.cwd.display().to_string();
        return Ok(
            Reply::plain(format!("{}\nworking directory: {cwd}", super::NO_FOLDER))
                .with_data(serde_json::json!({ "project_root": null, "cwd": cwd })),
        );
    }
    let root = ctx.loaded.project_root.display().to_string();
    let cwd = ctx.cwd.display().to_string();
    Ok(
        Reply::plain(format!("project root: {root}\nworking directory: {cwd}"))
            .with_data(serde_json::json!({ "project_root": root, "cwd": cwd })),
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, reply};

    #[test]
    fn shows_root_and_cwd() {
        assert_eq!(
            reply(&ctx(), "/pwd"),
            (
                "project root: /project\nworking directory: /project/src".to_owned(),
                false
            )
        );
    }
}
