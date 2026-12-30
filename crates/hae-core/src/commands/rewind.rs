//! `/rewind`, `/undo`, `/redo`, and what `/retry` shares with them (docs/design/REWIND.md §4, §9): what the person asks for, and the
//! words of the answers. The engine runs them itself (`run/going_back.rs`), since they change its
//! session; the op router refuses them while a turn runs or a message waits.

use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::{
    BackHow, FileBack, FileLeft, LeftWhy, RecordState, RewindList, RewindPlan, RewindWhat, WentBack,
};

use super::mode::INTERACTIVE;
use super::{Builtin, CommandCtx, Reply, builtin};

pub(crate) const TURN_RUNS: &str = "A turn is running. Stop it first (Esc), then go back.";
pub(crate) const WAITS: &str =
    "A message is waiting to start. Let it run or stop it, then go back.";
pub(crate) const ELSEWHERE: &str = "This chat was taken back in another window. Open it again \
     there (/resume): what this window did since is not saved.";
pub(crate) const OLD_LIST: &str = "The chat changed since this list was made. Look again.";
pub(crate) const OLD_PLAN: &str = "The files changed since they were shown. Look again.";
pub(crate) const NO_REDO: &str = "Nothing to bring back.";
pub(crate) const REDO_OVER: &str = "Nothing to bring back: you sent a message after going back.";
pub(crate) const TWENTY: &str =
    "You went back 20 times without sending a message. Send one, or /redo.";
const FIRST: &str = "After this, Haecceity 0.3.1 and older cannot open this chat.";

pub(super) const REWIND: Builtin = Builtin {
    def: CommandDef {
        name: "rewind",
        summary: "go back to before one of your messages",
        args: "[<n> [--is <id>] [--chat | --files] [--force <hash>]] [--json]",
        ..DEF
    },
    run: Some(engine_only),
};

pub(super) const UNDO: Builtin = Builtin {
    def: CommandDef {
        name: "undo",
        summary: "take back the last turn and what its edits changed",
        ..DEF
    },
    run: Some(engine_only),
};

pub(super) const REDO: Builtin = Builtin {
    def: CommandDef {
        name: "redo",
        summary: "bring back what you just took back",
        ..DEF
    },
    run: Some(engine_only),
};

pub(super) const DEF: CommandDef = CommandDef {
    group: Group::Session,
    surfaces: INTERACTIVE,
    ..CommandDef::DEFAULT
};

/// The engine takes these commands before their handler is asked.
pub(super) fn engine_only(_: &CommandCtx, _: &str) -> Result<Reply, String> {
    Err("only the engine of an open chat can go back in it".into())
}

/// The canonical name when `name` is one of the four commands that go back.
pub(crate) fn goes_back(name: &str) -> Option<&'static str> {
    let name = builtin(name)?.def.name;
    ["rewind", "undo", "redo", "retry"]
        .contains(&name)
        .then_some(name)
}

