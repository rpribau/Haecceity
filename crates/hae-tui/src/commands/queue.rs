//! `/queue`: list the prompts typed while a turn runs, waiting for their turn. Runs while a
//! turn runs.

use hae_protocol::Op;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Command, FRONTEND};
use crate::AppState;

pub(super) const COMMAND: Command = Command {
    def: CommandDef {
        name: "queue",
        summary: "list the prompts waiting for the running turn",
        group: Group::Session,
        busy: Busy::Now,
        // only useful while a turn runs, when the (idle-only) popup is closed
        hidden: true,
        ..FRONTEND
    },
    run,
};

/// Longest part of a prompt's first line shown.
const SHOWN: usize = 80;

fn run(s: &mut AppState, _: &str) -> Option<Option<Op>> {
    let text = if s.queued.is_empty() {
        "no queued prompts".to_owned()
    } else {
        let rows: Vec<String> = s
            .queued
            .iter()
            .enumerate()
            .map(|(i, (prompt, _))| {
                let first = prompt.lines().next().unwrap_or_default();
                let mut row: String = first.chars().take(SHOWN).collect();
                if row.len() < prompt.len() {
                    row.push('…');
                }
                format!("  {}. {row}", i + 1)
            })
            .collect();
        format!("queued prompts ({}):\n{}", rows.len(), rows.join("\n"))
    };
    s.notice(&text, false);
    Some(None)
}
