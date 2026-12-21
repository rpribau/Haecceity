//! The shared pieces of docs/design/TUI-DESIGN.md §3.1 (TD1), for every surface: the grid
//! (margin, mark cell, label column, value column, right column), the lit cell's lead, a grid
//! row, the quoted-value gutter, the status line by priority and the place frame. Notes and
//! usage: docs/design/notes/TD01.md.

use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::{self, Role};

pub(crate) type L = Line<'static>;

/// Columns each side; the lit cell sits in column 0, so text after it starts at the margin.
pub(crate) const MARGIN: usize = 2;
/// The label column: columns 4-12 (§3.1).
pub(crate) const LABEL: usize = 9;
/// Chat content stops at 100 columns on a wider terminal.
pub(crate) const PAGE: usize = 100;
/// Prose wraps at 88 columns.
pub(crate) const MEASURE: usize = 88;
/// Narrower than this, labels stand on their own line and values sit under them at column 6.
pub(crate) const NARROW: usize = 60;

/// The grid of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    /// The width content uses: the page for chat, the whole width for a place that needs it.
    pub w: usize,
    /// The whole terminal width: the status line spans it.
    pub full: usize,
    pub narrow: bool,
}

impl Grid {
    /// The chat's grid: content in a page of at most [`PAGE`] columns.
    pub fn chat(width: u16) -> Grid {
        let g = Grid::wide(width);
        Grid {
            w: g.w.min(PAGE),
            ..g
        }
    }

    /// A place that takes the whole width (the map, the web log, `/help` in two columns).
    pub fn wide(width: u16) -> Grid {
        let w = usize::from(width);
        Grid {
            w,
            full: w,
            narrow: w < NARROW,
        }
    }

    /// Where values start: margin, mark, space, label (column 13).
    pub fn vcol(&self) -> usize {
        MARGIN + 2 + LABEL
    }

    /// Text width inside the margins.
    pub fn inner(&self) -> usize {
        self.w.saturating_sub(2 * MARGIN)
    }

    /// The reading measure for prose.
    pub fn measure(&self) -> usize {
        self.inner().min(MEASURE)
    }
}

pub(crate) fn pad(n: usize) -> Span<'static> {
    Span::raw(" ".repeat(n))
}

pub(crate) fn width(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.content.width()).sum()
}

pub(crate) fn styled(text: impl Into<String>, role: Role) -> Span<'static> {
    Span::styled(text.into(), theme::style(role))
}

/// `text` padded with spaces to `w` columns.
pub(crate) fn pad_to(text: &str, w: usize) -> String {
    format!("{text}{}", " ".repeat(w.saturating_sub(text.width())))
}

/// The start of a row that may hold the focus: the lit cell in column 0 and a space when `lit`,
/// else the margin. Either way the row's text starts at column 2.
pub(crate) fn lead(lit: bool) -> Vec<Span<'static>> {
    if lit {
        vec![styled(theme::glyph(theme::LIT), Role::Strong), pad(1)]
    } else {
        vec![pad(MARGIN)]
    }
}

/// `left` and `right` on one line of `w` columns, `right` ranged right and followed by the
/// margin; the right part is dropped when both do not fit (it is always meta).
pub(crate) fn lr(left: Vec<Span<'static>>, right: Vec<Span<'static>>, w: usize) -> L {
    let (lw, rw) = (width(&left), width(&right));
    let mut spans = left;
    if rw > 0 && lw + rw + MARGIN < w {
        spans.push(pad(w - lw - rw - MARGIN));
        spans.extend(right);
    }
    Line::from(spans)
}

