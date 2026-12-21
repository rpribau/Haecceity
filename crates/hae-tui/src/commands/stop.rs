//! `/stop`: interrupt the running turn, as Esc does. Runs while a turn runs.

use hae_protocol::Op;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "stop",
        summary: "interrupt the running turn (as Esc)",
        group: Group::Session,
        busy: Busy::Now,
        // only useful while a turn runs, when the (idle-only) popup is closed
        hidden: true,
        ..FRONTEND
    },
    run,
};

fn run(s: &mut AppState, _: &str) -> Option<Option<Op>> {
    if s.busy {
        return Some(Some(Op::Interrupt));
    }
    s.notice("nothing to stop", false);
    Some(None)
}
