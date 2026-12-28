//! `/snippet`: the person's prompt snippets (docs/design/ATTACH-STEER-IMAGES.md §8.2). Its writing
//! forms (`save`, `delete`) are a person's acts. AT1's stub; AT7 writes it.

use hae_protocol::commands::{CommandDef, Group};

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "snippet",
        summary: "list, show, save or delete your prompt snippets",
        args: "[show <name> | save <name> [--description <d>] <text> | delete <name>] [--json]",
        takes_args: true,
        group: Group::Extensions,
        hidden: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(_: &CommandCtx, _: &str) -> Result<Reply, String> {
    Err("/snippet is not available yet".into())
}
