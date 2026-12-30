//! Drawing `AppState` into a ratatui frame.

use std::time::Instant;

use hae_protocol::{
    Evidence, ExitStatus, Flag, McpStatus, PermissionMode, PermissionRequest, TodoStatus,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

pub use hae_protocol::visible;

use crate::app::{AppState, Block, level_word, mode_word};
use crate::chrome::{self, Grid, MARGIN, Segment, lead, lr, pad, pad_to, quoted, row, styled};
use crate::theme::{self, Role};

const MAX_TODOS: usize = 5;
const MAX_INPUT_LINES: u16 = 6;
/// The composer's placeholder while the card question is open (§4.22).
const CARD_HINT: &str = "a letter types into the message";

impl AppState {
    /// Draw the whole screen and clear the dirty flag.
    pub fn render(&mut self, frame: &mut Frame<'_>) {
        self.dirty = false;
        // TD5: the map is a place: the whole screen. TD7: an ask goes before it (answered
        // first, in the chat); the map is back after.
        if self.map_shown() {
            self.dialog_view = None;
            return self.render_map(frame);
        }
        let area = frame.area();
        // TD1 (§3.1), bottom up: the status line; the composer, growing upward; the gap row;
        // the transcript, bottom-aligned on them.
        let g = Grid::chat(area.width);
        // TD6: `/team` or `/kanban` takes the screen, unless an ask waits (it is answered first).
        if self.front_request().is_none()
            && self.trust_screen.is_none()
            && let Some(lines) = self.team_place_lines(area.width, area.height, self.status_line(g))
        {
            self.dialog_view = None;
            self.slash_drawn = false;
            frame.render_widget(Paragraph::new(lines), area);
            self.shown_secs = self.busy_secs();
            return;
        }
        // TD4: a place (the trust screen, /model, /resume, the keys, the web log) takes the frame;
        // after TD6's, in the order the keys reach them (`app.rs::key`), the trust screen first
        if let Some(lines) = self.place_lines(area) {
            self.slash_drawn = false;
            frame.render_widget(Paragraph::new(lines), area);
            self.shown_secs = self.busy_secs();
            return;
        }
        let todo_lines = self.todo_lines();
        // TD3 (§4.5): the ask at the live end; its key row stands in the composer's place while
        // the ask has the keys and the composer is empty. Under the trust screen it is not
        // drawn, so it is not live either.
        self.settle_focus();
        if self.trust_screen.is_some() {
            self.dialog_view = None;
        }
        let shown = self
            .front_request()
            .cloned()
            .filter(|_| self.trust_screen.is_none());
        let in_composer = shown.is_some() && self.ask_has_keys() && self.input.is_empty();
        let keys_rows = shown
            .as_ref()
            .filter(|_| in_composer)
            .map_or(0, |r| self.keys_row_height(r, g) as u16);
        let reader = theme::reader();
        let hint_rows = if reader && self.input.is_empty() && !in_composer {
            self.spoken_hint(g).len() as u16
        } else {
            0
        };
        let input_rows = (self.input.lines().len() as u16)
            .clamp(1, MAX_INPUT_LINES)
            .max(keys_rows)
            .max(hint_rows);
        let card = (self.trust_screen.is_none())
            .then(|| self.card_lines(g))
            .flatten();
        // AT6: what is attached and what the keys do, on the composer; the transcript keeps 3 rows
        let mut above_composer = self.rewind_above(g);
        above_composer.extend(self.above_composer(g));
        let taken = 2 + usize::from(input_rows) + todo_lines.len() + 3;
        let room = usize::from(area.height).saturating_sub(taken);
        if above_composer.len() > room {
            above_composer.drain(..above_composer.len() - room);
        }
        let gap_rows = card.as_ref().map_or(1, |c| c.len() as u16) + above_composer.len() as u16;
        // for a screen reader the line that has the keys is the last one
        let (last, above_it) = if reader {
            (input_rows, 1)
        } else {
            (1, input_rows)
        };
        let [transcript, todos, gap, one, two] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(todo_lines.len() as u16),
            Constraint::Length(gap_rows),
            Constraint::Length(above_it),
            Constraint::Length(last),
        ])
        .areas(area);
        let (input, status) = if reader { (two, one) } else { (one, two) };
        let linear = |lines: Vec<Line<'static>>| {
            if reader {
                crate::transcript::linear(lines)
            } else {
                lines
            }
        };

        self.picker_fits(transcript.width, transcript.height);
        let mut ask_keys = Vec::new();
        let dialog = shown.map(|request| {
            let (lines, keys) =
                self.ask_lines(&request, g, transcript.height as usize, in_composer);
            ask_keys = keys;
            let h = (lines.len() as u16).min(transcript.height);
            (lines, h)
        });
        // One overlay at a time: the ask over the palette (the pickers are places, TD4).
        let slash = dialog
            .is_none()
            .then(|| self.palette_lines(transcript))
            .flatten()
            .map(|lines| {
                let h = lines.len() as u16;
                (lines, h)
            });
        self.slash_drawn = slash.is_some();
        // AT6: the `@` completion, in the palette's place
        let slash = slash.or_else(|| {
            let lines = (dialog.is_none())
                .then(|| self.at_lines(transcript.width, transcript.height))
                .flatten()?;
            let h = lines.len() as u16;
            Some((lines, h))
        });
        self.attach.drawn = slash.is_some() && !self.slash_drawn;
        let [above, popup] = Layout::vertical([
            Constraint::Min(0),
            Constraint::Length(dialog.as_ref().or(slash.as_ref()).map_or(0, |(_, h)| *h)),
        ])
        .areas(transcript);
        self.render_transcript(frame, above);
        frame.render_widget(Paragraph::new(linear(todo_lines)), todos);
        // the empty screen lists each waiting item when its whole block fits above the gap row
        let listed = self.entries.is_empty()
            && self.empty_lines(Grid::chat(above.width)).len() <= usize::from(above.height);
        let mut gap_lines =
            card.unwrap_or_else(|| vec![self.gap_line(g, listed).unwrap_or_default()]);
        gap_lines.extend(above_composer);
        frame.render_widget(Paragraph::new(linear(gap_lines)), gap);
        if ask_keys.is_empty() {
            self.render_composer(frame, input, g);
        } else {
            // bottom-aligned: the key row is the row above the status line
            let mut rows =
                vec![Line::default(); (input.height as usize).saturating_sub(ask_keys.len())];
            rows.extend(ask_keys);
            frame.render_widget(Paragraph::new(rows), input);
        }
        let mut line = self.status_line(g);
        if reader {
            line.spans.insert(0, Span::raw("Status: "));
            line = linear(vec![line]).remove(0);
            for span in &mut line.spans {
                span.content = span.content.replace(" - ", ", ").into();
            }
            // a reader follows the terminal's own cursor
            let at = self.input.screen_cursor();
            let (top, left) = self.input.scroll_offset();
            frame.set_cursor_position((
                (input.x + MARGIN as u16 + (at.col as u16).saturating_sub(left))
                    .min(input.right().saturating_sub(1)),
                (input.y + (at.row as u16).saturating_sub(top))
                    .min(input.bottom().saturating_sub(1)),
            ));
        }
        frame.render_widget(Paragraph::new(line), status);
        self.shown_secs = self.busy_secs();

        if let Some((lines, _)) = slash {
            frame.render_widget(Clear, popup);
            frame.render_widget(Paragraph::new(linear(lines)), popup);
        }
        if let Some((lines, _)) = dialog {
            frame.render_widget(Clear, popup);
            frame.render_widget(Paragraph::new(lines), popup);
        }
    }

    fn render_transcript(&mut self, frame: &mut Frame<'_>, area: Rect) {
        self.page = (area.height as usize).saturating_sub(2).max(1);
        // TD2: ctrl+g says there is no verdict yet in place of the empty screen
        if self.entries.is_empty() && !self.evidence_open {
            self.scroll = 0;
            // §4.2: the block sits on the composer, so the first turn grows from the same place
            let mut block = self.empty_lines(Grid::chat(area.width));
            if theme::reader() {
                block = crate::transcript::linear(block);
            }
            let room = area.height as usize;
            let mut lines = vec![Line::default(); room.saturating_sub(block.len())];
            lines.extend(block.into_iter().take(room));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        }
        let width = area.width;
        let rows = frame.area().height;
        let lines = self.transcript_lines(width, rows, area.height as usize);
        // A scrolled view keeps its top line while lines arrive; after a re-wrap every count
        // changed, so it keeps its distance from the bottom instead.
        if let Some((w, before)) = self.last_view
            && self.scroll > 0
            && w == width
            && lines.len() > before
        {
            self.scroll = self.scroll.saturating_add(lines.len() - before);
            self.new_output = true;
        }
        self.last_view = Some((width, lines.len()));
        let height = area.height as usize;
        let max_scroll = lines.len().saturating_sub(height);
        self.scroll = self.scroll.min(max_scroll);
        self.seek_turn(lines.len(), height);
        self.new_output &= self.scroll > 0;
        let start = max_scroll - self.scroll;
        // §3.1: bottom-aligned on the composer, like text on a baseline, so nothing jumps
        let mut visible = vec![Line::default(); height.saturating_sub(lines.len())];
        visible.extend(lines.into_iter().skip(start).take(height));
        frame.render_widget(Paragraph::new(visible), area);
    }

    /// The gap row while scrolled up (§4.27): how far the live end is, and the key that jumps
    /// there; shorter below 30 columns, none below 12.
    fn scroll_line(&self, g: Grid) -> Option<Line<'static>> {
        if self.scroll == 0 || g.full < 12 {
            return None;
        }
        let down = if theme::reader() {
            "Scrolled up,"
        } else {
            theme::glyph(theme::DOWN)
        };
        let dot = theme::glyph(theme::SEP);
        let (text, key) = match (g.full < 30, self.new_output) {
            (true, true) => (format!("{down} new"), None),
            (true, false) => (format!("{down} {}", self.scroll), None),
            (false, true) => (
                format!("{down} new output {dot} {} lines below", self.scroll),
                self.keymap.last_key(),
            ),
            (false, false) => (
                format!("{down} {} lines below", self.scroll),
                self.keymap.last_key(),
            ),
        };
        // TD2 (§4.27): `ctrl+end · turn 24 of 24`
        let key = key
            .map(|k| match self.turn_of() {
                Some((k_, n)) => format!("{k} {} turn {k_} of {n}", theme::glyph(theme::SEP)),
                None => k.to_string(),
            })
            .map(|k| vec![styled(k, Role::Quiet)])
            .unwrap_or_default();
        Some(lr(vec![pad(MARGIN), styled(text, Role::Attn)], key, g.w))
    }

    /// The gap row (§3.1): empty unless it says something. The scroll position first, then
    /// project code that waits for `/trust` (an engine line), unless the trust screen is open
    /// or the empty screen's "Waiting for you" list (`listed`) already names each item (TD4).
    fn gap_line(&self, g: Grid, listed: bool) -> Option<Line<'static>> {
        if let Some(line) = self.focus_line(g).or_else(|| self.scroll_line(g)) {
            return Some(line);
        }
        if let Some(line) = self.at_subagent_line(g) {
            return Some(line);
        }
        let pending = self.trust_pending();
        if self.trust_screen.is_some() || pending == 0 || listed {
            return None;
        }
        let what = if pending == 1 {
            "1 project item waits for your approval".to_owned()
        } else {
            format!("{pending} project items wait for your approval")
        };
        let mark = styled(theme::glyph(theme::WAIT), Role::Attn);
        let lines = row(
            g,
            Some(mark),
            "trust",
            vec![styled(what, Role::Ink)],
            vec![styled("/trust", Role::Quiet)],
        );
        // one row: at a narrow width only the label and the command stay
        Some(match lines.len() {
            1 => lines.into_iter().next().unwrap_or_default(),
            _ => lr(
                vec![
                    pad(MARGIN),
                    styled(theme::glyph(theme::WAIT), Role::Attn),
                    pad(1),
                    styled(
                        chrome::cut(&format!("trust {pending}"), g.inner()),
                        Role::Ink,
                    ),
                ],
                vec![styled("/trust", Role::Quiet)],
                g.w,
            ),
        })
    }

    /// SUBAGENTS SA6 (SA7a `at-agent`, `at-file`): what Enter does with `@<subagent> …`.
    fn at_subagent_line(&self, g: Grid) -> Option<Line<'static>> {
        let text = self.input.lines().join("\n");
        let (name, read_only, file) = self.at_subagent(&text)?;
        let name = crate::visible(name);
        let words = match (file, read_only) {
            (true, _) => format!("@{name} is a file here; /task @{name} runs the subagent"),
            (false, true) => format!("enter runs this in subagent {name} (read-only)"),
            (false, false) => format!("enter runs this in subagent {name}"),
        };
        Some(Line::from(vec![
            pad(MARGIN),
            styled(chrome::cut(&words, g.inner()), Role::Quiet),
        ]))
    }

    /// The card question in the gap row's slot (TKL, §4.22): what it asks, the card's title
    /// quoted (others write it), `because` with the proposer's reason, a blank, then its keys
    /// (wrapped between keys when narrow). `None` when no question is open.
    fn card_lines(&self, g: Grid) -> Option<Vec<Line<'static>>> {
        let ask = self.card_ask.as_ref()?;
        let mark = styled(theme::glyph(theme::WAIT), Role::Attn);
        let what = "this work looks like a card of the team";
        let mut lines = row(
            g,
            Some(mark),
            "card",
            vec![styled(what, Role::Attn)],
            vec![],
        );
        let title = match ask.number() {
            Some(n) => format!("#{} {}", visible(n), visible(&ask.title)),
            None => visible(&ask.title),
        };
        lines.extend(quoted(g, None, "", &title, false));
        if let Some(reason) = &ask.reason {
            let reason = visible(reason).replace(theme::GUTTER.0, "|");
            lines.extend(row(
                g,
                None,
                "because",
                vec![styled(reason, Role::Ink)],
                vec![],
            ));
        }
        lines.push(Line::default());
        let mut keys = vec![pad(MARGIN)];
        for (i, (k, word)) in [
            ("enter", "yes, link it"),
            ("ctrl+n", "no card"),
            ("esc", "later"),
        ]
        .into_iter()
        .enumerate()
        {
            let w = k.len() + 1 + word.len();
            if i > 0 && chrome::width(&keys) + 3 + w > g.w.saturating_sub(MARGIN) {
                lines.push(Line::from(std::mem::replace(&mut keys, vec![pad(MARGIN)])));
            } else if i > 0 {
                keys.push(pad(3));
            }
            keys.push(styled(k, Role::Strong));
            keys.push(styled(format!(" {word}"), Role::Ink));
        }
        lines.push(Line::from(keys));
        Some(lines)
    }

    /// The composer has the keys: no ask (TD3: one that waits while the person types leaves
    /// them here), place or palette takes them (the palette's selected row holds the lit cell
    /// while it is drawn, TD4).
    pub(crate) fn composer_lit(&self) -> bool {
        !self.ask_has_keys()
            && self.picker.is_none()
            && self.resume.is_none()
            && self.trust_screen.is_none()
            && self.help.is_none()
            && self.web_log.is_none()
            && self.rewind.picker.is_none()
            && !self.slash_drawn
            && !self.attach.drawn
            // TD6: a place hides the composer, except under an ask (the chat is drawn then)
            && (self.team_place.is_none() || self.front_request().is_some())
            && (self.map.is_none() || self.front_request().is_some())
    }

    /// The composer is on the screen: no place is over it, and an ask's feedback is not typed.
    pub(crate) fn composer_shown(&self) -> bool {
        let place = self.picker.is_some()
            || self.resume.is_some()
            || self.help.is_some()
            || self.web_log.is_some()
            || self.rewind.picker.is_some()
            || self.team_place.is_some();
        self.feedback.is_none() && (!place || self.front_request().is_some())
    }

    /// The map has the screen and the keys: it is open and no ask waits.
    pub(crate) fn map_shown(&self) -> bool {
        self.map.is_some() && self.front_request().is_none()
    }

    /// For a screen reader: what the empty composer says, whole at every width.
    fn spoken_hint(&self, g: Grid) -> Vec<String> {
        let text = if let Some(request) = self.front_request() {
            self.spoken_keys(request, self.dialog_end_shown())
        } else if self.replacing() {
            "Enter replaces it. Escape keeps the old one.".to_owned()
        } else if self.busy {
            "Working. Escape stops it.".to_owned()
        } else if self.card_ask.is_some() {
            CARD_HINT.to_owned()
        } else if let Some(hint) = self.rewind_hint(g) {
            hint.replace('·', theme::glyph(theme::SEP))
        } else {
            "Ready. Type a message and press Enter.".to_owned()
        };
        chrome::wrap(&text, g.w.saturating_sub(MARGIN).max(1))
    }

    /// The composer without a box (§2, §4.2): the lit cell in column 0 when it has the keys,
    /// the text at the margin. Empty with the keys, it shows what Enter does (the lit cell is the
    /// only focus mark, so the editor's own cursor is not drawn) and, while a turn runs, the keys
    /// that queue, steer and stop; empty without them, nothing.
    fn render_composer(&mut self, frame: &mut Frame<'_>, area: Rect, g: Grid) {
        let page = (g.w as u16).min(area.width);
        let lit = self.composer_lit();
        if self.input.lines().iter().all(String::is_empty) {
            if !lit {
                // an ask or a picker has the keys: what Enter does is said there
                return;
            }
            if theme::reader() {
                let lines: Vec<Line<'static>> = (self.spoken_hint(g).into_iter().enumerate())
                    .map(|(i, l)| Line::from([lead(i == 0), vec![styled(l, Role::Ink)]].concat()))
                    .collect();
                frame.render_widget(Paragraph::new(lines), area);
                return;
            }
            let busy = self.busy_hint(g);
            let going_back = self.rewind_hint(g);
            let hint = if self.replacing() {
                "enter replaces it · esc keeps the old one"
            } else if self.busy {
                &busy
            } else if self.card_ask.is_some() {
                // §4.22: the question does not take the composer's keys; it says how they split
                CARD_HINT
            } else if let Some(hint) = &going_back {
                hint
            } else {
                crate::app::COMPOSER_HINT
            };
            let mut left = lead(lit);
            // TD7: the hints' separator in the glyph set (ASCII `-`)
            let hint = hint.replace('·', theme::glyph(theme::SEP));
            left.push(styled(chrome::cut(&hint, g.inner()), Role::Quiet));
            frame.render_widget(Paragraph::new(Line::from(left)), area);
            return;
        }
        let margin = (MARGIN as u16).min(area.width);
        frame.render_widget(
            Paragraph::new(Line::from(lead(lit))),
            Rect {
                height: 1,
                width: margin,
                ..area
            },
        );
        let text_area = Rect {
            x: area.x + margin,
            width: page.saturating_sub(2 * margin),
            ..area
        };
        frame.render_widget(&self.input, text_area);
    }

    /// The empty session (§4.2): the project by name, where it stands, what hae knows of it,
    /// and only when something waits, the "Waiting for you" list.
    fn empty_lines(&self, g: Grid) -> Vec<Line<'static>> {
        let at_margin = |text: String, role| Line::from(vec![pad(MARGIN), styled(text, role)]);
        let mut out = Vec::new();
        if let Some(p) = &self.project {
            out.push(at_margin(
                chrome::cut(&visible(&p.name), g.inner()),
                Role::Strong,
            ));
            if !p.facts.is_empty() {
                let dot = format!(" {} ", theme::glyph(theme::SEP));
                out.push(at_margin(
                    chrome::cut(&p.facts.join(&dot), g.inner()),
                    Role::Quiet,
                ));
            }
            if let Some(knows) = &p.knows {
                out.push(Line::default());
                for l in chrome::wrap(knows, g.measure()) {
                    out.push(at_margin(l, Role::Ink));
                }
            }
        }
        let waiting: Vec<String> = (self.trust.iter())
            .filter(|e| e.status == hae_protocol::TrustStatus::Pending)
            .map(|e| {
                format!(
                    "Project code: {}",
                    visible(&e.item.id).replacen('.', " ", 1)
                )
            })
            .collect();
        if !waiting.is_empty() {
            if !out.is_empty() {
                out.push(Line::default());
            }
            out.push(at_margin("Waiting for you".to_owned(), Role::Strong));
            for name in waiting {
                let mut spans = vec![
                    pad(MARGIN),
                    styled(theme::glyph(theme::WAIT), Role::Attn),
                    pad(2),
                ];
                if g.narrow {
                    spans.push(styled(chrome::cut(&name, g.inner() - 3), Role::Ink));
                } else {
                    spans.push(styled(pad_to(&chrome::cut(&name, 28), 30), Role::Ink));
                    spans.push(styled("not run yet, /trust", Role::Quiet));
                }
                out.push(Line::from(spans));
            }
        }
        if let Some(example) = &self.example {
            if !out.is_empty() {
                out.push(Line::default());
            }
            for l in chrome::wrap(example, g.measure()) {
                out.push(at_margin(l, Role::Quiet));
            }
        }
        out
    }

    fn todo_lines(&self) -> Vec<Line<'static>> {
        let open = |s: TodoStatus| matches!(s, TodoStatus::Pending | TodoStatus::InProgress);
        if !self.todos.iter().any(|t| open(t.status)) {
            return Vec::new();
        }
        let done = self.todos.iter().filter(|t| !open(t.status)).count();
        let mut lines = vec![Line::styled(
            format!(" Todos {done}/{}", self.todos.len()),
            theme::accent(),
        )];
        for todo in self.todos.iter().take(MAX_TODOS) {
            let (mark, style) = match todo.status {
                TodoStatus::Pending => ("[ ]", Style::new()),
                TodoStatus::InProgress => (
                    if theme::look().ascii { "[*]" } else { "[•]" },
                    theme::warning(),
                ),
                TodoStatus::Completed => ("[x]", theme::dim().add_modifier(Modifier::CROSSED_OUT)),
                TodoStatus::Cancelled => ("[-]", theme::dim().add_modifier(Modifier::CROSSED_OUT)),
            };
            lines.push(Line::styled(format!(" {mark} {}", todo.content), style));
        }
        if self.todos.len() > MAX_TODOS {
            lines.push(Line::styled(
                format!(
                    "     {} {} more",
                    theme::glyph(theme::RUN),
                    self.todos.len() - MAX_TODOS
                ),
                theme::dim(),
            ));
        }
        lines
    }

    /// The chat's model as a person reads it.
    pub(crate) fn model_shown(&self) -> &str {
        (self.models.iter())
            .find(|m| m.answers_to(&self.model))
            .and_then(|m| m.name.as_deref())
            .unwrap_or(model_label(&self.model))
    }

    /// The status line (§4.11): left the mode word, the running turn with its seconds, the
    /// agent when it is not the default, the model, the thinking level, the context above 60 %;
    /// right what waits, a note that needs a look, the last verdict and `hae`. Segments leave by
    /// priority as the width shrinks; the mode word, what waits and `hae` stay.
    pub(crate) fn status_line(&self, g: Grid) -> Line<'static> {
        let word = mode_word(self.mode);
        let mode = match self.mode {
            PermissionMode::Manual | PermissionMode::AcceptEdits => styled(word, Role::Ink),
            PermissionMode::Auto => styled(word, Role::Attn),
            PermissionMode::Plan => styled(word, Role::Strong),
            // the word carries the state, not only the colour (§C2)
            PermissionMode::Yolo => styled(format!(" {word} "), Role::Alarm),
        };
        let mut left: Vec<Segment> = vec![(0, vec![mode])];
        if let Some(words) = self.isolation_off {
            // SB1 `[SA15]`: stays at every width, as the mode word does.
            left.push((0, vec![styled(words, Role::Alarm)]));
        }
        // for a screen reader the last line says that it works, and what runs has its own line
        if self.busy && !theme::reader() {
            let answering = self
                .entries
                .last()
                .is_some_and(|e| matches!(e.block, Block::Assistant(_)));
            let word = if answering { "answering" } else { "working" };
            let secs = self.busy_secs().unwrap_or(0);
            // TD2: a running command in its own words (`cargo test 12s`)
            let what = self
                .running_words()
                .unwrap_or_else(|| format!("{word} {secs}s"));
            left.push((1, vec![styled(what, Role::Ink)]));
        }
        let name = self.project.as_ref().map_or("", |p| p.name.as_str());
        if let Some(words) = (self.reading.as_ref()).and_then(|r| AppState::reading_words(name, r))
        {
            // Leaves after the thinking level and before the model (§5.3's narrow widths).
            left.push((4, vec![styled(words, Role::Quiet)]));
        }
        if self.agent_shown() {
            left.push((3, vec![styled(visible(&self.agent), Role::Ink)]));
        }
        let model = self.model_shown();
        if !model.is_empty() {
            left.push((3, vec![styled(visible(model), Role::Quiet)]));
        }
        let no_reasoning = (self.models.iter()).any(|m| m.answers_to(&self.model) && !m.reasoning);
        let level = match level_word((self.thinking, self.reasoning_budget)) {
            _ if no_reasoning => "no thinking",
            "off" => "thinking off",
            word => word,
        };
        left.push((4, vec![styled(level, Role::Quiet)]));
        if let Some((usage, window)) = &self.usage {
            let used = if usage.total_tokens > 0 {
                usage.total_tokens
            } else {
                usage.prompt_tokens + usage.completion_tokens
            };
            if *window > 0 && used * 10 > window * 6 {
                let text = format!("{} of {}", tokens(used), tokens(*window));
                left.push((2, vec![styled(text, Role::Attn)]));
            }
        }
        let mut right: Vec<Segment> = Vec::new();
        let waits = self.asks_waiting() + self.trust_pending() + self.rewind_waits();
        if waits > 0 {
            right.push((0, vec![styled(format!("{waits} waits"), Role::Attn)]));
        }
        if let Some(retry) = &self.retry {
            let secs = (retry.until)
                .saturating_duration_since(Instant::now())
                .as_millis()
                .div_ceil(1000);
            let text = if theme::reader() {
                format!("retry {}", retry.attempt)
            } else {
                format!("retry {} in {secs}s", retry.attempt)
            };
            right.push((1, vec![styled(text, Role::Attn)]));
        }
        if self.one_at_a_time {
            right.push((1, vec![styled("subagents one at a time", Role::Attn)]));
        }
        let failed: Vec<&String> = (self.mcp.iter())
            .filter(|(_, s)| matches!(s, McpStatus::Failed { .. } | McpStatus::NeedsAuth { .. }))
            .map(|(name, _)| name)
            .collect();
        match failed.as_slice() {
            [] => {}
            [one] => right.push((
                1,
                vec![styled(format!("mcp {} failed", visible(one)), Role::Fail)],
            )),
            many => right.push((
                1,
                vec![styled(format!("mcp {} failed", many.len()), Role::Fail)],
            )),
        }
        // the turn's own line said it; only what that line leaves out is news
        let news = |v: &&hae_protocol::Verdict| {
            !theme::reader() || !v.flags.is_empty() || !v.gaps.is_empty()
        };
        if let Some(v) = self.verdict.as_ref().filter(news) {
            right.push((2, verdict_segment(v)));
        }
        if let Some(card) = &self.linked_card {
            // §4.11: the card leaves with thinking and the model, before the verdict
            right.push((3, vec![styled(card.clone(), Role::Quiet)]));
        }
        if theme::reader() {
            // one list of words, nothing at the right edge
            left.extend(right);
            return chrome::status(g, left, Vec::new());
        }
        right.push((0, vec![styled("hae", Role::Quiet)]));
        chrome::status(g, left, right)
    }
}

