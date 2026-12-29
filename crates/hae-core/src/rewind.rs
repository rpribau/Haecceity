//! Going back in a chat (docs/design/REWIND.md §4 to §6): the turns to choose from, what going back
//! to before one of them would do, and the cut of the session. Nothing is written here: the
//! engine's part, which also says the order, is `run/going_back.rs`. [`files`] is the files' half,
//! [`note`] what the model is told.

pub mod files;

use std::collections::{BTreeMap, BTreeSet};

use hae_knowledge::journal;
use hae_protocol::{
    AttachKind, Attached, Draft, LeftWhy, Message, OutsideCalls, RedoInfo, RewindList, RewindPlan,
    RewindTurn, RewindWhat, SeenChanged, Todo, Usage, keys, visible,
};
use sha2::{Digest, Sha256};

use crate::checkpoints::{Line, Redo, RedoState, Told};
use crate::knowledge::turn_starts;
use crate::permission::hide_held;
use crate::trace::{TraceRecord, hae_tool, left, redact_command};
use crate::{CallClass, Session, estimate_tokens};

/// Turns in a list, and rows of each list of a plan.
pub const MAX_ROWS: usize = 200;
/// Commands a plan shows, and the characters of each.
const MAX_COMMANDS: usize = 8;
const COMMAND_CHARS: usize = 80;
const PROMPT_CHARS: usize = 120;
/// Paths the model is told of, and the characters of each.
const MAX_PATHS: usize = 8;
const PATH_CHARS: usize = 200;

/// What the list and the plan are made from, read when they are asked for.
pub(crate) struct Facts<'a> {
    pub session: &'a Session,
    /// The checkpoint index.
    pub lines: Vec<Line>,
    pub redos: Vec<(u32, Redo)>,
    pub store_bytes: u64,
    /// The whole trace file, the turns that left too; empty without one.
    pub trace: Vec<TraceRecord>,
    pub journal: Vec<journal::Line>,
    pub secrets: &'a [String],
    pub secret_names: &'a [String],
}

/// The number the trace, the journal and the store give the turn that starts at `message`, the
/// `place`-th of the chat: the journal's, else the trace's, else its place (§6).
pub(crate) fn number(
    message: usize,
    place: u32,
    journal: &[journal::Line],
    trace: &[TraceRecord],
) -> u32 {
    let journal = journal.iter().rev().find_map(|l| match l {
        journal::Line::Turn { turn, message: m } if *m as usize == message => Some(*turn),
        _ => None,
    });
    let trace = || {
        trace.iter().rev().find_map(|r| match r {
            TraceRecord::Turn {
                turn,
                child: None,
                message: Some(m),
                ..
            } if *m as usize == message => Some(*turn),
            _ => None,
        })
    };
    journal.or_else(trace).unwrap_or(place)
}

/// The first number that leaves the trace, whose records are `standing`, when the chat is cut at
/// `cut`; `first` is that turn's [`number`]. Counted from the trace's own turns, so that one that
/// began in the middle of the chat loses none that stays.
pub(crate) fn trace_from(standing: &[TraceRecord], cut: usize, first: u32) -> u32 {
    let turns = || {
        standing.iter().filter_map(|r| match r {
            TraceRecord::Turn {
                turn,
                child: None,
                message: Some(m),
                ..
            } => Some((*turn, *m as usize)),
            _ => None,
        })
    };
    let leaves = turns().filter(|(_, m)| *m >= cut).map(|(t, _)| t).min();
    let stays = turns().filter(|(_, m)| *m < cut).map(|(t, _)| t).max();
    leaves.unwrap_or_else(|| first.max(stays.map_or(1, |t| t + 1)))
}

/// What `--is` takes for the turn that starts at `message` (D2): 8 hex that change with the turn,
/// with the length of the chat and with each going-back.
pub(crate) fn check(session: &Session, message: usize) -> String {
    let content = match session.messages.get(message) {
        Some(Message::User { content, .. }) => content.as_str(),
        _ => "",
    };
    let of = serde_json::json!([
        session.id,
        message,
        content,
        session.messages.len(),
        session.went_back
    ]);
    let mut hex = format!("{:x}", Sha256::digest(of.to_string()));
    hex.truncate(8);
    hex
}

