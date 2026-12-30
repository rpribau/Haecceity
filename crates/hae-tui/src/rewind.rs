//! RW7 (docs/design/REWIND.md §11.5, §18; the mock `docs/design/ui-mock-3/rewind.html` and its
//! frames `docs/design/tui-mock/rewind-*`): going back in the chat, in the terminal. The list of
//! the person's messages and the page that says what will change, Esc twice, the editor filled
//! again, and the lines after. Notes: docs/design/notes/RW7.md.
//!
//! The screen decides nothing here: the engine says what each command would do and does it. Names of
//! files, commands, servers and messages are others' text: they go through `visible`, and one that
//! could pass for a line of this page stands behind the gutter.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_protocol::text::visible_lines;
use hae_protocol::{
    BackHow, Draft, FileBack, FileLeft, LeftWhy, Op, RecordState, RewindList, RewindPlan,
    RewindTurn, RewindWhat, WentBack, keys,
};
use ratatui::text::{Line, Span};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::app::{AppState, Block, new_input};
use crate::attach::{Panel, Thing};
use crate::chrome::{self, Grid, L, LABEL, MARGIN, lead, lr, pad, pad_to, styled};
use crate::keymap::{Action, ESC_PAIR};
use crate::render::visible;
use crate::theme::{self, Role};

/// An Enter this soon after another key is the same press held down: it does not go back, and it
/// does not send the message that has just come back.
const REST: Duration = Duration::from_millis(300);
/// Files named under the line after.
const LEFT_SHOWN: usize = 20;
/// Commands named by `/retry`'s question.
const COMMANDS_SHOWN: usize = 8;

const ALL_FIXED: &str = "Going back changes this chat and the files the agent edited. It does not \
     undo a command, a commit, or anything sent outside this computer.";
const UNTIL: &str = "/redo brings all of it back until you send your next message.";
const FIRST: &str = "From then on, only Haecceity 0.3.2 or newer can open this chat.";
const FIRST_AFTER: &str = "From now on, only Haecceity 0.3.2 or newer can open this chat.";
const BUSY: &str = "Haecceity is still working. Esc stops it; then go back.";
const WAITS: &str =
    "Your next message is waiting to start. Let it run, or withdraw it, then go back.";
const EMPTY: &str = "This chat has no message yet.";
const ELSEWHERE: &str = "You went back in this chat from another window, so this one shows an \
     older copy. What this window did since then is not saved.";
const FULL: &str = "There is no room to keep more earlier versions of files for this chat \
     (256 MB). Going back still works, but it will not put back what the agent changes from now on.";
const CHAT_CHANGED: &str =
    "This chat got a new message while the list was open. Below is how it is now.";
const FILES_CHANGED: &str =
    "Your files changed while this was open. Below is how it is now; nothing was done.";
const ESC_AGAIN: &str = "esc again: go back to an earlier message";

/// The engine's sentences that the mock says in other words, here only: the engine's own (and the
/// page's) stay. The left side is the engine's, word for word
/// (`the_engine_still_says_what_is_put_in_other_words`).
const ENGINE_OLD_LIST: &str = "The chat changed since this list was made. Look again.";
const ENGINE_OLD_PLAN: &str = "The files changed since they were shown. Look again.";
const ENGINE_ELSEWHERE: &str = "This chat was taken back in another window. Open it again there \
     (/resume): what this window did since is not saved.";
const ENGINE_FULL: &str = "This chat's checkpoints are full (256 MiB). Files the agent changes \
     from now on are not kept for going back.";
const ENGINE_FIRST: &str = "After this, Haecceity 0.3.1 and older cannot open this chat.";
const ENGINE_HELD: &str = "Going back stopped half-way last time. Choose /redo or /rewind ";
const ENGINE_NOT_FINISHED: &str = " had not finished last time. It is finished now.";
const SAID: [(&str, &str); 6] = [
    (
        "A turn is running. Stop it first (Esc), then go back.",
        BUSY,
    ),
    (
        "A message is waiting to start. Let it run or stop it, then go back.",
        WAITS,
    ),
    (
        "You went back 20 times without sending a message. Send one, or /redo.",
        "You went back 20 times without sending a message, and that is as far as /redo can \
         remember. Send a message or /redo first.",
    ),
    ("this chat has no message yet", EMPTY),
    (ENGINE_OLD_LIST, CHAT_CHANGED),
    (ENGINE_OLD_PLAN, FILES_CHANGED),
];

/// The engine's refusal in the words of the mock; one that is not known is said as it is.
fn said(refused: &str) -> String {
    if let Some((_, words)) = SAID.iter().find(|(engine, _)| *engine == refused) {
        return (*words).to_owned();
    }
    if refused == ENGINE_ELSEWHERE {
        return ELSEWHERE.to_owned();
    }
    if refused.starts_with("This chat has ") && refused.ends_with(" is not one of them.") {
        return format!("{refused} /rewind lists them.");
    }
    if let Some((name, _)) = (refused.strip_prefix("/retry: the command /"))
        .and_then(|rest| rest.split_once(" that started this turn is no longer there."))
    {
        return format!(
            "This answer came from /{name}, and that command is no longer here. /undo it and ask \
             in your own words."
        );
    }
    refused.to_owned()
}

/// Why a file is not put back.
fn why(why: LeftWhy) -> &'static str {
    match why {
        LeftWhy::Env => "a .env file holds secrets, so no copy of it is kept",
        LeftWhy::Protected => "one of Haecceity's own files",
        LeftWhy::RunsLater => {
            "it decides what runs later (a git hook, a config): put it back yourself"
        }
        LeftWhy::Bound => "a hook or server you approved runs it: put it back yourself",
        LeftWhy::Outside => "outside this project",
        LeftWhy::Rule => "your own rules hold the agent back from this file",
        LeftWhy::Git => "inside .git, which Haecceity never changes",
        LeftWhy::Linked => {
            "it has a second name elsewhere, or is no ordinary file, so writing it could change \
             something else"
        }
        LeftWhy::Large => "over 4 MB: too large to keep a copy",
        LeftWhy::Full => "there was no room left to keep a copy",
        LeftWhy::Error => "its copy could not be saved",
        LeftWhy::Aged => "its copy was deleted after 30 days",
        LeftWhy::Gone => "its copy is missing or damaged",
        LeftWhy::Before => "changed before Haecceity kept copies (0.3.2)",
        LeftWhy::Changed => "changed since by you or a command",
    }
}