impl AppState {
    /// What the knowledge build is reading, in words (V0.3.1 §5.3): `reading <name> 41%` while
    /// files are read, then `reading <name> · history`, `· memory`, `· sessions 12 of 38` (the word
    /// alone when the count is not known); `None` when `done` or `off`. A number only where both
    /// of its parts were counted. `name` is the project's (shown through `visible`; `""`: none).
    pub fn reading_words(name: &str, reading: &hae_protocol::wire::Reading) -> Option<String> {
        use hae_protocol::wire::ReadingPhase as P;
        let head = match name {
            "" => "reading".to_owned(),
            name => format!("reading {}", visible(name)),
        };
        let sep = theme::glyph(theme::SEP);
        // a count that runs is motion to a screen reader
        let total = if theme::reader() { 0 } else { reading.total };
        let counted = |word: &str| match total {
            0 => format!("{head} {sep} {word}"),
            total => format!("{head} {sep} {word} {} of {total}", reading.done.min(total)),
        };
        match reading.phase {
            P::Off | P::Done => None,
            P::Files => Some(match total {
                0 => head,
                total => format!("{head} {}%", reading.done.min(total) * 100 / total),
            }),
            P::History => Some(counted("history")),
            P::Memory => Some(counted("memory")),
            P::Sessions => Some(counted("sessions")),
        }
    }
}

