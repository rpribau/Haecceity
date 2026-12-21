//! `/agent [name]`: switch the primary agent, or show the choices (T29-004).

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "agent",
        summary: "switch to another agent",
        group: Group::Session,
        args: "[name]",
        takes_args: true,
        ..FRONTEND
    },
    run,
};

fn run(s: &mut AppState, args: &str) -> Option<Option<Op>> {
    if args.is_empty() {
        s.show_choices("agent");
        return Some(None);
    }
    Some(Some(Op::SetAgent {
        name: args.to_owned(),
    }))
}