/// What the person typed for a stored message: its command line, else its text without what the
/// engine put after it.
pub(crate) fn typed(message: &Message) -> String {
    let Message::User { content, typed, .. } = message else {
        return String::new();
    };
    if let Some(typed) = typed {
        return typed.clone();
    }
    match hae_protocol::text::person_task(content) {
        Some((agent, brief)) => format!("/task @{agent} {brief}"),
        None => hae_protocol::text::without_knowledge(content).to_owned(),
    }
}

/// The turn's first message for the editor.
pub(crate) fn draft(message: &Message) -> Option<Draft> {
    let Message::User { attachments, .. } = message else {
        return None;
    };
    Some(Draft {
        text: typed(message),
        attachments: attachments.clone(),
    })
}

/// It has no path, address or picture to attach again (§6.8).
fn lost(attached: &Attached) -> bool {
    attached.kind != AttachKind::Url && attached.path.is_none() && attached.picture.is_none()
}

fn cut_at(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_owned(),
    }
}

/// What one turn did, as far as it is known.
#[derive(Default)]
struct Did {
    at: Option<u64>,
    /// Redacted command lines.
    commands: Vec<String>,
    outside: Vec<(Option<String>, String)>,
    /// Files its edit tools wrote, where the checkpoint index has no line of the turn.
    edited: BTreeSet<String>,
    children: u32,
    changed: Vec<crate::TreeDelta>,
    /// The trace holds every call of the turn.
    watched: bool,
}

struct Turn {
    n: u32,
    message: usize,
    end: usize,
}

