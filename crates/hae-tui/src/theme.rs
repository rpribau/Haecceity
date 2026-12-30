//! The system of docs/design/TUI-DESIGN.md §3 (TD0): roles × theme × colour depth × glyph set.
//!
//! Colour is a word with one meaning (§3.3): six hues, each a role; the rest is weight. The look
//! is decided once at start ([`detect`], then [`set`]) and read by every drawing function through
//! [`style`] and [`glyph`]; before [`set`] (and in tests) it is [`Look::DEFAULT`].

// The whole table of §3 is here; TD2-TD7 draw the roles and glyphs TD1 does not use yet.
#![allow(dead_code)]

use std::sync::OnceLock;

use hae_config::TuiConfig;
use ratatui::style::{Color, Modifier, Style};

/// The paper the person's terminal shows. The TUI never paints it (§3.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Dark,
    Light,
}

/// How many colours the terminal shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Depth {
    True,
    C256,
    C16,
    /// `NO_COLOR`: weights only.
    None,
}

/// §3.5: with `Reduced` the seconds update every 5 s and streaming text is drawn a line at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motion {
    Full,
    Reduced,
}

/// The roles. Six colours in all, one meaning each; the rest is weight (§3.2, §3.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Text.
    Ink,
    /// Bold ink: the request, headings, the name of the page, the lit cell, the keys of a choice.
    Strong,
    /// Meta, labels, verbs, hints, the gutter, separators.
    Quiet,
    /// Needs you: an ask, a stalled card, auto mode, the context above 60 %.
    Attn,
    /// The one alarm: YOLO. Attention, reversed, bold.
    Alarm,
    /// Verified by a run.
    Ok,
    /// Failed, or destructive.
    Fail,
    /// Proposed by the model, not established. Italic.
    Model,
    /// Inside a diff only (the sign always says it too).
    Add,
    Del,
    /// The selected choice of an ask: reverse video.
    Sel,
}

/// What the person's terminal can show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    pub theme: Theme,
    pub depth: Depth,
    pub ascii: bool,
    pub motion: Motion,
    /// `tui.screen_reader` (V0.3.2-PART-B §10.2): the chat is lines of words, and no cell changes
    /// unless something happened. Always with `ascii` and reduced `motion`.
    pub reader: bool,
}

/// (role, truecolour, 256-colour index); the truecolour values are the web design's (UI-DESIGN-2
/// §4.3), so the terminal and the web are one product.
const DARK: [(Role, u32, u8); 9] = [
    (Role::Ink, 0xebebe6, 255),
    (Role::Strong, 0xebebe6, 255),
    (Role::Quiet, 0x9a9a93, 246),
    (Role::Attn, 0xf1b35a, 215),
    (Role::Ok, 0x5cc28a, 72),
    (Role::Fail, 0xff7d72, 209),
    (Role::Model, 0xb9a3f7, 147),
    (Role::Add, 0x7fcf9c, 115),
    (Role::Del, 0xf0918a, 210),
];
const LIGHT: [(Role, u32, u8); 9] = [
    (Role::Ink, 0x1b1b19, 234),
    (Role::Strong, 0x1b1b19, 234),
    (Role::Quiet, 0x62625d, 59),
    (Role::Attn, 0x8f5200, 94),
    (Role::Ok, 0x17703f, 22),
    (Role::Fail, 0xb3261e, 124),
    (Role::Model, 0x6a45b8, 61),
    (Role::Add, 0x17703f, 22),
    (Role::Del, 0xb3261e, 124),
];

