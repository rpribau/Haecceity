//! `/learn`: a turn of the hidden `learn` agent that writes lessons to `learned.md` (F12). The
//! turn itself is `Op::RunCommand` in `run.rs`; a user's `command.learn` replaces it.

use hae_protocol::commands::{Class, CommandDef, Group, Run};

use super::Builtin;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "learn",
        aliases: &["refine"],
        summary: "write lessons from this session to learned.md",
        group: Group::Memory,
        class: Class::Prompt,
        run: Run::Turn,
        ..CommandDef::DEFAULT
    },
    run: None,
};
