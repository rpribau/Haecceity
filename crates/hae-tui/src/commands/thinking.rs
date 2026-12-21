//! `/thinking`: show or hide the reasoning blocks (display only; Ctrl+O does the same).

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "thinking",
        summary: "show or hide reasoning blocks",
        group: Group::Ui,
        ..FRONTEND
    },
    run,
};

fn run(s: &mut AppState, _: &str) -> Option<Option<Op>> {
    s.toggle_display_thinking();
    Some(None)
}