fn rgb(v: u32) -> Color {
    Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Look {
    /// Before detection and in tests: dark, the terminal's own 16 colours, Unicode.
    pub const DEFAULT: Look = Look {
        theme: Theme::Dark,
        depth: Depth::C16,
        ascii: false,
        motion: Motion::Full,
        reader: false,
    };

    /// The foreground of a role, `None` for the terminal's default.
    pub fn color(&self, role: Role) -> Option<Color> {
        let role = match role {
            Role::Alarm => Role::Attn,
            Role::Sel => Role::Ink,
            r => r,
        };
        let table = match self.theme {
            Theme::Dark => &DARK,
            Theme::Light => &LIGHT,
        };
        match self.depth {
            Depth::None => None,
            Depth::True | Depth::C256 => {
                let (_, hex, idx) = *table.iter().find(|(r, _, _)| *r == role)?;
                Some(if self.depth == Depth::True {
                    rgb(hex)
                } else {
                    Color::Indexed(idx)
                })
            }
            // The terminal's ANSI palette, which its theme already fits to its background; ink is
            // the default foreground. Quiet on a light terminal is DIM (bright black is too pale).
            Depth::C16 => match role {
                Role::Quiet if self.theme == Theme::Dark => Some(Color::DarkGray),
                Role::Attn => Some(Color::Yellow),
                Role::Ok | Role::Add => Some(Color::Green),
                Role::Fail | Role::Del => Some(Color::Red),
                Role::Model => Some(Color::Magenta),
                _ => None,
            },
        }
    }

    /// The whole style of a role: its colour and its weight. With 16 colours or none, attention
    /// and failure add bold, and the model's italic carries it without a hue (§3.3).
    pub fn style(&self, role: Role) -> Style {
        let mut s = Style::new();
        if let Some(c) = self.color(role) {
            s = s.fg(c);
        }
        let weak = matches!(self.depth, Depth::C16 | Depth::None);
        let m = match role {
            Role::Strong => Modifier::BOLD,
            Role::Alarm => Modifier::BOLD | Modifier::REVERSED,
            Role::Sel => Modifier::REVERSED,
            Role::Model => Modifier::ITALIC,
            Role::Quiet if self.depth == Depth::None || (self.theme == Theme::Light && weak) => {
                Modifier::DIM
            }
            Role::Attn | Role::Fail if weak => Modifier::BOLD,
            _ => Modifier::empty(),
        };
        s.add_modifier(m)
    }

    pub fn glyph(&self, g: Glyph) -> &'static str {
        if self.ascii { g.1 } else { g.0 }
    }
}

/// A glyph and its ASCII fallback (§3.4). Nothing else non-ASCII is drawn by the chrome.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Glyph(pub &'static str, pub &'static str);

/// The lit cell: what Enter acts on. Exactly one on any screen.
pub const LIT: Glyph = Glyph("▌", ">");
/// Quoted model or project text (T45-023).
pub const GUTTER: Glyph = Glyph("┃", "|");
pub const WAIT: Glyph = Glyph("?", "?");
pub const FAIL: Glyph = Glyph("✗", "x");
pub const OK: Glyph = Glyph("✓", "+");
pub const HOLLOW: Glyph = Glyph("○", "o");
pub const RUN: Glyph = Glyph("…", "*");
pub const MODEL: Glyph = Glyph("~", "~");
pub const PERSON: Glyph = Glyph("@", "@");
pub const TRAIL: Glyph = Glyph("›", ">");
pub const SEP: Glyph = Glyph("·", "-");
pub const MINUS: Glyph = Glyph("−", "-");
pub const RULE: Glyph = Glyph("─", "-");
pub const DOWN: Glyph = Glyph("↓", "v");
pub const BULLET: Glyph = Glyph("•", "*");
pub const VALUE_LEFT: Glyph = Glyph("‹", "<");
pub const VALUE_RIGHT: Glyph = Glyph("›", ">");
/// The end of a cut name (the mock's; §3.4 does not list it).
pub const ELLIPSIS: Glyph = Glyph("…", "...");

static LOOK: OnceLock<Look> = OnceLock::new();

/// Fix the look for the process; only the first call counts (the TUI calls it once at start).
pub fn set(look: Look) {
    let _ = LOOK.set(look);
}

pub fn look() -> Look {
    #[cfg(test)]
    if let Some(l) = OVERRIDE.with(std::cell::Cell::get) {
        return l;
    }
    LOOK.get().copied().unwrap_or(Look::DEFAULT)
}

#[cfg(test)]
thread_local! {
    static OVERRIDE: std::cell::Cell<Option<Look>> = const { std::cell::Cell::new(None) };
}

/// Tests: draw with `look` on this thread while `f` runs (`set` is once per process, and tests
/// share the process).
#[cfg(test)]
pub(crate) fn with_look<R>(look: Look, f: impl FnOnce() -> R) -> R {
    let before = OVERRIDE.with(|o| o.replace(Some(look)));
    let out = f();
    OVERRIDE.with(|o| o.set(before));
    out
}

/// TD7 (§5): the plainest terminal: ASCII glyphs, no colour, reduced motion.
#[cfg(test)]
pub(crate) const PLAIN: Look = Look {
    theme: Theme::Dark,
    depth: Depth::None,
    ascii: true,
    motion: Motion::Reduced,
    reader: false,
};