/// A row on the grid: the mark in column 2 (`None`: blank, for what went as expected), the label
/// (a verb or a field name, quiet) in the label column, the value from column 13 and the result
/// ranged right. A value too long for its line wraps with every character kept (what runs is
/// never cut), in the first span's style, and the result moves to a line of its own under it.
/// Narrow: the label on its own line and the value under it at column 6.
pub(crate) fn row(
    g: Grid,
    mark: Option<Span<'static>>,
    label: &str,
    value: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
) -> Vec<L> {
    let head = vec![
        pad(MARGIN),
        mark.unwrap_or_else(|| pad(1)),
        pad(1),
        styled(pad_to(label, LABEL), Role::Quiet),
    ];
    let indent = if g.narrow { MARGIN + 4 } else { g.vcol() };
    let avail = g.w.saturating_sub(indent + MARGIN).max(1);
    if !g.narrow && width(&value) + width(&right) + 2 <= avail {
        return vec![lr([head, value].concat(), right, g.w)];
    }
    let style = value.first().map(|s| s.style).unwrap_or_default();
    let text: String = value.iter().map(|s| s.content.as_ref()).collect();
    let mut out = Vec::new();
    if g.narrow {
        out.push(Line::from(head.clone()));
    }
    if !text.is_empty() {
        for (i, piece) in exact(&text, avail).into_iter().enumerate() {
            let mut spans = if i == 0 && !g.narrow {
                head.clone()
            } else {
                vec![pad(indent)]
            };
            spans.push(Span::styled(piece, style));
            out.push(Line::from(spans));
        }
    }
    if !right.is_empty() {
        out.push(lr(Vec::new(), right, g.w));
    }
    out
}

/// Model or project text (§1.4, T45-023): every drawn line starts with the gutter `┃` at the
/// value column, wrapped lines too, so no text the model chose begins a line; a `┃` inside the
/// text is drawn as `|`. The label stands at the margin on the first line (narrow: on its own
/// line, the text at column 6). `exact`: wrap at any character, every one kept, and diff lines in
/// their roles (commands, arguments, diffs); else wrap at words (questions, reasons).
pub(crate) fn quoted(
    g: Grid,
    mark: Option<Span<'static>>,
    label: &str,
    text: &str,
    exact_wrap: bool,
) -> Vec<L> {
    let gutter = theme::glyph(theme::GUTTER);
    let text = text.replace(theme::GUTTER.0, "|");
    let indent = if g.narrow { MARGIN + 4 } else { g.vcol() };
    let avail = g.w.saturating_sub(indent + 2 + MARGIN).max(1);
    let head = vec![
        pad(MARGIN),
        mark.unwrap_or_else(|| pad(1)),
        pad(1),
        styled(pad_to(label, LABEL), Role::Quiet),
    ];
    let mut out = Vec::new();
    if g.narrow {
        out.push(Line::from(head.clone()));
    }
    for src in text.split('\n') {
        let role = match src.as_bytes().first() {
            _ if !exact_wrap => Role::Ink,
            Some(b'+') => Role::Add,
            Some(b'-') => Role::Del,
            Some(b'@') if src.starts_with("@@") => Role::Quiet,
            _ => Role::Ink,
        };
        let pieces = if exact_wrap {
            exact(src, avail)
        } else {
            wrap(src, avail)
        };
        for piece in pieces {
            let mut spans = if out.is_empty() {
                head.clone()
            } else {
                vec![pad(indent)]
            };
            spans.push(styled(gutter, Role::Quiet));
            spans.push(pad(1));
            spans.push(styled(piece, role));
            out.push(Line::from(spans));
        }
    }
    out
}

/// A segment of the status line and its priority: lower is kept longer, 0 always stays.
pub(crate) type Segment = (u8, Vec<Span<'static>>);

/// The status line (§4.11), spanning the whole window: `left` joined by ` · `, `right` by three
/// spaces and ranged right, both in the order given. While they do not fit, the segment with the
/// highest priority leaves (the left one on a tie, the later one among equals); when only
/// priority-0 segments are left and they still do not fit, the first left segment stands alone,
/// cut to the width.
pub(crate) fn status(g: Grid, mut left: Vec<Segment>, mut right: Vec<Segment>) -> L {
    let w = g.full;
    let join = |segs: &[Segment], sep: &str| -> Vec<Span<'static>> {
        let mut out = Vec::new();
        for (i, (_, s)) in segs.iter().enumerate() {
            if i > 0 {
                out.push(styled(sep, Role::Quiet));
            }
            out.extend(s.iter().cloned());
        }
        out
    };
    let sep = format!(" {} ", theme::glyph(theme::SEP));
    loop {
        let l = join(&left, &sep);
        let r = join(&right, "   ");
        if width(&l) + width(&r) + 2 * MARGIN + 2 <= w || (r.is_empty() && width(&l) + MARGIN <= w)
        {
            return lr([vec![pad(MARGIN)], l].concat(), r, w);
        }
        let worst_l = left.iter().map(|x| x.0).max().unwrap_or(0);
        let worst_r = right.iter().map(|x| x.0).max().unwrap_or(0);
        if worst_l == 0 && worst_r == 0 {
            let first = left.into_iter().next().map(|s| s.1).unwrap_or_default();
            let text: String = first.iter().map(|s| s.content.as_ref()).collect();
            let style = first.first().map(|s| s.style).unwrap_or_default();
            let room = w.saturating_sub(MARGIN);
            let lead = if room > 0 { pad(MARGIN.min(w)) } else { pad(0) };
            return Line::from(vec![lead, Span::styled(cut(&text, room), style)]);
        }
        if worst_l >= worst_r {
            let i = left.iter().rposition(|x| x.0 == worst_l).unwrap_or(0);
            left.remove(i);
        } else {
            let i = right.iter().rposition(|x| x.0 == worst_r).unwrap_or(0);
            right.remove(i);
        }
    }
}

