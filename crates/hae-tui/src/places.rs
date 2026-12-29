//! The places of TD4 (docs/design/TUI-DESIGN.md §4.13-4.16, §4.23): the command palette on the
//! composer, the keys (`?` on an empty composer, `/help` alone), `/model`, `/resume` and
//! `/web log`, each a place drawn by `chrome::place` (title, body, the key row, the status line).
//! `/trust` is a place too; its rules live in `trust.rs`. Notes: docs/design/notes/TD4.md.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hae_protocol::Op;
use ratatui::layout::Rect;
use ratatui::text::Line;
use serde_json::Value;

use crate::AppState;
use crate::app::{ModelChoice, level_word, levels, shown};
use crate::chrome::{
    self, Grid, L, MARGIN, cut, lead, lr, pad, pad_to, place, styled, title, width,
};
use crate::keymap::Action;
use crate::render::{model_label, tokens, visible};
use crate::theme::{self, Role};

/// The arrows in a key row, as the mock writes them (ASCII: words).
pub(crate) const UP_DOWN: theme::Glyph = theme::Glyph("↑↓", "up/down");
pub(crate) const LEFT_RIGHT: theme::Glyph = theme::Glyph("←→", "left/right");

/// The keys place (§4.13): typing filters the keys and the commands.
#[derive(Debug, Default)]
pub(crate) struct Help {
    pub(crate) filter: String,
}

/// The web log place (§4.23): the requests of a `/web log` reply, one selected; Enter shows it
/// whole.
#[derive(Debug)]
pub(crate) struct WebLog {
    /// The reply's `data.entries`, every string already through `visible()` by the engine.
    pub(crate) rows: Vec<Value>,
    pub(crate) selected: usize,
    pub(crate) open: bool,
}

impl WebLog {
    /// The place for a `/web log` reply's `data`; `None` without entries (the notice says so).
    pub(crate) fn from_data(data: &Value) -> Option<Self> {
        let rows = data.get("entries")?.as_array()?.clone();
        (!rows.is_empty()).then(|| Self {
            selected: rows.len() - 1,
            rows,
            open: false,
        })
    }
}

/// A typed character for a filter: printable, no control or alt.
fn typed(key: &KeyEvent) -> Option<char> {
    match key.code {
        KeyCode::Char(c)
            if !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            Some(c)
        }
        _ => None,
    }
}

/// Edit `filter` with `key`: a character is added, Backspace takes the last one off. True when
/// the key was one of those.
pub(crate) fn edit_filter(filter: &mut String, key: &KeyEvent) -> bool {
    if let Some(c) = typed(key) {
        filter.push(c);
        return true;
    }
    if key.code == KeyCode::Backspace {
        filter.pop();
        return true;
    }
    false
}

/// Every word of `filter` is in `text` (case ignored).
pub(crate) fn matches(text: &str, filter: &str) -> bool {
    let text = text.to_lowercase();
    filter
        .to_lowercase()
        .split_whitespace()
        .all(|w| text.contains(w))
}

/// The key row of a place: `left` at the margin (quiet), `right` ranged right. TD7: too long for
/// the width, it breaks between keys onto more rows, so no key is cut away.
pub(crate) fn keys_row(g: Grid, left: &str, right: &str) -> Vec<L> {
    let right = if right.is_empty() {
        Vec::new()
    } else {
        vec![styled(right, Role::Quiet)]
    };
    let mut rows: Vec<L> = (chrome::key_lines(left, g.inner()).into_iter())
        .map(|k| Line::from(vec![pad(MARGIN), styled(k, Role::Quiet)]))
        .collect();
    if let Some(last) = rows.pop() {
        rows.push(lr(last.spans, right, g.w));
    }
    rows
}

/// Prose at the margin, wrapped at the measure.
fn prose(g: Grid, text: &str, role: Role) -> Vec<L> {
    chrome::wrap(text, g.measure().max(1))
        .into_iter()
        .map(|l| Line::from(vec![pad(MARGIN), styled(l, role)]))
        .collect()
}

/// A window of `room` rows that keeps `selected` in view.
pub(crate) fn window(len: usize, selected: usize, room: usize) -> std::ops::Range<usize> {
    let room = room.max(1);
    let top = (selected + 1).saturating_sub(room);
    top..(top + room).min(len)
}

