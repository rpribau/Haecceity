//! The trust screen (docs/design/TRUST-WITHOUT-CODE.md §5, TR3): the list of project items
//! (`AgentEvent::TrustState`), the detail view of one, and the choice row that decides it with
//! `Op::TrustDecide`. Opened only by the user's own `/trust` or `/mcp`; nothing typed (no
//! letter, digit, paste or burst) approves anything.
//!
//! Input rules (§5), each a branch of [`TrustScreen::key`] judged on the injected clock:
//! 1. keys are ignored until [`OPEN_IGNORE`] after the first frame that drew the screen;
//! 2. a key less than [`BURST`] after the previous one is dropped and taints the next Enter;
//! 3. the cursor starts on the first choice (Reject or Keep) when a detail opens, after a
//!    resize, while too small, after a refused Enter and when the item's hash changes;
//!    only `←`/`→` move it;
//! 4. an approve or forget choice acts on Enter only if the cursor was moved onto it by a key,
//!    the last frame drew the detail to its end with the cursor on it, [`SILENCE`] passed since
//!    the previous key, and the Enter has no modifier and is not tainted; otherwise `wait…`;
//!    Reject and Keep act at once (they grant nothing);
//! 5. a paste is discarded (and taints), the wheel scrolls, clicks do nothing;
//! 6. too small for the detail: nothing can be approved, Enter on a row says so;
//! 7. a long detail scrolls and the choice acts only once its end has been drawn;
//! 8. the op carries the hash the screen showed; a new hash resets the view (and the engine
//!    refuses a stale one).

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use hae_protocol::{Op, TrustDecision, TrustDefinition, TrustEntry, TrustKind, TrustStatus};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::chrome::{self, Grid, L, MARGIN, cut, lead, pad, pad_to, place, styled, title};
use crate::render::{trust_lines, visible};
use crate::theme::{self, Role};

/// Rule 1: the user's own Enter that opened the screen, and its auto-repeat.
pub(crate) const OPEN_IGNORE: Duration = Duration::from_millis(300);
/// Rule 2: keys closer together than this come from a paste or a program, not a person.
pub(crate) const BURST: Duration = Duration::from_millis(10);
/// Rule 4 (c): auto-repeat never leaves this much silence.
pub(crate) const SILENCE: Duration = Duration::from_millis(250);
/// Rule 6: an item needs its title, a blank, its head, one body line, the read row, a blank,
/// the choices, the key row and the status line.
const MIN_DETAIL_ROWS: u16 = 10;
const MIN_WIDTH: u16 = 20;

/// What a choice does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Reject,
    Session,
    Remember,
    Keep,
    Forget,
    /// MC6: sign in to an approved MCP server that needs it (`/mcp login <id>`).
    Authenticate,
}

impl Choice {
    fn label(self, status: TrustStatus) -> &'static str {
        match (self, status) {
            (Self::Reject, TrustStatus::Session | TrustStatus::Remembered) => {
                "stop it for this session"
            }
            (Self::Reject, _) => "don't run it",
            (Self::Session, _) => "run for this session",
            (Self::Remember, _) => "approve and remember",
            (Self::Keep, _) => "keep it",
            (Self::Forget, _) => "forget it",
            (Self::Authenticate, _) => "sign in",
        }
    }

    /// It grants nothing, so it acts at once (rule 4).
    fn harmless(self) -> bool {
        matches!(self, Self::Reject | Self::Keep)
    }
}

/// The choice row of an item in `status`; the first is where the cursor starts. Q5: the stronger
/// choice is the farther one.
pub(crate) fn choices(status: TrustStatus) -> &'static [Choice] {
    match status {
        TrustStatus::Pending | TrustStatus::Rejected => {
            &[Choice::Reject, Choice::Session, Choice::Remember]
        }
        TrustStatus::Session | TrustStatus::Remembered => {
            &[Choice::Keep, Choice::Forget, Choice::Reject]
        }
        // A rule in the user's own config decides it; the screen cannot change that.
        TrustStatus::Rule => &[Choice::Keep],
    }
}

