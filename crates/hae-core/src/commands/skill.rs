//! `/skill <name> [text]`: invoke a skill by name (SK4), the long form of `/<name> [text]`. The
//! turn is `Op::RunCommand` in `run.rs` (`Engine::skill_invocation`): the same rules as `/<name>`.

use hae_protocol::commands::{CommandDef, Group, Run};

use super::Builtin;

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "skill",
        summary: "load a skill and send it with your text as one message",
        group: Group::Extensions,
        args: "<name> [text]",
        takes_args: true,
        run: Run::Turn,
        ..CommandDef::DEFAULT
    },
    run: None,
};