impl AppState {
    /// The place open now, as the frame's lines, `None` for the chat. The trust screen always
    /// wins (an ask under it is not drawn, so it is not live); otherwise an ask over a place
    /// leaves the chat on screen and the place comes back when it is answered.
    pub(crate) fn place_lines(&mut self, area: Rect) -> Option<Vec<L>> {
        let g = Grid::wide(area.width);
        let h = usize::from(area.height);
        if let Some(mut screen) = self.trust_screen.take() {
            self.dialog_view = None;
            let now = (self.clock)();
            screen.needs_auth = crate::app::needs_auth(&self.mcp);
            let name = self.project.as_ref().map(|p| p.name.clone());
            let status = self.status_line(g);
            let lines = screen.lines(area, &self.trust, now, status, name.as_deref());
            self.trust_screen = Some(screen);
            return Some(lines);
        }
        if self.front_request().is_some() {
            return None;
        }
        self.picker_fits(area.width, area.height);
        if self.picker.is_some() {
            return Some(self.model_place(g, h));
        }
        if self.resume.is_some() {
            return Some(self.resume_place(g, h));
        }
        if self.help.is_some() {
            return Some(self.help_place(g, h));
        }
        if self.web_log.is_some() {
            return Some(self.web_log_place(g, h));
        }
        if self.rewind.picker.is_some() {
            return Some(self.rewind_place(area.width, h));
        }
        None
    }

    // ---- the palette (§4.14) ----

    /// The palette's lines on the composer, `None` when it is not drawn: no matching row, an
    /// ask open, or under 16 columns or 4 transcript rows. The selected row holds the lit cell
    /// (the composer gives it up while the palette is drawn); name, what it does, its group at
    /// the right (`project` for a project's command: it never runs on one key). Names and
    /// descriptions are escaped and cut, since a project chose them.
    pub(crate) fn palette_lines(&self, area: Rect) -> Option<Vec<L>> {
        if self.front_request().is_some() || area.width < 16 || area.height < 4 {
            return None;
        }
        let rows = self.slash_rows();
        if rows.is_empty() {
            return None;
        }
        let g = Grid::chat(area.width);
        let selected = self.slash_selected.min(rows.len() - 1);
        let dot = theme::glyph(theme::SEP);
        let keys = keys_row(
            g,
            &format!(
                "{} choose {dot} tab completes {dot} enter runs {dot} esc closes",
                theme::glyph(UP_DOWN)
            ),
            "",
        );
        // the rows, a blank and the key rows; one row of the transcript stays above
        let room = usize::from(area.height)
            .saturating_sub(2 + keys.len())
            .max(1);
        let shown = window(rows.len(), selected, room);
        // SUBAGENTS SA6 (SA7a `task-typed`): `/task` alone in the list shows its arguments and
        // what it does with them
        let task = rows.len() == 1
            && self
                .builtin(&rows[0].name)
                .is_some_and(|d| d.name == "task");
        let name = |c: &crate::CommandInfo| {
            let hint = if task {
                self.builtin(&c.name)
                    .map_or(String::new(), |d| format!(" {}", d.args))
            } else if c.takes_args {
                format!(" {}", theme::glyph(theme::ELLIPSIS))
            } else {
                String::new()
            };
            format!("/{}{hint}", cut(&visible(&c.name), 24))
        };
        let column = (rows[shown.clone()].iter())
            .map(|c| chrome::width(&[styled(name(c), Role::Ink)]))
            .max()
            .unwrap_or(0);
        let mut out = Vec::new();
        for i in shown {
            let c = rows[i];
            let mut left = lead(i == selected);
            // a project's command keeps its mark: the text leaves room for it
            let mark_w = if c.project { 9 } else { 0 };
            let room = g.inner().saturating_sub(mark_w);
            if g.w < 30 {
                left.push(styled(cut(&name(c), room), Role::Strong));
            } else {
                left.push(styled(pad_to(&name(c), column + 2), Role::Strong));
                let rest = room.saturating_sub(column + 2);
                left.push(styled(cut(&visible(&c.description), rest), Role::Ink));
            }
            let group = match self.builtin(&c.name) {
                _ if c.project => "project".to_owned(),
                Some(d) => format!("{:?}", d.group).to_lowercase(),
                None if c.snippet => "snippets".to_owned(),
                None if let Some(server) = self.prompt_server(&c.name) => cut(server, 20),
                None => "yours".to_owned(),
            };
            let right = if g.narrow && !c.project {
                Vec::new()
            } else {
                vec![styled(group, Role::Quiet)]
            };
            out.push(lr(left, right, g.w));
        }
        if task {
            out.push(Line::default());
            for piece in chrome::exact(TASK_NOTE, g.inner()) {
                out.push(Line::from(vec![
                    pad(MARGIN),
                    styled(piece.trim_end().to_owned(), Role::Ink),
                ]));
            }
        }
        out.push(Line::default());
        out.extend(keys);
        Some(out)
    }

    // ---- the keys (§4.13) ----

    /// `?` on an empty composer, or `/help` alone: the keys place.
    pub(crate) fn open_help(&mut self) {
        self.help = Some(Help::default());
        self.dirty = true;
    }