/// The choice row of `entry`: [`choices`], with Authenticate after the first choice for an
/// approved MCP server that waits for a sign-in (MC6). A pending server is never signed in to:
/// it must be approved first.
pub(crate) fn row_of(
    entry: &TrustEntry,
    needs_auth: &std::collections::BTreeSet<String>,
) -> Vec<Choice> {
    let mut row = choices(entry.status).to_vec();
    let approved = matches!(
        entry.status,
        TrustStatus::Session | TrustStatus::Remembered | TrustStatus::Rule
    );
    if approved && entry.item.kind() == TrustKind::Mcp && needs_auth.contains(&entry.item.id) {
        row.insert(1, Choice::Authenticate);
    }
    row
}

/// The detail view of one item.
pub(crate) struct Detail {
    pub(crate) kind: TrustKind,
    pub(crate) id: String,
    /// The hash the view shows; a decision carries it.
    pub(crate) hash: String,
    pub(crate) cursor: usize,
    /// The cursor was put where it is by an arrow key (rule 4 a).
    moved: bool,
    /// The end of the body has been drawn at least once (rule 7).
    end_seen: bool,
    /// The last frame drew the end with the cursor on this choice (rule 4 b).
    drawn: Option<usize>,
    pub(crate) scroll: usize,
    room: usize,
}

impl Detail {
    fn reset(&mut self) {
        self.cursor = 0;
        self.moved = false;
        self.drawn = None;
    }
}

/// The open screen.
pub(crate) struct TrustScreen {
    /// `/mcp` shows MCP servers only.
    pub(crate) filter: Option<TrustKind>,
    pub(crate) selected: usize,
    pub(crate) detail: Option<Detail>,
    /// The first frame that drew the screen (rule 1).
    first_frame: Option<Instant>,
    last_key: Option<Instant>,
    /// A burst or a paste came since the last Enter (rule 2).
    tainted: bool,
    /// One footer message (`wait…`, too small), until the next key.
    pub(crate) note: Option<&'static str>,
    /// The last frame's area, to reset the cursor on a resize (rule 3).
    size: Option<(u16, u16)>,
    /// The last frame had no room for a detail view (rule 6).
    pub(crate) too_small: bool,
    /// Select the first pending item at the next frame (after a decision).
    reselect: bool,
    /// MCP servers waiting for a sign-in, set by the app before each key and frame (MC6).
    pub(crate) needs_auth: std::collections::BTreeSet<String>,
}

/// What a key did.
pub(crate) enum Outcome {
    Nothing,
    Close,
    Decide(Op),
}

impl TrustScreen {
    pub(crate) fn new(filter: Option<TrustKind>) -> Self {
        Self {
            filter,
            selected: 0,
            detail: None,
            first_frame: None,
            last_key: None,
            tainted: false,
            note: None,
            size: None,
            too_small: false,
            reselect: true,
            needs_auth: Default::default(),
        }
    }

