//! The first run with no key (docs/design/TUI-DESIGN.md §4.1, TD1): the product says its name
//! once, and the person chooses how to talk to a model. No engine runs (there is no key), so the
//! screen draws, takes the choice and returns it; `hae` prints what to do next.

use std::io::{self, stdout};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::chrome::{self, Grid, MARGIN, Segment, lead, lr, pad, pad_to, styled};
use crate::theme::{self, Role};

/// The four ways to talk to a model: name, what to do (§4.1).
pub const PROVIDERS: [(&str, &str); 4] = [
    ("NVIDIA", "set NVIDIA_API_KEY, from build.nvidia.com"),
    ("OpenRouter", "set OPENROUTER_API_KEY"),
    ("Anthropic", "set ANTHROPIC_API_KEY"),
    ("A local server", "an OpenAI-compatible URL, no key"),
];

/// The screen's state: the selected row among the shown ones and the typed filter.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct FirstRun {
    pub selected: usize,
    pub filter: String,
}

impl FirstRun {
    /// The rows the filter keeps (a provider's name containing it, any case), as indexes.
    fn shown(&self) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        (0..PROVIDERS.len())
            .filter(|&i| PROVIDERS[i].0.to_lowercase().contains(&f))
            .collect()
    }

    /// One key: `Some(Some(i))` chose provider `i`, `Some(None)` left without a choice, `None`
    /// keeps the screen.
    fn key(&mut self, code: KeyCode, ctrl: bool) -> Option<Option<usize>> {
        let shown = self.shown();
        match code {
            KeyCode::Esc => return Some(None),
            KeyCode::Char('c' | 'd') if ctrl => return Some(None),
            KeyCode::Enter => return shown.get(self.selected).map(|&i| Some(i)),
            KeyCode::Char(c @ '1'..='4') if self.filter.is_empty() => {
                return Some(Some(c as usize - '1' as usize));
            }
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(shown.len().saturating_sub(1)),
            KeyCode::Backspace => {
                self.filter.pop();
                self.selected = 0;
            }
            KeyCode::Char(c) if !ctrl && !c.is_control() => {
                self.filter.push(c);
                self.selected = 0;
            }
            _ => {}
        }
        None
    }

    /// The frame, exactly `h` lines: the block sits on the key row, like the empty session.
    pub(crate) fn lines(&self, project: &str, w: u16, h: u16) -> Vec<Line<'static>> {
        let g = Grid::chat(w);
        let at_margin = |text: String, role| Line::from(vec![pad(MARGIN), styled(text, role)]);
        let mut body = vec![at_margin("Haecceity".to_owned(), Role::Strong)];
        // TD7: wrapped, not cut, where the window is narrow
        body.extend(
            chrome::wrap(
                "hek-SEE-i-tee: the quality of being this one, and no other",
                g.measure(),
            )
            .into_iter()
            .map(|l| at_margin(l, Role::Quiet)),
        );
        body.push(Line::default());
        // shortcut: no "it is reading <project> now": nothing reads the project before a key
        // exists (no engine starts); the guided first-run set-up of 0.3.1 adds it (notes TD01.md)
        let about = format!(
            "hae learns this project: what is in it, what happened in it, and who did what. \
             To talk about {project}, it needs a model."
        );
        body.extend(
            chrome::wrap(&about, g.measure())
                .into_iter()
                .map(|l| at_margin(l, Role::Ink)),
        );
        body.push(Line::default());
        let shown = self.shown();
        for (row, &i) in shown.iter().enumerate() {
            let (name, how) = PROVIDERS[i];
            let lit = row == self.selected;
            let mut spans = lead(lit);
            spans.push(styled((i + 1).to_string(), Role::Strong));
            spans.push(pad(2));
            if g.narrow {
                spans.push(styled(name, if lit { Role::Strong } else { Role::Ink }));
            } else {
                spans.push(styled(
                    pad_to(name, 15),
                    if lit { Role::Strong } else { Role::Ink },
                ));
                spans.push(pad(2));
                spans.push(styled(
                    chrome::cut(how, g.inner().saturating_sub(22)),
                    Role::Quiet,
                ));
            }
            body.push(Line::from(spans));
        }
        if shown.is_empty() {
            body.push(at_margin(
                format!("no provider called {}", hae_protocol::visible(&self.filter)),
                Role::Quiet,
            ));
        }
        body.push(Line::default());
        body.extend(
            chrome::wrap(
                "Keys stay in your environment; hae never writes one to the project. /model \
                 changes this later.",
                g.measure(),
            )
            .into_iter()
            .map(|l| at_margin(l, Role::Quiet)),
        );
        let keys = if self.filter.is_empty() {
            "1-4 to choose, or type a provider's name".to_owned()
        } else {
            format!(
                "{} {} backspace edits",
                hae_protocol::visible(&self.filter),
                theme::glyph(theme::SEP)
            )
        };
        let key_row = lr(
            vec![
                pad(MARGIN),
                styled(chrome::cut(&keys, g.inner()), Role::Quiet),
            ],
            vec![styled("enter", Role::Quiet)],
            g.w,
        );
        let left: Vec<Segment> = vec![
            (0, vec![styled("manual", Role::Ink)]),
            (1, vec![styled("no model", Role::Quiet)]),
        ];
        let status = chrome::status(g, left, vec![(0, vec![styled("hae", Role::Quiet)])]);
        let h = usize::from(h);
        let room = h.saturating_sub(3);
        // too short for all of it: the choices and what follows them stay, the name goes first
        if body.len() > room {
            body.drain(..body.len() - room);
        }
        let mut out = vec![Line::default(); room - body.len()];
        out.extend(body);
        out.push(Line::default());
        out.push(key_row);
        out.push(status);
        out.truncate(h);
        out
    }
}

