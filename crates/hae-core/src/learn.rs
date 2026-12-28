//! `/learn` and `.hae/learned.md` (docs/design/V0.1-EXTENSIONS.md §B6 item 3): the
//! built-in template run with the hidden `learn` agent, and the capped file loaded into the prompt.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::ledger::TurnRecord;

/// Project-relative path of the learned instructions (also the `learn` agent's edit ask pattern).
pub const LEARNED_FILE: &str = ".hae/learned.md";
/// Bytes of `learned.md` loaded into the prompt.
pub const LEARNED_CAP: usize = 4096;

/// The `/learn` user message; `{summary}` and `{root}` (absolute project root) are filled by [`learn_prompt`].
const TEMPLATE: &str = "Review this conversation for mistakes that cost steps or failed: tool errors, repeated or rejected calls, wrong
assumptions about this project. The harness counted: {summary}.
If one to three short instructions would have prevented them in future sessions in this project, write them;
otherwise say that nothing should be learned. Each instruction is one line of at most 200 characters, specific to
this project (commands, paths, conventions), not general advice, and not already in AGENTS.md or
.hae/learned.md. Append them to {root}/.hae/learned.md (create it if needed) with the edit or write
tool: only the instruction lines, no heading, no blank line, no explanation. You cannot run commands in this turn.
Then show the lines you added.";

/// The `/learn` message for the turns this engine finished (its in-memory ledger counts).
pub(crate) fn learn_prompt(turns: &[TurnRecord], project_root: &Path) -> String {
    TEMPLATE
        .replace("{summary}", &summary(turns))
        .replace("{root}", &project_root.display().to_string())
}

/// One line of counts: turns by end, steps, tool calls and errors, reminders, unknown tools.
fn summary(turns: &[TurnRecord]) -> String {
    if turns.is_empty() {
        return "no finished turns in this session".to_owned();
    }
    let mut ends: BTreeMap<&str, u32> = BTreeMap::new();
    let mut total = TurnRecord::default();
    for t in turns {
        *ends.entry(&t.end).or_default() += 1;
        total.steps += t.steps;
        for (map, add) in [
            (&mut total.tool_calls, &t.tool_calls),
            (&mut total.tool_errors, &t.tool_errors),
            (&mut total.reminders, &t.reminders),
        ] {
            for (k, n) in add {
                *map.entry(k.clone()).or_default() += n;
            }
        }
        total.unknown_tools.extend(t.unknown_tools.iter().cloned());
        total.doom_asks += t.doom_asks;
        total.hook_blocks += t.hook_blocks;
        total.rejections += t.rejections;
    }
    let list = |map: &BTreeMap<String, u32>| -> String {
        if map.is_empty() {
            return "none".to_owned();
        }
        let items: Vec<String> = map.iter().map(|(k, n)| format!("{k} {n}")).collect();
        items.join(", ")
    };
    let ends: Vec<String> = ends.iter().map(|(e, n)| format!("{n} {e}")).collect();
    let unknown = if total.unknown_tools.is_empty() {
        "none".to_owned()
    } else {
        total.unknown_tools.join(", ")
    };
    format!(
        "{} turns ({}), {} steps; tool calls: {}; tool errors: {}; reminders: {}; unknown tools: {}; \
         doom-loop asks {}, hook blocks {}, permission rejections {}",
        turns.len(),
        ends.join(", "),
        total.steps,
        list(&total.tool_calls),
        list(&total.tool_errors),
        list(&total.reminders),
        unknown,
        total.doom_asks,
        total.hook_blocks,
        total.rejections
    )
}

/// `<project_root>/.hae/learned.md` cut at the last line break within [`LEARNED_CAP`]
/// bytes, and the warning when it was cut. `None` when the file is missing or unreadable; empty
/// content and a warning when it resolves outside the project (T25-001).
pub fn read_learned(project_root: &Path) -> Option<(PathBuf, String, Option<String>)> {
    let path = hae_config::legacy::project_path(project_root, LEARNED_FILE);
    // A project file symlinked out of the project is not read (T25-001); T90-002: judged on what
    // was opened, and read through it.
    let mut content = match hae_config::opened::read_text_in(project_root, &path) {
        Ok((real, _)) if crate::run::no_read_place(&real, project_root) => {
            let warning = format!("{LEARNED_FILE} is a file the model may not read; ignored");
            return Some((path, String::new(), Some(warning)));
        }
        Ok((_, content)) => content,
        Err(e) if e.to_string() == hae_config::opened::ENV_FILE => {
            let warning = format!("{LEARNED_FILE} is {e}; ignored");
            return Some((path, String::new(), Some(warning)));
        }
        Err(e) if e.to_string() == hae_config::opened::OUTSIDE => {
            let warning = format!("{LEARNED_FILE} resolves outside the project; ignored");
            return Some((path, String::new(), Some(warning)));
        }
        Err(_) => return None,
    };
    if content.len() <= LEARNED_CAP {
        return Some((path, content, None));
    }
    let cut = content.as_bytes()[..LEARNED_CAP]
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| i + 1);
    content.truncate(cut);
    let warning = format!("learned.md is over 4 KiB; only the first {cut} bytes are used");
    Some((path, content, Some(warning)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_counts_the_session_turns() {
        assert_eq!(summary(&[]), "no finished turns in this session");
        let turn = |end: &str, steps| TurnRecord {
            end: end.into(),
            steps,
            tool_calls: [("edit".to_owned(), 2)].into(),
            tool_errors: [("edit".to_owned(), 1)].into(),
            ..TurnRecord::default()
        };
        let mut failed = turn("failed", 4);
        failed.unknown_tools = vec!["finish".into()];
        failed.reminders = [("repeated_error".to_owned(), 1)].into();
        failed.rejections = 1;
        assert_eq!(
            summary(&[turn("completed", 3), failed]),
            "2 turns (1 completed, 1 failed), 7 steps; tool calls: edit 4; tool errors: edit 2; \
             reminders: repeated_error 1; unknown tools: finish; doom-loop asks 0, hook blocks 0, \
             permission rejections 1"
        );
        let prompt = learn_prompt(&[], Path::new("/work/proj"));
        assert!(!prompt.contains("{summary}"));
        assert!(prompt.contains("Append them to /work/proj/.hae/learned.md "));
    }
}