/// A model id without its first segment, the vendor or provider (`nvidia/nemotron-3-x` →
/// `nemotron-3-x`, `moonshotai/kimi-k3` → `kimi-k3`, `openrouter/openai/gpt-x` → `openai/gpt-x`);
/// an id with no `/` (or nothing after it) is shown whole. Same rule for every vendor (PV4).
pub(crate) fn model_label(id: &str) -> &str {
    id.split_once('/')
        .map(|(_, rest)| rest)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(id)
}

pub(crate) fn exit_word(exit: ExitStatus) -> String {
    match exit {
        ExitStatus::Code(n) => n.to_string(),
        ExitStatus::Signal(n) => format!("signal {n}"),
        ExitStatus::Timeout => "timeout".to_owned(),
        ExitStatus::ToolError => "error".to_owned(),
        ExitStatus::Unknown => "unknown".to_owned(),
        ExitStatus::NotApplicable => "-".to_owned(),
    }
}

/// The verdict in the status line (§4.11): its mark and word in its role, then each flag as a
/// word in attention and `?` when the verdict has gaps; `ctrl+g` shows the evidence.
fn verdict_segment(v: &hae_protocol::Verdict) -> Vec<Span<'static>> {
    let (mark, word, role) = match v.evidence {
        Evidence::Verified => (Some(theme::OK), "verified", Role::Ok),
        Evidence::Checked => (Some(theme::OK), "checked", Role::Ok),
        Evidence::Unchecked => (Some(theme::HOLLOW), "unchecked", Role::Attn),
        Evidence::Failing => (Some(theme::FAIL), "failing", Role::Fail),
        Evidence::NoChange => (None, "no change", Role::Quiet),
    };
    let mut spans = Vec::new();
    if let Some(mark) = mark.filter(|_| !theme::reader()) {
        spans.push(styled(format!("{} ", theme::glyph(mark)), role));
    }
    spans.push(styled(word, role));
    for flag in &v.flags {
        let word = match flag {
            Flag::ProtectedWritten => "protected",
            Flag::DeliverableMissing => "deliverable missing",
            Flag::VcsRestore => "vcs restore",
            Flag::LspErrorsUnresolved => "lsp errors",
            Flag::OutsideEffect => "outside effect",
        };
        spans.push(styled(
            format!(" {} {word}", theme::glyph(theme::SEP)),
            Role::Attn,
        ));
    }
    if !v.gaps.is_empty() {
        let gaps = if theme::reader() { " with gaps" } else { " ?" };
        spans.push(styled(gaps, Role::Attn));
    }
    spans
}

