//! TD2, the transcript (docs/design/TUI-DESIGN.md §4.3, §4.4, §4.12, §4.26, §4.27; notes in
//! docs/design/notes/TD2.md): the request as the turn's heading with its number; work rows on
//! the grid (the verb in the label column, the object whole, the result ranged right, no mark
//! for what went as expected); consecutive read-only steps in one row; the outcome line; the
//! evidence in place under it; the compaction rule; the long session's ledger fold.
//!
//! Model and tool text goes through the existing cleaning, never around it: objects (paths,
//! commands) through `visible` (escaped, as the asks show them), prose and output through the
//! markdown wrappers (controls and bidi stripped).

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_protocol::{Evidence, PermissionReply, PermissionRequest, Verdict, keys, visible};
use ratatui::text::{Line, Span};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::app::{AppState, Block, Child, Entry, ToolRow};
use crate::chrome::{self, Grid, LABEL, MARGIN, lr, pad, pad_to, styled};
use crate::markdown::{self, plain, wrap_chars};
use crate::render::{diff_visible, exit_word};
use crate::theme::{self, Glyph, Role};

type L = Line<'static>;

/// A diff opened with ctrl+o shows this many lines.
const MAX_DIFF_LINES: usize = 20;
/// A finished diff on a tall screen shows its first lines (§4.4).
const TALL_DIFF_LINES: usize = 7;
/// A screen taller than this is tall.
const TALL_ROWS: u16 = 30;
/// A command's output opened with ctrl+o shows this many lines.
const MAX_OUTPUT_LINES: usize = 8;
/// This many consecutive read-only steps or more fold into one row.
const GROUP_MIN: usize = 3;
/// In a long session the last this many turns stay whole.
const LEDGER_KEEP: usize = 2;
/// The request's width in a ledger line (§4.27).
const LEDGER_TEXT: usize = 44;

/// The transcript's view state: the turn in focus and what the person opened.
#[derive(Default)]
pub(crate) struct View {
    /// The turn `[` `]` moved to; ctrl+o opens or folds it, ctrl+end leaves it.
    pub(crate) focus: Option<usize>,
    /// ctrl+o with no turn in focus opened every row that folds (a read group, a diff, a
    /// command's output); it opens them with the thinking and folds them with it.
    pub(crate) open: bool,
    /// Folded turns the person opened.
    opened: BTreeSet<usize>,
    /// Turns the last frame folded into ledger lines.
    folded: BTreeSet<usize>,
    /// The next frame scrolls the focused turn to the top of the view.
    seek: bool,
    /// The last frame was tall: a finished diff shows its first lines.
    tall: bool,
    /// Requests in the last frame, and the line each turn started on (index = its number).
    turns: usize,
    starts: Vec<usize>,
}

/// What every block of one frame is drawn with.
struct Ctx {
    g: Grid,
    /// ctrl+o opened every row that folds.
    open: bool,
    /// The thinking is shown (`tui.show_thinking`, then ctrl+o).
    thinking: bool,
    tall: bool,
    busy: bool,
    now: Instant,
    /// Configured MCP servers: a tool named `<server>_…` is an `mcp` row.
    mcp: Vec<String>,
    /// The open asks, in order.
    asks: Vec<OpenAsk>,
    /// Subagents of running `task` calls that got their place, the first `task` call whose
    /// child waits for one, and why it waits.
    queue: (usize, Option<String>, String),
}

/// What an open ask says of who waits on it.
struct OpenAsk {
    /// The call it waits on.
    call: Option<String>,
    /// From a subagent: its `task` call.
    task: Option<String>,
    /// The session that asks: a subagent's own.
    session: String,
    /// A `task` ask's agent and brief: which item of a batch it is about.
    brief: Option<(String, String)>,
}

/// One turn being assembled: its lines and what its ledger line says.
#[derive(Default)]
struct Turn {
    lines: Vec<L>,
    /// The last piece added was a work row (no blank between work rows).
    work: bool,
    request: String,
    verdict: Option<Evidence>,
    adds: usize,
    dels: usize,
    files: BTreeSet<String>,
    exit: Option<i64>,
}

impl Turn {
    /// One blank line between blocks, none between work rows (§0.4).
    fn add(&mut self, lines: Vec<L>, work: bool) {
        if lines.is_empty() {
            return;
        }
        if !self.lines.is_empty() && !(work && self.work) && !theme::reader() {
            self.lines.push(Line::default());
        }
        self.lines.extend(lines);
        self.work = work;
    }

    /// What the ledger line says the turn did.
    fn note(&mut self, block: &Block) {
        match block {
            Block::User(text) => self.request.clone_from(text),
            Block::Verdict(v) => self.verdict = Some(v.evidence),
            Block::Tool(row) if row.output.is_some() && !row.is_error => {
                let args = args(row);
                if let Some(diff) = row_diff(row, &args) {
                    let (a, d) = counts(&diff);
                    self.adds += a;
                    self.dels += d;
                    let path = args.get("filePath").and_then(Value::as_str);
                    self.files.insert(path.unwrap_or(&row.call.id).to_owned());
                }
                if row.call.name == keys::BASH {
                    self.exit = row.exit.or(self.exit);
                }
            }
            Block::Tool(row) if row.call.name == keys::BASH && row.exit.is_some() => {
                self.exit = row.exit;
            }
            _ => {}
        }
    }

    /// The turn folded to one line (§4.27): number, verdict mark, request, what it did.
    fn ledger(&self, g: Grid, n: usize) -> L {
        let mark = match self.verdict.map(verdict_mark) {
            Some((Some(m), _, role)) => styled(theme::glyph(m), role),
            _ => pad(1),
        };
        let tw = if g.narrow {
            g.inner().saturating_sub(6)
        } else {
            LEDGER_TEXT.min(g.inner().saturating_sub(30))
        };
        let first = self.request.lines().next().unwrap_or("");
        let text = chrome::cut(&visible(first), tw);
        let mut spans = vec![
            pad(MARGIN),
            styled(format!("{n:>3}"), Role::Quiet),
            pad(1),
            mark,
            pad(1),
            styled(pad_to(&text, tw), Role::Ink),
        ];
        if !g.narrow {
            spans.push(pad(2));
            spans.push(styled(self.what(), Role::Quiet));
        }
        Line::from(spans)
    }

    fn what(&self) -> String {
        if !self.files.is_empty() {
            let n = self.files.len();
            let mut s = format!("+{}", self.adds);
            if self.dels > 0 {
                s += &format!(" {}{}", theme::glyph(theme::MINUS), self.dels);
            }
            return format!("{s}, {n} file{}", if n == 1 { "" } else { "s" });
        }
        match self.exit {
            Some(e) => format!("exit {e}"),
            None => "no change".to_owned(),
        }
    }
}

impl AppState {
    /// The transcript at `width` in a frame `rows` tall whose transcript area is `height` rows:
    /// every turn, the long session's early turns folded to ledger lines, then the prompts still
    /// queued.
    pub(crate) fn transcript_lines(&mut self, width: u16, rows: u16, height: usize) -> Vec<L> {
        let g = Grid::chat(width);
        let tall = rows > TALL_ROWS;
        if tall != self.td.tall {
            self.td.tall = tall;
            for e in &mut self.entries {
                e.cache = None;
            }
        }
        let ctx = Ctx {
            g,
            open: self.td.open,
            thinking: self.show_thinking,
            tall,
            busy: self.busy,
            now: (self.clock)(),
            mcp: self.mcp.keys().cloned().collect(),
            asks: (self.pending.iter())
                .filter(|r| !self.replied.contains(&r.id))
                .map(|r| {
                    let text = |k: &str| Some(r.metadata.get(k)?.as_str()?.to_owned());
                    OpenAsk {
                        call: r.tool_call_id.clone(),
                        task: r.child.as_ref().map(|c| c.call_id.clone()),
                        session: r.session_id.clone(),
                        brief: text("agent").zip(text("brief")),
                    }
                })
                .collect(),
            queue: self.queue(),
        };
        let last = self.entries.len().saturating_sub(1);
        // §4.5: the ask stands in place of the row it waits on, so that row is not drawn; a
        // plan's row stays, since it is the plan its ask is about (§4.10)
        let asked = (self.trust_screen.is_none())
            .then(|| self.front_request())
            .flatten()
            // a child's call is no row of this transcript, whatever its id (T82-006)
            .filter(|r| !crate::app::is_plan(r) && r.child.is_none())
            .and_then(|r| r.tool_call_id.clone());
        // A batch's row stays: the ask is about one of its items, and the others may run.
        let is_asked = |e: &Entry| matches!(&e.block, Block::Tool(r) if Some(&r.call.id) == asked.as_ref() && batch_rows(r).is_none());
        let evidence = self
            .evidence_open
            .then(|| evidence_lines(g, self.verdict.as_ref()))
            .map(|l| if theme::reader() { linear(l) } else { l });
        let evidence_at = (self.evidence_open && self.verdict.is_some())
            .then(|| (self.entries.iter()).rposition(|e| matches!(e.block, Block::Verdict(_))))
            .flatten();
        let reader = theme::reader();
        let mut turns = vec![Turn::default()];
        let mut i = 0;
        while i < self.entries.len() {
            // for a screen reader every row is written once and stays: no groups, no ledger
            let end = if ctx.open || reader {
                i
            } else {
                (i..self.entries.len())
                    .find(|&j| {
                        let e = &self.entries[j];
                        is_asked(e) || !matches!(&e.block, Block::Tool(r) if read_only(r))
                    })
                    .unwrap_or(self.entries.len())
            };
            if end - i >= GROUP_MIN {
                let rows: Vec<&ToolRow> = (self.entries[i..end].iter())
                    .filter_map(|e| match &e.block {
                        Block::Tool(r) => Some(&**r),
                        _ => None,
                    })
                    .collect();
                let lines = group_lines(&rows, &ctx);
                if let Some(t) = turns.last_mut() {
                    t.add(lines, true);
                }
                i = end;
                continue;
            }
            if is_asked(&self.entries[i]) {
                i += 1;
                continue;
            }
            let entry = &mut self.entries[i];
            if matches!(entry.block, Block::User(_)) {
                turns.push(Turn::default());
            }
            let number = turns.len() - 1;
            let streaming = ctx.busy
                && i == last
                && matches!(entry.block, Block::Assistant(_) | Block::Reasoning(_));
            let live =
                streaming || matches!(&entry.block, Block::Tool(r) if ctx.busy && running(r));
            // a live block is never cached, so the first frame after it ends draws it again
            let lines = if live {
                block_lines(&entry.block, &ctx, number, streaming)
            } else {
                if entry.cache.as_ref().is_none_or(|(w, _)| *w != width) {
                    let lines = block_lines(&entry.block, &ctx, number, false);
                    entry.cache = Some((width, lines));
                }
                entry
                    .cache
                    .as_ref()
                    .map(|(_, l)| l.clone())
                    .unwrap_or_default()
            };
            let work = matches!(entry.block, Block::Tool(_) | Block::Reasoning(_));
            if let Some(t) = turns.last_mut() {
                t.note(&entry.block);
                if matches!(
                    entry.block,
                    Block::Panel(crate::attach::Panel::Sent(_)) | Block::FromServer { .. }
                ) {
                    // what a message carries stands right under it
                    t.lines.extend(lines);
                } else {
                    t.add(lines, work);
                }
                if Some(i) == evidence_at {
                    t.lines.extend(evidence.clone().unwrap_or_default());
                }
            }
            i += 1;
        }
        if evidence_at.is_none()
            && let (Some(t), Some(lines)) = (turns.last_mut(), evidence)
        {
            t.add(lines, false);
        }

        let requests = turns.len() - 1;
        let total: usize = turns.iter().map(|t| t.lines.len() + 1).sum();
        let fold = total > height && requests > LEDGER_KEEP && !reader;
        let mut out: Vec<L> = Vec::new();
        let mut starts = vec![0; turns.len()];
        let mut folded = BTreeSet::new();
        let mut in_ledger = false;
        for (k, t) in turns.into_iter().enumerate() {
            if fold && k >= 1 && k + LEDGER_KEEP <= requests && !self.td.opened.contains(&k) {
                if !out.is_empty() && !in_ledger {
                    out.push(Line::default());
                }
                starts[k] = out.len();
                out.push(t.ledger(g, k));
                folded.insert(k);
                in_ledger = true;
            } else if !t.lines.is_empty() {
                if !out.is_empty() && !reader {
                    out.push(Line::default());
                }
                starts[k] = out.len();
                out.extend(t.lines);
                in_ledger = false;
            }
        }
        // the turn in focus: its number in bold
        if let Some(k) = self.td.focus.filter(|k| (1..=requests).contains(k))
            && let Some(line) = out.get_mut(starts[k])
        {
            let n = k.to_string();
            for span in line.spans.iter_mut().filter(|s| s.content.trim() == n) {
                span.style = theme::style(Role::Strong);
            }
        }
        // prompts still waiting for their turn sit below the transcript, marked as queued
        let mut waiting = self.waiting_lines(g);
        if reader {
            waiting = linear(waiting);
        } else if !out.is_empty() && !waiting.is_empty() {
            out.push(Line::default());
        }
        out.extend(waiting);
        self.td.turns = requests;
        self.td.starts = starts;
        self.td.folded = folded;
        out
    }

