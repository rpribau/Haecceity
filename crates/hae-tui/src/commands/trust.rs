//! `/trust` and `/mcp`: open the trust screen (TRUST-WITHOUT-CODE §5), all items or MCP servers
//! only. `Control` class: no file may define or shadow them. Works during a turn.

use hae_protocol::Op;
use hae_protocol::TrustKind;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const TRUST: Command = Command {
    def: CommandDef {
        name: "trust",
        summary: "review and approve the project's code (servers, hooks, commands)",
        group: Group::Extensions,
        busy: Busy::Now,
        // The notice line names `/trust`; a popup row would push the first screen (CMD-P0 §1).
        hidden: true,
        ..FRONTEND
    },
    run: |s, _| open(s, None),
};

/// `/mcp` is one command with two halves: the engine's (MC3: list, `reconnect`, `enable`,
/// `disable`, through `Op::Command`) and this screen's (the trust decisions on project servers).
/// Without arguments it opens the screen filtered to MCP servers and asks the engine for the
/// list (its reply is in the transcript behind the screen); with arguments only the engine acts.
/// A reconnect or enable never starts a server whose trust state is pending or rejected.
pub(super) const MCP: Command = Command {
    def: CommandDef {
        name: "mcp",
        summary: "MCP servers: their approval, the list, reconnect, enable or disable one",
        group: Group::Extensions,
        args: "[reconnect|enable|disable <server>]",
        busy: Busy::Now,
        // The notice line names `/trust`; a popup row would push the first screen (CMD-P0 §1).
        hidden: true,
        ..FRONTEND
    },
    run: |s, args| {
        if args.trim().is_empty() {
            s.open_trust(Some(TrustKind::Mcp));
        }
        Some(Some(Op::Command {
            name: "mcp".into(),
            args: args.trim().to_owned(),
        }))
    },
};

fn open(s: &mut AppState, filter: Option<TrustKind>) -> Option<Option<Op>> {
    s.open_trust(filter);
    Some(None)
}