pub(crate) fn tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..100_000 => format!("{:.1}k", n as f64 / 1000.0),
        _ => format!("{}k", n / 1000),
    }
}

/// One diff line with nothing hidden but its layout kept (the web UI's `visibleLines`, T45-013): the `+`/`-`/` `
/// column and the indentation as they are, the rest through [`visible`] between tabs.
pub(crate) fn diff_visible(line: &str) -> String {
    hae_protocol::text::visible_diff_line(line)
}

/// What a trust ask approves, from its metadata (T28-003): the kind and item (`hook <id>
/// (<event>)`, `MCP server <name>`, `LSP server <id>`, `command /<name>`), the file and plugin
/// that define it, and the variables it reads. `None` for other asks.
fn trust_summary(request: &PermissionRequest) -> Option<String> {
    let meta = &request.metadata;
    let text = |key: &str| meta.get(key).and_then(|v| v.as_str());
    let mut summary = match (request.permission.as_str(), text("kind")) {
        (hae_protocol::keys::MCP_PROJECT_SERVER, _) => {
            format!("MCP server {}", text("server")?)
        }
        (_, Some("hook")) => format!("hook {} ({})", text("id")?, text("event").unwrap_or("?")),
        (_, Some("lsp")) => format!("LSP server {}", text("server")?),
        (_, Some("command")) => format!("command /{}", text("command")?),
        (_, Some("verify")) => "verify.command (the check run at turn end)".to_owned(),
        (_, Some("skill")) => format!("installed skill {}", text("skill")?),
        (_, Some("plugin")) => format!(
            "plugin {}{} (one approval covers everything it adds)",
            text("plugin_name")?,
            text("version").map(|v| format!("@{v}")).unwrap_or_default()
        ),
        (_, Some("edit")) => {
            let items: Vec<&str> = (meta.get("items").and_then(|v| v.as_array()).into_iter())
                .flatten()
                .filter_map(|v| v.as_str())
                .collect();
            format!(
                "edit of {}: this file is run by the approved {}",
                text("file")?,
                items.join(", ")
            )
        }
        _ => return None,
    };
    if let Some(source) = text("source") {
        summary.push_str(&format!(" from {source}"));
    }
    if let Some(plugin) = text("plugin") {
        summary.push_str(&format!(" (plugin {plugin})"));
    }
    let vars: Vec<&str> = (meta.get("env_vars").and_then(|v| v.as_array()).into_iter())
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    if !vars.is_empty() {
        summary.push_str(&format!("; reads env {}", vars.join(", ")));
    }
    Some(visible(&summary))
}