    /// A key for the open keys place; `None` when it is closed. Esc (and ctrl+c) close it,
    /// typing filters, ctrl+d quits.
    pub(crate) fn help_key(
        &mut self,
        key: &KeyEvent,
        action: Option<Action>,
    ) -> Option<Option<Op>> {
        let help = self.help.as_mut()?;
        if action == Some(Action::Exit) {
            return Some(self.shutdown());
        }
        if key.code == KeyCode::Esc || action == Some(Action::InputClear) {
            self.help = None;
        } else {
            edit_filter(&mut help.filter, key);
        }
        Some(None)
    }

    /// The keys, grouped by what a person is doing; each one works where the place says (33
    /// characters at most: what a column has at 60 and at 120 columns, T99-011), and
    /// a key the person unbound in `tui.keybinds` is not listed.
    fn key_rows(&self) -> Vec<(&'static str, String, &'static str)> {
        let k = |a: Action| self.keymap.name(a);
        let mut rows: Vec<(&'static str, Option<String>, &'static str)> = vec![
            ("write", k(Action::Submit), "send; while it works, queue"),
            ("write", k(Action::Newline), "new line"),
            ("write", Some("/".into()), "a command"),
            ("write", Some("@".into()), "a file into the message"),
            // no row for `?`: the composer says it, and the last row must fit 24 lines
            (
                "steer",
                k(Action::Steer),
                "stop, and follow this message now",
            ),
            (
                "steer",
                k(Action::Interrupt),
                "stop the turn; leave a place",
            ),
            (
                "steer",
                k(Action::ModeCycle),
                "mode: manual, edits, auto, plan",
            ),
            ("steer", k(Action::AgentCycle), "next agent"),
            ("steer", k(Action::ThinkingToggle), "thinking on or off"),
            ("steer", k(Action::InputClear), "clear the message, or quit"),
            ("steer", k(Action::Exit), "quit"),
        ];
        let page = match (k(Action::PageUp), k(Action::PageDown)) {
            (Some(up), Some(down)) => Some(format!("{up} {down}")),
            (one, other) => one.or(other),
        };
        rows.extend([
            ("read", page, "scroll"),
            ("read", k(Action::MessagesFirst), "to the first line"),
            ("read", k(Action::MessagesLast), "back to the live end"),
            (
                "read",
                Some("[ ]".into()),
                "previous, next turn (no message)",
            ),
            (
                "read",
                k(Action::DisplayThinking),
                "open, fold the turn or thinking",
            ),
            (
                "decide",
                Some("o a r f".into()),
                "once, always, don't, don't + why",
            ),
            (
                "decide",
                Some("tab".into()),
                "between an ask and the composer",
            ),
        ]);
        if self.builtin("knowledge").is_some() {
            rows.push(("know", Some("/knowledge".into()), "the map of this project"));
        }
        rows.push(("know", k(Action::Evidence), "evidence of the last turn"));
        rows.into_iter()
            .filter_map(|(g, key, what)| Some((g, key?, what)))
            .collect()
    }

