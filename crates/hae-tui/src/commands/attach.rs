//! `/attach`: what goes with the next message (docs/design/ATTACH-STEER-IMAGES.md §5.2). The
//! screen keeps the list; the engine's command of the same name answers the finder and the
//! folder's facts (`crate::attach`).

use hae_protocol::Op;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "attach",
        summary: "add a file, a folder, a picture or a page to the next message",
        args: "[<path or address> | drop <n> | clear]",
        takes_args: true,
        group: Group::Session,
        busy: Busy::Now,
        ..FRONTEND
    },
    run,
};

fn run(s: &mut AppState, args: &str) -> Option<Option<Op>> {
    s.attach_command(args);
    Some(None)
}