/// TD7: a frame drawn with [`PLAIN`] is fit for a no-colour, ASCII, screen-reader terminal: every
/// cell ASCII, no hue anywhere (the weights carry it), and exactly one lit cell (`>` in column 0).
/// Returns the frame as text, one row per line, for a snapshot.
#[cfg(test)]
pub(crate) fn assert_plain(buf: &ratatui::buffer::Buffer) -> String {
    let w = usize::from(buf.area.width);
    let mut rows = Vec::new();
    for (y, line) in buf.content.chunks(w).enumerate() {
        let row: String = line.iter().map(|c| c.symbol()).collect();
        for c in line {
            assert!(
                c.symbol().is_ascii(),
                "row {y} holds {:?}:\n{row}",
                c.symbol()
            );
            assert!(
                c.fg == Color::Reset && c.bg == Color::Reset,
                "row {y} has a colour:\n{row}"
            );
        }
        rows.push(row);
    }
    let text = rows.join("\n");
    let lit = rows.iter().filter(|r| r.starts_with('>')).count();
    assert_eq!(lit, 1, "exactly one lit cell in column 0:\n{text}");
    text
}

/// The chat is drawn for a screen reader.
pub(crate) fn reader() -> bool {
    look().reader
}

pub fn style(role: Role) -> Style {
    look().style(role)
}

pub fn glyph(g: Glyph) -> &'static str {
    look().glyph(g)
}

/// The look from the config and the environment (`var` reads one variable). shortcut: no OSC 11
/// query of the background (TUI-DESIGN §6 lists it first to cut); `COLORFGBG` and the config
/// decide, else dark.
pub fn detect(config: &TuiConfig, var: &dyn Fn(&str) -> Option<String>) -> Look {
    let set = |k: &str| var(k).is_some_and(|v| !v.is_empty());
    let theme = match config.theme.as_deref() {
        Some("light") => Theme::Light,
        Some("dark") => Theme::Dark,
        _ => var("COLORFGBG")
            .as_deref()
            .and_then(theme_of_colorfgbg)
            .unwrap_or(Theme::Dark),
    };
    // no-color.org: present with any value, even empty
    let depth = if var("NO_COLOR").is_some() {
        Depth::None
    } else if matches!(var("COLORTERM").as_deref(), Some("truecolor" | "24bit")) {
        Depth::True
    } else if var("TERM").is_some_and(|t| t.ends_with("256color")) {
        Depth::C256
    } else {
        Depth::C16
    };
    let reader = config.screen_reader || var("HAE_SCREEN_READER").is_some_and(|v| v == "1");
    let ascii = reader
        || config.ascii.unwrap_or_else(|| {
            // the first locale variable that is set decides, as setlocale(3) does
            let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
                .into_iter()
                .find(|k| set(k))
                .and_then(var)
                .unwrap_or_default()
                .to_ascii_lowercase();
            !(locale.contains("utf-8") || locale.contains("utf8"))
        });
    let reduced = reader
        || config.motion.as_deref() == Some("reduced")
        || var("HAE_REDUCED_MOTION").is_some_and(|v| v == "1");
    Look {
        theme,
        depth,
        ascii,
        motion: if reduced {
            Motion::Reduced
        } else {
            Motion::Full
        },
        reader,
    }
}

/// `COLORFGBG` is `fg;bg` (rxvt; some terminals put a middle field): the last field is the
/// background's ANSI index, 0-6 and 8 dark, 7 and 9-15 light.
fn theme_of_colorfgbg(value: &str) -> Option<Theme> {
    let bg: u8 = value.rsplit(';').next()?.trim().parse().ok()?;
    match bg {
        0..=6 | 8 => Some(Theme::Dark),
        7 | 9..=15 => Some(Theme::Light),
        _ => None,
    }
}