/// Draw the first-run screen until the person chooses (the index in [`PROVIDERS`]) or leaves
/// (`None`). Restores the terminal before it returns, also on error.
pub fn first_run(project: &str, config: &hae_config::TuiConfig) -> io::Result<Option<usize>> {
    let var = |k: &str| std::env::var_os(k).map(|v| v.to_string_lossy().into_owned());
    theme::set(theme::detect(config, &var));
    enable_raw_mode()?;
    let result = (|| {
        execute!(
            stdout(),
            EnterAlternateScreen,
            SetTitle(format!(
                "{} {} hae",
                hae_protocol::visible(project),
                theme::glyph(theme::SEP)
            ))
        )?;
        let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
        let mut state = FirstRun::default();
        loop {
            terminal.draw(|f| {
                let area = f.area();
                f.render_widget(
                    Paragraph::new(state.lines(project, area.width, area.height)),
                    area,
                );
            })?;
            if let Event::Key(k) = event::read()?
                && k.kind != KeyEventKind::Release
                && let Some(choice) = state.key(k.code, k.modifiers.contains(KeyModifiers::CONTROL))
            {
                return Ok(choice);
            }
        }
    })();
    let _ = execute!(stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
    let _ = disable_raw_mode();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn first_run_frame_at_80x24() {
        let out = text(&FirstRun::default().lines("tamarind", 80, 24));
        assert_eq!(out.len(), 24);
        insta::assert_snapshot!("first_run_80x24", out.join("\n"));
        let out = text(&FirstRun::default().lines("tamarind", 40, 16));
        assert_eq!(out.len(), 16);
        assert!(
            out.iter()
                .all(|l| unicode_width::UnicodeWidthStr::width(l.as_str()) <= 40)
        );
        insta::assert_snapshot!("first_run_40x16", out.join("\n"));
    }

    /// TD7 (§5): the first run at 60 columns in ASCII, no colour, reduced motion.
    #[test]
    fn td7_first_run_reads_in_plain_ascii_at_60_columns() {
        let frame = crate::theme::with_look(crate::theme::PLAIN, || {
            let lines = FirstRun::default().lines("tamarind", 60, 24);
            let area = ratatui::layout::Rect::new(0, 0, 60, 24);
            let mut buf = ratatui::buffer::Buffer::empty(area);
            ratatui::widgets::Widget::render(
                ratatui::widgets::Paragraph::new(lines),
                area,
                &mut buf,
            );
            crate::theme::assert_plain(&buf)
        });
        insta::assert_snapshot!("td7_first_run_60", frame);
    }

    /// The README's first-run image (docs/assets/README.md): the frame in true colour, dark and
    /// light, as a styled buffer for `docs/assets/tools/snapshot_to_svg.py`.
    #[test]
    fn readme_first_run() {
        use crate::theme::{Depth, Look, Motion, Theme};
        for (word, theme) in [("dark", Theme::Dark), ("light", Theme::Light)] {
            let look = Look {
                theme,
                depth: Depth::True,
                ascii: false,
                motion: Motion::Full,
            };
            let frame = crate::theme::with_look(look, || {
                let lines = FirstRun::default().lines("tamarind", 80, 24);
                let area = ratatui::layout::Rect::new(0, 0, 80, 24);
                let mut buf = ratatui::buffer::Buffer::empty(area);
                ratatui::widgets::Widget::render(
                    ratatui::widgets::Paragraph::new(lines),
                    area,
                    &mut buf,
                );
                format!("{buf:?}")
            });
            insta::assert_snapshot!(format!("readme_first_run_{word}"), frame);
        }
    }

    #[test]
    fn first_run_keys_choose_filter_and_leave() {
        let mut s = FirstRun::default();
        assert_eq!(s.key(KeyCode::Enter, false), Some(Some(0)));
        assert_eq!(s.key(KeyCode::Char('3'), false), Some(Some(2)));
        assert_eq!(s.key(KeyCode::Down, false), None);
        assert_eq!(s.key(KeyCode::Enter, false), Some(Some(1)));
        // typing filters; the lit cell goes to the first row that stays
        for c in "LOC".chars() {
            assert_eq!(s.key(KeyCode::Char(c), false), None);
        }
        assert_eq!(s.shown(), [3]);
        assert_eq!(
            s.key(KeyCode::Char('4'), false),
            None,
            "a digit types once filtering"
        );
        assert_eq!(s.key(KeyCode::Enter, false), None, "nothing matches `loc4`");
        s.key(KeyCode::Backspace, false);
        assert_eq!(s.key(KeyCode::Enter, false), Some(Some(3)));
        assert_eq!(s.key(KeyCode::Esc, false), Some(None));
        assert_eq!(s.key(KeyCode::Char('c'), true), Some(None));
        // exactly one lit cell
        let lit = text(&s.lines("p", 80, 24)).concat().matches('▌').count();
        assert_eq!(lit, 1);
    }
}