    /// After `[` `]` or ctrl+o on a turn: scroll so the turn in focus starts the view.
    pub(crate) fn seek_turn(&mut self, len: usize, height: usize) {
        if !std::mem::take(&mut self.td.seek) {
            return;
        }
        let Some(at) = (self.td.focus).and_then(|k| self.td.starts.get(k).copied()) else {
            return;
        };
        let max = len.saturating_sub(height);
        self.scroll = max - at.min(max);
    }

    /// `[` `]` on an empty composer that has the keys: the previous or next turn (§4.27). `[`
    /// from the live end goes to the last turn; `]` past the last returns to the live end.
    pub(crate) fn turn_key(&mut self, key: &KeyEvent) -> bool {
        let KeyCode::Char(c @ ('[' | ']')) = key.code else {
            return false;
        };
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            || !self.input.is_empty()
            || !self.composer_lit()
            || self.td.turns == 0
            || (c == ']' && self.td.focus.is_none())
        {
            return false;
        }
        let n = self.td.turns;
        self.td.focus = match (c, self.td.focus) {
            ('[', None) => Some(n),
            ('[', Some(k)) => Some(k.saturating_sub(1).max(1)),
            (_, Some(k)) if k < n => Some(k + 1),
            _ => None,
        };
        if self.td.focus.is_some() {
            self.td.seek = true;
        } else {
            self.scroll = 0;
        }
        true
    }

    /// ctrl+o on a turn in focus that is folded (or was opened): open or fold it. `false` when
    /// no such turn is in focus.
    pub(crate) fn toggle_focused_turn(&mut self) -> bool {
        let Some(k) = self.td.focus else {
            return false;
        };
        if self.td.opened.remove(&k) {
        } else if self.td.folded.contains(&k) {
            self.td.opened.insert(k);
        } else {
            return false;
        }
        self.td.seek = true;
        true
    }

    /// The gap row while a turn is in focus: which, what ctrl+o does to it, and the way back.
    pub(crate) fn focus_line(&self, g: Grid) -> Option<L> {
        let k = self.td.focus?;
        let dot = theme::glyph(theme::SEP);
        let mut left = vec![
            pad(MARGIN),
            styled(format!("turn {k} of {}", self.td.turns), Role::Ink),
        ];
        let what = if self.td.folded.contains(&k) {
            Some("ctrl+o opens")
        } else if self.td.opened.contains(&k) {
            Some("ctrl+o folds")
        } else {
            None
        };
        if let Some(what) = what {
            left.push(styled(format!(" {dot} {what}"), Role::Quiet));
        }
        let back = self.keymap.last_key().unwrap_or_default();
        Some(lr(left, vec![styled(back, Role::Quiet)], g.w))
    }

    /// The turn the scroll line names: the one in focus, else the last (§4.27).
    pub(crate) fn turn_of(&self) -> Option<(usize, usize)> {
        let n = self.td.turns;
        (n > 0).then(|| (self.td.focus.unwrap_or(n), n))
    }

    /// The `task` calls still running: their rows.
    fn running_tasks(&self) -> Vec<&ToolRow> {
        (self.entries.iter())
            .filter_map(|e| match &e.block {
                Block::Tool(r) if self.busy && running(r) && keys::is_task(&r.call.name) => {
                    Some(&**r)
                }
                _ => None,
            })
            .collect()
    }

    /// [`Self::running_tasks`] with each batch as its items, those that ended left out.
    fn running_children(&self) -> Vec<Cow<'_, ToolRow>> {
        (self.running_tasks().into_iter())
            .flat_map(|r| match batch_rows(r) {
                Some(items) => items.into_iter().map(Cow::Owned).collect(),
                None => vec![Cow::Borrowed(r)],
            })
            .filter(|r| running(r))
            .collect()
    }

    /// Subagents that got their place, the first `task` call whose child waits for one (a
    /// running call that has sent no event while another runs: SA7a W7), and the reason that
    /// row gives: one child at a time is the engine's rule while only one runs.
    fn queue(&self) -> (usize, Option<String>, String) {
        let rows = self.running_children();
        let started: usize = rows.iter().map(|r| r.subagent.len()).sum();
        let first = (rows.iter().find(|r| r.subagent.is_empty())).map(|r| r.call.id.clone());
        let provider = (self.models.iter())
            .find(|m| m.answers_to(&self.model))
            .map(|m| visible(&m.provider));
        let why = match provider {
            _ if self.one_at_a_time => "waits its turn: the provider limited requests".to_owned(),
            _ if started != 1 => "waits its turn".to_owned(),
            Some(p) => format!("waits its turn: {p} runs one subagent at a time"),
            None => "waits its turn: one subagent runs at a time".to_owned(),
        };
        (started, first, why)
    }

    /// The status line while subagents run (SA7a W2): `1 subagent 12s`, `3 subagents 12s`, and
    /// `1 of 3 subagents 12s` when some wait their turn; the seconds of the one running longest.
    pub(crate) fn subagent_words(&self) -> Option<String> {
        let rows = self.running_children();
        let total: usize = rows.iter().map(|r| r.subagent.len().max(1)).sum();
        let live: Vec<Instant> = rows
            .iter()
            .flat_map(|r| &r.subagent)
            .map(|c| c.since)
            .collect();
        let since = live.iter().min()?;
        let secs = shown_secs(*since, (self.clock)());
        let n = live.len();
        Some(match (n, total) {
            (1, 1) => format!("1 subagent {secs}s"),
            (n, total) if total > n => format!("{n} of {total} subagents {secs}s"),
            (n, _) => format!("{n} subagents {secs}s"),
        })
    }

    /// Running `task` calls' children, counted as `esc stops all 3` counts them.
    pub(crate) fn subagents_running(&self) -> usize {
        (self.running_children().iter())
            .map(|r| r.subagent.len().max(1))
            .sum()
    }

    /// The subagent behind an ask (§7.2): the harness's field alone. A server that numbers each
    /// response's calls gives the parent and a child the same ids (T82-006).
    pub(crate) fn child_of(&self, request: &PermissionRequest) -> Option<(String, String)> {
        (request.child.as_ref()).map(|c| (c.agent.clone(), c.label.clone()))
    }

    /// While a command runs, the status line says it in its own words (§4.11:
    /// `cargo test 12s`): its first two words and the seconds since it started.
    pub(crate) fn running_words(&self) -> Option<String> {
        if let Some(words) = self.subagent_words() {
            return Some(words);
        }
        let row = (self.entries.iter().rev())
            .take_while(|e| !matches!(e.block, Block::User(_)))
            .find_map(|e| match &e.block {
                Block::Tool(r) if running(r) => Some(r),
                _ => None,
            })?;
        if row.call.name != keys::BASH {
            return None;
        }
        let command = args(row).get("command")?.as_str()?.to_owned();
        let words: Vec<&str> = command.split_whitespace().take(2).collect();
        let secs = shown_secs(row.started?, (self.clock)());
        Some(format!(
            "{} {secs}s",
            chrome::cut(&visible(&words.join(" ")), 24)
        ))
    }
}

impl ToolRow {
    /// A row for a call that has not finished.
    pub(crate) fn new(call: hae_protocol::ToolCall) -> Self {
        ToolRow {
            call,
            title: None,
            output: None,
            is_error: false,
            diff: None,
            subagent: Vec::new(),
            children: Vec::new(),
            started: None,
            secs: None,
            exit: None,
            allowed: None,
            person: false,
            picture: None,
        }
    }
}

/// CB3 (docs/design/V0.3.2-PART-B.md §3.4): a side question; `answer` is `None` while it waits.
pub(crate) struct Aside {
    question: String,
    answer: Option<Answered>,
}

struct Answered {
    text: String,
    error: bool,
    tokens: Option<u64>,
}

impl AppState {
    /// `/btw <question>` was sent: its row waits.
    pub(crate) fn aside_asked(&mut self, question: &str) {
        self.push(Block::Aside(Aside {
            question: question.trim().to_owned(),
            answer: None,
        }));
    }

    /// The reply of `/btw`: into the row that waits for it, else a row of its own.
    pub(crate) fn aside_reply(&mut self, text: &str, error: bool, data: &Value) {
        let Some(question) = data["question"].as_str() else {
            // `/btw` alone: its usage line
            return self.notice(text, error);
        };
        let answered = Answered {
            text: text.to_owned(),
            error,
            tokens: data["usage"]["total_tokens"].as_u64(),
        };
        let mut waiting = self.entries.iter_mut().filter(
            |e| matches!(&e.block, Block::Aside(a) if a.answer.is_none() && a.question == question),
        );
        // Of two equal questions the later one is refused.
        let row = if error {
            waiting.next_back()
        } else {
            waiting.next()
        };
        if let Some(entry) = row {
            entry.cache = None;
            if let Block::Aside(aside) = &mut entry.block {
                aside.answer = Some(answered);
            }
            return;
        }
        self.push(Block::Aside(Aside {
            question: question.to_owned(),
            answer: Some(answered),
        }));
    }
}

fn aside_lines(g: Grid, aside: &Aside) -> Vec<L> {
    let label = ("aside", Role::Quiet);
    let question = (aside.question.as_str(), Role::Ink);
    let Some(answer) = &aside.answer else {
        let right = vec![styled("answering", Role::Quiet)];
        return work(g, None, label, question, right, true);
    };
    let mark = (answer.error).then(|| styled(theme::glyph(theme::FAIL), Role::Fail));
    let mut out = work(g, mark, label, question, Vec::new(), true);
    let at = indent(g, label.0);
    let width = g.w.saturating_sub(MARGIN + at).min(g.measure()).max(1);
    let quiet = |text: &str| {
        plain(
            text,
            theme::style(Role::Quiet),
            at + width,
            pad(at),
            pad(at),
        )
    };
    if answer.error {
        out.extend(quiet(&answer.text));
        return out;
    }
    out.extend(
        (markdown::render(&answer.text, width, false).into_iter()).map(|mut l| {
            l.spans.insert(0, pad(at));
            l
        }),
    );
    let unseen = format!("{} the agent does not see this", theme::glyph(theme::SEP));
    out.extend(quiet(&match answer.tokens {
        Some(n) => format!("{} tokens {unseen}", crate::map::count(n)),
        None => "the agent does not see this".to_owned(),
    }));
    out
}

fn running(row: &ToolRow) -> bool {
    row.output.is_none() && row.started.is_some()
}

/// Seconds since `from`, in steps of the motion setting (§3.5).
fn shown_secs(from: Instant, now: Instant) -> u64 {
    let secs = now.saturating_duration_since(from).as_secs();
    let step = match theme::look().motion {
        theme::Motion::Full => 1,
        theme::Motion::Reduced => 5,
    };
    secs - secs % step
}

fn args(row: &ToolRow) -> Value {
    serde_json::from_str(&row.call.arguments).unwrap_or_default()
}

/// A read-only step that went as expected: it may fold with its neighbours.
fn read_only(row: &ToolRow) -> bool {
    let reads = [
        keys::READ,
        keys::GLOB,
        keys::GREP,
        keys::LIST,
        keys::KNOWLEDGE,
    ];
    reads.contains(&row.call.name.as_str()) && !(row.is_error && row.output.is_some())
}