/// Everything a trust ask approves (T30-001), one line each and escaped (T30-003): the summary,
/// then what runs or is contacted: the argv, a hook's tool matcher, `cwd`, URL, header names,
/// each variable set (`env NAME=value`), LSP `extensions` and `initialization` as JSON, the
/// project files the command names with their hash, and the file whose change asked again. The
/// shell text of a hook or command is the request's patterns. `None` for other asks; `hae run`
/// prints the same lines.
pub fn trust_lines(request: &PermissionRequest) -> Option<Vec<String>> {
    let mut lines = vec![trust_summary(request)?];
    let meta = &request.metadata;
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(items) if items.iter().all(|i| i.is_string()) => items
            .iter()
            .filter_map(|i| i.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    };
    if let Some(argv) = meta.get("command").and_then(|c| c.as_array()) {
        let argv: Vec<String> = argv.iter().filter_map(|a| a.as_str()).map(quote).collect();
        lines.push(format!("command: {}", argv.join(" ")));
    }
    for (key, label) in [
        ("tools", "for tools"),
        ("cwd", "cwd"),
        ("url", "url"),
        ("headers", "header names"),
    ] {
        if let Some(v) = meta.get(key).filter(|v| !v.is_null()) {
            lines.push(format!("{label}: {}", text(v)));
        }
    }
    for key in ["environment", "env"] {
        for (name, value) in meta
            .get(key)
            .and_then(|e| e.as_object())
            .into_iter()
            .flatten()
        {
            lines.push(format!("env {name}={}", text(value)));
        }
    }
    for key in ["extensions", "initialization"] {
        if let Some(v) = meta.get(key).filter(|v| !v.is_null()) {
            lines.push(format!("{key}: {v}"));
        }
    }
    for (path, hash) in meta
        .get("files")
        .and_then(|f| f.as_object())
        .into_iter()
        .flatten()
    {
        // A hash, or why the file (or, for the empty path, the command) was not checked.
        let value = text(hash);
        lines.push(match path.as_str() {
            "" => format!("files not checked: {value}"),
            _ if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) => {
                format!(
                    "file {path} (sha256 {}{})",
                    &value[..12],
                    theme::glyph(theme::ELLIPSIS)
                )
            }
            _ => format!("file {path}: {value}"),
        });
    }
    // An installed skill (TR4 §4.7): its trust level, licence and every file it holds.
    for (key, label) in [("trust_level", "trust level"), ("license", "licence")] {
        if let Some(v) = meta
            .get(key)
            .and_then(|v| v.as_str())
            .filter(|v| !v.is_empty())
        {
            lines.push(format!("{label}: {v}"));
        }
    }
    // SK6: the scanner's findings on an installed skill, before its files and the decision row.
    for finding in meta
        .get("skill_findings")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str())
    {
        lines.push(finding.to_owned());
    }
    for item in meta
        .get("plugin_items")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str())
    {
        lines.push(format!("adds {item}"));
    }
    for file in meta
        .get("skill_files")
        .and_then(|f| f.as_array())
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str())
    {
        lines.push(format!("file {file}"));
    }
    if let Some(path) = meta.get("changed").and_then(|v| v.as_str()) {
        lines.push(format!("asked again: {path} changed since it was approved"));
    }
    Some(lines.iter().map(|l| visible(l)).collect())
}