fn count(n: u32, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `one` for 1, else `many`.
fn by(n: u32, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

/// The value of a row, a line of its own each.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    /// The harness's words.
    Words(String),
    /// Others' text that a person must not take for the harness's: behind the gutter.
    Quoted(String),
    Path(String),
    /// Under a path: what is said of it.
    Why(&'static str),
}

/// A path or a name of a server's tool, cleaned: behind the gutter unless it is one plain word.
fn name(text: &str) -> Item {
    let plain = |c: char| c.is_alphanumeric() || "/._-+@~#%=:,()[]".contains(c);
    let shown = visible(text);
    if shown.chars().all(plain) {
        Item::Path(shown)
    } else {
        Item::Quoted(shown)
    }
}

/// One piece of a page or of the lines after.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Part {
    Gap,
    /// The page's heading, and what stands at its right end.
    Head(String, String),
    Say(String),
    /// A quieter sentence: what can still be done.
    Hint(String),
    /// Keys or commands, broken between them.
    Keys(String),
    /// `waits`: the mark of what needs an answer.
    Row {
        waits: bool,
        label: &'static str,
        items: Vec<Item>,
    },
    /// The label once, then the names under each other.
    List(&'static str, Vec<Item>),
}

fn row(label: &'static str, items: Vec<Item>) -> Part {
    Part::Row {
        waits: false,
        label,
        items,
    }
}

fn say(text: impl Into<String>) -> Part {
    Part::Say(text.into())
}

/// A row for one name, a list for more; nothing for none.
fn named(out: &mut Vec<Part>, label: &'static str, items: Vec<Item>) {
    let names = (items.iter())
        .filter(|i| !matches!(i, Item::Why(_)))
        .count();
    match names {
        0 => {}
        1 => out.push(row(label, items)),
        _ => out.push(Part::List(label, items)),
    }
}

/// A path without spaces broken after a slash where it can be, every character kept.
fn path_lines(path: &str, w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = path.to_owned();
    while rest.width() > w {
        let first = chrome::exact(&rest, w).swap_remove(0);
        let at = match first.rfind('/') {
            Some(i) if i >= 6 => i + 1,
            _ => first.len(),
        };
        let tail = rest.split_off(at);
        out.push(std::mem::replace(&mut rest, tail));
    }
    out.push(rest);
    out
}

/// The items from column `at`; `short`: columns taken off the right end besides the margin.
fn item_lines(g: Grid, at: usize, short: usize, item: &Item) -> Vec<Vec<Span<'static>>> {
    let w = g.w.saturating_sub(at + MARGIN + short).max(8);
    match item {
        Item::Words(text) => (chrome::wrap(text, w).into_iter())
            .map(|l| vec![styled(l, Role::Ink)])
            .collect(),
        Item::Path(text) => (path_lines(text, w).into_iter())
            .map(|l| vec![styled(l, Role::Ink)])
            .collect(),
        Item::Why(text) => (chrome::wrap(
            text,
            w.saturating_sub(if at == MARGIN + 4 { 2 } else { 4 })
                .max(8),
        )
        .into_iter())
        .map(|l| vec![pad(2), styled(l, Role::Quiet)])
        .collect(),
        Item::Quoted(text) => {
            let text = text.replace(theme::GUTTER.0, "|");
            (chrome::exact(&text, w.saturating_sub(2)).into_iter())
                .map(|l| {
                    let gutter = styled(theme::glyph(theme::GUTTER), Role::Quiet);
                    vec![gutter, pad(1), styled(l, Role::Ink)]
                })
                .collect()
        }
    }
}

fn sentence(g: Grid, text: &str, role: Role) -> Vec<L> {
    (chrome::wrap(text, g.inner()).into_iter())
        .map(|l| Line::from(vec![pad(MARGIN), styled(l, role)]))
        .collect()
}

/// The parts on the grid of the mock.
pub(crate) fn part_lines(g: Grid, parts: &[Part]) -> Vec<L> {
    let mut out: Vec<L> = Vec::new();
    for part in parts {
        match part {
            Part::Gap => out.push(Line::default()),
            Part::Head(text, right) => {
                let mut lines = sentence(g, text, Role::Strong);
                let right = vec![styled(right.clone(), Role::Quiet)];
                let w = chrome::width(&right);
                match lines.as_slice() {
                    _ if w == 0 => out.append(&mut lines),
                    [one] if one.width() + w + 2 + MARGIN <= g.w => {
                        out.push(lr(lines.swap_remove(0).spans, right, g.w));
                    }
                    _ => {
                        out.append(&mut lines);
                        out.push(Line::from([vec![pad(MARGIN)], right].concat()));
                    }
                }
            }
            Part::Say(text) => out.extend(sentence(g, text, Role::Ink)),
            Part::Hint(text) => out.extend(sentence(g, text, Role::Quiet)),
            Part::Keys(text) => {
                let text = text.replace('·', theme::glyph(theme::SEP));
                out.extend(crate::places::keys_row(g, &text, ""));
            }
            Part::Row {
                waits,
                label,
                items,
            } => {
                let own_line =
                    g.narrow && !label.is_empty() && matches!(items.first(), Some(Item::Quoted(_)));
                let (at, short) = match (g.narrow, own_line) {
                    (_, true) => (MARGIN + 4, 0),
                    (true, _) if label.is_empty() => (MARGIN + 2, 2),
                    _ => (g.vcol(), 0),
                };
                let mark = match waits {
                    true => styled(theme::glyph(theme::WAIT), Role::Attn),
                    false => pad(1),
                };
                let mut head = vec![pad(MARGIN), mark, pad(1)];
                if !label.is_empty() || !g.narrow {
                    head.push(styled(pad_to(label, LABEL), Role::Quiet));
                }
                let mut head = Some(head);
                if own_line {
                    out.extend(head.take().map(Line::from));
                }
                for line in items.iter().flat_map(|i| item_lines(g, at, short, i)) {
                    let start = head.take().unwrap_or_else(|| vec![pad(at)]);
                    out.push(Line::from([start, line].concat()));
                }
            }
            Part::List(label, items) => {
                let (at, mut head) = if g.narrow {
                    let label = vec![pad(MARGIN + 2), styled(*label, Role::Quiet)];
                    out.push(Line::from(label));
                    (MARGIN + 4, None)
                } else {
                    let label = styled(pad_to(label, LABEL), Role::Quiet);
                    (g.vcol(), Some(vec![pad(MARGIN + 2), label]))
                };
                for line in items.iter().flat_map(|i| item_lines(g, at, 0, i)) {
                    let start = head.take().unwrap_or_else(|| vec![pad(at)]);
                    out.push(Line::from([start, line].concat()));
                }
            }
        }
    }
    out
}

/// Who asked for the reply that comes next: every one of these commands is answered once, in order.
#[derive(Debug)]
enum Asker {
    /// Typed: the line stands over its answer.
    Typed(String),
    /// Esc twice.
    Esc,
    /// ctrl+z.
    Key,
    List,
    Plan(u32),
    Act,
}

/// The open picker: the list of the person's messages, or what going back to one would do.
pub(crate) struct Picker {
    /// `None` while the plan was asked for by its number.
    list: Option<RewindList>,
    /// The turn that is lit, or whose plan is shown.
    turn: u32,
    filter: String,
    /// The last plan that came; it is `turn`'s only when its number is.
    plan: Option<RewindPlan>,
    /// The engine has no plan for this turn: not asked again.
    refused: Option<u32>,
    /// The page with the plan, else the list.
    page: bool,
    what: RewindWhat,
    /// The changed files too.
    too: bool,
    /// The next going-back makes this chat unreadable by 0.3.1.
    first: bool,
    scroll: usize,
    /// How far the last frame could scroll, and by how much a page goes.
    room: (usize, usize),
    /// What happened while it was open.
    note: Option<String>,
    /// The last key, or the last change of the page.
    since: Instant,
}

impl Picker {
    fn new(turn: u32, now: Instant) -> Self {
        Self {
            list: None,
            turn,
            filter: String::new(),
            plan: None,
            refused: None,
            page: false,
            what: RewindWhat::All,
            too: false,
            first: false,
            scroll: 0,
            room: (0, 1),
            note: None,
            since: now,
        }
    }

    fn shown(&self) -> Vec<&RewindTurn> {
        (self.list.iter())
            .flat_map(|l| &l.turns)
            .filter(|t| crate::places::matches(&t.prompt, &self.filter))
            .collect()
    }

    /// The plan of the turn it stands on.
    fn plan(&self) -> Option<&RewindPlan> {
        self.plan.as_ref().filter(|p| p.turn.n == self.turn)
    }

    /// Lights what the filter keeps.
    fn settle(&mut self) {
        let shown = self.shown();
        if !shown.iter().any(|t| t.n == self.turn)
            && let Some(first) = shown.first().map(|t| t.n)
        {
            self.turn = first;
        }
    }

    fn turn_page(&mut self, page: bool) {
        self.page = page;
        self.scroll = 0;
        self.what = RewindWhat::All;
        self.too = false;
        if !page {
            self.note = None;
        }
    }

    /// `a` changes something: files changed since, and files go back.
    fn can_force(&self) -> bool {
        self.what != RewindWhat::Chat && self.plan().is_some_and(|p| !p.force.is_empty())
    }
}

/// What the terminal keeps of going back.
#[derive(Default)]
pub(crate) struct Rewind {
    pub(crate) picker: Option<Picker>,
    /// The first Esc of two, with nothing running and nothing typed.
    esc: Option<Instant>,
    /// Why the line in the editor was not taken, until it changes.
    note: Option<&'static str>,
    /// ctrl+z brings back what left.
    redo: bool,
    /// What going back put in the editor: Redo takes it away again if nobody changed it.
    filled: Option<(String, Vec<Thing>)>,
    /// An Enter held since then sends nothing.
    rest: Option<Instant>,
    asked: VecDeque<Asker>,
    /// The transcript's length when it was asked: what the engine says on the way stays.
    since: usize,
    /// The commands of the turn `/undo` takes back, and whether one may still run.
    ran: (u32, bool),
    /// A going-back that stopped half-way: its turn.
    held: Option<u32>,
    /// Another window went back in this chat.
    elsewhere: bool,
    /// `/branch --at`: the new chat, the old one's title, the turn.
    branched: Option<(String, Option<String>, u64)>,
}

/// `held` in an engine's sentence: the turn, and how many of its files were put back.
fn half_way(text: &str) -> Option<(u32, Option<(u32, u32)>)> {
    let number = |text: &str| -> Option<u32> {
        let end = (text.find(|c: char| !c.is_ascii_digit())).unwrap_or(text.len());
        text[..end].parse().ok()
    };
    let (_, rest) = text.split_once(ENGINE_HELD)?;
    let files = (rest.split_once('\n'))
        .and_then(|(_, line)| Some((number(line)?, number(line.split_once(" of ")?.1)?)));
    Some((number(rest)?, files))
}

impl AppState {
    // ---- the keys of the chat ----

    /// The first Esc of two is over with any other key, and with time.
    pub(crate) fn esc_taken(&mut self) -> Option<Instant> {
        self.rewind.esc.take()
    }

    /// Esc with nothing to stop: the second of two opens the list.
    pub(crate) fn esc_idle(&mut self, before: Option<Instant>) -> Option<Op> {
        if !self.input.is_empty()
            || !self.composer_lit()
            || self.front_request().is_some()
            || self.waiting()
            || self.builtin("rewind").is_none()
        {
            return None;
        }
        let now = (self.clock)();
        if before.is_some_and(|t| now.saturating_duration_since(t) <= ESC_PAIR) {
            return Some(self.ask_rewind(Asker::Esc, "rewind", "--json".into()));
        }
        self.rewind.esc = Some(now);
        None
    }

    /// Called on every tick.
    pub(crate) fn rewind_tick(&mut self) {
        let now = (self.clock)();
        if (self.rewind.esc).is_some_and(|t| now.saturating_duration_since(t) > ESC_PAIR) {
            self.rewind.esc = None;
            self.dirty = true;
        }
    }

    /// ctrl+z while there is something to bring back.
    pub(crate) fn redo_key(&mut self, key: &KeyEvent) -> Option<Op> {
        let pressed =
            key.code == KeyCode::Char('z') && key.modifiers.contains(KeyModifiers::CONTROL);
        if !pressed
            || !self.rewind.redo
            || self.busy
            || self.waiting()
            || !self.composer_lit()
            || self.front_request().is_some()
        {
            return None;
        }
        Some(self.ask_rewind(Asker::Key, "redo", String::new()))
    }

    /// The Enter that went back, held: it does not send what it put in the editor.
    pub(crate) fn enter_rests(&mut self) -> bool {
        let now = (self.clock)();
        let rests = (self.rewind.rest).is_some_and(|t| now.saturating_duration_since(t) < REST);
        self.rewind.rest = rests.then_some(now);
        rests
    }

    /// A message is on its way to its turn.
    fn waiting(&self) -> bool {
        !self.queued.is_empty() || !self.attach.steers.is_empty() || self.attach.resolving
    }

    fn ask_rewind(&mut self, from: Asker, name: &str, args: String) -> Op {
        self.rewind.asked.push_back(from);
        self.rewind.since = self.entries.len();
        Op::Command {
            name: name.to_owned(),
            args,
        }
    }

    /// `/rewind`, `/undo`, `/redo` or `/retry` as typed. While something runs or waits it stays in
    /// the editor, with the reason over it.
    pub(crate) fn rewind_typed(&mut self, line: &str, name: &str, args: &str) -> Option<Op> {
        if self.busy || self.waiting() {
            self.rewind.note = Some(if self.busy { BUSY } else { WAITS });
            return None;
        }
        self.clear_input();
        self.rewind.ran = self.last_commands();
        Some(self.ask_rewind(Asker::Typed(line.to_owned()), name, args.to_owned()))
    }

    /// The chat takes no message: it waits for the person's choice, or is an older copy.
    pub(crate) fn rewind_holds(&mut self) -> bool {
        self.rewind.note = match (self.rewind.elsewhere, self.rewind.held) {
            (true, _) => Some(ELSEWHERE),
            (_, Some(_)) => Some("Choose first: finish going back, or undo what was started."),
            _ => return false,
        };
        true
    }

    pub(crate) fn rewind_text_changed(&mut self) {
        self.rewind.note = None;
        self.rewind.rest = None;
    }

    pub(crate) fn rewind_turn_began(&mut self) {
        self.rewind.redo = false;
        self.rewind.filled = None;
        self.rewind.note = None;
    }

    pub(crate) fn rewind_turn_ended(&mut self) {
        self.rewind.note = None;
    }

    /// `1 waits` in the status line.
    pub(crate) fn rewind_waits(&self) -> usize {
        usize::from(self.rewind.held.is_some())
    }

    /// Over the composer: why the line in it was not taken.
    pub(crate) fn rewind_above(&self, g: Grid) -> Vec<L> {
        (self.rewind.note.iter())
            .flat_map(|note| sentence(g, note, Role::Ink))
            .collect()
    }

    /// In the empty composer; what does not fit leaves whole.
    pub(crate) fn rewind_hint(&self, g: Grid) -> Option<String> {
        if self.rewind.esc.is_some() {
            return Some(ESC_AGAIN.to_owned());
        }
        if self.rewind.elsewhere {
            return Some("/resume opens the chat as it is now".to_owned());
        }
        let n = self.rewind.held?;
        let first = format!("/rewind {n} finishes it");
        let both = format!("{first} · /redo undoes it");
        Some(if both.width() > g.inner() {
            first
        } else {
            both
        })
    }

    /// The commands the last turn ran, and whether one was cut and may still run.
    fn last_commands(&self) -> (u32, bool) {
        let rows = self.last_turn_rows();
        let cut = |r: &crate::app::ToolRow| {
            r.is_error && r.output.as_deref().map(str::trim) == Some(crate::transcript::INTERRUPTED)
        };
        let ran = rows.iter().filter(|r| r.exit.is_some() || cut(r));
        (ran.count() as u32, rows.iter().any(|r| cut(r)))
    }

    /// The commands of the last turn as the transcript has them.
    fn last_turn_rows(&self) -> Vec<&crate::app::ToolRow> {
        let start = (self.entries.iter()).rposition(|e| matches!(e.block, Block::User(_)));
        (self.entries[start.unwrap_or(0)..].iter())
            .filter_map(|e| match &e.block {
                Block::Tool(row) if row.call.name == keys::BASH => Some(&**row),
                _ => None,
            })
            .collect()
    }

    // ---- what the engine says ----

    /// An `Error` of the engine about going back, in the mock's words. `false`: another.
    pub(crate) fn rewind_error(&mut self, message: &str) -> bool {
        let parts = if let Some((turn, files)) = half_way(message) {
            self.rewind.held = Some(turn);
            half_way_parts(turn, files)
        } else if message == ENGINE_ELSEWHERE {
            self.rewind.elsewhere = true;
            self.rewind.redo = false;
            vec![say(ELSEWHERE)]
        } else if message == ENGINE_FULL {
            vec![row("note", vec![Item::Words(FULL.to_owned())])]
        } else if let Some(what) = message.strip_suffix(ENGINE_NOT_FINISHED) {
            self.rewind.redo = !what.starts_with("Bringing back");
            vec![say(format!(
                "{what} had not finished when Haecceity last stopped. It is finished now."
            ))]
        } else {
            return false;
        };
        self.push(Block::Rewind(parts));
        true
    }

    /// The transcript is made again after a going-back; what the engine said on the way stays.
    /// `None`: only files changed, so it stays as it is.
    pub(crate) fn rewind_loaded(&mut self, went: &WentBack) -> Option<Vec<crate::app::Entry>> {
        if went.what == RewindWhat::Files && !went.again {
            return None;
        }
        let since = self.rewind.since.min(self.entries.len());
        let mut kept = self.entries.split_off(since);
        kept.retain(|e| matches!(e.block, Block::Notice { error: true, .. }));
        Some(kept)
    }

    /// Another chat is open: nothing of the old one holds. The line that says where a branch comes
    /// from, when it is one made at a turn.
    pub(crate) fn rewind_reset(&mut self, session: &str) -> Option<Vec<Part>> {
        let old = std::mem::take(&mut self.rewind);
        let (_, title, at) = old.branched.filter(|(id, ..)| id == session)?;
        let of = match title {
            Some(title) => format!("\"{}\"", visible(&title)),
            None => "the chat before".to_owned(),
        };
        Some(vec![say(format!(
            "A copy of {of} up to turn {at}. That chat stays as it was. Your files are as they \
             are now, not as they were then."
        ))])
    }

    /// `/branch --at <n>` answered: said when the copy opens. `false`: another `/branch`.
    pub(crate) fn branch_reply(&mut self, data: &Value) -> bool {
        let (Some(id), Some(at)) = (data["id"].as_str(), data["at"].as_u64()) else {
            return false;
        };
        // a title of the person's own does not name the old chat
        let title = (data["title"].as_str())
            .and_then(|t| t.strip_suffix(" (branch)"))
            .map(str::to_owned);
        self.rewind.branched = Some((id.to_owned(), title, at));
        true
    }

    /// The answer to one of the four commands.
    pub(crate) fn rewind_reply(&mut self, name: &str, text: &str, is_error: bool, data: &Value) {
        let from = self.rewind.asked.pop_front();
        let now = (self.clock)();
        if let Ok(went) = serde_json::from_value::<WentBack>(data["went_back"].clone()) {
            return self.went(name, from, &went, text.contains(ENGINE_FIRST));
        }
        if let Ok(list) = serde_json::from_value::<RewindList>(data.clone()) {
            return self.list_came(from, list, now);
        }
        if let Ok(plan) = serde_json::from_value::<RewindPlan>(data.clone()) {
            return self.plan_came(from, plan, text.contains(ENGINE_FIRST), now);
        }
        let refused = data["refused"].as_str().unwrap_or(text);
        let held = is_error && half_way(refused).is_some();
        // a page that is open says it there
        if !held && let Some(p) = self.rewind.picker.as_mut() {
            match from {
                Some(Asker::Plan(n)) => {
                    p.refused = Some(n);
                    p.note = Some(said(refused));
                    return;
                }
                Some(Asker::Act) => {
                    p.plan = None;
                    p.since = now;
                    p.scroll = 0;
                    if refused == ENGINE_OLD_LIST {
                        // the newest is lit when the list comes
                        p.list = None;
                        p.turn = 0;
                        p.turn_page(false);
                    }
                    p.note = Some(said(refused));
                    return;
                }
                _ => {}
            }
        }
        // closed while its answer was on the way
        if matches!(from, Some(Asker::Plan(_) | Asker::List)) && !held {
            return;
        }
        let mut parts = Vec::new();
        if let Some(Asker::Typed(line)) = from {
            self.push(Block::Panel(Panel::Said(line)));
        }
        if held {
            self.rewind.picker = None;
            // `<what failed>\n<the engine's sentence>`
            if let Some((what, _)) = refused.split_once(&format!("\n{ENGINE_HELD}")) {
                self.notice(what, true);
            }
            self.rewind_error(refused);
            return;
        }
        if let Some(ask) = data.get("ask") {
            parts = self.again_parts(ask);
        } else if refused == ENGINE_ELSEWHERE {
            self.rewind_error(refused);
            return;
        } else if !is_error
            || said(refused) != refused
            || refused.starts_with("Nothing to bring back")
        {
            // a refusal is an answer: one that has no words here is drawn as a failure
            parts.push(say(visible_lines(&said(refused))));
        } else {
            return self.notice(text, true);
        }
        self.push(Block::Rewind(parts));
    }

    fn list_came(&mut self, from: Option<Asker>, list: RewindList, now: Instant) {
        let Some(newest) = list.turns.first().map(|t| t.n) else {
            self.rewind.picker = None;
            if let Some(Asker::Typed(line)) = from {
                self.push(Block::Panel(Panel::Said(line)));
            }
            return self.push(Block::Rewind(vec![say(EMPTY)]));
        };
        match from {
            Some(Asker::Typed(_) | Asker::Esc) => {
                self.rewind.picker = Some(Picker::new(newest, now));
            }
            _ if self.rewind.picker.is_none() => return,
            _ => {}
        }
        if let Some(p) = &mut self.rewind.picker {
            p.first = list.first;
            // turns may have been numbered again since: every plan is asked again
            p.plan = None;
            p.refused = None;
            p.list = Some(list);
            p.settle();
        }
    }

    fn plan_came(&mut self, from: Option<Asker>, plan: RewindPlan, first: bool, now: Instant) {
        if let Some(Asker::Typed(_)) = from {
            let mut p = Picker::new(plan.turn.n, now);
            p.first = first;
            p.page = true;
            self.rewind.picker = Some(p);
        }
        if let Some(p) = &mut self.rewind.picker {
            if p.turn == plan.turn.n {
                p.since = now;
            }
            p.plan = Some(plan);
        }
    }

    /// It is done: the line after, and the message back in the editor.
    fn went(&mut self, name: &str, from: Option<Asker>, went: &WentBack, first: bool) {
        self.rewind.picker = None;
        self.rewind.held = None;
        self.rewind.redo = went.redo;
        let typed = match from {
            Some(Asker::Typed(line)) => Some(line),
            _ => None,
        };
        // the answer of a `/retry` is the turn that starts now
        if let Some(line) = typed.filter(|_| !went.again && name != "rewind") {
            self.push(Block::Panel(Panel::Said(line)));
        }
        let ran = match name {
            "undo" => self.rewind.ran,
            _ => (0, false),
        };
        let mut parts = after_parts(name, went, ran);
        if first {
            parts.push(Part::Hint(FIRST_AFTER.to_owned()));
        }
        if went.redone {
            self.empty_editor();
        } else if let Some(draft) = &went.editor {
            parts.extend(self.fill_editor(draft));
        }
        self.push(Block::Rewind(parts));
        self.scroll = 0;
    }

    /// The message that left is in the editor again, with what was attached; text begun there
    /// stays, and the message is shown instead.
    fn fill_editor(&mut self, draft: &Draft) -> Vec<Part> {
        let mut parts = Vec::new();
        if !self.input.is_empty() {
            parts.push(say(
                "Your text stays in the editor. The message that left was:",
            ));
            parts.push(row("", vec![Item::Quoted(visible(&draft.text))]));
            return parts;
        }
        self.input = new_input();
        self.input.insert_str(&draft.text);
        // its Enter sends it, not a row of the palette
        self.dismissed = Some(draft.text.clone());
        for lost in self.attach_again(&draft.text, &draft.attachments) {
            let words = Item::Words("Attach it again: Haecceity no longer has it.".to_owned());
            parts.push(row("attached", vec![name(&lost), words]));
        }
        self.rewind.filled = Some((draft.text.clone(), self.attached_now()));
        self.rewind.rest = Some((self.clock)());
        parts
    }

    /// Redo: the message is in the chat again, so it leaves the editor if nobody changed it.
    fn empty_editor(&mut self) {
        let Some((text, things)) = self.rewind.filled.take() else {
            return;
        };
        if self.input.lines().join("\n") == text && self.attached_now() == things {
            self.clear_input();
            self.detach_all();
        }
    }

    /// `/retry` on a turn that ran something: what may happen a second time.
    fn again_parts(&self, ask: &Value) -> Vec<Part> {
        let mut parts = vec![say("Ask again, and maybe run these again?")];
        let rows = self.last_turn_rows();
        let commands: Vec<Item> = (rows.iter())
            .filter_map(|r| {
                let args: Value = serde_json::from_str(&r.call.arguments).ok()?;
                let command = visible(args["command"].as_str()?);
                Some(Item::Quoted(chrome::cut(&command, 160)))
            })
            .take(COMMANDS_SHOWN)
            .collect();
        let all = ask["commands"].as_u64().unwrap_or(0) as u32;
        let more = all.saturating_sub(commands.len() as u32);
        if all > 0 {
            let mut items = commands;
            match (items.len(), more) {
                (_, 0) => {}
                (0, n) => items.push(Item::Words(format!("{n} ran"))),
                (_, n) => items.push(Item::Words(format!("and {n} more, not listed"))),
            }
            parts.push(row("commands", items));
        }
        let services = ask["outside"].as_array().into_iter().flatten();
        let services: Vec<Item> = services.filter_map(Value::as_str).map(name).collect();
        if !services.is_empty() {
            parts.push(row("service", services));
        }
        if let Some(n) = ask["subagents"].as_u64() {
            parts.push(row("subagent", vec![Item::Words(format!("{n} ran"))]));
        }
        parts.push(say(
            "The answer you have now is replaced at once, and /redo cannot bring it back.",
        ));
        parts.push(Part::Keys(
            "/retry --yes asks again · /branch first keeps this answer".to_owned(),
        ));
        parts
    }

    // ---- the picker ----

    /// The next question of the open picker, one at a time, from the tick.
    pub(crate) fn rewind_due(&mut self) -> Option<Op> {
        if !self.rewind.asked.is_empty() {
            return None;
        }
        let p = self.rewind.picker.as_ref()?;
        if !p.page && p.list.is_none() {
            return Some(self.ask_rewind(Asker::List, "rewind", "--json".into()));
        }
        let turn = p.turn;
        if p.plan().is_some() || p.refused == Some(turn) {
            return None;
        }
        Some(self.ask_rewind(Asker::Plan(turn), "rewind", format!("{turn} --json")))
    }

    /// The wheel over the open picker.
    pub(crate) fn rewind_wheel(&mut self, up: bool) -> bool {
        let Some(p) = &mut self.rewind.picker else {
            return false;
        };
        if p.page {
            p.scroll = match up {
                true => p.scroll.saturating_sub(3),
                false => (p.scroll + 3).min(p.room.0),
            };
        }
        true
    }

    /// A key for the open picker; `None` when it is closed.
    pub(crate) fn rewind_key(
        &mut self,
        key: &KeyEvent,
        action: Option<Action>,
    ) -> Option<Option<Op>> {
        let now = (self.clock)();
        let p = self.rewind.picker.as_mut()?;
        let held = now.saturating_duration_since(p.since) < REST;
        p.since = now;
        match action {
            Some(Action::Exit) => return Some(self.shutdown()),
            Some(Action::InputClear) => {
                self.rewind.picker = None;
                return Some(None);
            }
            _ => {}
        }
        if p.page {
            return Some(self.plan_key_of(key, held));
        }
        if crate::places::edit_filter(&mut p.filter, key) {
            p.settle();
            return Some(None);
        }
        if !key.modifiers.is_empty() {
            return Some(None);
        }
        let turns: Vec<u32> = p.shown().iter().map(|t| t.n).collect();
        let at = turns.iter().position(|n| *n == p.turn);
        match (key.code, at) {
            (KeyCode::Esc, _) if p.filter.is_empty() => self.rewind.picker = None,
            (KeyCode::Esc, _) => p.filter.clear(),
            (KeyCode::Up, Some(i)) => p.turn = turns[i.saturating_sub(1)],
            (KeyCode::Down, Some(i)) => p.turn = turns[(i + 1).min(turns.len() - 1)],
            (KeyCode::PageUp, Some(_)) => p.turn = turns[0],
            (KeyCode::PageDown, Some(_)) => p.turn = turns[turns.len() - 1],
            (KeyCode::Enter, Some(_)) => p.turn_page(true),
            _ => {}
        }
        Some(None)
    }

    fn plan_key_of(&mut self, key: &KeyEvent, held: bool) -> Option<Op> {
        let free = self.rewind.asked.is_empty();
        let p = self.rewind.picker.as_mut()?;
        if !key.modifiers.is_empty() {
            return None;
        }
        let (most, step) = p.room;
        let turned = match p.what {
            RewindWhat::All => (RewindWhat::Files, RewindWhat::Chat),
            RewindWhat::Chat => (RewindWhat::All, RewindWhat::Files),
            RewindWhat::Files => (RewindWhat::Chat, RewindWhat::All),
        };
        match key.code {
            KeyCode::Esc => p.turn_page(false),
            KeyCode::Left | KeyCode::Right => {
                p.what = match key.code {
                    KeyCode::Left => turned.0,
                    _ => turned.1,
                };
                p.scroll = 0;
            }
            KeyCode::Char('a') if p.can_force() => p.too = !p.too,
            KeyCode::Up => p.scroll = p.scroll.saturating_sub(1),
            KeyCode::Down => p.scroll = (p.scroll + 1).min(most),
            KeyCode::PageUp => p.scroll = p.scroll.saturating_sub(step),
            KeyCode::PageDown => p.scroll = (p.scroll + step).min(most),
            KeyCode::Enter if !held && free => {
                let plan = p.plan()?;
                let mut args = format!("{} --is {}", plan.turn.n, plan.turn.is);
                args += match p.what {
                    RewindWhat::All => "",
                    RewindWhat::Chat => " --chat",
                    RewindWhat::Files => " --files",
                };
                if p.too && p.can_force() {
                    args += &format!(" --force {}", plan.force);
                }
                p.note = None;
                return Some(self.ask_rewind(Asker::Act, "rewind", args));
            }
            _ => {}
        }
        None
    }

    /// The picker as the whole frame.
    pub(crate) fn rewind_place(&mut self, width: u16, h: usize) -> Vec<L> {
        let g = Grid::chat(width);
        let status = self.status_line(g);
        let now = crate::team::unix_now();
        let Some(p) = &mut self.rewind.picker else {
            return Vec::new();
        };
        let mut out = match p.page {
            true => p.plan_lines(g, h.saturating_sub(1)),
            false => p.list_lines(g, h.saturating_sub(1), now),
        };
        out.push(status);
        out
    }
}

/// The rows of `[?] back  did not finish`.
fn half_way_parts(turn: u32, files: Option<(u32, u32)>) -> Vec<Part> {
    let put = files.map_or(String::new(), |(done, all)| {
        format!(
            "{done} of {} {} put back; ",
            count(all, "file"),
            by(all, "was", "were")
        )
    });
    let chat = match put.is_empty() {
        true => "The chat still has every turn.",
        false => "the chat still has every turn.",
    };
    vec![
        Part::Row {
            waits: true,
            label: "back",
            items: vec![Item::Words("did not finish".to_owned())],
        },
        row(
            "",
            vec![Item::Words(format!(
                "Haecceity stopped in the middle of going back to before turn {turn}. {put}{chat}"
            ))],
        ),
        row(
            "",
            vec![Item::Words(
                "A new message would throw away the only copy of what those files held, so this \
                 chat takes none until you choose."
                    .to_owned(),
            )],
        ),
    ]
}

fn left_items(left: &[FileLeft], most: usize, more: u32) -> Vec<Item> {
    let mut items: Vec<Item> = (left.iter().take(most))
        .flat_map(|f| [name(&f.path), Item::Why(why(f.why))])
        .collect();
    let more = more + left.len().saturating_sub(most) as u32;
    if more > 0 {
        items.push(Item::Words(format!("and {more} more, not listed")));
    }
    items
}

/// What was done, in the words of the mock.
fn after_parts(name: &str, went: &WentBack, (ran, running): (u32, bool)) -> Vec<Part> {
    let n = went.turn;
    let files = count(went.back, "file");
    let not = went.left.len() as u32 + went.more;
    let but = match not {
        0 => String::new(),
        n => format!(", {n} not"),
    };
    let put = match (went.back, not) {
        (0, 0) => "no file had to be put back".to_owned(),
        (0, k) => format!("no file put back, {k} not"),
        _ => format!("{files} put back{but}"),
    };
    let turns = count(went.turns, "turn");
    let line = if went.again {
        format!("Asked again. The first answer was replaced; {put}.")
    } else if went.redone {
        match (went.turns, went.back) {
            (0, _) => format!("Brought back {files}{but}."),
            (_, 0) => format!("Brought back {turns}{but}."),
            _ => format!("Brought back {turns} and {files}{but}."),
        }
    } else if went.what == RewindWhat::Files {
        let are = by(went.back, "is as it was", "are as they were");
        format!("{files} {are} before turn {n}{but}. The chat keeps every turn.")
    } else if name == "undo" {
        let mut put = put;
        if put.starts_with("no") {
            put.replace_range(..1, "N");
        }
        format!("Took back turn {n}. {put}.")
    } else {
        let are = by(went.turns, "is", "are");
        let put = match went.what {
            RewindWhat::Chat => "your files stay as they are now".to_owned(),
            _ => put,
        };
        format!("Went back to before turn {n}. {turns} {are} out of the chat; {put}.")
    };
    let mut parts = vec![say(line)];
    named(
        &mut parts,
        "stays",
        left_items(&went.left, LEFT_SHOWN, went.more),
    );
    if ran > 0 {
        let it = by(ran, "it", "they");
        let still = match (running, ran) {
            (false, _) => "",
            (_, 1) => " It may still be running.",
            _ => " One may still be running.",
        };
        let words = format!("{ran} ran, and what {it} did stays.{still}");
        parts.push(row("commands", vec![Item::Words(words)]));
    }
    if went.redo && !went.redone {
        parts.push(Part::Hint(match (went.what, went.turns) {
            (RewindWhat::Files, _) => format!(
                "ctrl+z or /redo puts {} until you send a message.",
                by(
                    went.back,
                    "it back as it was a moment ago,",
                    "them back as they were a moment ago,"
                )
            ),
            (_, turns) => format!(
                "ctrl+z or /redo brings {} back until you send a message.",
                by(turns, "it", "them")
            ),
        }));
    }
    parts
}

fn turns_leave(n: u32) -> String {
    format!(
        "{} {} this chat",
        count(n, "turn"),
        by(n, "leaves", "leave")
    )
}

/// `Some(how many)`: files changed, and not one of them has a copy.
fn all_before(p: &RewindPlan) -> Option<u32> {
    let none = p.back.is_empty() && p.changed.is_empty() && !p.left.is_empty();
    (none && p.left.iter().all(|f| f.why == LeftWhy::Before))
        .then(|| p.left.len() as u32 + p.more[2])
}

/// The one line under the list.
fn in_one_line(turns: u32, plan: Option<&RewindPlan>) -> String {
    let leave = turns_leave(turns);
    let Some(plan) = plan else {
        return format!("{leave}.");
    };
    if let Some(n) = all_before(plan) {
        return format!(
            "{leave}. The {} {} changed cannot be put back: {} changed before Haecceity kept \
             copies (0.3.2).",
            count(n, "file"),
            by(turns, "it", "they"),
            by(n, "it was", "they"),
        );
    }
    let back = plan.back.len() as u32 + plan.more[0];
    let stay = (plan.changed.len() + plan.left.len()) as u32 + plan.more[1] + plan.more[2];
    let are = |n: u32| format!("{} {}", count(n, "file"), by(n, "is", "are"));
    match (back, stay) {
        (0, 0) => format!("{leave}."),
        (0, n) => format!("{leave}, and {} not put back.", are(n)),
        (n, 0) => format!("{leave}, and {} put back.", are(n)),
        (n, m) => format!("{leave}, and {} put back, {m} not.", are(n)),
    }
}

/// `3 files · ran a command · reached outside`.
fn facts(t: &RewindTurn) -> String {
    let mut out = Vec::new();
    if t.edits > 0 {
        out.push(count(t.edits, "file"));
    }
    match t.commands {
        0 => {}
        1 => out.push("ran a command".to_owned()),
        n => out.push(format!("ran {n} commands")),
    }
    if t.outside > 0 {
        out.push("reached outside".to_owned());
    }
    out.join(&format!(" {} ", theme::glyph(theme::SEP)))
}

impl Picker {
    /// `lines 1-19 of 49 · pgdn`, or nothing.
    fn window_note(what: &str, from: usize, to: usize, of: usize, keys: bool) -> L {
        if from == 0 && to >= of {
            return Line::default();
        }
        let dot = theme::glyph(theme::SEP);
        let mut text = format!("{what} {}-{to} of {of}", from + 1);
        if keys && from > 0 {
            text += &format!(" {dot} pgup");
        }
        if keys && to < of {
            text += &format!(" {dot} pgdn");
        }
        Line::from(vec![pad(MARGIN), styled(text, Role::Quiet)])
    }

    /// The list, `h` lines.
    fn list_lines(&mut self, g: Grid, h: usize, now: u64) -> Vec<L> {
        let shown = self.shown();
        let all = self.list.as_ref().map_or(0, |l| l.turns.len());
        let newest = (self.list.as_ref())
            .and_then(|l| l.turns.first())
            .map_or(0, |t| t.n);
        let lit = shown.iter().position(|t| t.n == self.turn);
        let right = match (&self.list, self.filter.is_empty()) {
            (None, _) => String::new(),
            (_, true) => format!("{} in this chat", count(newest, "turn")),
            _ => format!("{} of {}", shown.len(), count(all as u32, "turn")),
        };
        let mut head = vec![
            Part::Head("Go back to before one of your messages".to_owned(), right),
            Part::Gap,
        ];
        if let Some(note) = &self.note {
            head.extend([say(note.clone()), Part::Gap]);
        }
        if let Some(half) = self.list.as_ref().and_then(|l| l.interrupted.as_ref()) {
            let n = half.turn;
            head.extend([
                say(format!(
                    "Going back to before turn {n} did not finish. /rewind {n} finishes it, /redo \
                     undoes it."
                )),
                Part::Gap,
            ]);
        }
        let mut out = part_lines(g, &head);
        let foot = match self.filter.is_empty() {
            true => "type to find a message · enter shows what will change · esc chat".to_owned(),
            false => "enter shows what will change · esc clears what you typed".to_owned(),
        };
        let mut keys = Vec::new();
        if !self.filter.is_empty() {
            keys.push(say(format!("find: \"{}\"", visible(&self.filter))));
        }
        keys.push(Part::Keys(foot));
        let keys = part_lines(g, &keys);
        let below = match lit {
            _ if self.list.is_none() => {
                vec![say(format!("Looking{}", theme::glyph(theme::ELLIPSIS)))]
            }
            None => vec![say(format!(
                "No message has \"{}\" in it.",
                visible(&self.filter)
            ))],
            Some(_) => {
                let turns = newest.saturating_sub(self.turn) + 1;
                vec![Part::Gap, say(in_one_line(turns, self.plan()))]
            }
        };
        let below = part_lines(g, &below);
        let each = if g.narrow { 2 } else { 1 };
        let free = h.saturating_sub(out.len() + below.len() + keys.len() + 1);
        let room = (free / each).max(1);
        let window = crate::places::window(shown.len(), lit.unwrap_or(0), room);
        let note = Picker::window_note("messages", window.start, window.end, shown.len(), false);
        let most = h.saturating_sub(keys.len() + 1);
        // on a very small screen the lit message goes before the words over it
        out.truncate(most.saturating_sub(window.len() * each));
        out.extend(turn_rows(g, &shown, window, lit, now));
        out.extend(below);
        out.truncate(most);
        out.resize(most, Line::default());
        out.push(note);
        out.extend(keys);
        out
    }

    /// The page with what will change, `h` lines: it is read from its top, and its foot stays.
    fn plan_lines(&mut self, g: Grid, h: usize) -> Vec<L> {
        let body = part_lines(g, &self.plan_parts());
        let act = match self.what {
            RewindWhat::All => "go back: the chat and the files",
            RewindWhat::Chat => "go back: the chat only",
            RewindWhat::Files => "put the files back: the files only",
        };
        let foot = |more: bool| {
            let act = styled(chrome::cut(act, g.inner()), Role::Strong);
            let mut keys = vec![
                "enter goes back".to_owned(),
                format!(
                    "{} chat only, files only",
                    theme::glyph(crate::places::LEFT_RIGHT)
                ),
            ];
            if self.can_force() {
                let n = self
                    .plan()
                    .map_or(0, |p| p.changed.len() as u32 + p.more[1]);
                let ones = by(n, "one", "ones");
                let n = match n {
                    1 => String::new(),
                    n => format!("{n} "),
                };
                keys.push(match self.too {
                    false => format!("a the {n}changed {ones} too"),
                    true => format!("a leaves the {n}changed {ones}"),
                });
            }
            // the line over the foot says it too
            if more && self.can_force() {
                keys.push("pgdn more".to_owned());
            }
            keys.push("esc the list".to_owned());
            let mut out = vec![Line::from([lead(true), vec![act]].concat())];
            out.extend(part_lines(g, &[Part::Keys(keys.join(" · "))]));
            out
        };
        let mut keys = foot(false);
        if body.len() + keys.len() + 1 > h {
            keys = foot(true);
        }
        let room = h.saturating_sub(keys.len() + 1);
        self.room = (body.len().saturating_sub(room), room.max(1));
        self.scroll = self.scroll.min(self.room.0);
        let (from, of) = (self.scroll, body.len());
        let to = (from + room).min(of);
        let mut out: Vec<L> = body.into_iter().skip(from).take(room).collect();
        out.resize(room, Line::default());
        out.push(Picker::window_note("lines", from, to, of, true));
        out.extend(keys);
        out
    }

    fn plan_parts(&self) -> Vec<Part> {
        let prompt = (self.plan().map(|p| &p.turn))
            .or_else(|| self.shown().into_iter().find(|t| t.n == self.turn))
            .map(|t| format!(": \"{}\"", visible(&t.prompt)))
            .unwrap_or_default();
        let mut out = vec![
            Part::Head(
                format!("Go back to before turn {}{prompt}", self.turn),
                String::new(),
            ),
            Part::Gap,
        ];
        if let Some(note) = &self.note {
            out.extend([say(note.clone()), Part::Gap]);
        }
        let Some(plan) = self.plan() else {
            if self.refused != Some(self.turn) {
                out.push(say(format!(
                    "Looking at what will change{}",
                    theme::glyph(theme::ELLIPSIS)
                )));
            }
            return out;
        };
        let leave = turns_leave(plan.turns);
        match self.what {
            RewindWhat::Chat => {
                out.push(say(format!("{leave}.")));
                out.push(say(
                    "Your files stay as they are now. The agent is told, so it checks before it \
                     relies on them.",
                ));
            }
            RewindWhat::Files => out.push(say(
                "The chat keeps every turn. The agent is told that the files are older than the \
                 chat.",
            )),
            RewindWhat::All => out.push(say(self.summary(plan, &leave))),
        }
        if self.what != RewindWhat::Chat {
            self.file_parts(plan, &mut out);
        }
        if self.what == RewindWhat::All {
            not_undone(plan, &mut out);
        }
        out.push(Part::Gap);
        if self.what == RewindWhat::All {
            out.push(say(ALL_FIXED));
        }
        out.push(say(UNTIL));
        if self.first && self.what != RewindWhat::Files {
            out.push(say(FIRST));
        }
        out
    }

    /// The numbers first when some files stay and some commands ran: they are far down the page.
    fn summary(&self, plan: &RewindPlan, leave: &str) -> String {
        let changed = plan.changed.len() as u32 + plan.more[1];
        let (too, stays) = if self.too { (changed, 0) } else { (0, changed) };
        let back = plan.back.len() as u32 + plan.more[0] + too;
        let stay = plan.left.len() as u32 + plan.more[2] + stays;
        let ran = plan.commands_count;
        if stay == 0 || ran == 0 {
            return format!("{leave}.");
        }
        let undone = format!(
            "{} {} not undone",
            count(ran, "command"),
            by(ran, "is", "are")
        );
        let as_is = by(stay, "stays as it is", "stay as they are");
        match back {
            0 => format!("{leave}. {} {as_is}, and {undone}.", count(stay, "file")),
            _ => format!(
                "{leave}. {} {} back, {stay} {as_is}, and {undone}.",
                count(back, "file"),
                by(back, "goes", "go")
            ),
        }
    }

    fn file_parts(&self, plan: &RewindPlan, out: &mut Vec<Part>) {
        let made = |f: &FileBack| match f.how {
            BackHow::Remove => Some(Item::Why("deleted: the agent made it")),
            _ => None,
        };
        let more = |n: u32| (n > 0).then(|| Item::Words(format!("and {n} more, not listed")));
        let files = |files: &[FileBack]| -> Vec<Item> {
            (files.iter())
                .flat_map(|f| [Some(name(&f.path)), made(f)])
                .flatten()
                .collect()
        };
        let mut back = files(&plan.back);
        back.extend(more(plan.more[0]));
        let mut stays = Vec::new();
        if self.too {
            back.extend(files(&plan.changed));
            back.extend(more(plan.more[1]));
        } else {
            for f in &plan.changed {
                stays.extend([name(&f.path), Item::Why(why(LeftWhy::Changed))]);
            }
            stays.extend(more(plan.more[1]));
        }
        stays.extend(left_items(&plan.left, usize::MAX, plan.more[2]));
        out.push(Part::Gap);
        if back.is_empty() && stays.is_empty() {
            out.push(say(match plan.turns {
                1 => "No file has to be put back: this turn changed none.",
                _ => "No file has to be put back: these turns changed none.",
            }));
            return;
        }
        let both = !back.is_empty() && !stays.is_empty();
        named(out, "put back", back);
        if self.too {
            out.push(say(
                "What was changed in them since is lost once you send the next message.",
            ));
        }
        if both {
            out.push(Part::Gap);
        }
        named(out, "stays", stays);
    }
}

/// `Going back does not undo`, when there is something.
fn not_undone(plan: &RewindPlan, out: &mut Vec<Part>) {
    let mut rows = Vec::new();
    let words = |text: String| Item::Words(text);
    let ran = plan.commands_count;
    if ran > 0 {
        let mut items = vec![words(format!(
            "{ran} ran. What {} did stays.",
            by(ran, "it", "they")
        ))];
        items.extend(plan.commands.iter().map(|c| Item::Quoted(visible(c))));
        let more = ran.saturating_sub(plan.commands.len() as u32);
        if more > 0 {
            items.push(words(format!("and {more} more, not listed")));
        }
        rows.push(row("commands", items));
    }
    if plan.running {
        let one = by(ran, "It", "One of them");
        rows.push(row(
            "",
            vec![words(format!(
                "{one} may still be running and may go on changing files."
            ))],
        ));
    }
    let seen = &plan.by_commands;
    if !seen.paths.is_empty() {
        let mut items = vec![words(format!(
            "{} changed while they ran:",
            count(seen.count, "file")
        ))];
        items.extend(seen.paths.iter().map(|p| name(p)));
        let more = seen.count.saturating_sub(seen.paths.len() as u32);
        if more > 0 {
            items.push(words(format!("and {more} more, not listed")));
        } else if seen.cut {
            items.push(words(
                "The list stops here: a command changed more files than Haecceity notes."
                    .to_owned(),
            ));
        }
        rows.push(row("changed", items));
        rows.push(row(
            "",
            vec![words(
                "There may be more: Haecceity does not see a file a command deleted, a file your \
                 ignore rules leave out, or anything outside the project. It keeps no copy of \
                 what a command changes."
                    .to_owned(),
            )],
        ));
    } else if ran > 0 && !seen.watched {
        rows.push(row(
            "changed",
            vec![words(
                "Haecceity was not watching what they changed.".to_owned(),
            )],
        ));
    }
    if !plan.commits.is_empty() {
        let stay = by(plan.commits.len() as u32, "stays", "stay");
        let commits: Vec<String> = plan.commits.iter().map(|c| visible(c)).collect();
        rows.push(row(
            "commit",
            vec![words(format!("{} {stay} in git", commits.join(", ")))],
        ));
    }
    for (i, o) in plan.outside.iter().enumerate() {
        let calls = count(o.calls, "call");
        let who = (o.server.iter().chain([&o.tool])).map(|s| visible(s));
        let who = who.collect::<Vec<_>>();
        let odd = who.iter().any(|w| matches!(name(w), Item::Quoted(_)));
        let text = format!("{}, {calls}", who.join(" "));
        let item = if odd { Item::Quoted(text) } else { words(text) };
        // a quoted one needs its label at a narrow width
        let label = if i == 0 || odd { "service" } else { "" };
        rows.push(row(label, vec![item]));
    }
    if plan.children > 0 {
        let own = by(plan.children, "its", "their");
        rows.push(row(
            "subagent",
            vec![words(format!(
                "{} ran commands of {own} own",
                plan.children
            ))],
        ));
    }
    let team = plan.record.map(|r| match r {
        RecordState::Waiting => {
            "This chat's work record is not published yet. It will be made from the chat as it is \
             after going back."
        }
        RecordState::Published => {
            "This chat's work record is published and still tells of these turns. /team publish \
             replaces it; /team withdraw takes it back."
        }
    });
    rows.extend(team.map(|t| row("team", vec![words(t.to_owned())])));
    if !rows.is_empty() {
        out.extend([Part::Gap, say("Going back does not undo")]);
        out.extend(rows);
    }
}

/// The person's messages, one line each; at a narrow width when and what under it.
fn turn_rows(
    g: Grid,
    turns: &[&RewindTurn],
    window: std::ops::Range<usize>,
    lit: Option<usize>,
    now: u64,
) -> Vec<L> {
    let widest = |i: &mut dyn Iterator<Item = usize>| i.max().unwrap_or(0);
    let when = |t: &RewindTurn| t.at.map(|at| crate::map::ago(now, at)).unwrap_or_default();
    let num = widest(&mut turns.iter().map(|t| t.n.to_string().len()));
    let when_w = widest(&mut turns.iter().map(|t| when(t).width()));
    let at = MARGIN + num + 2;
    // the message keeps 20 columns
    let most = g.w.saturating_sub(at + MARGIN + when_w + 3 + 3 + 20);
    let facts_w = widest(&mut turns.iter().map(|t| facts(t).width())).min(most);
    let mut out = Vec::new();
    for i in window {
        let Some(t) = turns.get(i) else { break };
        let is_lit = lit == Some(i);
        let role = if is_lit { Role::Strong } else { Role::Ink };
        let mut spans = lead(is_lit);
        spans.push(styled(format!("{:>num$}  ", t.n), Role::Quiet));
        let prompt = visible(&t.prompt);
        if g.narrow {
            let room = g.w.saturating_sub(at + MARGIN);
            spans.push(styled(chrome::cut(&prompt, room), role));
            out.push(Line::from(spans));
            let parts: Vec<String> = [when(t), facts(t)]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            let under = parts.join(&format!(" {} ", theme::glyph(theme::SEP)));
            let under = chrome::cut(&under, room);
            out.push(Line::from(vec![pad(at), styled(under, Role::Quiet)]));
            continue;
        }
        let room = g.w.saturating_sub(at + MARGIN + when_w + 3 + facts_w + 3);
        spans.push(styled(pad_to(&chrome::cut(&prompt, room), room + 3), role));
        spans.push(styled(pad_to(&when(t), when_w + 3), Role::Quiet));
        spans.push(styled(chrome::cut(&facts(t), facts_w), Role::Quiet));
        out.push(Line::from(spans));
    }
    out
}

/// What of the engine's words is known here.
#[cfg(test)]
pub(crate) fn engine_sentences() -> impl Iterator<Item = &'static str> {
    (SAID.iter().map(|(engine, _)| *engine)).chain([
        ENGINE_ELSEWHERE,
        ENGINE_FULL,
        ENGINE_FIRST,
        ENGINE_HELD,
        ENGINE_NOT_FINISHED,
        "This chat has {}; turn {asked} is not one of them.",
        "/retry: the command /{} that started this turn is no longer there.",
        "{done} of {} put back.",
    ])
}