/// V0.3.2-PART-B §10.2: rows of the grid as lines of words, one for one: no columns and no marks. The
/// gutter stays, because it says whose words follow.
pub(crate) fn linear(lines: Vec<L>) -> Vec<L> {
    let gutter = theme::glyph(theme::GUTTER);
    let marks = [theme::WAIT, theme::RUN, theme::OK, theme::HOLLOW].map(theme::glyph);
    let one = |line: L| {
        let at = (line.spans.iter()).position(|s| s.content == gutter);
        let (own, theirs) = line.spans.split_at(at.unwrap_or(line.spans.len()));
        let words: String = (own.iter().enumerate())
            .map(|(i, s)| match s.content.as_ref() {
                m if i < 3 && marks.contains(&m.trim_end()) => " ",
                m if i < 3 && m == theme::glyph(theme::FAIL) => "failed:",
                text => text,
            })
            .collect();
        let mut out = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if !theirs.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.extend(theirs.iter().map(|s| s.content.as_ref()));
        }
        Line::from(styled(out, Role::Ink))
    };
    lines.into_iter().map(one).collect()
}

/// The words the harness starts a line with; a later line of anybody's text that starts with one
/// stands behind the gutter, so that no answer writes a question or a verdict of its own.
const SPOKEN: [&str; 17] = [
    "you:",
    "answer:",
    "question:",
    "choices:",
    "note:",
    "error:",
    "plan:",
    "thinking:",
    "aside:",
    "status:",
    "verified:",
    "checked:",
    "unchecked:",
    "failing:",
    "no change:",
    "ran ",
    "waiting for",
];

fn unforged(mut lines: Vec<L>) -> Vec<L> {
    for line in lines.iter_mut().skip(1) {
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        let text = text.trim_start().to_lowercase();
        if SPOKEN.iter().any(|w| text.starts_with(w)) {
            let gutter = format!("{} ", theme::glyph(theme::GUTTER));
            line.spans.insert(0, styled(gutter, Role::Quiet));
        }
    }
    lines
}

/// `You: …`: a word that says whose line it is, then the text whole.
fn say(g: Grid, label: &str, text: &str) -> Vec<L> {
    let style = theme::style(Role::Ink);
    let w = g.w.saturating_sub(MARGIN).max(1);
    unforged(plain(&format!("{label}: {text}"), style, w, pad(0), pad(0)))
}

/// [`say`] for text in markdown; a list, a heading or a code block starts on its own line.
fn say_markdown(g: Grid, label: &str, text: &str) -> Vec<L> {
    let text = text.trim();
    let number = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let prose = text.starts_with(char::is_alphanumeric)
        && !(number.len() < text.len() && number.starts_with(['.', ')']));
    let sep = if prose { " " } else { "\n\n" };
    let w = g.w.saturating_sub(MARGIN).max(1);
    let lines = markdown::render(&format!("{label}:{sep}{text}"), w, false);
    let bare =
        |l: &L| (l.spans.iter()).all(|s| s.content.chars().all(|c| " ─┌┬┐├┼┤└┴┘".contains(c)));
    let mut lines: Vec<L> = lines.into_iter().filter(|l| !bare(l)).collect();
    for span in lines.iter_mut().flat_map(|l| &mut l.spans) {
        // the renderer's own bullets and borders, which a reader spells out
        if !span.content.is_ascii() {
            span.content = (span.content.replace(['•', '◦', '▪'], "-"))
                .replace('│', "|")
                .into();
        }
    }
    unforged(lines)
}