    fn help_place(&self, g: Grid, h: usize) -> Vec<L> {
        let filter = self
            .help
            .as_ref()
            .map(|x| x.filter.clone())
            .unwrap_or_default();
        let mut rows: Vec<(String, String, String)> = (self.key_rows().into_iter())
            .filter(|(group, key, what)| matches(&format!("{group} {key} {what}"), &filter))
            .map(|(group, key, what)| (group.to_owned(), key, what.to_owned()))
            .collect();
        if !filter.trim().is_empty() {
            for c in &self.commands {
                let (name, what) = (format!("/{}", visible(&c.name)), visible(&c.description));
                if matches(&format!("{name} {what}"), &filter) {
                    rows.push(("command".to_owned(), name, what));
                }
            }
        }
        let two = g.w >= 110;
        let col = if two { (g.inner() - 2) / 2 } else { g.inner() };
        // the key is never cut: its column is as wide as the widest key
        let gw = if g.narrow { 8 } else { 9 };
        let kw = (rows.iter().map(|(_, k, _)| k.chars().count()).max())
            .unwrap_or(0)
            .clamp(if g.narrow { 9 } else { 12 }, 24)
            + 2;
        let draw = |rows: &[(String, String, String)]| -> Vec<Vec<ratatui::text::Span<'static>>> {
            let mut last = "";
            rows.iter()
                .map(|(group, key, what)| {
                    let label = if group != last { group.as_str() } else { "" };
                    last = group;
                    let key = cut(key, kw - 2);
                    vec![
                        styled(pad_to(label, gw), Role::Quiet),
                        styled(pad_to(&key, kw), Role::Strong),
                        styled(cut(what, col.saturating_sub(gw + kw)), Role::Ink),
                    ]
                })
                .collect()
        };
        let mut body: Vec<L> = Vec::new();
        if rows.is_empty() {
            body.push(Line::from(vec![
                pad(MARGIN),
                styled(
                    cut(&format!("nothing matches {filter}"), g.inner()),
                    Role::Quiet,
                ),
            ]));
        } else if two {
            // write, steer and read on the left; decide, know and the commands on the right
            let split = rows
                .iter()
                .position(|(group, _, _)| !matches!(group.as_str(), "write" | "steer" | "read"))
                .unwrap_or(rows.len());
            let (left, right) = (draw(&rows[..split]), draw(&rows[split..]));
            for i in 0..left.len().max(right.len()) {
                let mut spans = vec![pad(MARGIN)];
                let l = left.get(i).cloned().unwrap_or_default();
                let used = chrome::width(&l);
                spans.extend(l);
                if let Some(r) = right.get(i) {
                    spans.push(pad((col + 2).saturating_sub(used)));
                    spans.extend(r.iter().cloned());
                }
                body.push(Line::from(spans));
            }
        } else {
            for spans in draw(&rows) {
                body.push(Line::from([vec![pad(MARGIN)], spans].concat()));
            }
        }
        let mut row = lead(true);
        if filter.is_empty() {
            row.push(styled(
                cut("type to find a key or a command", g.inner()),
                Role::Quiet,
            ));
        } else {
            row.push(styled(cut(&visible(&filter), g.inner()), Role::Ink));
        }
        let head = title(g, "Keys", vec![styled("esc closes", Role::Quiet)]);
        place(h, head, body, vec![Line::from(row)], self.status_line(g))
    }

    // ---- /model (§4.15) ----

    /// The models the picker shows now: [`Self::picker_rows`], filtered by what was typed.
    pub(crate) fn picker_shown(&self) -> Vec<ModelChoice> {
        let filter = self
            .picker
            .as_ref()
            .map(|p| p.filter.as_str())
            .unwrap_or("");
        (self.picker_rows().into_iter())
            .filter(|m| {
                let name = m.name.as_deref().unwrap_or("");
                matches(&format!("{} {name} {}", m.id, m.provider), filter)
            })
            .collect()
    }

    fn model_place(&self, g: Grid, h: usize) -> Vec<L> {
        let Some(picker) = self.picker.as_ref() else {
            return Vec::new();
        };
        let rows = self.picker_shown();
        let id = |m: &ModelChoice| visible(m.name.as_deref().unwrap_or(model_label(&m.id)));
        let mut body = Vec::new();
        if let Some(pin) = self.pinned.get(&self.agent) {
            let text = format!(
                "agent {} uses {} (its config); your choice applies to agents without a model",
                visible(&self.agent),
                visible(model_label(pin))
            );
            body.extend(prose(g, &text, Role::Attn));
            body.push(Line::default());
        }
        let selected = picker.selected.min(rows.len().saturating_sub(1));
        let name_w = (rows.iter().map(|m| id(m).chars().count()).max())
            .unwrap_or(0)
            .min(28);
        let prov_w = (rows
            .iter()
            .map(|m| visible(&m.provider).chars().count())
            .max())
        .unwrap_or(0)
        .min(20);
        // the rows get what the rest of the place leaves (title, blank, thinking, keys, status)
        let room = h.saturating_sub(body.len() + 9).max(1);
        let mut model_rows = Vec::new();
        for i in window(rows.len(), selected, room) {
            let m = &rows[i];
            let mut left = lead(i == selected);
            if g.narrow {
                left.push(styled(cut(&id(m), g.inner()), Role::Ink));
            } else {
                left.push(styled(pad_to(&cut(&id(m), name_w), name_w + 2), Role::Ink));
                left.push(styled(
                    pad_to(&cut(&visible(&m.provider), prov_w), prov_w + 2),
                    Role::Quiet,
                ));
                if m.context_window > 0 {
                    left.push(styled(tokens(m.context_window), Role::Quiet));
                }
            }
            let mut notes = Vec::new();
            if m.answers_to(&self.model) {
                notes.push("current".to_owned());
            }
            if !m.reasoning {
                notes.push("no thinking".to_owned());
            }
            notes.extend(m.note.as_deref().map(visible));
            let dot = format!(" {} ", theme::glyph(theme::SEP));
            let mut right = if notes.is_empty() {
                Vec::new()
            } else {
                vec![styled(notes.join(&dot), Role::Quiet)]
            };
            // T108-007: "no key" stays on a line too short for all of it; the name is cut last.
            let no_key = "no key";
            if m.note.as_deref().is_some_and(|n| n.starts_with(no_key)) {
                let fits = |left: &[_], right: &[_]| width(left) + width(right) + MARGIN < g.w;
                if !fits(&left, &right) {
                    right = vec![styled(no_key.to_owned(), Role::Quiet)];
                }
                if !fits(&left, &right) {
                    let room = g.inner().saturating_sub(no_key.len() + 2);
                    left = lead(i == selected);
                    left.push(styled(cut(&id(m), room), Role::Ink));
                }
            }
            model_rows.push(lr(left, right, g.w));
        }
        if rows.is_empty() {
            let filter = picker.filter.as_str();
            model_rows.push(Line::from(vec![
                pad(MARGIN),
                styled(
                    cut(&format!("no model matches {}", visible(filter)), g.inner()),
                    Role::Quiet,
                ),
            ]));
        }
        body.extend(model_rows);
        body.push(Line::default());
        let mut thinking = vec![pad(MARGIN), styled(pad_to("thinking", 11), Role::Quiet)];
        match rows.get(selected) {
            Some(row) if !levels(row).is_empty() => {
                let level = level_word(shown(row, picker.level));
                let (l, r) = (
                    theme::glyph(theme::VALUE_LEFT),
                    theme::glyph(theme::VALUE_RIGHT),
                );
                thinking.push(styled(format!("{l} {level} {r}"), Role::Strong));
                if !g.narrow {
                    let all: Vec<&str> = levels(row).into_iter().map(level_word).collect();
                    thinking.push(styled(format!("   {}", all.join(", ")), Role::Quiet));
                }
            }
            Some(_) => thinking.push(styled("not supported by this model", Role::Quiet)),
            None => {}
        }
        body.push(Line::from(thinking));
        let dot = theme::glyph(theme::SEP);
        let typing = if picker.filter.is_empty() {
            "type to filter".to_owned()
        } else {
            format!("filter: {}", visible(&picker.filter))
        };
        let (ud, lr_) = (theme::glyph(UP_DOWN), theme::glyph(LEFT_RIGHT));
        let keys = format!("{ud} model {dot} {lr_} thinking {dot} enter keeps {dot} {typing}");
        let head = title(g, "Model", vec![styled("for this session", Role::Quiet)]);
        place(h, head, body, keys_row(g, &keys, ""), self.status_line(g))
    }

    // ---- /web log (§4.23) ----

    /// A key for the open web log; `None` when it is closed.
    pub(crate) fn web_log_key(
        &mut self,
        key: &KeyEvent,
        action: Option<Action>,
    ) -> Option<Option<Op>> {
        let log = self.web_log.as_mut()?;
        if action == Some(Action::Exit) {
            return Some(self.shutdown());
        }
        let last = log.rows.len().saturating_sub(1);
        match key.code {
            _ if action == Some(Action::InputClear) => self.web_log = None,
            KeyCode::Esc if log.open => log.open = false,
            KeyCode::Esc => self.web_log = None,
            KeyCode::Up if !log.open => log.selected = log.selected.saturating_sub(1),
            KeyCode::Down if !log.open => log.selected = (log.selected + 1).min(last),
            KeyCode::Enter => log.open = !log.open,
            _ => {}
        }
        Some(None)
    }

    fn web_log_place(&self, g: Grid, h: usize) -> Vec<L> {
        let Some(log) = self.web_log.as_ref() else {
            return Vec::new();
        };
        let f = |row: &Value, k: &str| match &row[k] {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            v => v.to_string(),
        };
        let is = |row: &Value, k: &str, words: &[&str]| words.contains(&f(row, k).as_str());
        let refused = ["robots", "refused", "blocked", "signals"];
        let count = |p: &dyn Fn(&Value) -> bool| log.rows.iter().filter(|r| p(r)).count();
        let cached = count(&|r| is(r, "cache", &["fresh"]));
        let no = count(&|r| is(r, "outcome", &refused));
        let dot = format!(" {} ", theme::glyph(theme::SEP));
        let mut facts = vec![format!(
            "{} request{}",
            log.rows.len(),
            if log.rows.len() == 1 { "" } else { "s" }
        )];
        if cached > 0 {
            facts.push(format!("{cached} from cache"));
        }
        if no > 0 {
            facts.push(format!("{no} refused"));
        }
        let mut body = vec![Line::from(vec![
            pad(MARGIN),
            styled(cut(&facts.join(&dot), g.inner()), Role::Quiet),
        ])];
        body.push(Line::default());
        let role = |r: &Value| match f(r, "source") {
            s if s.is_empty() => f(r, "role"),
            s => s,
        };
        let result = |r: &Value| -> (String, Role) {
            let outcome = f(r, "outcome");
            if f(r, "cache") == "fresh" {
                return ("fresh, from cache".into(), Role::Ink);
            }
            if outcome == "robots" {
                return ("refused: robots.txt".into(), Role::Fail);
            }
            let bytes: u64 = f(r, "bytes").parse().unwrap_or(0);
            let size = if bytes >= 1024 {
                format!("{}k", bytes.div_ceil(1024))
            } else {
                format!("{bytes} B")
            };
            match outcome.as_str() {
                "ok" | "not_modified" | "redirected" | "" => (
                    format!("{} {size}", f(r, "status")).trim().to_owned(),
                    Role::Ink,
                ),
                o => (
                    format!("{} {}", f(r, "status"), o.replace('_', " "))
                        .trim()
                        .to_owned(),
                    Role::Fail,
                ),
            }
        };
        if log.open {
            let r = &log.rows[log.selected.min(log.rows.len() - 1)];
            let (res, res_role) = result(r);
            // the address came from a page or the model: quoted, whole
            let url = format!("{}{}", f(r, "host"), f(r, "path"));
            body.extend(chrome::quoted(g, None, "url", &url, true));
            for (label, value, role) in [
                ("result", res, res_role),
                ("time", f(r, "t"), Role::Ink),
                ("role", role(r), Role::Ink),
                ("method", f(r, "method"), Role::Ink),
                ("bytes", f(r, "bytes"), Role::Ink),
                ("took", format!("{} ms", f(r, "ms")), Role::Ink),
                ("cache", f(r, "cache"), Role::Ink),
                ("robots", f(r, "robots"), Role::Ink),
                ("outcome", f(r, "outcome"), Role::Ink),
            ] {
                body.extend(chrome::row(
                    g,
                    None,
                    label,
                    vec![styled(value, role)],
                    Vec::new(),
                ));
            }
        } else {
            let (tw, rw) = (7, 8);
            let res_w = 20.min(g.inner() / 3);
            let host_w = g
                .inner()
                .saturating_sub(tw + if g.narrow { 0 } else { rw } + res_w + 2);
            let head = |a: &str, b: &str, c: &str, d: &str| {
                let mut s = vec![pad(MARGIN), styled(pad_to(a, tw), Role::Quiet)];
                if !g.narrow {
                    s.push(styled(pad_to(b, rw), Role::Quiet));
                }
                s.push(styled(pad_to(c, host_w + 2), Role::Quiet));
                s.push(styled(d.to_owned(), Role::Quiet));
                Line::from(s)
            };
            let where_ = if g.narrow { "host" } else { "host and path" };
            body.push(head("time", "role", where_, "result"));
            // the rows get what the rest leaves (facts, header, the sentence, keys, status)
            let room = h.saturating_sub(13).max(1);
            for i in window(log.rows.len(), log.selected, room) {
                let r = &log.rows[i];
                let t = f(r, "t");
                let time = t.get(11..16).unwrap_or(&t).to_owned();
                let mut s = lead(i == log.selected);
                s.push(styled(pad_to(&time, tw), Role::Quiet));
                if !g.narrow {
                    s.push(styled(pad_to(&cut(&role(r), rw - 2), rw), Role::Quiet));
                }
                let addr = if g.narrow {
                    f(r, "host")
                } else {
                    format!("{}{}", f(r, "host"), f(r, "path"))
                };
                s.push(styled(pad_to(&cut(&addr, host_w), host_w + 2), Role::Ink));
                let (res, res_role) = result(r);
                s.push(styled(cut(&res, res_w), res_role));
                body.push(Line::from(s));
            }
            body.push(Line::default());
            body.extend(prose(
                g,
                "A key or a secret in a URL is shown as <key>.",
                Role::Quiet,
            ));
        }
        let keys = if log.open {
            "enter or esc back to the list".to_owned()
        } else {
            let dot = theme::glyph(theme::SEP);
            let ud = theme::glyph(UP_DOWN);
            format!("{ud} a request {dot} enter shows it whole {dot} esc chat")
        };
        let head = title(
            g,
            "Web log",
            vec![styled("what left this machine", Role::Quiet)],
        );
        place(h, head, body, keys_row(g, &keys, ""), self.status_line(g))
    }
}

