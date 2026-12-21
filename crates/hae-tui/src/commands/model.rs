//! `/model [id]` (also `/models`): set the model, or open the model and thinking picker (U4).

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "model",
        aliases: &["models"],
        summary: "choose the model and thinking level (also /models)",
        group: Group::Model,
        args: "[id]",
        ..FRONTEND
    },
    run,
};

fn run(s: &mut AppState, args: &str) -> Option<Option<Op>> {
    if !args.is_empty() {
        return Some(Some(Op::SetModel {
            model: args.to_owned(),
            thinking: None,
            reasoning_budget: None,
        }));
    }
    // The picker waits for a queued prompt's turn (`docs/design/V0.2-UX.md`).
    if !s.queued.is_empty() {
        return None;
    }
    s.open_picker();
    Some(None)
}
