//! `/exit` and `/quit`: two popup rows (U2), one handler.

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

const DEF: CommandDef = CommandDef {
    name: "exit",
    summary: "quit hae",
    group: Group::Session,
    ..FRONTEND
};

pub(super) const EXIT: Command = Command { def: DEF, run };

pub(super) const QUIT: Command = Command {
    def: CommandDef {
        name: "quit",
        ..DEF
    },
    run,
};

fn run(s: &mut AppState, _: &str) -> Option<Option<Op>> {
    Some(s.shutdown())
}