/// What the person asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    List,
    /// What going back to before the turn would do.
    Plan(u32),
    Back(Back),
    Redo,
    /// `/retry`; `yes`: also when the turn ran a command or reached outside.
    Again {
        yes: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Back {
    /// `None`: the last one.
    pub turn: Option<u32>,
    /// What the list gave for the turn.
    pub is: Option<String>,
    pub what: RewindWhat,
    pub force: Option<String>,
    /// `/retry`: the turn's first message stays, and starts it again.
    pub again: bool,
}

/// `args` of `/rewind`, `/undo`, `/redo` or `/retry` (the canonical `name`), less `--json`.
pub(crate) fn parse(name: &str, args: &str) -> Result<Ask, String> {
    let usage = || match name {
        "rewind" => format!("usage: /rewind {}", REWIND.def.args),
        "retry" => "usage: /retry [--yes]".to_owned(),
        _ => format!("/{name} takes no arguments"),
    };
    let mut words = args.split_whitespace().filter(|w| *w != "--json");
    let mut back = Back {
        turn: None,
        is: None,
        what: RewindWhat::All,
        force: None,
        again: false,
    };
    match name {
        "rewind" => {}
        "retry" => {
            return match (words.next(), words.next()) {
                (None, _) => Ok(Ask::Again { yes: false }),
                (Some("--yes"), None) => Ok(Ask::Again { yes: true }),
                _ => Err(usage()),
            };
        }
        _ if words.next().is_some() => return Err(usage()),
        "redo" => return Ok(Ask::Redo),
        _ => return Ok(Ask::Back(back)),
    }
    while let Some(word) = words.next() {
        match word {
            "--is" if back.is.is_none() => {
                back.is = Some(words.next().ok_or_else(usage)?.to_owned());
            }
            "--force" if back.force.is_none() => {
                back.force = Some(words.next().ok_or_else(usage)?.to_owned());
            }
            "--chat" if back.what == RewindWhat::All => back.what = RewindWhat::Chat,
            "--files" if back.what == RewindWhat::All => back.what = RewindWhat::Files,
            n if back.turn.is_none() => back.turn = Some(n.parse().map_err(|_| usage())?),
            _ => return Err(usage()),
        }
    }
    match back {
        Back {
            turn: Some(n),
            is: None,
            ..
        } => Ok(Ask::Plan(n)),
        Back { turn: Some(_), .. } => Ok(Ask::Back(back)),
        _ if back.is.is_none() && back.force.is_none() && back.what == RewindWhat::All => {
            Ok(Ask::List)
        }
        _ => Err(usage()),
    }
}

/// `1 turn`, `3 turns`.
pub(super) fn count(n: u32, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub(crate) fn no_such_turn(has: usize, asked: u32) -> String {
    format!(
        "This chat has {}; turn {asked} is not one of them.",
        count(has as u32, "turn")
    )
}

pub(crate) fn held(turn: u32) -> String {
    format!(
        "Going back stopped half-way last time. Choose /redo or /rewind {turn} before you send a \
         message."
    )
}

pub(crate) fn redo_held(turn: u32) -> String {
    format!("Bringing back turn {turn} stopped half-way. Choose /redo before you send a message.")
}

/// The detail under [`held`].
pub(crate) fn half_way(turn: u32, done: usize, files: usize) -> String {
    format!(
        "{done} of {} put back. /redo takes it back; /rewind {turn} finishes it.",
        match files {
            1 => "1 file was".to_owned(),
            n => format!("{n} files were"),
        }
    )
}

pub(crate) fn finished(turn: u32, again: bool) -> String {
    if again {
        return format!(
            "Asking again had not started last time: the answer of turn {turn} left this chat. \
             /retry asks now; /redo brings the answer back."
        );
    }
    format!("Going back to before turn {turn} had not finished last time. It is finished now.")
}

pub(crate) fn redo_finished(turn: u32) -> String {
    format!("Bringing back turn {turn} had not finished last time. It is finished now.")
}

/// The line after a going-back or a redo (§9.4). `first`: the first one of the chat.
pub(crate) fn done(went: &WentBack, first: bool) -> String {
    let (n, files) = (went.turn, count(went.back, "file"));
    let mut said = match (went.redone, went.what, went.turns, went.back) {
        (true, _, 0, _) => format!("Brought back {files}."),
        _ if went.again => format!(
            "Asking again. The last answer left this chat. {}",
            match went.back {
                0 => "No file had to be put back.".to_owned(),
                _ => format!("{files} put back."),
            }
        ),
        (true, _, turns, 0) => format!("Brought back {}.", count(turns, "turn")),
        (true, _, turns, _) => format!("Brought back {} and {files}.", count(turns, "turn")),
        (_, RewindWhat::Files, ..) => format!(
            "Put {files} back to how {} before turn {n}. The chat keeps every turn.",
            if went.back == 1 {
                "it was"
            } else {
                "they were"
            }
        ),
        (_, what, turns, back) => format!(
            "Went back to before turn {n}. {} left this chat. {}",
            count(turns, "turn"),
            match (what, back) {
                (RewindWhat::Chat, _) => "The files were not touched.".to_owned(),
                (_, 0) => "No file had to be put back.".to_owned(),
                _ => format!("{files} put back."),
            }
        ),
    };
    match went.left.len() as u32 + went.more {
        0 => {}
        1 => said += " 1 left as it is.",
        left => said += &format!(" {left} left as they are."),
    }
    if first {
        said += &format!("\n{FIRST}");
    }
    said
}

/// The list, for a front end without a picker.
pub(crate) fn list_text(list: &RewindList) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some(stopped) = &list.interrupted {
        lines.push(held(stopped.turn));
    }
    for t in &list.turns {
        let mut what = Vec::new();
        if t.edits > 0 {
            what.push(format!("changed {}", count(t.edits, "file")));
        }
        if t.commands > 0 {
            what.push(format!("ran {}", count(t.commands, "command")));
        }
        if t.outside > 0 {
            what.push("reached outside".to_owned());
        }
        lines.push(format!(
            "{:>4}  {}  \"{}\"{}{}",
            t.n,
            t.at.map_or("          ".to_owned(), crate::run::date),
            t.prompt,
            if what.is_empty() { "" } else { "  " },
            what.join(", ")
        ));
    }
    if let Some(redo) = &list.redo {
        let turns = match redo.turns {
            0 => count(redo.files, "file"),
            n => count(n, "turn"),
        };
        lines.push(format!("/redo brings back {turns}."));
    }
    if !list.turns.is_empty() {
        lines.push("/rewind <n> shows what going back to before turn n changes.".to_owned());
    }
    lines.join("\n")
}

/// The plan in the words of §9.2, and how to go on.
pub(crate) fn plan_text(plan: &RewindPlan, first: bool) -> String {
    let n = plan.turn.n;
    let mut lines = vec![
        format!("Go back to before turn {n}: \"{}\"", plan.turn.prompt),
        match plan.turns {
            1 => "1 turn leaves this chat.".to_owned(),
            turns => format!("{turns} turns leave this chat."),
        },
    ];
    if first {
        lines.push(FIRST.to_owned());
    }
    let rows = |lines: &mut Vec<String>, head: String, rows: Vec<String>, more: u32| {
        if rows.is_empty() {
            return;
        }
        lines.push(head);
        lines.extend(rows.into_iter().map(|r| format!("  {r}")));
        if more > 0 {
            lines.push(format!("  and {more} more"));
        }
    };
    let total = |shown: usize, more: u32| shown as u32 + more;
    let back = |files: &[FileBack]| files.iter().map(back_row).collect::<Vec<_>>();
    rows(
        &mut lines,
        format!("Put back ({}):", total(plan.back.len(), plan.more[0])),
        back(&plan.back),
        plan.more[0],
    );
    rows(
        &mut lines,
        format!(
            "Changed since, by you or a command ({}): left as they are.",
            total(plan.changed.len(), plan.more[1])
        ),
        back(&plan.changed),
        plan.more[1],
    );
    rows(
        &mut lines,
        format!(
            "Cannot be put back ({}):",
            total(plan.left.len(), plan.more[2])
        ),
        plan.left.iter().map(left_row).collect(),
        plan.more[2],
    );
    let seen = &plan.by_commands;
    rows(
        &mut lines,
        format!(
            "Haecceity saw these files change while commands ran ({}):",
            seen.count
        ),
        seen.paths.clone(),
        0,
    );
    if !seen.paths.is_empty() {
        if seen.cut {
            lines.push("and more: the list was cut.".to_owned());
        }
        lines.push(
            "It does not see files a command deleted, files your ignore rules leave out, or \
             anything outside the project. It keeps no copy of what a command changes."
                .to_owned(),
        );
    }
    if !seen.watched && plan.commands_count > 0 {
        lines.push(
            "Commands ran in these turns. Haecceity did not watch what they changed.".to_owned(),
        );
    }
    rows(
        &mut lines,
        format!("Commands that ran ({}):", plan.commands_count),
        plan.commands.clone(),
        plan.commands_count - plan.commands.len() as u32,
    );
    if !plan.commits.is_empty() {
        lines.push(format!(
            "Commits made in these turns stay in git: {}.",
            plan.commits.join(", ")
        ));
    }
    if !plan.outside.is_empty() {
        let calls: Vec<String> = (plan.outside.iter())
            .map(|o| {
                let what = format!("{}, {}", o.tool, count(o.calls, "call"));
                match &o.server {
                    Some(server) => format!("{server} ({what})"),
                    None => what,
                }
            })
            .collect();
        lines.push(format!(
            "Reached outside, not undone: {}.",
            calls.join("; ")
        ));
    }
    if plan.children > 0 {
        lines.push(format!(
            "{} ran commands.",
            count(plan.children, "subagent")
        ));
    }
    if plan.running {
        lines.push("A command of these turns may still be running.".to_owned());
    }
    match plan.record {
        Some(RecordState::Waiting) => lines.push(
            "This chat's work record has not been published. It will be made again from the chat \
             as it is."
                .to_owned(),
        ),
        Some(RecordState::Published) => lines.push(
            "This chat's work record was published and still tells of these turns. /team publish \
             replaces it; /team withdraw takes it back."
                .to_owned(),
        ),
        None => {}
    }
    lines.push(
        "Going back changes this chat and the files the agent wrote with its edit tools. It does \
         not undo what a command did, what a server did, a commit, or anything sent outside this \
         computer."
            .to_owned(),
    );
    lines.push("Redo brings all of it back until you send the next message.".to_owned());
    lines.push(format!("To go back: /rewind {n} --is {}", plan.turn.is));
    if !plan.force.is_empty() {
        lines.push(format!(
            "To put back the changed files too, add: --force {}",
            plan.force
        ));
    }
    lines.join("\n")
}

fn back_row(file: &FileBack) -> String {
    let path = hae_protocol::visible(&file.path);
    match file.how {
        BackHow::Remove => format!("{path} (removed: the agent made it)"),
        BackHow::Restore | BackHow::Create => path,
    }
}

fn left_row(file: &FileLeft) -> String {
    let why = match file.why {
        LeftWhy::Env => "a .env file: no copy of it is kept",
        LeftWhy::Protected => "in Haecceity's own folders",
        LeftWhy::RunsLater => {
            "it shapes what runs later (a config, a git hook): put it back yourself"
        }
        LeftWhy::Bound => "an approved hook or server runs it: put it back yourself",
        LeftWhy::Outside => "outside the project",
        LeftWhy::Rule => "your rules do not let the agent edit or read it",
        LeftWhy::Git => "in a .git folder: Haecceity does not touch git",
        LeftWhy::Linked => "the file has another name, or is no ordinary file",
        LeftWhy::Large => "larger than 4 MiB: no copy was kept",
        LeftWhy::Full => "this chat's checkpoints were full",
        LeftWhy::Error => "its copy could not be kept",
        LeftWhy::Aged => "its copy was more than 30 days old",
        LeftWhy::Gone => "its copy is missing or damaged",
        LeftWhy::Before => "changed before Haecceity kept copies",
        LeftWhy::Changed => "changed since, by you or a command",
    };
    format!("{}: {why}", hae_protocol::visible(&file.path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_words_ask_for() {
        let back = |turn, is: Option<&str>, what, force: Option<&str>| {
            Ok(Ask::Back(Back {
                turn,
                is: is.map(str::to_owned),
                what,
                force: force.map(str::to_owned),
                again: false,
            }))
        };
        assert_eq!(parse("rewind", ""), Ok(Ask::List));
        assert_eq!(parse("rewind", "--json"), Ok(Ask::List));
        assert_eq!(parse("rewind", "4 --json"), Ok(Ask::Plan(4)));
        // Nothing is done without the list's check.
        assert_eq!(parse("rewind", "4 --chat"), Ok(Ask::Plan(4)));
        assert_eq!(
            parse("rewind", "4 --is ab --files"),
            back(Some(4), Some("ab"), RewindWhat::Files, None)
        );
        assert_eq!(
            parse("rewind", "--force ff --is ab 4"),
            back(Some(4), Some("ab"), RewindWhat::All, Some("ff"))
        );
        assert_eq!(parse("undo", ""), back(None, None, RewindWhat::All, None));
        assert_eq!(parse("redo", " "), Ok(Ask::Redo));
        assert_eq!(parse("retry", "--json"), Ok(Ask::Again { yes: false }));
        assert_eq!(parse("retry", "--yes"), Ok(Ask::Again { yes: true }));
        for (name, wrong) in [
            ("rewind", "four"),
            ("rewind", "4 5"),
            ("rewind", "--chat"),
            ("rewind", "--is ab"),
            ("rewind", "4 --is"),
            ("rewind", "4 --is ab --chat --files"),
            ("undo", "4"),
            ("redo", "2"),
            ("retry", "2"),
            ("retry", "--yes 2"),
        ] {
            assert!(parse(name, wrong).is_err(), "/{name} {wrong}");
        }
    }

    #[test]
    fn the_line_after() {
        let went = |what, turns, back, left: u32| WentBack {
            redone: false,
            turn: 4,
            what,
            turns,
            back,
            left: Vec::new(),
            more: left,
            redo: true,
            editor: None,
            again: false,
        };
        for (went, first, want) in [
            (
                went(RewindWhat::All, 3, 5, 2),
                false,
                "Went back to before turn 4. 3 turns left this chat. 5 files put back. 2 left as they are.",
            ),
            (
                went(RewindWhat::All, 1, 0, 0),
                true,
                "Went back to before turn 4. 1 turn left this chat. No file had to be put back.\nAfter this, Haecceity 0.3.1 and older cannot open this chat.",
            ),
            (
                went(RewindWhat::Chat, 2, 0, 0),
                false,
                "Went back to before turn 4. 2 turns left this chat. The files were not touched.",
            ),
            (
                went(RewindWhat::Files, 0, 5, 0),
                false,
                "Put 5 files back to how they were before turn 4. The chat keeps every turn.",
            ),
            (
                WentBack {
                    redone: true,
                    ..went(RewindWhat::All, 3, 5, 0)
                },
                false,
                "Brought back 3 turns and 5 files.",
            ),
        ] {
            assert_eq!(done(&went, first), want);
        }
    }
}