/// What `/task` does, under its row when it is the palette's only one (SA7a `task-typed`).
const TASK_NOTE: &str = "Runs in explore, the read-only search subagent, unless you name another \
                         with @. Its report goes to the model, which answers you.";

#[cfg(test)]
mod tests {
    use super::*;
    use hae_config::TuiConfig;
    use hae_protocol::AgentEvent;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use serde_json::json;

    fn state() -> AppState {
        state_with(TuiConfig::default())
    }

    fn state_with(config: TuiConfig) -> AppState {
        let mut s = AppState::new(config);
        s.apply(&AgentEvent::SessionStarted {
            protocol_version: hae_protocol::PROTOCOL_VERSION,
            session_id: "ses_1".into(),
            agent: "build".into(),
            model: "nvidia/nemotron-3-ultra-550b-a55b".into(),
            thinking: true,
            reasoning_budget: None,
        });
        s
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(s: &mut AppState, text: &str) {
        for c in text.chars() {
            assert_eq!(s.handle_key(key(KeyCode::Char(c))), None);
        }
    }

    fn draw(s: &mut AppState, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| s.render(f)).unwrap();
        t.backend().to_string()
    }

    /// Every frame of a place has exactly one lit cell, in column 0, and its own number of rows.
    fn one_lit(frame: &str, h: u16) {
        assert_eq!(frame.lines().count(), usize::from(h), "{frame}");
        assert_eq!(frame.matches('▌').count(), 1, "{frame}");
        assert_eq!(
            frame.lines().filter(|l| l.starts_with("\"▌")).count(),
            1,
            "{frame}"
        );
    }