/// One block for a screen reader: written once, when it is whole.
fn spoken(block: &Block, ctx: &Ctx, streaming: bool) -> Vec<L> {
    let g = ctx.g;
    match block {
        Block::Assistant(_) | Block::Reasoning(_) if streaming => Vec::new(),
        Block::Reasoning(_) if !ctx.thinking => Vec::new(),
        Block::User(text) => say(g, "You", text),
        Block::Assistant(text) if text.trim().is_empty() => Vec::new(),
        Block::Assistant(text) => say_markdown(g, "Answer", text),
        Block::Reasoning(text) => say(g, "Thinking", text.trim()),
        Block::Tool(row) => spoken_tool(row, ctx),
        Block::Verdict(v) => {
            let (_, word, _) = verdict_mark(v.evidence);
            say(g, &capital(word), &verdict_words(v))
        }
        Block::Notice { text, error } => say(g, if *error { "Error" } else { "Note" }, text),
        Block::Aside(aside) => {
            let mut out = say(g, "Aside", &aside.question);
            if let Some(answer) = &aside.answer {
                out.extend(if answer.error {
                    say(g, "Error", &answer.text)
                } else {
                    say_markdown(g, "Answer to the aside", &answer.text)
                });
            }
            out
        }
        _ => linear(grid_lines(block, ctx, 0, false)),
    }
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    (chars.next()).map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

/// A tool call: one line when it starts and how it ended. A command and a subagent can take long, so
/// their end is a line of its own; the others end on theirs.
fn spoken_tool(row: &ToolRow, ctx: &Ctx) -> Vec<L> {
    let g = ctx.g;
    let line = |text: String| {
        let w = g.w.saturating_sub(MARGIN).max(1);
        plain(&text, theme::style(Role::Ink), w, pad(0), pad(0))
    };
    let finished = row.output.is_some();
    if keys::is_task(&row.call.name) {
        let batch = batch_rows(row);
        let items = batch.as_deref().unwrap_or(std::slice::from_ref(row));
        let start = |r: &ToolRow| {
            line(format!(
                "task {}: {}",
                task_agent(r),
                visible(&task_label(r))
            ))
        };
        let mut out: Vec<L> = items.iter().flat_map(start).collect();
        let call = batch.is_some().then_some(&row.call.id);
        for r in items.iter().filter(|r| r.output.is_some()) {
            out.extend(linear(task_lines(r, ctx, call)));
        }
        return out;
    }
    let args = args(row);
    if row.call.name == keys::EXIT_PLAN
        && let Some(plan) = args.get("plan").and_then(Value::as_str)
    {
        return say_markdown(g, "Plan", plan);
    }
    let (label, object) = verb(row, &args, &ctx.mcp);
    let start = format!("{label} {object}");
    if !finished {
        return line(start);
    }
    if ctx.open || row.picture.is_some() {
        // ctrl+o: the row with its diff or its output
        return linear(tool_lines(row, ctx));
    }
    let bash = row.call.name == keys::BASH;
    let output = row.output.as_deref().unwrap_or("");
    let mut how = Vec::new();
    match output.trim() {
        INTERRUPTED if row.is_error => how.push("stopped by you".to_owned()),
        crate::attach::NOT_RUN if row.is_error => how.push("not run, you steered".to_owned()),
        _ => {
            how.push(if row.is_error { "failed" } else { "ok" }.to_owned());
            if let Some(e) = row.exit.filter(|e| bash && *e != 0) {
                how.push(format!("exit {e}"));
            }
            if let Some(diff) = row_diff(row, &args).filter(|_| !row.is_error) {
                let (a, r) = counts(&diff);
                how.push(format!("{a} lines added, {r} removed"));
            }
        }
    }
    if let Some(secs) = row
        .secs
        .map(|s| s.round() as u64)
        .filter(|s| bash && *s > 0)
    {
        how.push(if secs >= 60 {
            format!("{} min {} s", secs / 60, secs % 60)
        } else {
            format!("{secs} s")
        });
    }
    let how = how.join(", ");
    let mut out = if bash {
        [line(start), line(format!("ran {object}: {how}"))].concat()
    } else {
        line(format!("{start}: {how}"))
    };
    if row.is_error
        && let Some(first) = output
            .lines()
            .find(|l| !l.trim().is_empty() && !how.contains("you"))
    {
        let text = format!("{} {}", theme::glyph(theme::GUTTER), visible(first.trim()));
        out.push(Line::from(styled(chrome::cut(&text, g.w), Role::Ink)));
    }
    out
}

fn block_lines(block: &Block, ctx: &Ctx, number: usize, streaming: bool) -> Vec<L> {
    if theme::reader() {
        spoken(block, ctx, streaming)
    } else {
        grid_lines(block, ctx, number, streaming)
    }
}

fn grid_lines(block: &Block, ctx: &Ctx, number: usize, streaming: bool) -> Vec<L> {
    let g = ctx.g;
    match block {
        Block::User(text) => request_lines(g, text, Some(number)),
        Block::FromServer { server, text } => {
            let n = text.lines().count();
            let s = if n == 1 { "" } else { "s" };
            let dot = theme::glyph(theme::SEP);
            let what = format!("from the server \"{}\" {dot} {n} line{s}", visible(server));
            let shows = styled("ctrl+o shows", Role::Quiet);
            if !ctx.thinking && MARGIN + what.width() + 2 + shows.width() + MARGIN <= g.w {
                return vec![lr(
                    vec![pad(MARGIN), styled(what, Role::Quiet)],
                    vec![shows],
                    g.w,
                )];
            }
            let style = theme::style(Role::Quiet);
            let mut out = plain(
                &what,
                style,
                g.w - MARGIN.min(g.w),
                pad(MARGIN),
                pad(MARGIN),
            );
            if ctx.thinking {
                let text = crate::ask::lines_visible(text);
                out.extend(chrome::quoted(g, None, "text", &text, false));
            }
            out
        }
        Block::Assistant(text) => {
            // §3.5: with reduced motion, streaming text is drawn a line at a time
            let text = if streaming && theme::look().motion == theme::Motion::Reduced {
                &text[..text.rfind('\n').map_or(0, |i| i + 1)]
            } else {
                text
            };
            at_margin(markdown::render(text, g.measure(), streaming))
        }
        Block::Reasoning(text) => {
            let n = text.trim().lines().count();
            let what = if n == 1 {
                "1 line".to_owned()
            } else {
                format!("{n} lines")
            };
            let label = ("thinking", Role::Quiet);
            if !ctx.thinking {
                let right = vec![styled("ctrl+o shows", Role::Quiet)];
                return work(g, None, label, (&what, Role::Quiet), right, false);
            }
            let mut out = work(g, None, label, (&what, Role::Quiet), Vec::new(), false);
            let at = indent(g, label.0);
            let w = g.w.saturating_sub(MARGIN);
            out.extend(plain(text.trim(), theme::reasoning(), w, pad(at), pad(at)));
            out
        }
        Block::Tool(row) => tool_lines(row, ctx),
        Block::Rewind(parts) => crate::rewind::part_lines(g, parts),
        Block::Diff(text) => at_margin(crate::diff::lines(text, g.inner())),
        Block::Verdict(v) => outcome(g, v),
        // §4.12: engine lines at the margin with their label; one that reports a failure (or the
        // YOLO warning) carries the fail mark
        Block::Notice { text, error: true } => {
            let mark = styled(theme::glyph(theme::FAIL), Role::Fail);
            work(
                g,
                Some(mark),
                ("note", Role::Quiet),
                (text, Role::Ink),
                Vec::new(),
                true,
            )
        }
        Block::Notice { text, .. } => work(
            g,
            None,
            ("note", Role::Quiet),
            (text, Role::Ink),
            Vec::new(),
            true,
        ),
        Block::Compacted(n) => compacted(g, *n),
        Block::Panel(panel) => crate::attach::panel_lines(g, panel),
        Block::Aside(aside) => aside_lines(g, aside),
    }
}

/// Lines of the page's content moved right by the margin.
fn at_margin(lines: Vec<L>) -> Vec<L> {
    (lines.into_iter())
        .map(|mut l| {
            l.spans.insert(0, pad(MARGIN));
            l
        })
        .collect()
}

/// The person's request: the turn's heading, bold, at the margin where it was typed, the turn's
/// number ranged right (§4.4). A queued prompt has no number yet.
pub(crate) fn request_lines(g: Grid, text: &str, number: Option<usize>) -> Vec<L> {
    let num = number.map(|n| n.to_string()).unwrap_or_default();
    let room = g
        .measure()
        .min(g.inner().saturating_sub(num.len() + 2))
        .max(1);
    let style = theme::style(Role::Strong);
    let mut out = plain(text, style, MARGIN + room, pad(MARGIN), pad(MARGIN));
    if let Some(first) = out.first_mut()
        && !num.is_empty()
    {
        let w = first.width();
        if w + num.len() + MARGIN < g.w {
            first.spans.push(pad(g.w - MARGIN - num.len() - w));
            first.spans.push(styled(num, Role::Quiet));
        }
    }
    out
}

/// The start of a row: mark in column 2, the label (a verb or a field) in the label column.
fn head(mark: Option<Span<'static>>, label: &str, role: Role) -> Vec<Span<'static>> {
    vec![
        pad(MARGIN),
        mark.unwrap_or_else(|| pad(1)),
        pad(1),
        styled(pad_to(label, LABEL), role),
    ]
}

/// Where a row's value starts: the value column, one further for a label that fills the label
/// column (`unchecked`, `no change`); narrow, column 6 under the label.
fn indent(g: Grid, label: &str) -> usize {
    if g.narrow {
        MARGIN + 4
    } else {
        g.vcol().max(MARGIN + 2 + label.width() + 1)
    }
}

/// A row on the grid (`chrome::row`'s layout, through the markdown wrappers so the text is
/// cleaned): mark, label, the value whole (wrapped at words for prose, at any character for
/// what runs, so nothing is cut) and the result ranged right, or on its own line under a value
/// that leaves it no room. Narrow: the label on its own line, the value under it.
fn work(
    g: Grid,
    mark: Option<Span<'static>>,
    (label, label_role): (&str, Role),
    (text, role): (&str, Role),
    right: Vec<Span<'static>>,
    words: bool,
) -> Vec<L> {
    let at = indent(g, label);
    let w = g.w.saturating_sub(MARGIN);
    let style = theme::style(role);
    let mut lines = if words {
        plain(text, style, w, pad(at), pad(at))
    } else {
        wrap_chars(
            vec![Span::styled(text.to_owned(), style)],
            w,
            pad(at),
            pad(at),
        )
    };
    let head = head(mark, label, label_role);
    if g.narrow {
        lines.insert(0, Line::from(head));
    } else if let Some(first) = lines.first_mut() {
        let rest: Vec<Span<'static>> = first.spans.drain(1..).collect();
        let fill = at.saturating_sub(chrome::width(&head));
        first.spans = [head, vec![pad(fill)], rest].concat();
    }
    if chrome::width(&right) > 0 {
        let rw = chrome::width(&right);
        let fits = !g.narrow && lines.len() == 1 && lines[0].width() + rw + MARGIN + 2 <= g.w;
        let left = if fits {
            lines.pop().map(|l| l.spans).unwrap_or_default()
        } else {
            Vec::new()
        };
        lines.push(lr(left, right, g.w));
    }
    lines
}

/// A tool call as a work row (§4.4).
fn tool_lines(row: &ToolRow, ctx: &Ctx) -> Vec<L> {
    if keys::is_task(&row.call.name) {
        return match batch_rows(row) {
            Some(items) => (items.iter())
                .flat_map(|item| task_lines(item, ctx, Some(&row.call.id)))
                .collect(),
            None => task_lines(row, ctx, None),
        };
    }
    let g = ctx.g;
    let args = args(row);
    let (label, object) = verb(row, &args, &ctx.mcp);
    let dot = theme::glyph(theme::SEP);
    let finished = row.output.is_some();
    // AT6: Esc or a steer cut it, or a steer came before it: no failure
    let cut = match row.output.as_deref().map(str::trim) {
        Some(INTERRUPTED) if row.is_error => Some("stopped by you"),
        Some(crate::attach::NOT_RUN) if row.is_error => Some("not run: you steered"),
        _ => None,
    };
    let failed = finished && row.is_error && cut.is_none();
    let live = ctx.busy && running(row);
    let bash = row.call.name == keys::BASH;
    let diff = row_diff(row, &args).filter(|_| !failed && cut.is_none());
    let mut parts: Vec<(String, Role)> = Vec::new();
    if live && let Some(started) = row.started {
        parts.push((format!("{}s", shown_secs(started, ctx.now)), Role::Quiet));
    }
    if let Some(words) = cut {
        parts.push((words.to_owned(), Role::Quiet));
        if let Some(secs) = row.secs.filter(|_| words.starts_with("stopped")) {
            parts.push((duration(secs as u64), Role::Quiet));
        }
    } else if finished {
        if let Some(d) = &diff {
            let (a, r) = counts(d);
            let minus = theme::glyph(theme::MINUS);
            let text = match (a, r) {
                (a, 0) => format!("+{a}"),
                (0, r) => format!("{minus}{r}"),
                (a, r) => format!("+{a} {minus}{r}"),
            };
            parts.push((text, Role::Quiet));
        }
        let fail_role = if failed { Role::Fail } else { Role::Quiet };
        match row.exit {
            Some(e) if bash => parts.push((format!("exit {e}"), fail_role)),
            _ if failed => parts.push(("failed".to_owned(), Role::Fail)),
            _ => {}
        }
        if bash && let Some(secs) = row.secs {
            parts.push((format!("{secs:.1}s"), Role::Quiet));
        }
        match row.allowed {
            Some(PermissionReply::Once) => parts.push(("once, by you".to_owned(), Role::Quiet)),
            Some(PermissionReply::Always) => {
                parts.push(("always, by you".to_owned(), Role::Quiet));
            }
            _ => {}
        }
    }
    let mut right = Vec::new();
    for (i, (text, role)) in parts.into_iter().enumerate() {
        if i > 0 {
            right.push(styled(format!(" {dot} "), Role::Quiet));
        }
        right.push(styled(text, role));
    }
    let mark = if live {
        Some(styled(theme::glyph(theme::RUN), Role::Quiet))
    } else if failed {
        Some(styled(theme::glyph(theme::FAIL), Role::Fail))
    } else {
        None
    };
    let mut out = work(
        g,
        mark,
        (&label, Role::Quiet),
        (&object, Role::Ink),
        right,
        false,
    );
    let at = indent(g, &label);
    let avail = g.w.saturating_sub(at + MARGIN).max(1);

    // the plan stays in the transcript, drawn by the markdown renderer (controls and bidi stripped)
    if row.call.name == keys::EXIT_PLAN
        && let Some(plan) = args.get("plan").and_then(Value::as_str)
    {
        out.push(Line::default());
        out.extend(at_margin(markdown::render(plan, g.measure(), false)));
    }
    if failed {
        // §4.12: the first line of the error under the row
        let output = row.output.as_deref().unwrap_or("");
        if let Some(first) = output.lines().find(|l| !l.trim().is_empty()) {
            let text = chrome::cut(&visible(first.trim()), avail);
            out.push(Line::from(vec![pad(at), styled(text, Role::Ink)]));
        }
    } else if let Some(diff) = diff {
        out.extend(diff_block(&diff, ctx, at));
    } else if let Some(output) =
        (row.output.as_deref()).filter(|_| bash && ctx.open && cut.is_none())
    {
        // T91-012: the shared rule (`visible_lines`), as the page and the editor draw an output.
        let shown = hae_protocol::text::visible_lines(output.trim_end());
        let all: Vec<&str> = shown.lines().collect();
        let w = g.w.saturating_sub(MARGIN);
        for l in all.iter().take(MAX_OUTPUT_LINES) {
            for piece in unsplit_escapes(l, w.saturating_sub(at)) {
                let span = vec![styled(piece, Role::Quiet)];
                out.extend(wrap_chars(span, w, pad(at), pad(at)));
            }
        }
        if all.len() > MAX_OUTPUT_LINES {
            let more = format!("{} more lines", all.len() - MAX_OUTPUT_LINES);
            out.push(Line::from(vec![pad(at), styled(more, Role::Quiet)]));
        }
    }
    if let Some(picture) = &row.picture {
        // AT8: a tool's picture has no file, so its name is the tool's title
        let title = (row.call.name != keys::READ).then_some(row.title.as_deref());
        let title = title.flatten().filter(|t| !t.is_empty()).map(visible);
        let name = title.as_deref().unwrap_or(&object);
        out.extend(crate::attach::picture_lines(
            g,
            name,
            picture,
            row.call.name == keys::READ,
        ));
    }
    out
}

/// What a `task` call returns when Esc stopped it (`ToolError::Cancelled`).
pub(crate) const INTERRUPTED: &str = "[Tool execution was interrupted]";

/// SUBAGENTS SA5: a batch (`tasks` instead of `prompt`) as one `task` row per item, each with its
/// own child, record and part of the result, so an item is drawn as a single call is. `None` for
/// any other call, and for a batch that returned something else than one block per item (refused
/// or rejected whole): that is one row.
fn batch_rows(row: &ToolRow) -> Option<Vec<ToolRow>> {
    if !keys::is_task(&row.call.name) {
        return None;
    }
    let args = args(row);
    let prompt = args.get("prompt").and_then(Value::as_str).unwrap_or("");
    let tasks =
        (args.get("tasks")?.as_array()).filter(|t| !t.is_empty() && prompt.trim().is_empty())?;
    let stopped = row.is_error && row.output.as_deref().map(str::trim) == Some(INTERRUPTED);
    let blocks = match &row.output {
        Some(output) if !stopped => Some(task_blocks(output)).filter(|b| b.len() == tasks.len()),
        _ => Some(Vec::new()),
    }?;
    let mut rows = Vec::new();
    for (i, task) in tasks.iter().enumerate() {
        let mut item = ToolRow::new(hae_protocol::ToolCall {
            id: format!("{}#{i}", row.call.id),
            name: row.call.name.clone(),
            arguments: task.to_string(),
        });
        let mine = |n: Option<u64>| n == Some(i as u64);
        item.subagent = (row.subagent.iter())
            .filter(|c| mine(c.start.item.map(u64::from)))
            .cloned()
            .collect();
        item.children = (row.children.iter())
            .filter(|r| mine(r.get("item").and_then(Value::as_u64)))
            .cloned()
            .collect();
        (item.started, item.secs) = (row.started, row.secs);
        if let Some((failed, text)) = blocks.get(i) {
            item.output = Some(text.clone());
            item.is_error = *failed;
        } else if stopped {
            item.output.clone_from(&row.output);
            item.is_error = true;
        } else if let Some(end) = item.subagent.first().and_then(|c| c.end.clone()) {
            // its report comes with the whole result
            let failed = match end {
                hae_protocol::TurnEnd::Failed { message } => Some(message),
                _ => None,
            };
            item.is_error = failed.is_some();
            item.output = Some(failed.unwrap_or_default());
        }
        rows.push(item);
    }
    Some(rows)
}

/// The blocks of a batch's result, each `(it is an error, its text)`: a report whole, an error
/// without the lines around it. The engine writes the tags; no child's text holds one
/// (`task.rs`, `escape_body`).
fn task_blocks(output: &str) -> Vec<(bool, String)> {
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in output.lines() {
        if line.starts_with("<task ") {
            blocks.push(Vec::new());
        }
        if let Some(block) = blocks.last_mut() {
            block.push(line);
        }
    }
    (blocks.into_iter())
        .map(|lines| {
            let status =
                (lines[0].split_once("\" status=\"")).and_then(|(_, s)| s.split('"').next());
            let failed = matches!(status, Some("refused" | "failed"));
            if !failed {
                return (false, lines.join("\n"));
            }
            let text = (lines[1..].iter().copied())
                .take_while(|l| *l != "</task>")
                .filter(|l| !l.starts_with("<files "));
            (true, text.collect::<Vec<_>>().join("\n"))
        })
        .collect()
}

/// The agent of a `task` row, for the label column: the record's, the child's, the call's.
fn task_agent(row: &ToolRow) -> String {
    let record = row.children.first().and_then(|r| r.get("agent")?.as_str());
    let agent = (record.map(str::to_owned))
        .or_else(|| row.subagent.first().map(|c| c.agent.clone()))
        .or_else(|| args(row).get("subagent_type")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| "agent".to_owned());
    chrome::cut(&visible(&agent), LABEL - 1)
}

/// A `task` call's label as the engine makes it (`task.rs`): the record's, else the call's
/// `description`, else the first 40 characters of its brief. Model text, not cleaned here.
pub(crate) fn task_label(row: &ToolRow) -> String {
    if let Some(label) = row.children.first().and_then(|r| r.get("label")?.as_str()) {
        return label.to_owned();
    }
    let args = args(row);
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
    if !s("description").trim().is_empty() {
        return s("description").to_owned();
    }
    if let Some(tasks) = args.get("tasks").and_then(Value::as_array)
        && s("prompt").trim().is_empty()
    {
        return format!("{} tasks", tasks.len());
    }
    s("prompt").chars().take(40).collect()
}

/// `41s`, `3m 12s`.
fn duration(secs: u64) -> String {
    if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

fn calls_word(n: u64) -> String {
    if n == 1 {
        "1 call".to_owned()
    } else {
        format!("{n} calls")
    }
}

fn read_word(n: usize) -> String {
    match n {
        0 => "read nothing".to_owned(),
        1 => "read 1 file".to_owned(),
        n => format!("read {n} files"),
    }
}

/// Files a child read, as the result's harness-written `<files read="a, b, +9 more"/>` line
/// counts them (8 paths, then the rest; `task.rs`, `path_list`). The body cannot forge the line:
/// its `<files` is escaped, and only the line right after the opening tag is read.
fn header_reads(output: &str) -> Option<usize> {
    let mut lines = output.lines();
    lines.next().filter(|l| l.starts_with("<task "))?;
    let read = lines.next()?.strip_prefix("<files read=\"")?;
    let read = &read[..read.find('"')?];
    let more = read
        .rsplit_once(", +")
        .and_then(|(_, m)| m.strip_suffix(" more"));
    Some(match more.and_then(|m| m.parse::<usize>().ok()) {
        Some(n) => 8 + n,
        None => read.split(", ").count(),
    })
}

/// A line under a row at the value column: its left part cut to fit, its right part at the
/// right edge, or on a line of its own when both do not fit (the SA7a mock's `under`).
fn under(g: Grid, left: Vec<Span<'static>>, right: Vec<Span<'static>>) -> Vec<L> {
    let at = g.vcol();
    let avail = g.w.saturating_sub(at + MARGIN);
    let fit = |spans: Vec<Span<'static>>| {
        let mut out = vec![pad(at)];
        let mut used = 0;
        for s in spans {
            let w = s.content.width();
            if used + w <= avail {
                used += w;
                out.push(s);
            } else {
                let rest = avail.saturating_sub(used);
                if rest > 0 {
                    out.push(Span::styled(chrome::cut(&s.content, rest), s.style));
                }
                break;
            }
        }
        out
    };
    let rw = chrome::width(&right);
    if rw == 0 || chrome::width(&left) + rw + 2 <= avail {
        return vec![lr(fit(left), right, g.w)];
    }
    vec![Line::from(fit(left)), lr(vec![pad(at)], right, g.w)]
}

/// One subagent's facts as its record keeps them (SUBAGENTS §4.4), else as its live events told
/// them (a failed or stopped child has no record).
struct Facts {
    agent: String,
    status: Option<String>,
    secs: u64,
    tokens: u64,
    prompt: u64,
    completion: u64,
    steps: u64,
    calls: u64,
    read: Vec<String>,
    /// Files read: the record keeps 16 paths; the result's header counts them all.
    reads: usize,
    changed: Vec<String>,
    person: bool,
    /// The limit it hit: seconds or tokens, as `status` says.
    limit: Option<u64>,
    /// Its model when it is not the chat's, as `on <model>`.
    on: String,
}

/// `on glm-5.3-flash`: a subagent's own model, or nothing. Config text.
fn on_model(id: Option<&str>) -> String {
    id.map_or(String::new(), |id| {
        format!("on {}", visible(crate::render::model_label(id)))
    })
}

impl Facts {
    fn of_record(r: &Value, output: &str) -> Self {
        let n = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0);
        let list = |k: &str| -> Vec<String> {
            (r.get(k).and_then(Value::as_array).into_iter().flatten())
                .filter_map(|p| p.as_str().map(visible))
                .collect()
        };
        let usage = r.get("usage");
        let (prompt, completion) = (
            n(usage.and_then(|u| u.get("prompt_tokens"))),
            n(usage.and_then(|u| u.get("completion_tokens"))),
        );
        let total = n(usage.and_then(|u| u.get("total_tokens")));
        let calls = (r.get("calls").and_then(Value::as_array)).map_or(0, |c| c.len() as u64);
        Facts {
            agent: chrome::cut(
                &visible(r.get("agent").and_then(Value::as_str).unwrap_or("agent")),
                LABEL - 1,
            ),
            status: r.get("status").and_then(Value::as_str).map(str::to_owned),
            secs: n(r.get("seconds")),
            tokens: if total > 0 {
                total
            } else {
                prompt + completion
            },
            prompt,
            completion,
            steps: n(r.get("steps")),
            calls: calls + n(r.get("more_calls")),
            reads: header_reads(output).unwrap_or(list("read").len()),
            read: list("read"),
            changed: list("changed"),
            person: r.get("by").and_then(Value::as_str) == Some("person"),
            limit: r.get("limit").and_then(Value::as_u64),
            on: on_model(r.get("model").and_then(Value::as_str)),
        }
    }

    fn of_child(c: &Child, row: &ToolRow) -> Self {
        Facts {
            agent: chrome::cut(&visible(&c.agent), LABEL - 1),
            status: None,
            secs: c.secs.or(row.secs.map(|s| s as u64)).unwrap_or(0),
            tokens: c.tokens,
            prompt: 0,
            completion: 0,
            steps: u64::from(c.step),
            calls: u64::from(c.calls),
            read: c.read.iter().map(|p| visible(p)).collect(),
            reads: c.read.len(),
            changed: Vec::new(),
            person: false,
            limit: None,
            on: on_model(c.start.model.as_deref()),
        }
    }

    /// How it ended, in words (SA7a W4, W5), and their role; `None` for `completed`.
    fn ended(&self) -> Option<(String, Role)> {
        let words = match self.status.as_deref()? {
            "completed" => return None,
            "needs_input" => "came back with a question".to_owned(),
            "max_steps" => format!("hit its step limit ({})", self.steps),
            "timeout" => match self.limit {
                Some(s) if s >= 60 && s % 60 == 0 => format!("hit its time limit ({} min)", s / 60),
                Some(s) => format!("hit its time limit ({})", duration(s)),
                None => "hit its time limit".to_owned(),
            },
            "budget" => match self.limit {
                Some(n) => format!(
                    "hit this turn's {} token limit",
                    crate::render::tokens(n).replace(".0k", "k")
                ),
                None => "hit this turn's token limit".to_owned(),
            },
            other => visible(other),
        };
        Some((words, Role::Attn))
    }

    fn changed_words(&self) -> String {
        match self.changed.len() {
            0 => "changed nothing".to_owned(),
            1 => "changed 1 file".to_owned(),
            n => format!("changed {n} files"),
        }
    }
}

/// A `task` row (SUBAGENTS §8.3, drawn to the SA7a mock): the agent in the label column, its
/// task as the object, and under it where the child is while it runs (its step and call, or
/// that it waits its turn or for you) and, once it ended, what it read and changed, how it ended
/// and what it cost; ctrl+o opens the report the model read. Every value through `visible`.
///
/// `batch`: the call `row` is an item of.
fn task_lines(row: &ToolRow, ctx: &Ctx, batch: Option<&String>) -> Vec<L> {
    let g = ctx.g;
    let dot = theme::glyph(theme::SEP);
    let q = |t: String| styled(t, Role::Quiet);
    let finished = row.output.is_some();
    let output = row.output.as_deref().unwrap_or("");
    let stopped = finished && row.is_error && output.trim() == INTERRUPTED;
    let failed = finished && row.is_error && !stopped;
    let live = ctx.busy && running(row);
    let agent = task_agent(row);
    // the built-in `explore` has a fixed read-only tool list no layer widens (§2.2, S14)
    let read_only = (row.children.first())
        .and_then(|r| r.get("read_only")?.as_bool())
        .or_else(|| {
            row.subagent
                .first()
                .map(|c| c.start.read_only)
                .filter(|r| *r)
        })
        .unwrap_or(agent == "explore");
    let ro = if read_only { "read-only" } else { "" };
    let ask = (ctx.asks.iter()).position(|a| match batch {
        // of a batch: the child whose session asks, or the item the call itself asks about
        Some(_) if a.task.is_some() => {
            a.task.as_ref() == batch && row.subagent.iter().any(|c| c.session == a.session)
        }
        Some(_) => {
            let brief = args(row)
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            a.call.as_ref() == batch
                && row.subagent.is_empty()
                && (a.brief.as_ref()).is_some_and(|(who, text)| {
                    brief.starts_with(text) && (*who == agent || agent == "agent")
                })
        }
        None => a.task.as_ref() == Some(&row.call.id),
    });
    let ask = ask.filter(|_| live);
    let waiting = live && ask.is_none() && row.subagent.is_empty() && ctx.queue.0 > 0;

    let mut facts: Vec<Facts> = (row.children.iter())
        .map(|r| Facts::of_record(r, if row.children.len() == 1 { output } else { "" }))
        .collect();
    if facts.is_empty() && finished {
        facts = (row.subagent.iter())
            .map(|c| Facts::of_child(c, row))
            .collect();
    }
    let by = |f: &Facts| {
        if f.person {
            format!(" {dot} by you")
        } else {
            String::new()
        }
    };
    let join = |parts: Vec<String>| {
        let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(&format!(" {dot} "))
    };
    let right = if live {
        let secs = (row.subagent.iter().map(|c| c.since).min())
            .map(|t| format!("{}s", shown_secs(t, ctx.now)));
        let by = if row.person { "by you" } else { "" };
        q(join(vec![
            ro.to_owned(),
            secs.unwrap_or_default(),
            by.to_owned(),
        ]))
    } else if let [f] = facts.as_slice() {
        if stopped {
            q(format!("{}{}", duration(f.secs), by(f)))
        } else {
            q(format!(
                "{} {dot} {} tokens{}",
                duration(f.secs),
                crate::render::tokens(f.tokens),
                by(f)
            ))
        }
    } else {
        q(String::new())
    };
    let mark = if ask.is_some() {
        Some(styled(theme::glyph(theme::WAIT), Role::Attn))
    } else if live {
        Some(styled(theme::glyph(theme::RUN), Role::Quiet))
    } else if failed {
        Some(styled(theme::glyph(theme::FAIL), Role::Fail))
    } else {
        None
    };

    // the head: the agent, the task wrapped whole, the right part where it fits (the mock's
    // `work`: the label column at every width)
    let label = visible(&task_label(row));
    let at = g.vcol();
    let avail = g.w.saturating_sub(at + MARGIN).max(1);
    let head = head(mark, &agent, Role::Quiet);
    let right = if right.content.is_empty() {
        Vec::new()
    } else {
        vec![right]
    };
    let rw = chrome::width(&right);
    let mut out = Vec::new();
    if label.width() + rw + 2 <= avail {
        let mut left = head;
        left.push(styled(label, Role::Ink));
        out.push(lr(left, right, g.w));
    } else {
        for (i, piece) in chrome::exact(&label, avail).into_iter().enumerate() {
            let mut spans = if i == 0 { head.clone() } else { vec![pad(at)] };
            spans.push(styled(piece.trim_end().to_owned(), Role::Ink));
            out.push(Line::from(spans));
        }
        if rw > 0 {
            out.push(lr(Vec::new(), right, g.w));
        }
    }

    if live {
        if waiting {
            let why = if ctx.queue.1.as_ref() == Some(&row.call.id) {
                ctx.queue.2.clone()
            } else {
                "waits its turn".to_owned()
            };
            out.extend(under(g, vec![q(why)], Vec::new()));
        }
        let asks_you = |n: usize, lead: String| {
            let of = ctx.asks.len();
            let mut left = vec![q(lead), styled("waits for you", Role::Attn)];
            if of > 1 {
                left.push(q(format!(" {dot} {} of {of}", n + 1)));
            }
            under(g, left, Vec::new())
        };
        if let Some(n) = ask.filter(|_| row.subagent.is_empty() && batch.is_some()) {
            out.extend(asks_you(n, String::new()));
        }
        let many = row.subagent.len() > 1;
        for c in &row.subagent {
            let who = if many {
                format!("{} {dot} ", visible(&c.agent))
            } else {
                String::new()
            };
            let step = if c.step > 0 {
                format!("step {}", c.step)
            } else {
                String::new()
            };
            if let Some(n) = ask {
                let lead = if step.is_empty() {
                    who
                } else {
                    format!("{who}{step} {dot} ")
                };
                out.extend(asks_you(n, lead));
                continue;
            }
            let call = c.call.as_ref().map(|call| {
                let r = ToolRow::new(call.clone());
                let a = args(&r);
                let (verb, object) = verb(&r, &a, &ctx.mcp);
                let object = object.lines().next().unwrap_or("").to_owned();
                if matches!(call.name.as_str(), keys::GREP | keys::GLOB) {
                    let within = a.get("path").and_then(Value::as_str);
                    let within = within.map_or(String::new(), |p| format!(" in {}", visible(p)));
                    format!("{verb} \"{object}\"{within}")
                } else {
                    format!("{verb} {object}")
                }
            });
            let left = format!(
                "{who}{}",
                join(vec![
                    step,
                    call.unwrap_or_default(),
                    on_model(c.start.model.as_deref())
                ])
            );
            let tokens =
                (c.tokens > 0).then(|| format!("{} tokens", crate::render::tokens(c.tokens)));
            out.extend(under(g, vec![q(left)], tokens.map(q).into_iter().collect()));
        }
        return out;
    }

    let many = facts.len() > 1;
    for f in &facts {
        let who = if many {
            format!("{} {dot} ", f.agent)
        } else {
            String::new()
        };
        let mut list = vec![calls_word(f.calls), read_word(f.reads)];
        let report = Vec::from([q("ctrl+o report".to_owned())]);
        if stopped || failed {
            let (word, role) = if stopped {
                ("stopped by you", Role::Ink)
            } else {
                ("failed", Role::Fail)
            };
            out.extend(ended_lines(
                g,
                &who,
                (word.to_owned(), role),
                &join(list),
                Vec::new(),
            ));
        } else if let Some(word) = f.ended() {
            if !f.changed.is_empty() {
                list.push(f.changed_words());
            }
            out.extend(ended_lines(g, &who, word, &join(list), report));
        } else if row.children.is_empty() {
            // ended, its call not yet: what it changed and its report come with the result
            list.push(f.on.clone());
            out.extend(under(
                g,
                vec![q(format!("{who}{}", join(list)))],
                Vec::new(),
            ));
        } else {
            list.extend([f.changed_words(), f.on.clone()]);
            out.extend(under(g, vec![q(format!("{who}{}", join(list)))], report));
        }
        if many && !stopped && !failed {
            out.extend(under(
                g,
                vec![q(format!(
                    "{} {dot} {} tokens",
                    duration(f.secs),
                    crate::render::tokens(f.tokens)
                ))],
                Vec::new(),
            ));
        }
    }
    if failed && let Some(first) = output.lines().find(|l| !l.trim().is_empty()) {
        // §4.12: the error's first line under the row
        out.extend(under(
            g,
            vec![styled(visible(first.trim()), Role::Ink)],
            Vec::new(),
        ));
    }
    if ctx.open && !row.children.is_empty() && !failed {
        out.extend(report_lines(g, output, &facts));
    }
    out
}

/// How a child ended and its facts under its row; narrow, the words get a line of their own.
fn ended_lines(
    g: Grid,
    who: &str,
    (word, role): (String, Role),
    facts: &str,
    right: Vec<Span<'static>>,
) -> Vec<L> {
    let dot = theme::glyph(theme::SEP);
    let q = |t: String| styled(t, Role::Quiet);
    if g.narrow {
        let mut out = Vec::new();
        for l in chrome::wrap(
            &format!("{who}{word}"),
            g.w.saturating_sub(g.vcol() + MARGIN),
        ) {
            out.extend(under(g, vec![styled(l, role)], Vec::new()));
        }
        out.extend(under(g, vec![q(facts.to_owned())], right));
        return out;
    }
    let left = vec![
        q(who.to_owned()),
        styled(word, role),
        q(format!(" {dot} {facts}")),
    ];
    under(g, left, right)
}

/// The report a `task` call returned, opened with ctrl+o (SA7a, Q-D): the child's text quoted as
/// model text (the lines the harness wrote around it dropped: the record holds those facts),
/// then what it read and changed and what it cost.
fn report_lines(g: Grid, output: &str, facts: &[Facts]) -> Vec<L> {
    let dot = theme::glyph(theme::SEP);
    let lines: Vec<&str> = output.lines().collect();
    let start = (lines.iter().position(|l| l.starts_with("<task "))).map_or(0, |i| i + 1);
    let start = start + usize::from(lines.get(start).is_some_and(|l| l.starts_with("<files ")));
    let end = (lines.iter().rposition(|l| *l == "</task>")).unwrap_or(lines.len());
    let body: Vec<String> = (lines.get(start..end).unwrap_or_default().iter())
        .map(|l| visible(l))
        .collect();
    let mut out = Vec::new();
    if body.iter().any(|l| !l.trim().is_empty()) {
        out.extend(chrome::quoted(g, None, "report", &body.join("\n"), false));
    }
    for f in facts {
        let list = |paths: &[String], n: usize| match n {
            0 => "nothing".to_owned(),
            n if n > 3 => format!(
                "{}, +{} more",
                paths[..3.min(paths.len())].join(", "),
                n - 3
            ),
            _ => paths.join(", "),
        };
        let ink = |t: String| vec![styled(t, Role::Ink)];
        let (read, changed) = (list(&f.read, f.reads), list(&f.changed, f.changed.len()));
        out.extend(chrome::row(g, None, "read", ink(read), Vec::new()));
        out.extend(chrome::row(g, None, "changed", ink(changed), Vec::new()));
        let t = crate::render::tokens;
        let cost = format!(
            "{} {dot} {} {dot} {} {dot} {} tokens ({} in, {} out)",
            if f.steps == 1 {
                "1 step".to_owned()
            } else {
                format!("{} steps", f.steps)
            },
            calls_word(f.calls),
            duration(f.secs),
            t(f.tokens),
            t(f.prompt),
            t(f.completion)
        );
        out.extend(chrome::row(g, None, "cost", ink(cost), Vec::new()));
    }
    out
}

/// The verb in the label column and the object, escaped (§3.1: `read`, `edit`, `run`, `web`,
/// `mcp`, `know`). A `task` row has its agent's name as the verb (§7).
fn verb(row: &ToolRow, args: &Value, mcp: &[String]) -> (String, String) {
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_owned);
    let title = row.title.clone().filter(|t| !t.is_empty());
    let name = row.call.name.as_str();
    let (label, object) = match name {
        keys::BASH => ("run", s("command").or(title)),
        keys::READ => ("read", title.or_else(|| s("filePath"))),
        keys::EDIT => ("edit", title.or_else(|| s("filePath"))),
        "write" => ("write", title.or_else(|| s("filePath"))),
        keys::GREP | keys::GLOB => ("search", title.or_else(|| s("pattern"))),
        keys::LIST => ("list", title.or_else(|| s("path"))),
        keys::KNOWLEDGE => ("know", title),
        keys::WEB_SEARCH => (
            "web",
            title.or_else(|| s("query").map(|q| format!("\"{q}\""))),
        ),
        keys::WEBFETCH => ("web", title.or_else(|| s("url"))),
        keys::TODOWRITE => ("todo", title),
        keys::SKILL => ("skill", title.or_else(|| s("name"))),
        keys::EXIT_PLAN => ("plan", title),
        // the question itself is the ask's to show, once (§4.9)
        keys::ASK_USER => ("ask", title.or_else(|| Some("the model asks".to_owned()))),
        n if keys::is_task(n) => {
            return (task_agent(row), visible(&task_label(row)));
        }
        _ => {
            let server = mcp.iter().any(|m| name.starts_with(&format!("{m}_")));
            let what = title.unwrap_or_else(|| arg_summary(args));
            let label = if server { "mcp" } else { "tool" };
            return (label.to_owned(), visible(format!("{name} {what}").trim()));
        }
    };
    let object = object.unwrap_or_else(|| arg_summary(args));
    (label.to_owned(), visible(&object))
}

