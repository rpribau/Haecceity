//! `/skills`: the trust screen with installed skills only (TR4): each one from hae's store
//! or a Hermes hub, pending until approved for its content.

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::{Op, TrustKind};

use super::{Command, FRONTEND};

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "skills",
        summary: "skills: their approval, the list, info <name>, reload",
        args: "[list|info <name>|reload]",
        group: Group::Extensions,
        busy: Busy::Now,
        // Hidden like `/trust` and `/mcp` (a row would push the popup's first screen, CMD-P0 §1).
        hidden: true,
        ..FRONTEND
    },
    // One command, two halves, as `/mcp` (TR3 decision 17): without arguments the trust screen
    // filtered to installed skills opens and the engine's list lands in the transcript behind it;
    // with arguments (`list`, `info <name>`) only the engine answers (SK4).
    run: |s, args| {
        if args.trim().is_empty() {
            s.open_trust(Some(TrustKind::Skill));
        }
        Some(Some(Op::Command {
            name: "skills".into(),
            args: args.trim().to_owned(),
        }))
    },
};
