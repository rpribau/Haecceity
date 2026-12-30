//! The TUI's own slash commands: what only the screen can do (pickers, toggles, quit). One file
//! per command (its [`CommandDef`] and its handler), registered by one line in [`COMMANDS`];
//! the engine's commands come from `hae-core/src/commands/`. Recipe:
//! `docs/design/notes/CMD-P0.md`.

use hae_protocol::Op;
use hae_protocol::commands::{self as cmd, CommandDef};

use crate::AppState;

mod agent;
mod attach;
mod compact;
mod copy;
mod exit;
mod model;
mod queue;
mod skills;
mod steer;
mod stop;
mod thinking;
mod trust;

/// The registration list: one line per command, sorted by name.
const COMMANDS: &[Command] = &[
    agent::COMMAND,
    attach::COMMAND,
    compact::COMMAND,
    copy::COMMAND,
    exit::EXIT,
    trust::MCP,
    model::COMMAND,
    queue::COMMAND,
    exit::QUIT,
    skills::COMMAND,
    steer::COMMAND,
    stop::COMMAND,
    thinking::COMMAND,
    trust::TRUST,
];

/// A handler gets the state and the trimmed arguments. `None`: not taken now, the text stays in
/// the editor; `Some(op)`: taken (the editor is cleared), `op` goes to the engine.
pub(crate) type Handler = fn(&mut AppState, &str) -> Option<Option<Op>>;

pub(crate) struct Command {
    pub(crate) def: CommandDef,
    pub(crate) run: Handler,
}

/// The TUI's built-in commands, for `/help`, headless refusals and `hae commands`.
pub fn builtin_commands() -> Vec<CommandDef> {
    COMMANDS.iter().map(|c| c.def).collect()
}

pub(crate) fn find(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.def.answers_to(name))
}

/// A frontend command's definition: TUI only, run by the screen.
pub(crate) const FRONTEND: CommandDef = CommandDef {
    run: cmd::Run::Frontend,
    surfaces: cmd::Surfaces::TUI,
    ..CommandDef::DEFAULT
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_sorted_normalised_frontend_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for c in COMMANDS {
            assert_eq!(c.def.run, cmd::Run::Frontend, "{}", c.def.name);
            for name in std::iter::once(c.def.name).chain(c.def.aliases.iter().copied()) {
                assert_eq!(cmd::normalize(name), name);
                assert!(seen.insert(name), "duplicate {name}");
            }
        }
        let names: Vec<_> = COMMANDS.iter().map(|c| c.def.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "keep COMMANDS sorted by name");
    }
}