/// One argv word as a shell would need it: bare when plain, else single-quoted.
fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./=:,+@%-".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_protocol::text::default_ignorable;
    use serde_json::json;

    fn request(permission: &str, metadata: serde_json::Value) -> PermissionRequest {
        PermissionRequest {
            id: "p".into(),
            session_id: "s".into(),
            tool_call_id: None,
            permission: permission.into(),
            patterns: vec!["x".into()],
            always: Vec::new(),
            metadata,
            child: None,
        }
    }

    /// T30-003: nothing in project text can draw lines, hide characters or pad text away.
    #[test]
    fn diff_lines_keep_layout_and_show_hidden_characters() {
        assert_eq!(diff_visible("+    let x = 1;"), "+    let x = 1;");
        assert_eq!(diff_visible("-\tif a {\r"), "-\tif a {");
        assert_eq!(
            diff_visible("+ key\u{E0041}\u{200B}"),
            "+ key\\u{e0041}\\u{200b}"
        );
        assert_eq!(diff_visible(""), "");
    }

    #[test]
    fn visible_escapes_what_would_hide_text() {
        assert_eq!(visible("cargo fmt"), "cargo fmt");
        assert_eq!(visible("a  b"), "a  b");
        assert_eq!(visible(&format!("a{}b", " ".repeat(4000))), "a␠×4000b");
        assert_eq!(visible("a\n\nb\tc"), "a\\n\\nb\\tc");
        assert_eq!(visible(&"\n".repeat(60)), "\\n×60");
        assert_eq!(visible("x\u{1b}[2K\u{202e}y"), "x\\u{1b}[2K\\u{202e}y");
    }

    /// T31-003: no format or default-ignorable character, and no blank but the space, is shown as
    /// itself; ordinary text from any script is.
    #[test]
    fn visible_escapes_every_format_and_ignorable_character() {
        use unicode_general_category::{GeneralCategory as G, get_general_category};
        for c in (0..=0x10ffff).filter_map(char::from_u32) {
            // T32-005: drawn blank, from the code charts (see `BLANK_GLYPHS`), listed here as such.
            let blank = [
                '\u{2800}',
                '\u{16fe4}',
                '\u{1d159}',
                '\u{3164}',
                '\u{ffa0}',
                '\u{115f}',
            ];
            let hidden = default_ignorable(c)
                || blank.contains(&c)
                || matches!(
                    get_general_category(c),
                    G::Format
                        | G::Control
                        | G::SpaceSeparator
                        | G::LineSeparator
                        | G::ParagraphSeparator
                        | G::PrivateUse
                        | G::Unassigned
                );
            if hidden && c != ' ' {
                assert!(
                    !visible(&format!("a{c}b")).contains(c),
                    "U+{:04X}",
                    c as u32
                );
            }
        }
        assert_eq!(visible("sh fmt.sh\u{e0001}"), "sh fmt.sh\\u{e0001}");
        assert_eq!(
            visible("cargo fmt -- é ü ñ 日本 ①"),
            "cargo fmt -- é ü ñ 日本 ①"
        );
        assert_eq!(visible("e\u{301}"), "e\u{301}");
    }

    /// T30-001: every field that decides what runs or where data goes is listed.
    #[test]
    fn trust_lines_show_what_runs() {
        let lines = trust_lines(&request(
            "mcp_project_server",
            json!({"server": "fs", "command": ["sh", "-c", "echo 'hi' x"], "cwd": "/w",
                   "environment": {"A": "1"}, "source": "hae.jsonc"}),
        ))
        .unwrap();
        assert_eq!(
            lines,
            [
                "MCP server fs from hae.jsonc",
                "command: sh -c 'echo '\\''hi'\\'' x'",
                "cwd: /w",
                "env A=1",
            ]
        );
        let lines = trust_lines(&request(
            "project_code",
            json!({"kind": "hook", "id": "h", "event": "pre_tool", "tools": ["bash", "edit"],
                   "command": "x"}),
        ))
        .unwrap();
        assert_eq!(lines, ["hook h (pre_tool)", "for tools: bash, edit"]);
    }

    /// SK6: an installed skill's scan findings are shown escaped, before its files.
    #[test]
    fn trust_lines_show_skill_findings_before_files() {
        let lines = trust_lines(&request(
            "project_code",
            json!({"kind": "skill", "skill": "quotes", "trust_level": "community",
                   "skill_findings": ["scan: dangerous (a help, not a proof)",
                                      "dangerous  SKILL.md:5  x\u{1b}[2K\u{202e}y"],
                   "skill_files": ["SKILL.md 10 bytes"]}),
        ))
        .unwrap();
        assert_eq!(
            lines,
            [
                "installed skill quotes",
                "trust level: community",
                "scan: dangerous (a help, not a proof)",
                "dangerous  SKILL.md:5  x\\u{1b}[2K\\u{202e}y",
                "file SKILL.md 10 bytes",
            ]
        );
    }

    /// T28-003: every trust ask kind names its item, file, plugin and variables.
    #[test]
    fn trust_summary_names_the_item() {
        let cases = [
            (
                request(
                    "project_code",
                    json!({"kind": "hook", "id": "clippy", "event": "post_tool",
                    "source": "p/plugin.jsonc", "plugin": "lint", "env_vars": ["A", "B"]}),
                ),
                "hook clippy (post_tool) from p/plugin.jsonc (plugin lint); reads env A, B",
            ),
            (
                request(
                    "mcp_project_server",
                    json!({"server": "fs", "source": "hae.jsonc", "env_vars": null}),
                ),
                "MCP server fs from hae.jsonc",
            ),
            (
                request("project_code", json!({"kind": "lsp", "server": "gopls"})),
                "LSP server gopls",
            ),
            (
                request(
                    "project_code",
                    json!({"kind": "command", "command": "deploy"}),
                ),
                "command /deploy",
            ),
            (
                request(
                    "project_code",
                    json!({"kind": "verify", "command": "make test", "source": "hae.jsonc"}),
                ),
                "verify.command (the check run at turn end) from hae.jsonc",
            ),
        ];
        for (req, want) in cases {
            assert_eq!(trust_summary(&req).as_deref(), Some(want));
        }
        assert_eq!(trust_summary(&request("bash", json!({}))), None);
    }
}