    fn web_reply(s: &mut AppState) {
        let row = |t: &str,
                   source: &str,
                   host: &str,
                   path: &str,
                   status: Value,
                   bytes: u64,
                   cache: &str,
                   outcome: &str| {
            json!({"t": t, "session": "ses_1", "call": null, "role": "fetch", "source": source,
                   "method": "GET", "host": host, "path": path, "status": status, "bytes": bytes,
                   "ms": 120, "cache": cache, "robots": "allow", "outcome": outcome})
        };
        s.apply(&AgentEvent::CommandReply {
            name: "web".into(),
            text: "last 4 of 4 requests".into(),
            is_error: false,
            data: json!({"entries": [
                row("2026-12-20T14:02:11Z", "search", "html.duckduckgo.com", "/html?q=retry",
                    json!(200), 41_000, "miss", "ok"),
                row("2026-12-20T14:02:12Z", "", "www.rfc-editor.org", "/rfc/rfc9110#section-10.2.3",
                    json!(200), 88_000, "miss", "ok"),
                row("2026-12-20T14:09:40Z", "", "www.rfc-editor.org", "/rfc/rfc9110#section-10.2.3",
                    json!(200), 88_000, "fresh", "ok"),
                row("2026-12-20T14:10:02Z", "", "status.example.com", "/private/queue?token=<key>",
                    Value::Null, 0, "bypass", "robots"),
            ]}),
            format: Default::default(),
        });
    }

