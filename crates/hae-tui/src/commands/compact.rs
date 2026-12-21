//! `/compact [focus]`: summarise the history now, keeping what `focus` names (CM6).

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "compact",
        summary: "summarise the session now",
        group: Group::Context,
        args: "[focus]",
        ..FRONTEND
    },
    run,
};

fn run(_: &mut AppState, focus: &str) -> Option<Option<Op>> {
    Some(Some(if focus.is_empty() {
        Op::Compact
    } else {
        Op::CompactFocus {
            focus: focus.to_owned(),
        }
    }))
}