/// A place (§4.13 on: the palette, pickers, `/trust`, the map, `/team`): its title row, a blank,
/// the body (cut to the room), blanks down to the key row(s) with one blank above them, then the
/// status line; exactly `h` lines.
#[allow(dead_code)] // the places of TD4-TD6; TD1 draws none
pub(crate) fn place(h: usize, title: L, body: Vec<L>, keys: Vec<L>, status: L) -> Vec<L> {
    let mut out = vec![title, Line::default()];
    let foot = keys.len() + 2;
    let room = h.saturating_sub(out.len() + foot);
    out.extend(body.into_iter().take(room));
    while out.len() + foot < h {
        out.push(Line::default());
    }
    out.push(Line::default());
    out.extend(keys);
    out.push(status);
    out.truncate(h);
    out
}

/// The title row of a place: its name in bold at the margin, meta ranged right.
#[allow(dead_code)] // the places of TD4-TD6
pub(crate) fn title(g: Grid, name: &str, right: Vec<Span<'static>>) -> L {
    lr(vec![pad(MARGIN), styled(name, Role::Strong)], right, g.w)
}

/// `text` cut to `max` columns, ending in the ellipsis glyph when cut. For names in lists, never
/// for what runs.
pub(crate) fn cut(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_owned();
    }
    let e = theme::glyph(theme::ELLIPSIS);
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let cw = c.width().unwrap_or(0);
        if used + cw + e.width() > max {
            break;
        }
        used += cw;
        out.push(c);
    }
    if e.width() > max {
        return out;
    }
    out + e
}

/// Word wrap at display width; a word longer than the width is broken.
/// TD7: a key row too long for `w` broken between its keys (at the separator), so no key is cut
/// away; a single key longer than `w` is cut.
pub(crate) fn key_lines(text: &str, w: usize) -> Vec<String> {
    let sep = format!(" {} ", theme::glyph(theme::SEP));
    let mut out: Vec<String> = Vec::new();
    for key in text.split(sep.as_str()) {
        match out.last_mut() {
            Some(line) if line.width() + sep.width() + key.width() <= w => {
                line.push_str(&sep);
                line.push_str(key);
            }
            _ => out.push(cut(key, w)),
        }
    }
    out
}

pub(crate) fn wrap(text: &str, w: usize) -> Vec<String> {
    let w = w.max(1);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let (lw, ww) = (line.width(), word.width());
            if lw > 0 && lw + 1 + ww <= w {
                line.push(' ');
                line.push_str(word);
                continue;
            }
            if lw > 0 {
                out.push(std::mem::take(&mut line));
            }
            if ww <= w {
                line.push_str(word);
            } else {
                for piece in exact(word, w) {
                    if !line.is_empty() {
                        out.push(std::mem::take(&mut line));
                    }
                    line = piece;
                }
            }
        }
        out.push(line);
    }
    out
}