// Transitional names for the code TD2-TD4 rebuild; each is one role.
pub(crate) fn accent() -> Style {
    style(Role::Strong)
}
pub(crate) fn dim() -> Style {
    style(Role::Quiet)
}
pub(crate) fn reasoning() -> Style {
    style(Role::Quiet).add_modifier(Modifier::ITALIC)
}
pub(crate) fn user() -> Style {
    style(Role::Strong)
}
pub(crate) fn success() -> Style {
    style(Role::Ok)
}
pub(crate) fn error() -> Style {
    style(Role::Fail)
}
pub(crate) fn warning() -> Style {
    style(Role::Attn)
}
pub(crate) fn inline_code() -> Style {
    style(Role::Ink)
}
pub(crate) fn heading() -> Style {
    style(Role::Strong)
}
pub(crate) fn diff_hunk() -> Style {
    style(Role::Quiet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    const UTF8: (&str, &str) = ("LANG", "en_US.UTF-8");

    #[test]
    fn depth_follows_no_color_then_colorterm_then_term() {
        let c = TuiConfig::default();
        let depth = |pairs: &[(&str, &str)]| detect(&c, &env(pairs)).depth;
        assert_eq!(depth(&[]), Depth::C16);
        assert_eq!(depth(&[("TERM", "xterm-256color")]), Depth::C256);
        assert_eq!(depth(&[("COLORTERM", "truecolor")]), Depth::True);
        assert_eq!(depth(&[("COLORTERM", "24bit")]), Depth::True);
        assert_eq!(depth(&[("COLORTERM", "yes")]), Depth::C16);
        // NO_COLOR present with any value, even empty, wins
        let all = [("COLORTERM", "truecolor"), ("TERM", "xterm-256color")];
        assert_eq!(depth(&[all[0], all[1], ("NO_COLOR", "")]), Depth::None);
        assert_eq!(depth(&[all[0], ("NO_COLOR", "1")]), Depth::None);
    }

    #[test]
    fn theme_follows_the_config_then_colorfgbg_then_dark() {
        let with = |theme: Option<&str>, pairs: &[(&str, &str)]| {
            let c = TuiConfig {
                theme: theme.map(str::to_owned),
                ..TuiConfig::default()
            };
            detect(&c, &env(pairs)).theme
        };
        assert_eq!(with(None, &[]), Theme::Dark);
        assert_eq!(with(None, &[("COLORFGBG", "0;15")]), Theme::Light);
        assert_eq!(with(None, &[("COLORFGBG", "15;0")]), Theme::Dark);
        assert_eq!(with(None, &[("COLORFGBG", "0;default;7")]), Theme::Light);
        assert_eq!(with(None, &[("COLORFGBG", "garbage")]), Theme::Dark);
        assert_eq!(with(Some("auto"), &[("COLORFGBG", "0;15")]), Theme::Light);
        assert_eq!(with(Some("dark"), &[("COLORFGBG", "0;15")]), Theme::Dark);
        assert_eq!(with(Some("light"), &[]), Theme::Light);
    }

    #[test]
    fn ascii_follows_the_config_then_the_locale() {
        let with = |ascii: Option<bool>, pairs: &[(&str, &str)]| {
            let c = TuiConfig {
                ascii,
                ..TuiConfig::default()
            };
            detect(&c, &env(pairs)).ascii
        };
        assert!(!with(None, &[UTF8]));
        assert!(!with(None, &[("LC_CTYPE", "C.utf8")]));
        assert!(with(None, &[]));
        assert!(with(None, &[("LANG", "C")]));
        // LC_ALL overrides LANG; an empty one does not count
        assert!(with(None, &[UTF8, ("LC_ALL", "POSIX")]));
        assert!(!with(None, &[UTF8, ("LC_ALL", "")]));
        assert!(with(Some(true), &[UTF8]));
        assert!(!with(Some(false), &[]));
    }

    #[test]
    fn motion_is_reduced_by_the_config_or_the_variable() {
        let with = |motion: Option<&str>, pairs: &[(&str, &str)]| {
            let c = TuiConfig {
                motion: motion.map(str::to_owned),
                ..TuiConfig::default()
            };
            detect(&c, &env(pairs)).motion
        };
        assert_eq!(with(None, &[]), Motion::Full);
        assert_eq!(with(Some("reduced"), &[]), Motion::Reduced);
        assert_eq!(with(None, &[("HAE_REDUCED_MOTION", "1")]), Motion::Reduced);
        assert_eq!(
            with(Some("full"), &[("HAE_REDUCED_MOTION", "0")]),
            Motion::Full
        );
    }

    /// The table of §3.3, cell by cell for the colours, and the weights of 16 colours and none.
    #[test]
    fn the_role_table_is_the_design() {
        let look = |theme, depth| Look {
            theme,
            depth,
            ..Look::DEFAULT
        };
        let dark = look(Theme::Dark, Depth::True);
        let light = look(Theme::Light, Depth::True);
        for (role, d, l) in [
            (Role::Ink, 0xebebe6, 0x1b1b19),
            (Role::Quiet, 0x9a9a93, 0x62625d),
            (Role::Attn, 0xf1b35a, 0x8f5200),
            (Role::Ok, 0x5cc28a, 0x17703f),
            (Role::Fail, 0xff7d72, 0xb3261e),
            (Role::Model, 0xb9a3f7, 0x6a45b8),
            (Role::Add, 0x7fcf9c, 0x17703f),
            (Role::Del, 0xf0918a, 0xb3261e),
        ] {
            assert_eq!(dark.color(role), Some(rgb(d)), "{role:?}");
            assert_eq!(light.color(role), Some(rgb(l)), "{role:?}");
        }
        for (role, d, l) in [
            (Role::Ink, 255, 234),
            (Role::Quiet, 246, 59),
            (Role::Attn, 215, 94),
            (Role::Ok, 72, 22),
            (Role::Fail, 209, 124),
            (Role::Model, 147, 61),
            (Role::Add, 115, 22),
            (Role::Del, 210, 124),
        ] {
            let at = |t| look(t, Depth::C256).color(role);
            assert_eq!(at(Theme::Dark), Some(Color::Indexed(d)), "{role:?}");
            assert_eq!(at(Theme::Light), Some(Color::Indexed(l)), "{role:?}");
        }
        // 16 colours: the terminal's palette; attention and failure add bold
        let c16 = look(Theme::Dark, Depth::C16);
        assert_eq!(c16.color(Role::Ink), None);
        assert_eq!(c16.color(Role::Quiet), Some(Color::DarkGray));
        assert_eq!(look(Theme::Light, Depth::C16).color(Role::Quiet), None);
        assert!(
            look(Theme::Light, Depth::C16)
                .style(Role::Quiet)
                .add_modifier
                .contains(Modifier::DIM)
        );
        assert_eq!(c16.style(Role::Attn).fg, Some(Color::Yellow));
        assert!(c16.style(Role::Attn).add_modifier.contains(Modifier::BOLD));
        assert_eq!(c16.style(Role::Fail).fg, Some(Color::Red));
        assert!(c16.style(Role::Fail).add_modifier.contains(Modifier::BOLD));
        assert_eq!(c16.style(Role::Model).fg, Some(Color::Magenta));
        // NO_COLOR: no colour at all; the weights stay
        let none = look(Theme::Dark, Depth::None);
        for role in [
            Role::Ink,
            Role::Strong,
            Role::Quiet,
            Role::Attn,
            Role::Alarm,
            Role::Ok,
            Role::Fail,
            Role::Model,
            Role::Add,
            Role::Del,
            Role::Sel,
        ] {
            assert_eq!(none.style(role).fg, None, "{role:?}");
        }
        let has = |r, m| none.style(r).add_modifier.contains(m);
        assert!(has(Role::Strong, Modifier::BOLD));
        assert!(has(Role::Quiet, Modifier::DIM));
        assert!(has(Role::Attn, Modifier::BOLD));
        assert!(has(Role::Fail, Modifier::BOLD));
        assert!(has(Role::Model, Modifier::ITALIC));
        assert!(has(Role::Alarm, Modifier::REVERSED | Modifier::BOLD));
        assert!(has(Role::Sel, Modifier::REVERSED));
        // alarm is attention reversed, in every depth
        assert_eq!(dark.style(Role::Alarm).fg, dark.color(Role::Attn));
    }

    #[test]
    fn every_glyph_has_a_one_cell_unicode_form_and_an_ascii_form() {
        use unicode_width::UnicodeWidthStr;
        for g in [
            LIT,
            GUTTER,
            WAIT,
            FAIL,
            OK,
            HOLLOW,
            RUN,
            MODEL,
            PERSON,
            TRAIL,
            SEP,
            MINUS,
            RULE,
            DOWN,
            BULLET,
            VALUE_LEFT,
            VALUE_RIGHT,
            ELLIPSIS,
        ] {
            assert_eq!(g.0.width(), 1, "{g:?}");
            assert!(g.1.is_ascii(), "{g:?}");
            let ascii = Look {
                ascii: true,
                ..Look::DEFAULT
            };
            assert_eq!(ascii.glyph(g), g.1);
            assert_eq!(Look::DEFAULT.glyph(g), g.0);
        }
    }
}