    /// The entries this screen lists, pending ones first, each group in the engine's order.
    pub(crate) fn rows<'a>(&self, all: &'a [TrustEntry]) -> Vec<&'a TrustEntry> {
        let shown = |e: &&TrustEntry| self.filter.is_none_or(|k| e.item.kind() == k);
        let pending = |e: &&TrustEntry| e.status == TrustStatus::Pending;
        let (mut rows, rest): (Vec<_>, Vec<_>) = all.iter().filter(shown).partition(pending);
        rows.extend(rest);
        rows
    }

    /// A bracketed paste: discarded, and it taints the next Enter (rules 2, 5).
    pub(crate) fn paste(&mut self, now: Instant) {
        self.last_key = Some(now);
        self.tainted = true;
    }

    /// A wheel notch: scrolls the detail or moves the list; never decides.
    pub(crate) fn wheel(&mut self, up: bool, rows: usize) {
        match &mut self.detail {
            Some(d) if up => d.scroll = d.scroll.saturating_sub(3),
            Some(d) => d.scroll += 3,
            None if up => self.selected = self.selected.saturating_sub(1),
            None => self.selected = (self.selected + 1).min(rows.saturating_sub(1)),
        }
    }

    /// One key event (every kind counts for the timing rules).
    pub(crate) fn key(&mut self, key: &KeyEvent, now: Instant, all: &[TrustEntry]) -> Outcome {
        let previous = self.last_key.replace(now);
        if key.kind != KeyEventKind::Press {
            return Outcome::Nothing;
        }
        // Rule 1: nothing counts before the screen was drawn, nor for a moment after.
        if self
            .first_frame
            .is_none_or(|f| now.saturating_duration_since(f) < OPEN_IGNORE)
        {
            return Outcome::Nothing;
        }
        // Rule 2: a burst is dropped and taints the next Enter.
        if previous.is_some_and(|p| now.saturating_duration_since(p) < BURST) {
            self.tainted = true;
            return Outcome::Nothing;
        }
        self.note = None;
        let plain = key.modifiers.is_empty();
        let rows = self.rows(all);
        let Some(detail) = &mut self.detail else {
            return match key.code {
                KeyCode::Esc => Outcome::Close,
                KeyCode::Up if plain => {
                    self.selected = self.selected.saturating_sub(1);
                    Outcome::Nothing
                }
                KeyCode::Down if plain => {
                    self.selected = (self.selected + 1).min(rows.len().saturating_sub(1));
                    Outcome::Nothing
                }
                KeyCode::Enter => {
                    // Opening grants nothing; the taint is spent on it all the same.
                    self.tainted = false;
                    let Some(entry) = rows.get(self.selected) else {
                        return Outcome::Nothing;
                    };
                    if self.too_small {
                        self.note = Some("enlarge the terminal to review this item");
                        return Outcome::Nothing;
                    }
                    self.detail = Some(Detail {
                        kind: entry.item.kind(),
                        id: entry.item.id.clone(),
                        hash: entry.hash.clone(),
                        cursor: 0,
                        moved: false,
                        end_seen: false,
                        drawn: None,
                        scroll: 0,
                        room: 0,
                    });
                    Outcome::Nothing
                }
                _ => Outcome::Nothing,
            };
        };
        let Some(entry) = all
            .iter()
            .find(|e| e.item.kind() == detail.kind && e.item.id == detail.id)
        else {
            self.detail = None;
            return Outcome::Nothing;
        };
        let row = row_of(entry, &self.needs_auth);
        match key.code {
            KeyCode::Esc => {
                self.detail = None;
                Outcome::Nothing
            }
            KeyCode::Left if plain => {
                detail.cursor = detail.cursor.saturating_sub(1);
                detail.moved = true;
                Outcome::Nothing
            }
            KeyCode::Right if plain => {
                detail.cursor = (detail.cursor + 1).min(row.len() - 1);
                detail.moved = true;
                Outcome::Nothing
            }
            KeyCode::Up => {
                detail.scroll = detail.scroll.saturating_sub(1);
                Outcome::Nothing
            }
            KeyCode::Down => {
                detail.scroll += 1;
                Outcome::Nothing
            }
            KeyCode::PageUp => {
                detail.scroll = detail.scroll.saturating_sub(detail.room.max(1));
                Outcome::Nothing
            }
            KeyCode::PageDown => {
                detail.scroll += detail.room.max(1);
                Outcome::Nothing
            }
            KeyCode::Enter => {
                let tainted = std::mem::take(&mut self.tainted);
                let choice = row[detail.cursor.min(row.len() - 1)];
                let deliberate = plain
                    && !tainted
                    && !self.too_small
                    && (choice.harmless()
                        || (detail.moved
                            && detail.end_seen
                            && detail.drawn == Some(detail.cursor)
                            && previous
                                .is_some_and(|p| now.saturating_duration_since(p) >= SILENCE)));
                if !deliberate {
                    self.note = Some(if theme::look().ascii {
                        "wait..."
                    } else {
                        "wait…"
                    });
                    detail.reset();
                    return Outcome::Nothing;
                }
                let decision = match choice {
                    Choice::Keep => {
                        self.detail = None;
                        return Outcome::Nothing;
                    }
                    // Starts a sign-in through the engine's `/mcp login`; it grants the server
                    // nothing by itself (the user consents in the browser).
                    Choice::Authenticate => {
                        let op = Op::Command {
                            name: "mcp".into(),
                            args: format!("login {}", detail.id),
                        };
                        self.detail = None;
                        return Outcome::Decide(op);
                    }
                    Choice::Reject => TrustDecision::Reject,
                    Choice::Session => TrustDecision::Session,
                    Choice::Remember => TrustDecision::Remember,
                    Choice::Forget => TrustDecision::Forget,
                };
                let op = Op::TrustDecide {
                    kind: detail.kind,
                    id: detail.id.clone(),
                    hash: detail.hash.clone(),
                    decision,
                };
                self.detail = None;
                self.reselect = true;
                Outcome::Decide(op)
            }
            _ => Outcome::Nothing,
        }
    }

    /// The trust place's lines (TD4 §4.24, §4.25), exactly `area.height` of them, for the whole
    /// frame; records what the frame showed (rules 1, 3, 4 b, 6, 7).
    pub(crate) fn lines(
        &mut self,
        area: Rect,
        all: &[TrustEntry],
        now: Instant,
        status: L,
        project: Option<&str>,
    ) -> Vec<L> {
        self.first_frame.get_or_insert(now);
        let resized = self.size.is_some_and(|s| s != (area.width, area.height));
        self.size = Some((area.width, area.height));
        self.too_small = area.height < MIN_DETAIL_ROWS || area.width < MIN_WIDTH;
        let rows = self.rows(all);
        if self.reselect {
            self.reselect = false;
            self.selected = rows
                .iter()
                .position(|e| e.status == TrustStatus::Pending)
                .unwrap_or(0);
        }
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        let g = Grid::wide(area.width);
        let h = usize::from(area.height);
        if let Some((kind, id)) = self.detail.as_ref().map(|d| (d.kind, d.id.clone())) {
            match all
                .iter()
                .find(|e| e.item.kind() == kind && e.item.id == id)
            {
                Some(entry) => return self.detail_place(g, h, entry, &rows, resized, status),
                None => self.detail = None,
            }
        }
        self.list_place(g, h, &rows, status, project)
    }

    fn name(&self) -> &'static str {
        match self.filter {
            Some(TrustKind::Mcp) => "MCP servers",
            Some(TrustKind::Skill) => "Installed skills",
            _ => "Trust",
        }
    }

    /// The list (§4.24): the rule in a sentence, then one row per item: mark, kind, name, the
    /// file it comes from, its state in words. Names and files are project text: escaped and
    /// cut in their own columns, never at a line's start.
    fn list_place(
        &self,
        g: Grid,
        h: usize,
        rows: &[&TrustEntry],
        status: L,
        project: Option<&str>,
    ) -> Vec<L> {
        let count = |p: &dyn Fn(TrustStatus) -> bool| rows.iter().filter(|e| p(e.status)).count();
        let waiting = count(&|s| s == TrustStatus::Pending);
        let runs = count(&|s| {
            matches!(
                s,
                TrustStatus::Session | TrustStatus::Remembered | TrustStatus::Rule
            )
        });
        let refused = count(&|s| s == TrustStatus::Rejected);
        let dot = format!(" {} ", theme::glyph(theme::SEP));
        let facts: Vec<String> = [(waiting, "wait"), (runs, "runs"), (refused, "refused")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, w)| format!("{n} {w}"))
            .collect();
        let head = title(g, self.name(), vec![styled(facts.join(&dot), Role::Quiet)]);
        // The rule in a sentence; only what holds for every row is said.
        let mut sentence = String::new();
        if !rows.iter().any(|e| e.item.kind() == TrustKind::Skill) {
            let name = project.map_or_else(|| "the project".to_owned(), visible);
            sentence.push_str(&format!("These come from {name}'s own files. "));
        }
        sentence.push_str("None of them runs until you say so");
        if rows.iter().any(|e| e.content_not_bound) {
            sentence.push('.');
        } else {
            sentence.push_str("; a change to one asks again.");
        }
        let mut body: Vec<L> = chrome::wrap(&sentence, g.measure().max(1))
            .into_iter()
            .map(|l| Line::from(vec![pad(MARGIN), styled(l, Role::Ink)]))
            .collect();
        body.push(Line::default());
        if rows.is_empty() {
            body.push(Line::from(vec![
                pad(MARGIN),
                styled(
                    cut("no project items in this session", g.inner()),
                    Role::Quiet,
                ),
            ]));
        }
        let kind_w = (rows.iter().map(|e| e.item.kind().as_str().len()).max())
            .unwrap_or(4)
            .max(4)
            + 2;
        let state_w = (rows.iter().map(|e| state(e.status).1.len()).max()).unwrap_or(0) + 2;
        // too narrow for the state beside the name: it goes under it, at column 6
        let under = g.inner() < 2 + kind_w + 6 + state_w;
        let free = g
            .inner()
            .saturating_sub(2 + kind_w + if under { 0 } else { state_w });
        let id_w = (rows
            .iter()
            .map(|e| visible(&e.item.id).chars().count())
            .max())
        .unwrap_or(0)
        .min(16)
        .min(free.max(1));
        let src_w = if g.narrow {
            0
        } else {
            (rows.iter())
                .map(|e| {
                    visible(e.item.sources.first().map_or("", String::as_str))
                        .chars()
                        .count()
                })
                .max()
                .unwrap_or(0)
                .min(24)
                .min(free.saturating_sub(id_w + 2))
        };
        // the rows get what the sentence, the keys and the status line leave
        let per = if under { 2 } else { 1 };
        let room = (h.saturating_sub(body.len() + 5) / per).max(1);
        let top = (self.selected + 1).saturating_sub(room);
        for (i, entry) in rows.iter().enumerate().skip(top).take(room) {
            let (mark, word, role) = state(entry.status);
            let mut spans = lead(i == self.selected);
            spans.push(mark);
            spans.push(pad(1));
            spans.push(styled(
                pad_to(entry.item.kind().as_str(), kind_w),
                Role::Quiet,
            ));
            spans.push(styled(
                pad_to(&cut(&visible(&entry.item.id), id_w), id_w + 2),
                Role::Ink,
            ));
            if src_w > 0 {
                let source = visible(entry.item.sources.first().map_or("", String::as_str));
                spans.push(styled(pad_to(&cut(&source, src_w), src_w + 2), Role::Quiet));
            }
            if under {
                body.push(Line::from(spans));
                body.push(Line::from(vec![
                    pad(MARGIN + 4),
                    styled(cut(word, g.inner()), role),
                ]));
            } else {
                spans.push(styled(word, role));
                body.push(Line::from(spans));
            }
        }
        let dot = theme::glyph(theme::SEP);
        let keys = match self.note {
            Some(note) => key_row(g, note, Role::Attn),
            None => key_row(
                g,
                &format!(
                    "{} an item {dot} enter reads it {dot} esc chat",
                    theme::glyph(crate::places::UP_DOWN)
                ),
                Role::Quiet,
            ),
        };
        place(h, head, body, vec![keys], status)
    }

    /// One item (§4.25): what it is and where it comes from, everything it runs quoted behind
    /// the gutter (the engine's lines, values already shown by their role, `TrustState::shown`),
    /// whether all of it has been on screen, then the choices with the lit cell, starting on
    /// the one that grants nothing.
    fn detail_place(
        &mut self,
        g: Grid,
        h: usize,
        entry: &TrustEntry,
        rows: &[&TrustEntry],
        resized: bool,
        status: L,
    ) -> Vec<L> {
        let too_small = self.too_small;
        let note = self.note;
        let name = self.name();
        let pending: Vec<&&TrustEntry> = (rows.iter())
            .filter(|e| e.status == TrustStatus::Pending)
            .collect();
        let Some(detail) = self.detail.as_mut() else {
            return Vec::new();
        };
        // Rules 3 and 8: a resize, too little room or another definition puts the cursor back.
        if entry.hash != detail.hash {
            detail.hash.clone_from(&entry.hash);
            detail.reset();
            detail.end_seen = false;
            self.note = Some("changed while you were looking: review it again");
        } else if resized || too_small {
            detail.reset();
        }
        let row = row_of(entry, &self.needs_auth);
        detail.cursor = detail.cursor.min(row.len() - 1);
        let head = title(g, name, vec![styled("esc list", Role::Quiet)]);
        let dot = format!(" {} ", theme::glyph(theme::SEP));
        let (mark, word, role) = state(entry.status);
        let mut what = vec![styled(cut(&visible(&entry.item.id), 40), Role::Ink)];
        if let Some(source) = entry.item.sources.first() {
            what.push(styled(
                format!("{dot}from {}", cut(&visible(source), 40)),
                Role::Quiet,
            ));
        }
        match pending
            .iter()
            .position(|e| e.item.id == entry.item.id && e.item.kind() == entry.item.kind())
        {
            Some(i) if pending.len() > 1 => what.push(styled(
                format!("{dot}{} of {}", i + 1, pending.len()),
                Role::Quiet,
            )),
            Some(_) => {}
            None => what.push(styled(format!("{dot}{word}"), role)),
        }
        let mut body = chrome::row(g, Some(mark), entry.item.kind().as_str(), what, Vec::new());
        let keys_text = |n: Option<&'static str>, hint: String| match n {
            Some(note) => key_row(g, note, Role::Attn),
            None => key_row(g, &hint, Role::Quiet),
        };
        let arrows = theme::glyph(theme::SEP);
        let hint = format!(
            "{} choose {arrows} enter decides {arrows} esc back to the list",
            theme::glyph(crate::places::LEFT_RIGHT)
        );
        // The choices: on one row when they fit, else one a row; the lit cell on the row (or the
        // selected one), the selected choice reversed.
        let labels: Vec<&str> = row.iter().map(|c| c.label(entry.status)).collect();
        let one: usize = MARGIN + labels.iter().map(|l| l.chars().count() + 3).sum::<usize>();
        let choices: Vec<L> = if one + MARGIN <= g.w {
            let mut spans = lead(true);
            for (i, label) in labels.iter().enumerate() {
                if i > 0 {
                    spans.push(pad(3));
                }
                let r = if i == detail.cursor {
                    Role::Sel
                } else {
                    Role::Ink
                };
                spans.push(styled(*label, r));
            }
            vec![Line::from(spans)]
        } else {
            (labels.iter().enumerate())
                .map(|(i, label)| {
                    let mut spans = lead(i == detail.cursor);
                    let r = if i == detail.cursor {
                        Role::Sel
                    } else {
                        Role::Ink
                    };
                    spans.push(styled(cut(label, g.inner()), r));
                    Line::from(spans)
                })
                .collect()
        };
        let mut lines: Vec<L> = chrome::quoted(g, None, "runs", &body_text(entry).join("\n"), true);
        // narrow, the label stands on its own line: it stays with the head, outside the window
        let label = (g.narrow && !lines.is_empty()).then(|| lines.remove(0));
        let total = lines.len();
        let longest = format!(
            "lines {total}-{total} of {total}{dot}pgdn scrolls; the choice waits for the last line"
        );
        let read_rows = chrome::row(
            g,
            None,
            "read",
            vec![styled(longest, Role::Ink)],
            Vec::new(),
        )
        .len();
        // title, blank; the head; the body; the read row; blank, the choices, the keys, status
        let fixed =
            2 + body.len() + usize::from(label.is_some()) + read_rows + 1 + choices.len() + 2;
        let room = h.saturating_sub(fixed);
        if too_small || room == 0 {
            self.too_small = true;
            detail.reset();
            detail.drawn = None;
            for l in chrome::wrap("the terminal is too small to review this item", g.inner()) {
                body.push(Line::from(vec![pad(MARGIN), styled(l, Role::Attn)]));
            }
            let keys = keys_text(self.note.or(note), "esc back to the list".to_owned());
            return place(h, head, body, vec![keys], status);
        }
        let (shown, at_end, text) = if total <= room {
            let text = format!("all {total} lines shown; the choice is open");
            (lines, true, text)
        } else {
            detail.room = room;
            let top = detail.scroll.min(total - room);
            detail.scroll = top;
            let end = top + room;
            let at_end = end >= total;
            let text = if at_end {
                format!("lines {}-{end} of {total}; the choice is open", top + 1)
            } else {
                format!(
                    "lines {}-{end} of {total}{dot}pgdn scrolls; the choice waits for the last line",
                    top + 1
                )
            };
            (
                lines.into_iter().skip(top).take(room).collect(),
                at_end,
                text,
            )
        };
        body.extend(label);
        body.extend(shown);
        let r = if at_end { Role::Ink } else { Role::Attn };
        body.extend(chrome::row(
            g,
            None,
            "read",
            vec![styled(text, r)],
            Vec::new(),
        ));
        detail.end_seen |= at_end;
        detail.drawn = (at_end && detail.end_seen).then_some(detail.cursor);
        let mut keys = choices;
        keys.push(keys_text(self.note.or(note), hint));
        place(h, head, body, keys, status)
    }
}