impl Facts<'_> {
    fn turns(&self) -> Vec<Turn> {
        let starts = turn_starts(self.session);
        let end = self.session.messages.len();
        let next = starts.iter().skip(1).copied().chain([end]);
        (starts.iter().zip(next).zip(1..))
            .map(|((&message, end), n)| Turn { n, message, end })
            .collect()
    }

    /// The files the edit tools wrote in the turns from the message `from` on that no line of the
    /// index tells of: in turns that kept no copies, or whose copies are gone.
    pub fn unkept(&self, from: usize) -> Vec<files::Unkept> {
        let mut unkept = Vec::new();
        for turn in self.turns().iter().filter(|t| t.message >= from) {
            if self.lines_of(turn.message).next().is_some() || self.files_went_back(turn) {
                continue;
            }
            let did = self.did(turn);
            let recorded = self.of(turn).0.iter().any(|r| {
                matches!(
                    r,
                    TraceRecord::Turn {
                        message: Some(_),
                        ..
                    }
                )
            });
            let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
            let old = (did.at).is_some_and(|at| {
                now.as_secs().saturating_sub(at) > crate::checkpoints::MAX_AGE.as_secs()
            });
            let why = match (recorded, old) {
                // 0.3.1, which kept none, wrote no message index either.
                (false, _) => LeftWhy::Before,
                (true, true) => LeftWhy::Aged,
                (true, false) => LeftWhy::Error,
            };
            unkept.extend(did.edited.into_iter().map(|path| files::Unkept {
                message: turn.message as u32,
                path,
                why,
            }));
        }
        unkept
    }

    /// The files only form took the copies of `turn`: its files are as they were before it, or
    /// were named then.
    fn files_went_back(&self, turn: &Turn) -> bool {
        let of =
            |what: RewindWhat, cut: u32| what == RewindWhat::Files && cut as usize <= turn.message;
        if (self.redos.iter()).any(|(_, r)| r.state == RedoState::Done && of(r.what, r.cut)) {
            return true;
        }
        let first = self.of(turn).0.first().copied();
        let after = (self.trace.iter()).skip_while(|r| first.is_none_or(|f| !std::ptr::eq(*r, f)));
        // Those a redo did not take back; it can only until the next turn.
        let (mut went, mut open) = (false, Vec::new());
        for record in after.skip(1) {
            match record {
                TraceRecord::Rewind { what, cut, .. } => open.push(of(*what, *cut)),
                TraceRecord::Redo { .. } => {
                    open.pop();
                }
                TraceRecord::Turn { child: None, .. } => went |= open.drain(..).any(|of| of),
                _ => {}
            }
        }
        went || open.contains(&true)
    }

    /// The standing records of `turn`, and whether they are all it had.
    fn of(&self, turn: &Turn) -> (Vec<&TraceRecord>, bool) {
        let number = number(turn.message, turn.n, &self.journal, &self.trace);
        let left = left(&self.trace);
        let starts = |r: &TraceRecord| matches!(r, TraceRecord::Turn { child: None, .. });
        let start = |of: Option<u32>| {
            (self.trace.iter().zip(&left)).rposition(|(r, left)| {
                !left
                    && r.turn() == number
                    && matches!(r, TraceRecord::Turn { child: None, message, .. } if *message == of)
            })
        };
        // A turn of before 0.3.2 has no message; so has a refused command, which may have the
        // same number.
        let Some(first) = start(Some(turn.message as u32)).or_else(|| start(None)) else {
            return (Vec::new(), false);
        };
        let next = (self.trace[first + 1..].iter())
            .position(starts)
            .map(|i| first + 1 + i);
        let capped = self.trace.iter().position(
            |r| matches!(r, TraceRecord::Note { text, .. } if text.starts_with("trace capped")),
        );
        let end = next.unwrap_or(self.trace.len());
        let records = (self.trace[first..end].iter().zip(&left[first..end]))
            .filter(|(r, left)| !**left && r.turn() == number)
            .map(|(r, _)| r)
            .collect();
        (records, capped.is_none_or(|capped| end <= capped))
    }

    fn did(&self, turn: &Turn) -> Did {
        let (records, watched) = self.of(turn);
        let number = number(turn.message, turn.n, &self.journal, &self.trace);
        let mut did = Did {
            watched,
            ..Did::default()
        };
        let messages = &self.session.messages[turn.message..turn.end];
        let results = results(messages);
        // Refused, or wrong: it never ran. One that was cut did.
        let never_ran =
            |id: &str| (results.get(id)).is_none_or(|(text, error)| *error && *text != cut_text());
        for record in records {
            match record {
                TraceRecord::Turn {
                    ts, child: None, ..
                } => did.at = Some(*ts),
                TraceRecord::Subagent {
                    read_only: false, ..
                } => did.children += 1,
                TraceRecord::Call {
                    tool,
                    class,
                    command,
                    paths,
                    tree,
                    outside,
                    seq,
                    call_id,
                    exit,
                    ..
                } => {
                    let not = *class == CallClass::Other
                        && *exit == crate::ExitStatus::ToolError
                        && never_ran(call_id);
                    did.commands.extend(command.clone().filter(|_| !not));
                    did.changed.extend(tree.clone());
                    if *class == CallClass::Change && tool.to_lowercase() != keys::BASH {
                        did.edited.extend(paths.iter().cloned());
                    }
                    if *outside && !keys::is_task(tool) {
                        let server = self.journal.iter().find_map(|l| match l {
                            journal::Line::Used {
                                turn,
                                seq: of,
                                server,
                            } if (*turn, of) == (number, seq) => Some(server.clone()),
                            _ => None,
                        });
                        did.outside.push((server, tool.clone()));
                    }
                }
                _ => {}
            }
        }
        if !watched {
            // What the messages show, more than nothing: calls the trace did not record.
            did.commands.clear();
            did.outside.clear();
            did.children = (messages.iter())
                .filter_map(|m| match m {
                    Message::Tool { metadata, .. } => metadata["children"].as_array(),
                    _ => None,
                })
                .flatten()
                .filter(|child| child["read_only"] != true)
                .count() as u32;
            let ran = (messages.iter().flat_map(calls)).filter(|c| !never_ran(&c.id));
            for call in ran {
                let args: serde_json::Value =
                    serde_json::from_str(&call.arguments).unwrap_or_default();
                match call.name.to_lowercase().as_str() {
                    keys::BASH => did.commands.push(redact_command(
                        args["command"].as_str().unwrap_or_default(),
                        self.secret_names,
                    )),
                    "write" | keys::EDIT => {
                        (did.edited).extend(args["filePath"].as_str().map(str::to_owned));
                    }
                    name if !hae_tool(name) => did.outside.push((None, call.name.clone())),
                    _ => {}
                }
            }
        }
        did
    }

    fn lines_of(&self, message: usize) -> impl Iterator<Item = &Line> {
        (self.lines.iter()).filter(move |l| l.message as usize == message)
    }

    /// Text that is safe to show in one line: nothing held, nothing hidden.
    fn shown(&self, text: &str) -> String {
        visible(&hide_held(text, self.secrets))
    }

    fn turn(&self, turn: &Turn, did: &Did) -> RewindTurn {
        let typed = typed(&self.session.messages[turn.message]);
        let first = typed.trim_start().lines().next().unwrap_or_default();
        let prompt = self.shown(first);
        let kept: BTreeSet<&str> = (self.lines_of(turn.message))
            .map(|l| l.path.as_str())
            .collect();
        // From before copies were kept: the trace's or the messages' word for it.
        let before = if kept.is_empty() { did.edited.len() } else { 0 };
        RewindTurn {
            n: turn.n,
            message: turn.message as u32,
            is: check(self.session, turn.message),
            hidden: prompt != first,
            prompt: cut_at(&prompt, PROMPT_CHARS),
            at: did.at,
            edits: (kept.len() + before) as u32,
            commands: did.commands.len() as u32,
            outside: did.outside.len() as u32,
            kept: before == 0 && self.lines_of(turn.message).all(|l| l.left.is_none()),
        }
    }

    pub fn list(&self) -> RewindList {
        let info = |states: &[RedoState]| {
            (self.redos.iter().rev())
                .find(|(_, r)| states.contains(&r.state))
                .map(|(_, r)| redo_info(r))
        };
        RewindList {
            turns: (self.turns().iter().rev().take(MAX_ROWS))
                .map(|t| self.turn(t, &self.did(t)))
                .collect(),
            redo: info(&[RedoState::Done, RedoState::Redoing]),
            interrupted: info(&[RedoState::Started]),
            first: self.session.went_back == 0,
            store_bytes: self.store_bytes,
        }
    }

    /// Going back to before the turn that starts at `message`, one of [`turn_starts`]. `None`
    /// when it is not one of them.
    pub fn plan(
        &self,
        message: usize,
        files: files::Files,
        record: Option<hae_protocol::RecordState>,
    ) -> Option<RewindPlan> {
        let turns: Vec<Turn> = (self.turns().into_iter())
            .filter(|t| t.message >= message)
            .collect();
        let did: Vec<Did> = turns.iter().map(|t| self.did(t)).collect();
        let first = turns.first().filter(|t| t.message == message)?;
        let mut paths = BTreeSet::new();
        // Files a scan counted and did not name.
        let (mut unnamed, mut capped) = (0, false);
        for tree in did.iter().flat_map(|d| &d.changed) {
            paths.extend(tree.changed.iter().map(|p| self.shown(p)));
            unnamed += tree.count.saturating_sub(tree.changed.len() as u32);
            capped |= tree.capped;
        }
        let count = paths.len() as u32 + unnamed;
        let mut outside: BTreeMap<(Option<String>, String), u32> = BTreeMap::new();
        for (server, tool) in did.iter().flat_map(|d| &d.outside) {
            let tool = (server.as_ref())
                .and_then(|s| tool.strip_prefix(s.as_str())?.strip_prefix('_'))
                .unwrap_or(tool);
            let server = server.as_ref().map(|s| self.shown(s));
            *outside.entry((server, self.shown(tool))).or_default() += 1;
        }
        let mut commits: Vec<String> = Vec::new();
        let numbers: Vec<u32> = (turns.iter())
            .map(|t| number(t.message, t.n, &self.journal, &self.trace))
            .collect();
        let from = (self.journal.iter()).position(
            |l| matches!(l, journal::Line::Turn { message: m, .. } if *m as usize >= message),
        );
        for line in self.journal.iter().skip(from.unwrap_or(self.journal.len())) {
            if let journal::Line::Head { turn, made, .. } = line
                && numbers.contains(turn)
            {
                let short = made.iter().map(|id| id.chars().take(7).collect::<String>());
                commits.extend(short.map(|id| self.shown(&id)));
            }
        }
        let commands: Vec<&String> = did.iter().flat_map(|d| &d.commands).collect();
        Some(RewindPlan {
            turn: self.turn(first, &did[0]),
            turns: turns.len() as u32,
            back: files.back,
            changed: files.changed,
            left: files.left,
            more: files.more,
            by_commands: SeenChanged {
                cut: capped || count as usize > paths.len().min(MAX_ROWS),
                paths: paths.into_iter().take(MAX_ROWS).collect(),
                count,
                watched: did.iter().all(|d| d.watched),
            },
            commands_count: commands.len() as u32,
            commands: (commands.into_iter().take(MAX_COMMANDS))
                .map(|c| cut_at(&self.shown(c), COMMAND_CHARS))
                .collect(),
            commits,
            outside: (outside.into_iter())
                .map(|((server, tool), calls)| OutsideCalls {
                    server,
                    tool,
                    calls,
                })
                .collect(),
            children: did.iter().map(|d| d.children).sum(),
            running: may_run(&self.session.messages[message..]),
            record,
            lost_attachments: match &self.session.messages[message] {
                Message::User { attachments, .. } => {
                    attachments.iter().filter(|a| lost(a)).count() as u32
                }
                _ => 0,
            },
            force: files.force,
        })
    }
}

