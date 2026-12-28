//! `/attach find <text>`: the files and folders a front end's finder offers
//! (docs/design/ATTACH-STEER-IMAGES.md §12.4). AT1's stub; AT3a and AT3b write it.

use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "attach",
        summary: "find a file or folder to attach",
        args: "find <text> [--json]",
        takes_args: true,
        group: Group::Session,
        busy: Busy::Now,
        hidden: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(_: &CommandCtx, _: &str) -> Result<Reply, String> {
    Err("/attach is not available yet".into())
}