/// A place's key row: `text` at the margin in `role`, cut to the width.
fn key_row(g: Grid, text: &str, role: Role) -> L {
    Line::from(vec![pad(MARGIN), styled(cut(text, g.inner()), role)])
}

/// The state of an item: its mark (`?` waits, `✗` refused, blank when it runs) and its words,
/// never colour alone.
fn state(status: TrustStatus) -> (Span<'static>, &'static str, Role) {
    let mark = |g: theme::Glyph, r| styled(theme::glyph(g), r);
    match status {
        TrustStatus::Pending => (mark(theme::WAIT, Role::Attn), "not run yet", Role::Attn),
        TrustStatus::Session => (pad(1), "runs this session", Role::Ink),
        TrustStatus::Remembered => (pad(1), "runs, remembered", Role::Ink),
        TrustStatus::Rule => (pad(1), "runs by your settings", Role::Ink),
        TrustStatus::Rejected => (mark(theme::FAIL, Role::Fail), "you said no", Role::Fail),
    }
}

/// The detail body: everything the dialog showed (`trust_lines`, escaped), the shell text, the
/// files, then the lines §4.3, §4.4 and §4.6 add.
pub(crate) fn body_text(entry: &TrustEntry) -> Vec<String> {
    let mut lines = trust_lines(&entry.request).unwrap_or_default();
    lines.push(format!(
        "{}: {}",
        visible(&entry.request.permission),
        visible(&entry.request.patterns.join(" "))
    ));
    for source in entry.item.sources.iter().skip(1) {
        lines.push(format!("from {}", visible(source)));
    }
    if let TrustDefinition::Command { template, .. } = &entry.item.definition {
        lines.push(format!("template: {}", visible(template)));
        if template.contains("$ARGUMENTS") || template.contains("$1") {
            lines.push("your arguments are inserted here when you run it".to_owned());
        }
    }
    if entry.content_not_bound {
        lines.push("content not bound: updates are not checked".to_owned());
    }
    if !entry.changed.is_empty() {
        lines.push(format!(
            "changed since you approved it: {}",
            visible(&entry.changed.join(", "))
        ));
    }
    lines
}