/// The argument a row shows when the tool gave no title.
fn arg_summary(args: &Value) -> String {
    let keys = [
        "filePath",
        "command",
        "pattern",
        "url",
        "path",
        "query",
        "description",
    ];
    (keys.iter())
        .find_map(|k| args.get(*k).and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default()
}

/// The row's diff: the tool's own, or an edit's old and new strings.
fn row_diff(row: &ToolRow, args: &Value) -> Option<String> {
    if let Some(d) = &row.diff {
        return Some(d.clone());
    }
    if row.call.name != keys::EDIT {
        return None;
    }
    let get = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("");
    let derived: Vec<String> = (get("oldString").lines().map(|l| format!("-{l}")))
        .chain(get("newString").lines().map(|l| format!("+{l}")))
        .collect();
    (!derived.is_empty()).then(|| derived.join("\n"))
}

/// A diff's lines without its file headers.
fn diff_body(diff: &str) -> Vec<&str> {
    let mut in_hunk = !diff.lines().any(|l| l.starts_with("@@")); // no hunk marker: no header // T50-001: header lines only before the first `@@`
    (diff.lines())
        .filter(|l| {
            in_hunk |= l.starts_with("@@");
            in_hunk
                || !(l.starts_with("Index:")
                    || l.starts_with("====")
                    || l.starts_with("---")
                    || l.starts_with("+++"))
        })
        .collect()
}

/// Lines added and removed.
fn counts(diff: &str) -> (usize, usize) {
    let body = diff_body(diff);
    let n = |c: char| body.iter().filter(|l| l.starts_with(c)).count();
    (n('+'), n('-'))
}

/// A finished row's diff (§4.4): folded to a line on a short screen, its first lines on a tall
/// one, more with ctrl+o. Every line kept whole (wrapped) and cleaned as in an ask (T45-013).
fn diff_block(diff: &str, ctx: &Ctx, at: usize) -> Vec<L> {
    let body = diff_body(diff);
    let max = if ctx.open {
        MAX_DIFF_LINES
    } else if ctx.tall {
        TALL_DIFF_LINES
    } else {
        0
    };
    let w = ctx.g.w.saturating_sub(MARGIN);
    let mut out = Vec::new();
    for l in body.iter().take(max) {
        let role = match l.as_bytes().first() {
            Some(b'+') => Role::Add,
            Some(b'-') => Role::Del,
            _ => Role::Quiet,
        };
        let text = diff_visible(l).replace(theme::GUTTER.0, "|");
        out.extend(wrap_chars(vec![styled(text, role)], w, pad(at), pad(at)));
    }
    let rest = body.len().saturating_sub(max);
    if rest > 0 {
        let dot = theme::glyph(theme::SEP);
        let text = match (max, ctx.open) {
            (0, _) => format!("{rest} lines of diff {dot} ctrl+o opens"),
            (_, true) => format!("{rest} more lines"),
            _ => format!("{rest} more lines {dot} ctrl+o opens"),
        };
        out.push(Line::from(vec![pad(at), styled(text, Role::Quiet)]));
    }
    out
}

/// The consecutive read-only steps in one row (§4.4: `read  3 files, searched once, the map
/// once  ctrl+o opens`).
fn group_lines(rows: &[&ToolRow], ctx: &Ctx) -> Vec<L> {
    let (mut files, mut searched, mut map) = (0, 0, 0);
    for r in rows {
        match r.call.name.as_str() {
            keys::READ => files += 1,
            keys::KNOWLEDGE => map += 1,
            _ => searched += 1,
        }
    }
    let times = |n: usize| match n {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        n => format!("{n} times"),
    };
    let mut parts = Vec::new();
    if files > 0 {
        parts.push(format!("{files} file{}", if files == 1 { "" } else { "s" }));
    }
    if searched > 0 {
        parts.push(format!("searched {}", times(searched)));
    }
    if map > 0 {
        parts.push(format!("the map {}", times(map)));
    }
    let live = ctx.busy && rows.iter().any(|r| running(r));
    let mark = live.then(|| styled(theme::glyph(theme::RUN), Role::Quiet));
    let right = vec![styled("ctrl+o opens", Role::Quiet)];
    let text = parts.join(", ");
    let mut out = work(
        ctx.g,
        mark,
        ("read", Role::Quiet),
        (&text, Role::Ink),
        right,
        true,
    );
    let pictures: Vec<_> = (rows.iter())
        .filter_map(|r| Some((verb(r, &args(r), &ctx.mcp).1, r.picture.as_ref()?)))
        .collect();
    out.extend(crate::attach::folded_pictures(ctx.g, &pictures));
    out
}

/// A verdict's mark, word and role (§3.3, §4.4).
fn verdict_mark(e: Evidence) -> (Option<Glyph>, &'static str, Role) {
    match e {
        Evidence::Verified => (Some(theme::OK), "verified", Role::Ok),
        Evidence::Checked => (Some(theme::OK), "checked", Role::Ok),
        Evidence::Unchecked => (Some(theme::HOLLOW), "unchecked", Role::Attn),
        Evidence::Failing => (Some(theme::FAIL), "failing", Role::Fail),
        Evidence::NoChange => (None, "no change", Role::Quiet),
    }
}

/// The wire name of a protocol enum value (`no_change`).
fn tag(value: serde_json::Result<Value>) -> String {
    match value {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

/// The engine's sentence without its own `checked:` prefix.
fn verdict_words(v: &Verdict) -> String {
    let summary = visible(&v.summary);
    let prefix = format!("{}: ", tag(serde_json::to_value(v.evidence)));
    match summary.strip_prefix(&prefix) {
        Some(rest) => rest.to_owned(),
        None => summary,
    }
}

/// The outcome line (§4.4): the verdict's mark and word in its colour, then the engine's
/// sentence (its own `checked:` prefix dropped: the word says it).
fn outcome(g: Grid, v: &Verdict) -> Vec<L> {
    let (mark, word, role) = verdict_mark(v.evidence);
    let text = &verdict_words(v);
    let mark = mark.map(|m| styled(theme::glyph(m), role));
    work(g, mark, (word, role), (text, Role::Ink), Vec::new(), true)
}

/// ctrl+g: the evidence in place under the outcome line, as engine fields (§4.4).
fn evidence_lines(g: Grid, v: Option<&Verdict>) -> Vec<L> {
    let field = |label: &str, text: &str, role: Role| {
        work(
            g,
            None,
            (label, Role::Quiet),
            (text, role),
            Vec::new(),
            true,
        )
    };
    let Some(v) = v else {
        let text = "No verdict yet: it comes when a turn completes.";
        return field("evidence", text, Role::Quiet);
    };
    let dot = theme::glyph(theme::SEP);
    let mut out = Vec::new();
    for (label, call) in [("change", &v.last_change), ("run", &v.last_run)] {
        if let Some(c) = call {
            let what = c.path.as_deref().or(c.program.as_deref()).unwrap_or("?");
            let mut text = format!("step {} {dot} {}", c.step, visible(what));
            if let Some(e) = c
                .exit
                .filter(|e| *e != hae_protocol::ExitStatus::NotApplicable)
            {
                text += &format!(" {dot} exit {}", exit_word(e));
            }
            out.extend(field(label, &text, Role::Ink));
        }
    }
    let check = match &v.check {
        Some(c) => format!(
            "{} {dot} exit {} {dot} {:.1}s",
            visible(&c.source),
            exit_word(c.exit),
            c.duration_ms as f64 / 1000.0
        ),
        None => "none".to_owned(),
    };
    out.extend(field("check", &check, Role::Ink));
    let n = v.changed_files;
    let changed = format!("{n} file{}", if n == 1 { "" } else { "s" });
    out.extend(field("changed", &changed, Role::Ink));
    let words = |tags: Vec<String>| {
        (tags.into_iter())
            .map(|t| t.replace('_', " "))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !v.flags.is_empty() {
        let mut text = words(
            v.flags
                .iter()
                .map(|f| tag(serde_json::to_value(f)))
                .collect(),
        );
        if !v.flagged_paths.is_empty() {
            text += &format!(": {}", visible(&v.flagged_paths.join(", ")));
        }
        out.extend(field("flags", &text, Role::Attn));
    }
    if !v.gaps.is_empty() {
        out.extend(field(
            "gaps",
            &words(
                v.gaps
                    .iter()
                    .map(|f| tag(serde_json::to_value(f)))
                    .collect(),
            ),
            Role::Attn,
        ));
    }
    out
}

/// The compaction rule (§4.26): the one rule drawn, a boundary in the record, and what it
/// means. shortcut: the event carries no sizes, so the line says none (TD2.md).
fn compacted(g: Grid, turns: usize) -> Vec<L> {
    let dot = theme::glyph(theme::SEP);
    let (what, which) = match turns {
        0 => (
            "the session is a summary now".to_owned(),
            "the session".to_owned(),
        ),
        1 => ("turn 1 is a summary now".to_owned(), "turn 1".to_owned()),
        n => (
            format!("turns 1-{n} are a summary now"),
            format!("turns 1-{n}"),
        ),
    };
    let label = chrome::cut(&format!(" compacted {dot} {what} "), g.inner());
    let side = (g.inner().saturating_sub(label.width()) / 2).min(30);
    let rule = theme::glyph(theme::RULE).repeat(side);
    let mut out = vec![Line::from(vec![
        pad(MARGIN),
        styled(rule.clone(), Role::Quiet),
        styled(label, Role::Quiet),
        styled(rule, Role::Quiet),
    ])];
    let text = format!(
        "The model reads a summary instead of {which}. Nothing is lost: the session file keeps \
         every turn, and scrolling up still shows them."
    );
    for l in chrome::wrap(&text, g.measure()) {
        out.push(Line::from(vec![pad(MARGIN), styled(l, Role::Quiet)]));
    }
    out
}

/// `line` cut into pieces of at most `width` columns, never inside a `\u{…}` escape of
/// `visible_lines` (T91-012: a wrap in the middle of one hides what it names).
fn unsplit_escapes(line: &str, width: usize) -> Vec<String> {
    use unicode_width::UnicodeWidthStr;
    let (mut pieces, mut piece) = (Vec::new(), String::new());
    let mut rest = line;
    while !rest.is_empty() {
        let escape = (rest
            .strip_prefix("\\u{")
            .and_then(|r| r.find('}').map(|end| (r, end))))
        .filter(|(r, end)| {
            (1..=6).contains(end) && r[..*end].chars().all(|c| c.is_ascii_hexdigit())
        });
        let len = match escape {
            Some((_, end)) => end + 4,
            None => rest.chars().next().map_or(1, char::len_utf8),
        };
        let (token, after) = rest.split_at(len);
        if !piece.is_empty() && piece.width() + token.width() > width.max(1) {
            pieces.push(std::mem::take(&mut piece));
        }
        piece.push_str(token);
        rest = after;
    }
    pieces.push(piece);
    pieces
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::markdown::line_text;
    use hae_config::TuiConfig;
    use hae_protocol::{AgentEvent, CallRef, ExitStatus, ToolCall, TurnEnd};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use serde_json::json;

    /// A session whose clock moves only when told.
    fn state() -> (AppState, Arc<Mutex<Instant>>) {
        let mut s = AppState::new(TuiConfig::default());
        let clock = Arc::new(Mutex::new(Instant::now()));
        let c = clock.clone();
        s.clock = Box::new(move || *c.lock().unwrap());
        s.apply(&AgentEvent::SessionStarted {
            protocol_version: hae_protocol::PROTOCOL_VERSION,
            session_id: "ses_1".into(),
            agent: "build".into(),
            model: "nvidia/nemotron-3-ultra-550b-a55b".into(),
            thinking: true,
            reasoning_budget: None,
        });
        (s, clock)
    }

    fn btw(text: &str, is_error: bool, data: Value) -> AgentEvent {
        AgentEvent::CommandReply {
            name: "btw".into(),
            format: Default::default(),
            text: text.into(),
            is_error,
            data,
        }
    }

    #[test]
    fn a_side_question_has_a_row_of_its_own() {
        let (mut s, _) = state();
        s.set_builtins(vec![hae_protocol::commands::CommandDef {
            name: "btw",
            takes_args: true,
            busy: hae_protocol::commands::Busy::Now,
            ..hae_protocol::commands::CommandDef::DEFAULT
        }]);
        s.apply(&AgentEvent::TurnStarted);
        for c in "/btw which file?".chars() {
            key(&mut s, KeyCode::Char(c), KeyModifiers::NONE);
        }
        key(&mut s, KeyCode::Enter, KeyModifiers::NONE);
        let waits = shown(&mut s);
        assert!(waits.contains("aside") && waits.contains("which file?"));
        assert!(waits.contains("answering"), "{waits}");
        // A second one too soon has a row, refused; the first still waits.
        s.apply(&btw(
            "a side question is already being answered",
            true,
            json!({"question": "and why?"}),
        ));
        // `/btw` alone answers with its usage and touches no row.
        s.apply(&btw("usage: /btw <question>", true, Value::Null));
        assert!(shown(&mut s).contains("answering"));
        s.apply(&btw(
            "In **wait.rs**.\u{202e}",
            false,
            json!({"question": "which file?", "usage": {"total_tokens": 2310}}),
        ));
        let done = shown(&mut s);
        assert!(!done.contains("answering") && !done.contains('\u{202e}'));
        assert_eq!(done.matches("which file?").count(), 1, "{done}");
        for part in [
            "In wait.rs.",
            "2,310 tokens · the agent does not see this",
            "a side question is already being answered",
            "usage: /btw <question>",
        ] {
            assert!(done.contains(part), "{part}: {done}");
        }
        assert!(
            screen(&mut s, 40, 24)
                .backend()
                .to_string()
                .contains("which file?")
        );
    }

    fn screen(s: &mut AppState, w: u16, h: u16) -> Terminal<TestBackend> {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| s.render(f)).unwrap();
        t
    }

    fn shown(s: &mut AppState) -> String {
        screen(s, 80, 24).backend().to_string()
    }

    fn key(s: &mut AppState, code: KeyCode, m: KeyModifiers) {
        s.handle_key(KeyEvent::new(code, m));
    }

    /// The person sends `request` and its turn starts.
    fn ask(s: &mut AppState, request: &str) {
        for c in request.chars() {
            key(s, KeyCode::Char(c), KeyModifiers::NONE);
        }
        key(s, KeyCode::Enter, KeyModifiers::NONE);
        s.apply(&AgentEvent::TurnStarted);
    }

    fn tool(s: &mut AppState, id: &str, name: &str, args: Value) {
        let call = ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: args.to_string(),
        };
        s.apply(&AgentEvent::ToolCallStarted { call });
    }

    fn done(s: &mut AppState, id: &str, title: &str, output: &str, error: bool, meta: Value) {
        s.apply(&AgentEvent::ToolCallFinished {
            call_id: id.into(),
            title: title.into(),
            output: output.into(),
            is_error: error,
            metadata: meta,
        });
    }

    fn verdict(evidence: Evidence, summary: &str) -> Verdict {
        Verdict {
            evidence,
            flags: Vec::new(),
            gaps: Vec::new(),
            last_change: None,
            last_run: Some(CallRef {
                seq: 1,
                step: 1,
                path: None,
                program: Some("cargo".into()),
                exit: Some(ExitStatus::Code(0)),
            }),
            check: None,
            changed_files: 1,
            flagged_paths: Vec::new(),
            backoff_ms: 0,
            tool_timeout_ms: 0,
            wall_ms: 0,
            summary: summary.into(),
            looked_at: Vec::new(),
            outside_calls: Vec::new(),
        }
    }

    fn finish(s: &mut AppState, evidence: Evidence, summary: &str) {
        s.apply(&AgentEvent::TurnVerdict {
            verdict: verdict(evidence, summary),
        });
        s.apply(&AgentEvent::TurnFinished {
            reason: TurnEnd::Completed,
        });
    }

    /// §4.4: a turn of every kind of row, the way the record reads.
    fn record(s: &mut AppState, clock: &Arc<Mutex<Instant>>) {
        ask(
            s,
            "Make the retry budget configurable and respect Retry-After.",
        );
        tool(s, "r1", "read", json!({"filePath": "src/upload/retry.rs"}));
        done(s, "r1", "src/upload/retry.rs", "…", false, json!({}));
        tool(s, "r2", "grep", json!({"pattern": "Retry-After"}));
        done(s, "r2", "Retry-After", "3 matches", false, json!({}));
        tool(
            s,
            "r3",
            "knowledge",
            json!({"op": "find", "query": "retry"}),
        );
        done(s, "r3", "find \"retry\"", "4 hits", false, json!({}));
        let edit =
            json!({"filePath": "src/upload/retry.rs", "oldString": "a\nb", "newString": "c"});
        tool(s, "e1", "edit", edit);
        s.apply(&AgentEvent::PermissionRequested {
            request: hae_protocol::PermissionRequest {
                id: "p1".into(),
                session_id: "ses_1".into(),
                tool_call_id: Some("e1".into()),
                permission: "edit".into(),
                patterns: vec!["src/upload/retry.rs".into()],
                always: vec!["*".into()],
                metadata: json!({}),
                child: None,
            },
        });
        s.apply(&AgentEvent::PermissionResolved {
            request_id: "p1".into(),
            reply: PermissionReply::Once,
        });
        done(
            s,
            "e1",
            "src/upload/retry.rs",
            "Edit applied.",
            false,
            json!({}),
        );
        tool(
            s,
            "b1",
            "bash",
            json!({"command": "cargo test -p tamarind-http retry", "description": "tests"}),
        );
        *clock.lock().unwrap() += Duration::from_millis(3100);
        done(s, "b1", "tests", "14 passed", false, json!({"exit": 0}));
        tool(
            s,
            "b2",
            "bash",
            json!({"command": "cargo clippy -p tamarind-http -- -D warnings"}),
        );
        *clock.lock().unwrap() += Duration::from_millis(6000);
        let out = "\nerror: unused variable `n`\n  --> src/upload/retry.rs:40:9";
        done(s, "b2", "clippy", out, true, json!({"exit": 101}));
        s.apply(&AgentEvent::TextDelta {
            text: "`Retry` now takes `budget` from `[upload]`.".into(),
        });
        finish(s, Evidence::Checked, "checked: cargo exited 0");
    }

    #[test]
    fn a_turn_reads_as_a_record() {
        let (mut s, clock) = state();
        record(&mut s, &clock);
        insta::assert_snapshot!("td2_turn_record_80", screen(&mut s, 80, 24).backend());
        insta::assert_snapshot!("td2_turn_record_40", screen(&mut s, 40, 30).backend());
        let text = shown(&mut s);
        // the request is the heading with its number; no check mark on what went as expected
        assert!(text.contains("  Make the retry budget configurable and respect Retry-After."));
        assert!(text.lines().any(|l| {
            l.trim_matches('"')
                .trim_end()
                .ends_with("Retry-After.                1")
        }));
        assert!(!text.contains("✓ read") && !text.contains("✓ edit") && !text.contains("✓ run"));
        // three read-only steps in one row
        assert!(
            text.contains("read     1 file, searched once, the map once"),
            "{text}"
        );
        // the failure: its mark, the exit in the result, the first line of the error under it
        assert!(text.contains("✗ run      cargo clippy"), "{text}");
        assert!(text.contains("exit 101 · 6.0s"), "{text}");
        assert!(
            text.contains("             error: unused variable `n`"),
            "{text}"
        );
        assert!(text.contains("+1 −2 · once, by you"), "{text}");
        assert!(text.contains("✓ checked  cargo exited 0"), "{text}");
        // ctrl+o (the thinking shows: fold all, then open all) opens the group
        key(&mut s, KeyCode::Char('o'), KeyModifiers::CONTROL);
        key(&mut s, KeyCode::Char('o'), KeyModifiers::CONTROL);
        let open = screen(&mut s, 80, 40).backend().to_string();
        assert!(open.contains("    read     src/upload/retry.rs"), "{open}");
        assert!(open.contains("    know     find \"retry\""), "{open}");
    }

    #[test]
    fn a_running_command_says_its_own_words_and_seconds() {
        let (mut s, clock) = state();
        ask(&mut s, "Run the tests.");
        tool(
            &mut s,
            "b1",
            "bash",
            json!({"command": "cargo test -p tamarind-cli download"}),
        );
        *clock.lock().unwrap() += Duration::from_secs(12);
        let text = shown(&mut s);
        assert!(
            text.contains("  … run      cargo test -p tamarind-cli download"),
            "{text}"
        );
        assert!(text.contains("manual · cargo test 12s · "), "{text}");
        let row = text
            .lines()
            .find(|l| l.contains("… run"))
            .unwrap_or_default();
        assert!(row.trim_matches('"').trim_end().ends_with("12s"), "{row}");
        done(&mut s, "b1", "t", "ok", false, json!({"exit": 0}));
        let text = shown(&mut s);
        assert!(text.contains("manual · working 12s · "), "{text}");
        assert!(!text.contains("… run"), "{text}");
    }

    /// §3.5 (TD7): with reduced motion a streaming answer is drawn a line at a time; the rest
    /// shows once its line ends, or when the turn does.
    #[test]
    fn reduced_motion_draws_a_streaming_answer_a_line_at_a_time() {
        let (mut s, _) = state();
        ask(&mut s, "x");
        let reduced = theme::Look {
            motion: theme::Motion::Reduced,
            ..theme::Look::DEFAULT
        };
        let drawn = |s: &mut AppState| theme::with_look(reduced, || shown(s));
        s.apply(&AgentEvent::TextDelta {
            text: "First line.\nSecond ha".into(),
        });
        let out = drawn(&mut s);
        assert!(
            out.contains("First line.") && !out.contains("Second"),
            "{out}"
        );
        s.apply(&AgentEvent::TextDelta {
            text: "lf.\nThird".into(),
        });
        let out = drawn(&mut s);
        assert!(
            out.contains("Second half.") && !out.contains("Third"),
            "{out}"
        );
        assert!(
            shown(&mut s).contains("Third"),
            "full motion draws it as it comes"
        );
        finish(&mut s, Evidence::Unchecked, "unchecked");
        assert!(drawn(&mut s).contains("Third"), "the turn ended");
    }

    #[test]
    fn a_hostile_command_is_escaped_and_kept_whole() {
        let (mut s, _) = state();
        ask(&mut s, "x");
        let cmd = format!("echo \u{1b}[2J{}\u{202e}END", "y".repeat(150));
        tool(&mut s, "b1", "bash", json!({"command": cmd}));
        let text = shown(&mut s);
        for bad in ['\u{1b}', '\u{202e}'] {
            assert!(!text.contains(bad), "{text}");
        }
        assert!(
            text.contains("\\u{1b}[2J") && text.contains("\\u{202e}END"),
            "{text}"
        );
    }

    #[test]
    fn a_long_session_folds_into_a_ledger_and_brackets_walk_it() {
        let (mut s, _) = state();
        for n in 1..=12 {
            ask(&mut s, &format!("Request number {n}"));
            let answer = format!("Answer {n}, line one.\n\nLine two.\n\nLine three.");
            s.apply(&AgentEvent::TextDelta { text: answer });
            finish(
                &mut s,
                Evidence::NoChange,
                "no_change: answered, nothing changed",
            );
        }
        insta::assert_snapshot!("td2_long_session", screen(&mut s, 80, 24).backend());
        let text = shown(&mut s);
        assert!(text.contains("   10   Request number 10"), "{text}");
        assert!(!text.contains("Answer 10,"), "{text}");
        // `[` from the live end: the last turn, then back to turn 9, folded
        for _ in 0..4 {
            key(&mut s, KeyCode::Char('['), KeyModifiers::NONE);
        }
        assert_eq!(s.td.focus, Some(9));
        assert!(s.input.is_empty());
        let text = shown(&mut s);
        assert!(text.contains("turn 9 of 12 · ctrl+o opens"), "{text}");
        key(&mut s, KeyCode::Char('o'), KeyModifiers::CONTROL);
        let text = shown(&mut s);
        assert!(text.contains("Answer 9, line one."), "{text}");
        assert!(text.contains("turn 9 of 12 · ctrl+o folds"), "{text}");
        // the view starts at the turn in focus
        let first = text
            .lines()
            .find(|l| !l.trim_matches(['"', ' ']).is_empty())
            .unwrap();
        assert!(first.contains("Request number 9"), "{text}");
        // `]` walks forward, ctrl+end leaves the walk at the live end
        key(&mut s, KeyCode::Char(']'), KeyModifiers::NONE);
        assert_eq!(s.td.focus, Some(10));
        key(&mut s, KeyCode::End, KeyModifiers::CONTROL);
        assert_eq!((s.td.focus, s.scroll), (None, 0));
        // with text in the composer, `[` is typed
        key(&mut s, KeyCode::Char('a'), KeyModifiers::NONE);
        key(&mut s, KeyCode::Char('['), KeyModifiers::NONE);
        assert_eq!(s.input.lines(), ["a["]);
        assert_eq!(s.td.focus, None);
    }

    #[test]
    fn compaction_draws_the_one_rule() {
        let (mut s, _) = state();
        for n in 1..=2 {
            ask(&mut s, &format!("Request {n}"));
            finish(&mut s, Evidence::NoChange, "no_change: answered");
        }
        s.apply(&AgentEvent::CompactionStarted { auto: true });
        s.apply(&AgentEvent::CompactionFinished);
        ask(&mut s, "Now the sync client.");
        insta::assert_snapshot!("td2_compacted", screen(&mut s, 80, 24).backend());
        let text = shown(&mut s);
        assert!(
            text.contains("── compacted · turns 1-2 are a summary now ──"),
            "{text}"
        );
        assert!(text.contains("Now the sync client."), "{text}");
    }

    fn text(lines: &[L]) -> Vec<String> {
        lines.iter().map(line_text).collect()
    }

    fn grid(w: u16) -> Grid {
        Grid::chat(w)
    }

    #[test]
    fn a_row_keeps_its_object_whole_and_ranges_the_result_right() {
        let g = grid(40);
        let cmd = "cargo test -p tamarind-http --features staging -- --nocapture";
        let right = vec![styled("exit 0", Role::Quiet)];
        let lines = text(&work(
            g,
            None,
            ("run", Role::Quiet),
            (cmd, Role::Ink),
            right,
            false,
        ));
        let value: String = lines[1..3].iter().map(|l| &l[6..]).collect();
        assert_eq!(value, cmd, "{lines:?}");
        assert!(lines.iter().all(|l| l.width() <= 40), "{lines:?}");
        // narrow: the label alone, the value under it at column 6, the result under the value
        assert_eq!(lines[0].trim_end(), "    run");
        assert!(lines[1].starts_with("      cargo"), "{lines:?}");
        assert!(
            lines.last().is_some_and(|l| l.ends_with(" exit 0")),
            "{lines:?}"
        );
        let g = grid(80);
        let one = work(
            g,
            None,
            ("run", Role::Quiet),
            ("ls", Role::Ink),
            vec![styled("exit 0", Role::Quiet)],
            false,
        );
        assert_eq!(
            text(&one),
            vec![format!("    run      ls{}exit 0", " ".repeat(57))]
        );
    }

    #[test]
    fn a_row_drops_controls_and_escapes_from_its_value() {
        let g = grid(80);
        let lines = work(
            g,
            None,
            ("note", Role::Quiet),
            ("a\u{1b}[31mb\u{202e}c", Role::Ink),
            Vec::new(),
            true,
        );
        let shown = text(&lines).join("\n");
        assert!(
            !shown.contains('\u{1b}') && !shown.contains('\u{202e}'),
            "{shown:?}"
        );
    }

    #[test]
    fn the_ledger_says_what_a_turn_did() {
        let mut t = Turn {
            request: "Fix the failing resume test\nmore".to_owned(),
            verdict: Some(Evidence::Checked),
            adds: 31,
            dels: 4,
            ..Turn::default()
        };
        t.files.insert("a".into());
        t.files.insert("b".into());
        let line = line_text(&t.ledger(grid(80), 15));
        assert!(
            line.starts_with("   15 ✓ Fix the failing resume test "),
            "{line}"
        );
        assert!(line.trim_end().ends_with("+31 −4, 2 files"), "{line}");
        let t = Turn::default();
        assert!(
            line_text(&t.ledger(grid(80), 3))
                .trim_end()
                .ends_with("no change")
        );
    }

    #[test]
    fn the_compaction_rule_fits_every_width() {
        for w in [40, 80, 120] {
            let lines = text(&compacted(grid(w), 84));
            let label = if w < 60 {
                "compacted · turns 1-84"
            } else {
                "compacted · turns 1-84 are a summary now"
            };
            assert!(lines[0].contains(label), "{lines:?}");
            assert!(
                lines.iter().all(|l| l.width() <= usize::from(w)),
                "{lines:?}"
            );
        }
    }
}