fn calls(message: &Message) -> &[hae_protocol::ToolCall] {
    match message {
        Message::Assistant { tool_calls, .. } => tool_calls,
        _ => &[],
    }
}

/// The result of each call of `messages`, and whether it is an error.
fn results(messages: &[Message]) -> BTreeMap<&str, (&str, bool)> {
    (messages.iter())
        .filter_map(|m| match m {
            Message::Tool {
                tool_call_id,
                content,
                is_error,
                ..
            } => Some((tool_call_id.as_str(), (content.as_str(), *is_error))),
            _ => None,
        })
        .collect()
}

/// The result of a call that was cut.
fn cut_text() -> String {
    hae_tools::ToolError::Cancelled.to_string()
}

/// A command of `messages` was cut, or left something behind that did not stop.
fn may_run(messages: &[Message]) -> bool {
    let results = results(messages);
    (messages.iter().flat_map(calls))
        .filter(|c| c.name.eq_ignore_ascii_case(keys::BASH))
        .any(|c| match results.get(c.id.as_str()) {
            Some((text, _)) => *text == cut_text() || text.contains("it may still be running"),
            None => true,
        })
}

pub(crate) fn redo_info(redo: &Redo) -> RedoInfo {
    RedoInfo {
        turn: redo.turn,
        turns: redo.turns,
        files: redo.files.iter().filter(|f| f.done).count() as u32,
    }
}