    /// §4.13: `?` on an empty composer opens the keys; in a message it is a `?`. Typing filters
    /// the keys and finds commands; Esc closes; `/help` alone opens it too.
    #[test]
    fn keys_place_opens_filters_and_closes() {
        // The snapshots show macOS's first keys on every system (the default differs per OS: keymap.rs).
        let mut config = TuiConfig::default();
        for (action, keys) in [
            ("messages_first", "alt+pageup,ctrl+home"),
            ("messages_last", "alt+pagedown,ctrl+end"),
        ] {
            config.keybinds.insert(action.into(), keys.into());
        }
        let mut s = state_with(config);
        typed(&mut s, "why?");
        assert!(s.help.is_none());
        assert_eq!(s.input.lines(), ["why?"]);
        s.input = Default::default();
        typed(&mut s, "?");
        assert!(s.help.is_some() && s.input.is_empty());
        for (w, h) in [(80, 24), (120, 40), (40, 24)] {
            let frame = draw(&mut s, w, h);
            one_lit(&frame, h);
            insta::assert_snapshot!(format!("keys_place_{w}x{h}"), frame);
        }
        let frame = draw(&mut s, 80, 24);
        for k in [
            "enter",
            "shift+enter",
            "shift+tab",
            "ctrl+g",
            "o a r f",
            "esc closes",
        ] {
            assert!(frame.contains(k), "{k}: {frame}");
        }
        typed(&mut s, "think");
        let frame = draw(&mut s, 80, 24);
        assert!(frame.contains("open, fold the turn or thinking"), "{frame}");
        assert!(frame.contains("thinking on or off"), "{frame}");
        assert!(!frame.contains("new line"), "{frame}");
        assert!(frame.contains("▌ think"), "{frame}");
        assert!(
            frame.contains("/thinking"),
            "a command is found too: {frame}"
        );
        s.handle_key(key(KeyCode::Backspace));
        assert_eq!(s.help.as_ref().unwrap().filter, "thin");
        assert_eq!(s.handle_key(key(KeyCode::Esc)), None);
        assert!(s.help.is_none());
        assert!(
            draw(&mut s, 80, 24).contains("▌ Ask · / commands · @ files or subagents · ? keys")
        );
        s.set_builtins(vec![hae_protocol::commands::CommandDef {
            name: "help",
            ..hae_protocol::commands::CommandDef::DEFAULT
        }]);
        typed(&mut s, "/help");
        assert_eq!(s.handle_key(key(KeyCode::Enter)), None);
        assert!(s.help.is_some());
        // ctrl+c closes it and does not quit; ctrl+d quits
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        assert_eq!(s.handle_key(ctrl('c')), None);
        assert!(s.help.is_none() && !s.should_quit());
        s.open_help();
        assert_eq!(s.handle_key(ctrl('d')), Some(Op::Shutdown));
    }

    /// A key unbound in `tui.keybinds` is not listed, a rebound one is listed by its new key.
    #[test]
    fn keys_place_names_the_configured_keys() {
        let mut config = TuiConfig::default();
        config.keybinds.insert("evidence".into(), "none".into());
        config
            .keybinds
            .insert("thinking_toggle".into(), "f4".into());
        let mut s = AppState::new(config);
        s.open_help();
        let frame = draw(&mut s, 80, 24);
        assert!(!frame.contains("evidence of the last turn"), "{frame}");
        assert!(frame.contains("f4"), "{frame}");
        assert!(!frame.contains("ctrl+t"), "{frame}");
    }