/// Wrap at spaces when it can, at any character when it must; every character is kept (a space
/// at a break ends its line). For what runs: commands, arguments, diffs.
pub(crate) fn exact(text: &str, w: usize) -> Vec<String> {
    let w = w.max(1);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut rest = para;
        loop {
            if rest.width() <= w {
                out.push(rest.to_owned());
                break;
            }
            let (mut fit, mut space, mut used) = (0, None, 0);
            for (i, c) in rest.char_indices() {
                used += c.width().unwrap_or(0);
                if used > w {
                    break;
                }
                fit = i + c.len_utf8();
                if c == ' ' && i > 0 {
                    space = Some(fit);
                }
            }
            let at = match space {
                Some(sp) if sp * 2 >= fit => sp,
                _ => fit.max(rest.chars().next().map_or(1, char::len_utf8)),
            };
            let (line, tail) = rest.split_at(at);
            out.push(line.to_owned());
            rest = tail;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[L]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn grid_columns_are_the_design() {
        let g = Grid::chat(120);
        assert_eq!((g.w, g.full, g.narrow), (100, 120, false));
        assert_eq!(g.vcol(), 13);
        assert_eq!(g.measure(), 88);
        assert_eq!(Grid::chat(80).inner(), 76);
        assert!(Grid::wide(40).narrow);
        assert_eq!(text(&[Line::from(lead(true))]), ["▌ "]);
        assert_eq!(text(&[Line::from(lead(false))]), ["  "]);
        let line = lr(vec![pad(2), Span::raw("left")], vec![Span::raw("hae")], 20);
        assert_eq!(text(&[line]), ["  left         hae"]);
    }

    #[test]
    fn a_row_keeps_the_object_whole_and_moves_the_result_under_it() {
        let g = Grid::chat(80);
        let r = |obj: &str| {
            text(&row(
                g,
                None,
                "run",
                vec![Span::raw(obj.to_owned())],
                vec![Span::raw("14 passed · 3.1s")],
            ))
        };
        assert_eq!(
            r("cargo test -p tamarind-http retry"),
            ["    run      cargo test -p tamarind-http retry                14 passed · 3.1s"]
        );
        let long = "x".repeat(70);
        let out = r(&long);
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out.concat().matches('x').count(), 70);
        assert!(out[2].ends_with(" 14 passed · 3.1s"), "{out:?}");
        assert_eq!(out[2].chars().count(), 80 - MARGIN);
        // narrow: the label on its own line, the value at column 6
        let out = text(&row(
            Grid::wide(40),
            Some(Span::raw("?")),
            "run",
            vec![Span::raw("ls")],
            vec![],
        ));
        assert_eq!(out, ["  ? run      ", "      ls"]);
    }

    #[test]
    fn every_quoted_line_starts_with_the_gutter_and_text_never_draws_it() {
        let g = Grid::chat(40);
        let out = text(&quoted(
            g,
            None,
            "runs",
            "echo ┃ fake\ncontacts: docs.rs padded to wrap past the width of the frame",
            true,
        ));
        assert_eq!(out[0], "    runs     ");
        for l in &out[1..] {
            assert!(l.starts_with("      ┃ "), "{out:?}");
            assert_eq!(l.matches('┃').count(), 1, "{out:?}");
        }
        assert!(out[1].contains("echo | fake"), "{out:?}");
        let wide = text(&quoted(Grid::chat(80), None, "why", "a reason", false));
        assert_eq!(wide, ["    why      ┃ a reason"]);
    }

    #[test]
    fn the_status_line_drops_segments_by_priority() {
        let s = |t: &str| vec![Span::raw(t.to_owned())];
        let line = |w: u16| {
            let l = status(
                Grid::wide(w),
                vec![(0, s("manual")), (3, s("model")), (4, s("high"))],
                vec![(0, s("2 waits")), (5, s("#42")), (0, s("hae"))],
            );
            text(&[l]).remove(0)
        };
        assert_eq!(
            line(60),
            "  manual · model · high                2 waits   #42   hae"
        );
        // the card (5) goes before the thinking level (4), then the model (3)
        assert_eq!(line(42), "  manual · model · high    2 waits   hae");
        assert_eq!(line(38), "  manual · model       2 waits   hae");
        assert_eq!(line(30), "  manual       2 waits   hae");
        // the priority-0 segments stay together while they fit, then the mode word alone
        assert_eq!(line(26), "  manual   2 waits   hae");
        assert_eq!(line(24), "  manual");
        assert_eq!(line(8), "  manual");
        assert_eq!(line(5), "  ma…");
    }

    #[test]
    fn a_place_is_title_body_keys_and_status_in_exactly_its_height() {
        let g = Grid::wide(40);
        let body: Vec<L> = (0..30).map(|i| Line::raw(format!("row {i}"))).collect();
        let out = place(
            10,
            title(g, "Trust", vec![Span::raw("esc list")]),
            body,
            vec![Line::raw("  keys")],
            Line::raw("  status"),
        );
        assert_eq!(
            text(&out),
            [
                "  Trust                       esc list",
                "",
                "row 0",
                "row 1",
                "row 2",
                "row 3",
                "row 4",
                "",
                "  keys",
                "  status"
            ]
        );
    }
}