/// `session` ends before the message `at` (§6.1). What it held is in the redo record.
pub(crate) fn cut(session: &mut Session, at: usize) {
    session.messages.truncate(at);
    session.summaries.retain(|&i| i < at);
    // The newest summary of an older chat is known also without the list.
    session.summary_index = (session.summary_index)
        .filter(|&i| i < at)
        .or(session.summaries.last().copied());
    session.todos = last_todos(&session.messages);
    changed(session);
}

/// `session` was cut or got its turns back: what follows from its messages.
pub(crate) fn changed(session: &mut Session) {
    let from = session.summary_index.unwrap_or(0);
    let tokens = (session.messages[from..].iter())
        .map(|m| match m {
            Message::System { content }
            | Message::User { content, .. }
            | Message::Tool { content, .. } => estimate_tokens(content),
            Message::Assistant {
                content,
                tool_calls,
                ..
            } => {
                estimate_tokens(content.as_deref().unwrap_or_default())
                    + (tool_calls.iter())
                        .map(|c| estimate_tokens(&c.arguments))
                        .sum::<u64>()
            }
        })
        .sum();
    // An estimate, so that a history too long for the model is summarised before it is sent (`[R22]`).
    session.last_usage = Usage {
        prompt_tokens: tokens,
        total_tokens: tokens,
        ..Usage::default()
    };
}

/// The list of the last `todowrite` call that did not fail.
fn last_todos(messages: &[Message]) -> Vec<Todo> {
    let results = results(messages);
    let done = |id: &str| results.get(id).is_some_and(|(_, error)| !error);
    (messages.iter().rev())
        .flat_map(|m| calls(m).iter().rev())
        .filter(|c| c.name.eq_ignore_ascii_case(keys::TODOWRITE) && done(&c.id))
        .find_map(|c| {
            let args: serde_json::Value = serde_json::from_str(&c.arguments).ok()?;
            serde_json::from_value(args["todos"].clone()).ok()
        })
        .unwrap_or_default()
}

const REMINDER: &str = "<system-reminder>";
const REMINDER_END: &str = "</system-reminder>";
/// What the model is told in a chat branched at a point (§9.5).
pub(crate) const BRANCHED: &str = "<system-reminder>This conversation was branched from an \
     earlier point of another one. The project's files may have changed since that point. Check \
     before relying on them.</system-reminder>";

