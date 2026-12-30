//! `/steer <text>`: redirect the running turn, for a terminal that reports neither Ctrl+S nor
//! Ctrl+Enter (docs/design/ATTACH-STEER-IMAGES.md §9.5).

use hae_protocol::Op;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "steer",
        summary: "stop what runs and follow this now",
        args: "<text>",
        takes_args: true,
        group: Group::Session,
        busy: Busy::Now,
        // only useful while a turn runs, when the (idle-only) popup is closed
        hidden: true,
        ..FRONTEND
    },
    run,
};

fn run(s: &mut AppState, args: &str) -> Option<Option<Op>> {
    if args.is_empty() {
        s.notice("usage: /steer <text>", false);
        return Some(None);
    }
    Some(s.steer(args.to_owned()))
}