    /// §4.23: a `/web log` reply opens the place; rows newest last, the last one selected; a
    /// key in a URL stays `<key>`; Enter shows one request whole, Esc back, Esc to the chat.
    #[test]
    fn web_log_place() {
        let mut s = state();
        web_reply(&mut s);
        assert!(s.web_log.is_some());
        for (w, h) in [(80, 24), (40, 24), (120, 40)] {
            let frame = draw(&mut s, w, h);
            one_lit(&frame, h);
            insta::assert_snapshot!(format!("web_log_{w}x{h}"), frame);
        }
        let frame = draw(&mut s, 80, 24);
        for words in [
            "4 requests · 1 from cache · 1 refused",
            "fresh, from cache",
            "refused: robots.txt",
            "200 41k",
            "14:02",
        ] {
            assert!(frame.contains(words), "{words}: {frame}");
        }
        s.handle_key(key(KeyCode::Up));
        s.handle_key(key(KeyCode::Up));
        s.handle_key(key(KeyCode::Enter));
        let frame = draw(&mut s, 40, 24);
        // whole, behind the gutter, wrapped with every character kept
        assert!(
            frame.contains("┃ www.rfc-editor.org/rfc/rfc9110"),
            "{frame}"
        );
        assert!(frame.contains("┃ #section-10.2.3"), "{frame}");
        s.handle_key(key(KeyCode::Esc));
        assert!(s.web_log.as_ref().is_some_and(|l| !l.open));
        s.handle_key(key(KeyCode::Esc));
        assert!(s.web_log.is_none());
        // an empty log stays a notice
        s.apply(&AgentEvent::CommandReply {
            name: "web".into(),
            text: "no web requests logged".into(),
            is_error: false,
            data: json!({"entries": []}),
            format: Default::default(),
        });
        assert!(s.web_log.is_none());
        assert!(draw(&mut s, 80, 24).contains("no web requests logged"));
    }

    /// §4.15, §4.16: typing filters the models and the sessions; Enter takes the filtered row.
    #[test]
    fn model_and_resume_filter() {
        let mut s = state();
        s.set_models(
            [
                "nvidia/nemotron-3-ultra-550b-a55b",
                "nvidia/nemotron-3.5-bolt-e4b",
            ]
            .into_iter()
            .map(|id| ModelChoice {
                id: id.into(),
                provider: "nvidia".into(),
                context_window: 262_144,
                reasoning: true,
                ..ModelChoice::default()
            })
            .collect(),
        );
        typed(&mut s, "/model");
        s.handle_key(key(KeyCode::Enter));
        assert!(s.picker.is_some());
        typed(&mut s, "bolt");
        let frame = draw(&mut s, 80, 24);
        one_lit(&frame, 24);
        assert!(
            frame.contains("filter: bolt") && !frame.contains("ultra-550b  "),
            "{frame}"
        );
        assert!(matches!(
            s.handle_key(key(KeyCode::Enter)),
            Some(Op::SetModel { model, .. }) if model == "nvidia/nemotron-3.5-bolt-e4b"
        ));
        s.apply(&AgentEvent::CommandReply {
            name: "resume".into(),
            text: String::new(),
            is_error: false,
            data: json!({"sessions": [
                {"id": "ses_b", "title": "parser work", "updated_at": 2},
                {"id": "ses_a", "title": "Retry budget for uploads", "updated_at": 1},
            ]}),
            format: Default::default(),
        });
        typed(&mut s, "budget");
        let frame = draw(&mut s, 80, 24);
        one_lit(&frame, 24);
        assert!(!frame.contains("parser work"), "{frame}");
        assert_eq!(
            s.handle_key(key(KeyCode::Enter)),
            Some(Op::LoadSession { id: "ses_a".into() })
        );
    }

    #[test]
    fn a_filter_takes_every_word_and_ignores_case() {
        assert!(matches("ctrl+o show or hide the thinking", "THINK show"));
        assert!(!matches("ctrl+o show", "think"));
        assert!(matches("anything", "  "));
        let mut f = String::new();
        let k = |c| KeyEvent::new(c, KeyModifiers::NONE);
        assert!(edit_filter(&mut f, &k(KeyCode::Char('a'))));
        assert!(edit_filter(
            &mut f,
            &KeyEvent::new(KeyCode::Char('B'), KeyModifiers::SHIFT)
        ));
        assert!(!edit_filter(
            &mut f,
            &KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)
        ));
        assert_eq!(f, "aB");
        assert!(edit_filter(&mut f, &k(KeyCode::Backspace)));
        assert_eq!(f, "a");
        assert_eq!(window(10, 0, 3), 0..3);
        assert_eq!(window(10, 9, 3), 7..10);
        assert_eq!(window(2, 1, 5), 0..2);
    }
}