/// What the model is told after the next message of what the person went back over since the last
/// one (`redos`, oldest first): fixed sentences, counts, and a few paths as quoted names (§9.5,
/// R8). `None`: the project is as the conversation says, so nothing is (D15).
pub(crate) fn note<'a>(redos: impl Iterator<Item = &'a Redo>) -> Option<String> {
    let redos: Vec<&Redo> = redos.collect();
    let back = |of: &[&Redo]| -> usize {
        (of.iter())
            .map(|r| r.files.iter().filter(|f| f.done).count())
            .sum()
    };
    // Turns that left the chat later take what the files only form did in them along.
    let (files, chat): (Vec<usize>, Vec<usize>) = (0..redos.len()).partition(|&i| {
        let of = redos[i];
        of.what == RewindWhat::Files
            && !(redos[i + 1..].iter()).any(|r| r.what != RewindWhat::Files && r.from() <= of.cut)
    });
    let of = |which: Vec<usize>| -> Vec<&Redo> { which.into_iter().map(|i| redos[i]).collect() };
    let (files, chat) = (of(files), of(chat));

    let mut notes = Vec::new();
    let any = |fact: fn(&Told) -> bool| chat.iter().any(|r| fact(&r.told));
    let left: u32 = chat.iter().map(|r| r.told.left_count).sum();
    let (not_back, commands, outside) =
        (any(|t| t.not_back), any(|t| t.commands), any(|t| t.outside));
    if not_back || commands || outside || left > 0 {
        let turns = (chat.iter())
            .filter(|r| r.what != RewindWhat::Files && !r.again)
            .map(|r| r.turns)
            .sum();
        let mut said = Vec::new();
        match turns {
            0 => {}
            1 => said.push(
                "The person went back in this conversation: 1 later turn was removed from it."
                    .to_owned(),
            ),
            n => said.push(format!(
                "The person went back in this conversation: {n} later turns were removed from it."
            )),
        }
        if chat.iter().any(|r| r.again) {
            said.push(
                "The person asked again: your earlier answer to the last message was removed from \
                 this conversation."
                    .to_owned(),
            );
        }
        if not_back {
            said.push(
                "The project's files were not put back: they still hold what those turns did."
                    .to_owned(),
            );
        }
        let put = match back(&chat) {
            0 => None,
            1 => Some("1 file was put back as it was".to_owned()),
            n => Some(format!("{n} files were put back as they were")),
        };
        let kept = (left > 0).then(|| {
            let names: Vec<String> = (chat.iter())
                .flat_map(|r| &r.told.left)
                .filter(|path| hae_protocol::text::suspicious(path).is_none())
                .take(MAX_PATHS)
                .map(|path| crate::retrieve::quote(path, PATH_CHARS))
                .collect();
            let more = left as usize - names.len();
            let count = match left {
                1 => "1 file was left as it is now".to_owned(),
                n => format!("{n} files were left as they are now"),
            };
            match (names.is_empty(), more) {
                (true, _) => count,
                (_, 0) => format!("{count}: {}", names.join(", ")),
                _ => format!("{count}: {} and {more} more", names.join(", ")),
            }
        });
        let all: Vec<String> = put.into_iter().chain(kept).collect();
        if !all.is_empty() {
            said.push(format!("{}.", all.join("; ")));
        }
        if commands {
            said.push(
                "Commands that ran in those turns were not undone; they may have changed other \
                 files or things outside the project."
                    .to_owned(),
            );
        }
        if outside {
            said.push("Calls to outside services in those turns were not undone.".to_owned());
        }
        said.push(
            "Do not assume the project is as this conversation last described it: check before \
             relying on it."
                .to_owned(),
        );
        notes.push(format!("{REMINDER}{}{REMINDER_END}", said.join("\n")));
    }
    if let (put @ 1.., Some(turn)) = (back(&files), files.iter().map(|r| r.turn).min()) {
        let count = match put {
            1 => "1 file back to how it was".to_owned(),
            n => format!("{n} files back to how they were"),
        };
        notes.push(format!(
            "{REMINDER}The person put {count} before turn {turn} of this conversation. Edits this \
             conversation shows after that point are no longer in those files. Check before \
             relying on them.{REMINDER_END}"
        ));
    }
    (!notes.is_empty()).then(|| notes.join("\n"))
}
