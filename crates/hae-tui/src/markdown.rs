//! Markdown → wrapped ratatui lines, plus display-width wrapping for every other block.

use std::cell::RefCell;
use std::str::FromStr;
use std::sync::LazyLock;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use syntect::easy::HighlightLines;
use syntect::highlighting::{
    Color as Rgba, FontStyle, HighlightState, ScopeSelectors, StyleModifier, Theme, ThemeItem,
    ThemeSettings,
};
use syntect::parsing::{ParseState, SyntaxSet};
use unicode_width::UnicodeWidthChar;

use crate::theme::{self, Role};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// Marks a comment in the highlighter's output; never drawn as a colour.
const COMMENT: Rgba = Rgba {
    r: 1,
    g: 2,
    b: 3,
    a: 0xFF,
};

/// TD2 (§3.2): code by weight, not hue. The highlighter only tells keywords (bold) and
/// comments (quiet) from the rest (ink); the roles give the colour.
static THEME: LazyLock<Theme> = LazyLock::new(|| {
    let item = |scope: &str, style: StyleModifier| {
        ScopeSelectors::from_str(scope)
            .ok()
            .map(|scope| ThemeItem { scope, style })
    };
    let bold = StyleModifier {
        font_style: Some(FontStyle::BOLD),
        ..StyleModifier::default()
    };
    let quiet = StyleModifier {
        foreground: Some(COMMENT),
        ..StyleModifier::default()
    };
    Theme {
        settings: ThemeSettings {
            foreground: Some(Rgba::BLACK),
            ..ThemeSettings::default()
        },
        scopes: [
            item("keyword - keyword.operator, storage", bold),
            item("comment", quiet),
        ]
        .into_iter()
        .flatten()
        .collect(),
        ..Theme::default()
    }
});

/// How Haecceity reads an answer.
pub(crate) const OPTIONS: Options = Options::ENABLE_STRIKETHROUGH
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_TABLES);

/// Render (possibly still streaming) markdown. An unterminated code fence runs to the end of
/// the text (CommonMark), so a fence being streamed shows as code, not prose. While
/// `streaming`, a table still arriving at the end is held back as one `⋯ table` line, so the
/// grid never flips from text and its widths never jump.
/// shortcut: the whole text is re-parsed per render (code rows come from `code_rows`' cache);
/// the caller caches finished blocks per width, so this only costs while a block streams.
/// Re-parse only the open tail if long answers still lag.
pub(crate) fn render(text: &str, width: usize, streaming: bool) -> Vec<Line<'static>> {
    if streaming && let Some((at, rows)) = held_table(text) {
        let mut out = render(&text[..at], width, false);
        if !out.is_empty() {
            out.push(Line::default());
        }
        let s = if rows == 1 { "" } else { "s" };
        let dots = if theme::look().ascii { "..." } else { "⋯" };
        let held = Span::styled(format!("{dots} table ({rows} row{s})"), theme::dim());
        out.extend(wrap_spans(vec![held], width, Span::raw(""), Span::raw("")));
        return out;
    }
    let mut r = Renderer {
        width,
        out: Vec::new(),
        cur: Vec::new(),
        styles: vec![Style::new()],
        prefixes: Vec::new(),
        lists: Vec::new(),
        item_marker: None,
        code: None,
        links: Vec::new(),
        table: None,
    };
    for event in Parser::new_ext(text, OPTIONS) {
        r.event(event);
    }
    if let Some((lang, body)) = r.code.take() {
        r.code_block(&lang, &body);
    }
    r.flush();
    while r.out.last().is_some_and(|l| l.width() == 0) {
        r.out.pop();
    }
    r.out
}

/// Code lines drawn by earlier renders: the language, gutter and width, the complete lines so
/// far, their wrapped rows and the highlighter state after them. Highlighting a line depends
/// only on the language and the lines before it, so resuming from a cached prefix draws the
/// same.
struct Highlighted {
    lang: String,
    gutter: String,
    width: usize,
    text: String,
    rows: Vec<Line<'static>>,
    state: (HighlightState, ParseState),
}

/// Finished code blocks kept per thread (the TUI renders on one). Enough for the blocks of a
/// long answer; a block evicted is highlighted again once.
const HIGHLIGHT_CACHE: usize = 32;

thread_local! {
    static HIGHLIGHTED: RefCell<Vec<Highlighted>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn clear_highlight_cache() {
    HIGHLIGHTED.with_borrow_mut(Vec::clear);
}

/// Push the highlighted, wrapped rows of a code block body. A streaming fence highlights only
/// the lines added since the last render and a finished block none (T40-010).
/// shortcut: an earlier block that is a strict prefix of a later one in the same answer is
/// extended by it and highlighted again each frame; key entries by block if that shows up.
fn code_rows(
    lang: &str,
    body: &str,
    width: usize,
    gutter: &Span<'static>,
    out: &mut Vec<Line<'static>>,
) {
    HIGHLIGHTED.with_borrow_mut(|cache| {
        let hit = cache
            .iter()
            .enumerate()
            .filter(|(_, h)| {
                h.lang == lang
                    && h.width == width
                    && h.gutter == gutter.content
                    && body.starts_with(&h.text)
            })
            .max_by_key(|(_, h)| h.text.len())
            .map(|(i, _)| i);
        let mut h = match hit {
            Some(i) => cache.remove(i),
            None => {
                let syntax = SYNTAXES
                    .find_syntax_by_token(lang)
                    .unwrap_or_else(|| SYNTAXES.find_syntax_plain_text());
                Highlighted {
                    lang: lang.to_owned(),
                    gutter: gutter.content.to_string(),
                    width,
                    text: String::new(),
                    rows: Vec::new(),
                    state: HighlightLines::new(syntax, &THEME).state(),
                }
            }
        };
        out.extend(h.rows.iter().cloned());
        let start = h.text.len();
        for piece in body[start..].split_inclusive('\n') {
            let (hs, ps) = h.state.clone();
            let mut hl = HighlightLines::from_state(&THEME, hs, ps);
            let raw = piece.lines().next().unwrap_or("");
            let spans = match hl.highlight_line(&format!("{raw}\n"), &SYNTAXES) {
                Ok(ranges) => ranges
                    .into_iter()
                    .map(|(s, t)| {
                        let role = if s.foreground == COMMENT {
                            Role::Quiet
                        } else if s.font_style.contains(FontStyle::BOLD) {
                            Role::Strong
                        } else {
                            Role::Ink
                        };
                        Span::styled(t.trim_end_matches('\n').to_owned(), theme::style(role))
                    })
                    .collect(),
                Err(_) => vec![Span::raw(raw.to_owned())],
            };
            let rows = wrap_chars(spans, width, gutter.clone(), gutter.clone());
            out.extend(rows.iter().cloned());
            // the unfinished last line of a streaming fence may still change: not kept
            if piece.ends_with('\n') {
                h.text.push_str(piece);
                h.rows.extend(rows);
                h.state = hl.state();
            }
        }
        cache.push(h);
        if cache.len() > HIGHLIGHT_CACHE {
            cache.remove(0);
        }
    })
}

/// Strip what may precede a table row: spaces, `>` quote markers and list markers. Returns the
/// rest and whether a list marker was seen.
fn row_prefix(line: &str) -> (&str, bool) {
    let mut rest = line;
    let mut marker = false;
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        if let Some(r) = rest.strip_prefix('>') {
            rest = r;
            continue;
        }
        if let Some(r) = ["- ", "* ", "+ "].iter().find_map(|m| rest.strip_prefix(m)) {
            (rest, marker) = (r, true);
            continue;
        }
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0
            && let Some(r) = [". ", ") "]
                .iter()
                .find_map(|m| rest[digits..].strip_prefix(m))
        {
            (rest, marker) = (r, true);
            continue;
        }
        return (rest, marker);
    }
}

/// Byte offset of a table still arriving at the end of `text`, and how many of its lines are
/// in: a trailing run of `|` lines (after quote and list markers), after a blank line or the
/// start of the text, outside an open code fence.
fn held_table(text: &str) -> Option<(usize, usize)> {
    let mut lines = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        lines.push((at, line));
        at += line.len() + 1;
    }
    let last = lines.len() - 1;
    let mut start = lines.len();
    let mut rows = 0;
    for (i, (_, line)) in lines.iter().enumerate().rev() {
        let rest = row_prefix(line).0;
        if rest.starts_with('|') {
            rows += 1;
        } else if !(i == last && rest.is_empty()) {
            // the unfinished last line may hold only its prefix so far
            break;
        }
        start = i;
    }
    if rows == 0 {
        return None;
    }
    let after_blank = start == 0
        || row_prefix(lines[start - 1].1).0.trim().is_empty()
        || row_prefix(lines[start].1).1;
    let fences = lines[..start]
        .iter()
        .filter(|(_, l)| {
            let rest = row_prefix(l).0;
            rest.starts_with("```") || rest.starts_with("~~~")
        })
        .count();
    (after_blank && fences % 2 == 0).then_some((lines[start].0, rows))
}

/// A table being collected: cells are lists of lines (a `<br>` splits them), header first.
struct Table {
    aligns: Vec<Alignment>,
    rows: Vec<Vec<Vec<Vec<Span<'static>>>>>,
    cell: Vec<Vec<Span<'static>>>,
    head: bool,
}

struct Renderer {
    width: usize,
    out: Vec<Line<'static>>,
    cur: Vec<Span<'static>>,
    styles: Vec<Style>,
    /// Block-quote / list indentation, outermost first.
    prefixes: Vec<String>,
    /// Next number per open list (`None` = bullets).
    lists: Vec<Option<u64>>,
    /// Marker for the first line of the current list item, and the index of its list's prefix,
    /// which becomes the marker's width once the marker is out.
    item_marker: Option<(String, usize)>,
    code: Option<(String, String)>,
    /// Open links: URL, index of their first span in `cur`, and whether to show the URL.
    links: Vec<(String, usize, bool)>,
    table: Option<Table>,
}

fn is_br(html: &str) -> bool {
    matches!(
        html.trim().to_ascii_lowercase().as_str(),
        "<br>" | "<br/>" | "<br />"
    )
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    cells(spans).iter().map(|&(c, _)| char_width(c)).sum()
}

impl Renderer {
    fn style(&self) -> Style {
        *self.styles.last().unwrap_or(&Style::new())
    }

    fn push_style(&mut self, f: impl FnOnce(Style) -> Style) {
        self.styles.push(f(self.style()));
    }

    fn text(&mut self, s: &str) {
        if let Some((_, body)) = &mut self.code {
            body.push_str(s);
        } else {
            self.cur.push(Span::styled(s.to_owned(), self.style()));
        }
    }

    fn blank(&mut self) {
        if self.out.last().is_some_and(|l| l.width() > 0) {
            self.out.push(Line::default());
        }
    }

    fn indent(&self) -> String {
        self.prefixes.concat()
    }

    /// A line break: a new line in a table cell, else the end of the current line.
    fn line_break(&mut self) {
        match &mut self.table {
            Some(t) => t.cell.push(std::mem::take(&mut self.cur)),
            None => self.flush(),
        }
    }

    /// Emit the pending inline spans as wrapped lines.
    fn flush(&mut self) {
        if self.cur.is_empty() && self.item_marker.is_none() {
            return;
        }
        let indent = self.indent();
        let (first, rest) = match self.item_marker.take() {
            Some((marker, at)) => {
                let pad = " ".repeat(marker.chars().count());
                let first = format!("{indent}{marker}");
                // every later line of the item, later paragraphs included, sits under the text
                if let Some(p) = self.prefixes.get_mut(at) {
                    p.clone_from(&pad);
                }
                (first, self.indent())
            }
            None => (indent.clone(), indent),
        };
        let spans = std::mem::take(&mut self.cur);
        self.out.extend(wrap_spans(
            spans,
            self.width,
            Span::styled(first, theme::dim()),
            Span::styled(rest, theme::dim()),
        ));
    }

    /// One dim line behind the current indentation.
    fn dim_line(&mut self, text: String) {
        let indent = Span::styled(self.indent(), theme::dim());
        self.out.extend(wrap_chars(
            vec![Span::styled(text, theme::dim())],
            self.width,
            indent.clone(),
            indent,
        ));
    }

    /// A code block (§4.3): indented two columns, no box and no language label, so copying it
    /// carries no frame.
    fn code_block(&mut self, lang: &str, body: &str) {
        self.blank();
        let gutter = Span::styled(format!("{}  ", self.indent()), theme::dim());
        code_rows(lang, body, self.width, &gutter, &mut self.out);
        self.blank();
    }

    fn table(&mut self, t: Table) {
        let indent = self.indent();
        let cols = t
            .rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(0)
            .max(t.aligns.len());
        if cols == 0 {
            return;
        }
        let mut natural = vec![1; cols];
        for row in &t.rows {
            for (c, cell) in row.iter().enumerate() {
                for line in cell {
                    natural[c] = natural[c].max(spans_width(line));
                }
            }
        }
        let borders = indent.chars().map(char_width).sum::<usize>() + 3 * cols + 1;
        match fit(&natural, self.width.saturating_sub(borders)) {
            Some(widths) => self.grid(&t, &widths, &indent),
            None => self.stacked(&t, cols),
        }
        self.blank();
    }

    fn grid(&mut self, t: &Table, widths: &[usize], indent: &str) {
        let dim = theme::dim();
        let rule = |l: &str, m: &str, r: &str| {
            let segs: Vec<String> = widths.iter().map(|w| "─".repeat(w + 2)).collect();
            let mut spans = vec![Span::styled(format!("{l}{}{r}", segs.join(m)), dim)];
            if !indent.is_empty() {
                spans.insert(0, Span::styled(indent.to_owned(), dim));
            }
            Line::from(spans)
        };
        // each row: per column, its wrapped lines
        let rows: Vec<Vec<Vec<Line<'static>>>> = t
            .rows
            .iter()
            .map(|row| {
                widths
                    .iter()
                    .enumerate()
                    .map(|(c, &w)| {
                        let lines = row.get(c).map_or(&[][..], Vec::as_slice);
                        let mut out: Vec<Line<'static>> = lines
                            .iter()
                            .flat_map(|l| wrap_spans(l.clone(), w, Span::raw(""), Span::raw("")))
                            .collect();
                        if out.is_empty() {
                            out.push(Line::default());
                        }
                        out
                    })
                    .collect()
            })
            .collect();
        let height = |row: &Vec<Vec<Line<'static>>>| row.iter().map(Vec::len).max().unwrap_or(1);
        let tall = rows.iter().skip(1).any(|r| height(r) > 1);
        self.out.push(rule("┌", "┬", "┐"));
        for (r, row) in rows.iter().enumerate() {
            if r == 1 || (r > 1 && tall) {
                self.out.push(rule("├", "┼", "┤"));
            }
            for i in 0..height(row) {
                let mut spans = Vec::new();
                if !indent.is_empty() {
                    spans.push(Span::styled(indent.to_owned(), dim));
                }
                spans.push(Span::styled("│ ", dim));
                for (c, &w) in widths.iter().enumerate() {
                    let line = row[c].get(i).cloned().unwrap_or_default();
                    let gap = w.saturating_sub(line.width());
                    let left = match t.aligns.get(c) {
                        Some(Alignment::Right) => gap,
                        Some(Alignment::Center) => gap / 2,
                        _ => 0,
                    };
                    spans.push(Span::raw(" ".repeat(left)));
                    spans.extend(line.spans);
                    spans.push(Span::raw(" ".repeat(gap - left)));
                    let end = if c + 1 == widths.len() {
                        " │"
                    } else {
                        " │ "
                    };
                    spans.push(Span::styled(end, dim));
                }
                self.out.push(Line::from(spans));
            }
        }
        self.out.push(rule("└", "┴", "┘"));
    }

    /// Too narrow for a grid: one `name: value` block per row.
    fn stacked(&mut self, t: &Table, cols: usize) {
        let header = t.rows.first().filter(|_| t.rows.len() > 1);
        let named = header.is_some_and(|h| h.iter().flatten().any(|l| spans_width(l) > 0));
        let body = if t.rows.len() > 1 {
            &t.rows[1..]
        } else {
            &t.rows[..]
        };
        let indent = self.indent();
        let first = Span::styled(indent.clone(), theme::dim());
        let rest = Span::styled(format!("{indent}  "), theme::dim());
        for (r, row) in body.iter().enumerate() {
            if r > 0 {
                let w = self.width.saturating_sub(first.width()).clamp(1, 40);
                self.dim_line("─".repeat(w));
            }
            for c in 0..cols {
                let bold = Style::new().add_modifier(Modifier::BOLD);
                let mut spans = match header.and_then(|h| h.get(c)).filter(|_| named) {
                    Some(name) => name.join(&Span::raw(" ")),
                    None => vec![Span::styled((c + 1).to_string(), bold)],
                };
                spans.push(Span::styled(": ", bold));
                let lines = row.get(c).map_or(&[][..], Vec::as_slice);
                if let Some(l) = lines.first() {
                    spans.extend(l.iter().cloned());
                }
                self.out
                    .extend(wrap_spans(spans, self.width, first.clone(), rest.clone()));
                for l in lines.iter().skip(1) {
                    self.out.extend(wrap_spans(
                        l.clone(),
                        self.width,
                        rest.clone(),
                        rest.clone(),
                    ));
                }
            }
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.text(&t),
            // §4.3: inline code in ink, its backticks quiet
            Event::Code(t) => {
                self.cur.push(Span::styled("`", theme::dim()));
                self.cur
                    .push(Span::styled(t.into_string(), theme::inline_code()));
                self.cur.push(Span::styled("`", theme::dim()));
            }
            Event::Html(t) | Event::InlineHtml(t) if is_br(&t) => self.line_break(),
            Event::Html(t) | Event::InlineHtml(t) => self.text(&t),
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.line_break(),
            // §4.26: the compaction rule is the one rule drawn; a break in prose is a blank line
            Event::Rule => {
                self.flush();
                self.blank();
            }
            Event::TaskListMarker(done) => self.text(if done { "[x] " } else { "[ ] " }),
            Event::FootnoteReference(t) => self.text(&format!("[{t}]")),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.text(&t),
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { .. } => {
                self.flush();
                self.blank();
                // §3.2: headings bold, every level; no underline, no hue
                self.push_style(|_| theme::heading());
            }
            Tag::BlockQuote(_) => {
                self.flush();
                // the model's quote: the quiet `│`, upright (§3.2: italic is never for quotes)
                self.prefixes.push("│ ".to_owned());
                self.push_style(|s| s);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(start) => {
                self.flush();
                self.prefixes.push(String::new());
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                let depth = self.lists.len();
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => match depth {
                        1 => "• ",
                        2 => "◦ ",
                        _ => "▪ ",
                    }
                    .to_owned(),
                };
                let at = self.prefixes.len() - 1;
                self.prefixes[at].clear();
                self.item_marker = Some((marker, at));
            }
            Tag::Table(aligns) => {
                self.flush();
                self.table = Some(Table {
                    aligns,
                    rows: Vec::new(),
                    cell: Vec::new(),
                    head: false,
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.rows.push(Vec::new());
                    t.head = matches!(tag, Tag::TableHead);
                }
            }
            Tag::TableCell => {}
            Tag::Emphasis => self.push_style(|s| s.add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.push_style(|s| s.add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => self.push_style(|s| s.add_modifier(Modifier::CROSSED_OUT)),
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let show = !matches!(link_type, LinkType::Autolink | LinkType::Email);
                self.links
                    .push((dest_url.into_string(), self.cur.len(), show));
                // no hue and no underline (§3.2, §3.3): the address follows, quiet
                self.push_style(|s| s);
            }
            Tag::Image { .. } => {
                self.push_style(|_| theme::dim());
                self.text("[image: ");
            }
            _ => self.push_style(|s| s),
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.flush();
                if self.lists.is_empty() {
                    self.blank();
                }
            }
            TagEnd::Heading(_) => {
                self.styles.pop();
                self.flush();
                // no rule under a heading: the compaction rule is the one drawn (§4.26)
                self.blank();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.prefixes.pop();
                self.styles.pop();
                self.blank();
            }
            TagEnd::CodeBlock => {
                if let Some((lang, body)) = self.code.take() {
                    self.code_block(&lang, &body);
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                self.prefixes.pop();
                if self.lists.is_empty() {
                    self.blank();
                }
            }
            TagEnd::Item => self.flush(),
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    self.table(t);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {}
            TagEnd::TableCell => {
                if let Some(t) = &mut self.table {
                    let mut cell = std::mem::take(&mut t.cell);
                    cell.push(std::mem::take(&mut self.cur));
                    if t.head {
                        for span in cell.iter_mut().flatten() {
                            span.style = span.style.add_modifier(Modifier::BOLD);
                        }
                    }
                    if let Some(row) = t.rows.last_mut() {
                        row.push(cell);
                    }
                }
            }
            TagEnd::Link => {
                self.styles.pop();
                if let Some((url, from, show)) = self.links.pop() {
                    let text: String = self.cur[from.min(self.cur.len())..]
                        .iter()
                        .map(|s| s.content.as_ref())
                        .collect();
                    if show && !url.is_empty() && text != url {
                        self.cur
                            .push(Span::styled(format!(" ({url})"), theme::dim()));
                    }
                }
            }
            TagEnd::Image => {
                self.text("]");
                self.styles.pop();
            }
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::FootnoteDefinition
            | TagEnd::HtmlBlock
            | TagEnd::MetadataBlock(_)
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::Superscript
            | TagEnd::Subscript => {
                self.styles.pop();
            }
        }
    }
}

/// Column widths for a grid in `avail` cells, or `None` when it is too narrow for one. Natural
/// widths when they fit; else water-fill: columns narrower than an equal share keep their width,
/// the rest share what is left (the remainder one cell each, left first).
fn fit(natural: &[usize], avail: usize) -> Option<Vec<usize>> {
    if natural.iter().sum::<usize>() <= avail {
        return Some(natural.to_vec());
    }
    let mut widths = natural.to_vec();
    let mut open: Vec<usize> = (0..natural.len()).collect();
    let mut pool = avail;
    loop {
        let share = pool / open.len();
        let (keep, rest): (Vec<usize>, Vec<usize>) =
            open.iter().partition(|&&c| natural[c] <= share);
        if keep.is_empty() {
            break;
        }
        pool -= keep.iter().map(|&c| natural[c]).sum::<usize>();
        open = rest;
    }
    // `open` is never empty here: if every column kept its width, the natural widths fit
    let share = pool / open.len();
    if share < 4 {
        return None;
    }
    let extra = pool % open.len();
    for (i, &c) in open.iter().enumerate() {
        widths[c] = share + usize::from(i < extra);
    }
    Some(widths)
}

/// Plain text (may contain newlines) → wrapped lines in one style.
pub(crate) fn plain(
    text: &str,
    style: Style,
    width: usize,
    first: Span<'static>,
    rest: Span<'static>,
) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let mut prefix = first;
    for raw in text.split('\n') {
        out.extend(wrap_spans(
            vec![Span::styled(raw.to_owned(), style)],
            width,
            prefix,
            rest.clone(),
        ));
        prefix = rest.clone();
    }
    out
}

type Cells = Vec<(char, Style)>;

/// Model text is untrusted: control characters (a tab becomes 4 spaces), bidi controls and
/// marks, and line separators never reach the terminal, so widths match what is drawn. ZWJ
/// stays, or emoji sequences would split into their parts.
fn cells(spans: &[Span<'_>]) -> Cells {
    let mut out = Vec::new();
    for span in spans {
        for c in span.content.chars() {
            match c {
                '\t' => out.extend(std::iter::repeat_n((' ', span.style), 4)),
                '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{061C}'
                | '\u{2028}'
                | '\u{2029}' => {}
                c if c.is_control() => {}
                c => out.push((c, span.style)),
            }
        }
    }
    out
}

/// Display width of one char. shortcut: per-char, so ZWJ emoji sequences count as their parts;
/// switch to grapheme clusters if that shows up in practice.
fn char_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

/// Greedy word wrap by display width. `first`/`rest` prefix the first and continuation lines.
pub(crate) fn wrap_spans(
    spans: Vec<Span<'static>>,
    width: usize,
    first: Span<'static>,
    rest: Span<'static>,
) -> Vec<Line<'static>> {
    wrap(cells(&spans), width, first, rest, true)
}

/// Wrap at any character (code, diffs).
pub(crate) fn wrap_chars(
    spans: Vec<Span<'static>>,
    width: usize,
    first: Span<'static>,
    rest: Span<'static>,
) -> Vec<Line<'static>> {
    wrap(cells(&spans), width, first, rest, false)
}

fn wrap(
    cells: Cells,
    width: usize,
    first: Span<'static>,
    rest: Span<'static>,
    words: bool,
) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let mut prefix = fit_prefix(first, width);
    let rest = fit_prefix(rest, width);
    let mut start = 0;
    loop {
        let avail = width.saturating_sub(prefix.width()).max(1);
        let (mut w, mut end, mut brk) = (0, start, None);
        while end < cells.len() {
            let cw = char_width(cells[end].0);
            if w + cw > avail {
                break;
            }
            if words && cells[end].0 == ' ' {
                brk = Some(end);
            }
            w += cw;
            end += 1;
        }
        let (line_end, next) = if end >= cells.len() {
            (cells.len(), cells.len())
        } else if end == start {
            (start + 1, start + 1) // a wide char that does not fit even alone
        } else {
            match brk {
                Some(b) if b > start => (b, b + 1),
                _ => (end, end),
            }
        };
        out.push(build_line(prefix, &cells[start..line_end]));
        if next >= cells.len() {
            return out;
        }
        prefix = rest.clone();
        start = next;
    }
}

/// Cut a prefix that leaves no room for text on a narrow screen, keeping one cell for it.
fn fit_prefix(prefix: Span<'static>, width: usize) -> Span<'static> {
    if prefix.width() < width {
        return prefix;
    }
    let mut w = 0;
    let kept: String = prefix
        .content
        .chars()
        .take_while(|&c| {
            w += char_width(c);
            w < width
        })
        .collect();
    Span::styled(kept, prefix.style)
}

fn build_line(prefix: Span<'static>, cells: &[(char, Style)]) -> Line<'static> {
    let mut spans = Vec::new();
    if !prefix.content.is_empty() {
        spans.push(prefix);
    }
    let mut buf = String::new();
    let mut style = None;
    for &(c, s) in cells {
        if style.is_some_and(|st| st != s) {
            spans.push(Span::styled(
                std::mem::take(&mut buf),
                style.unwrap_or_default(),
            ));
        }
        style = Some(s);
        buf.push(c);
    }
    if !buf.is_empty() {
        spans.push(Span::styled(buf, style.unwrap_or_default()));
    }
    Line::from(spans)
}

#[cfg(test)]
pub(crate) fn line_text(line: &Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(line_text).collect()
    }

    #[test]
    fn wrap_width() {
        // wide (CJK, 2 cells each) and emoji characters wrap by display width
        let lines = plain(
            "日本語のテキスト",
            Style::new(),
            6,
            Span::raw(""),
            Span::raw(""),
        );
        assert_eq!(texts(&lines), ["日本語", "のテキ", "スト"]);
        for l in &lines {
            assert!(l.width() <= 6);
        }
        let lines = plain(
            "ab 🦀🦀🦀 cd",
            Style::new(),
            5,
            Span::raw(""),
            Span::raw(""),
        );
        assert_eq!(texts(&lines), ["ab", "🦀🦀", "🦀 cd"]);
        // a wide char never splits and never exceeds a 1-column budget forever
        let lines = plain("日日", Style::new(), 1, Span::raw(""), Span::raw(""));
        assert_eq!(texts(&lines), ["日", "日"]);
        // word wrap with continuation prefix
        let lines = plain(
            "hello wonderful world",
            Style::new(),
            12,
            Span::raw("> "),
            Span::raw("  "),
        );
        assert_eq!(texts(&lines), ["> hello", "  wonderful", "  world"]);
    }

    #[test]
    fn markdown_blocks() {
        let md = "# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n\n1. a\n2. b\n\n```rust\nfn main() {}\n```\n";
        let lines = texts(&render(md, 40, false));
        assert_eq!(
            lines,
            [
                "Title",
                "",
                "Some bold and `code`.",
                "",
                "• one",
                "• two",
                "",
                "1. a",
                "2. b",
                "",
                "  fn main() {}",
            ]
        );
    }

    #[test]
    fn unterminated_fence_is_code() {
        let lines = render("Here:\n\n```python\nprint('hi')\nx = [", 40, true);
        let texts = texts(&lines);
        assert_eq!(texts, ["Here:", "", "  print('hi')", "  x = ["]);
        // §3.2: code by weight, not hue: keywords bold, comments quiet, the rest ink
        let lines = render(
            "```rust
fn f() {} // done
```",
            40,
            false,
        );
        let style = |text: &str| {
            let spans = lines[0].spans.iter();
            spans
                .clone()
                .find(|s| s.content.contains(text))
                .map(|s| s.style)
        };
        assert_eq!(style("fn"), Some(theme::style(Role::Strong)));
        assert_eq!(style("done"), Some(theme::style(Role::Quiet)));
        assert_eq!(style("f()").or(style("f")), Some(theme::style(Role::Ink)));
    }

    /// Rendered text at 80 and 40 columns, one snapshot each, after checking no line is wider.
    fn snap(name: &str, md: &str) {
        for width in [80, 40] {
            let lines = render(md, width, false);
            for l in &lines {
                assert!(l.width() <= width, "{name} at {width}: {:?}", line_text(l));
            }
            insta::assert_snapshot!(format!("{name}_{width}"), texts(&lines).join("\n"));
        }
    }

    const TABLE: &str = "| Crate | Purpose | Lines |\n|:---|:---:|---:|\n| `hae-core` | the **agent loop**, permissions and [docs](http://x) | 12000 |\n| hae-tui | ratatui 前端 🦀 | 4000 |\n";

    #[test]
    fn md_table() {
        snap("md_table", TABLE);
        let lines = render(TABLE, 80, false);
        let t = texts(&lines);
        // right-aligned numbers, centred header, bold header, inline styles kept in cells
        assert!(t.iter().any(|l| l.ends_with("│ 12000 │")));
        assert!(t.iter().any(|l| l.ends_with("│  4000 │")));
        let header = &lines[1];
        assert!(
            header
                .spans
                .iter()
                .filter(|s| s.content.trim() == "Crate")
                .all(|s| s.style.add_modifier.contains(Modifier::BOLD))
        );
        assert!(
            lines
                .iter()
                .flat_map(|l| &l.spans)
                .any(|s| s.content == "hae-core" && s.style == theme::inline_code())
        );
        assert!(t.iter().any(|l| l.contains("docs (http://x)")));
    }

    #[test]
    fn md_table_wrap() {
        let md = "| Name | Note |\n|---|---|\n| quicksort | in place, fast on average, but its worst case is quadratic on sorted input unless the pivot is chosen with care |\n| merge | stable |\n";
        snap("md_table_wrap", md);
        let t = texts(&render(md, 80, false));
        // a body row more than one line tall puts a rule between every body row
        assert_eq!(t.iter().filter(|l| l.starts_with('├')).count(), 2);
    }

    #[test]
    fn md_table_stacked() {
        let md = "| Name | Average | Worst | Stable | Note |\n|---|---|---|---|---|\n| quicksort | n log n | n² | no | fast in practice |\n| merge sort | n log n | n log n | yes | needs memory |\n";
        let lines = texts(&render(md, 24, false));
        insta::assert_snapshot!("md_table_stacked_24", lines.join("\n"));
        assert!(lines.iter().all(|l| !l.contains('│')));
        assert_eq!(lines[0], "Name: quicksort");
        // an empty header row numbers the fields
        let lines = texts(&render("| | |\n|---|---|\n| a | b |\n", 8, false));
        assert_eq!(lines, ["1: a", "2: b"]);
        snap("md_table_stacked", md);
    }

    #[test]
    fn md_table_in_quote_and_list() {
        let md = "> | a | b |\n> |---|---|\n> | 1 | 2 |\n\n- item\n\n  | x | y |\n  |---|---|\n  | 3 | 4 |\n";
        snap("md_table_in_quote_and_list", md);
        let t = texts(&render(md, 80, false));
        assert!(t.contains(&"│ ┌───┬───┐".to_owned()));
        assert!(t.contains(&"  ┌───┬───┐".to_owned()));
    }

    #[test]
    fn md_headings() {
        let md = "# One\n\n## Two\n\n### Three\n\n#### Four\n";
        snap("md_headings", md);
        let lines = render(md, 80, false);
        let style = |text: &str| {
            let l = lines.iter().find(|l| line_text(l) == text).unwrap();
            l.spans[0].style.add_modifier
        };
        // TD2 (§3.2, §4.3): every heading bold, no underline, no italic, no rule under it
        for h in ["One", "Two", "Three", "Four"] {
            assert!(style(h).contains(Modifier::BOLD), "{h}");
            assert!(
                !style(h).intersects(Modifier::UNDERLINED | Modifier::ITALIC),
                "{h}"
            );
        }
        assert!(texts(&lines).iter().all(|l| !l.contains('━')));
        assert!(texts(&lines).iter().all(|l| !l.contains('#')));
    }

    #[test]
    fn md_lists() {
        let md = "- a\n  - b\n    - c\n      - d\n- e\n\n  second paragraph of e, long enough to wrap at forty columns\n\n7. seven\n8. eight\n";
        snap("md_lists", md);
        let t = texts(&render(md, 40, false));
        assert!(t.contains(&"  ◦ b".to_owned()) && t.contains(&"    ▪ c".to_owned()));
        assert!(t.contains(&"7. seven".to_owned()));
        assert!(t.iter().any(|l| l.starts_with("  second")));
    }

    #[test]
    fn md_quote_rule() {
        snap(
            "md_quote_rule",
            "> quoted text that is long enough to wrap at forty columns\n\n---\n\nafter",
        );
    }

    #[test]
    fn md_code() {
        snap(
            "md_code",
            "```rust\nfn main() { println!(\"a line long enough to wrap at forty columns\"); }\n```\n\n```\nplain\n```\n",
        );
    }

    #[test]
    fn md_links_images_br() {
        let md = "See [the docs](https://example.com/docs) and <https://example.com>.\n\n![a crab](crab.png)\n\nline one<br>line two\n\n| a |\n|---|\n| x<br/>y |\n\n<details>kept</details>\n";
        snap("md_links_images_br", md);
        let t = texts(&render(md, 80, false));
        assert!(t.contains(
            &"See the docs (https://example.com/docs) and https://example.com.".to_owned()
        ));
        assert!(t.contains(&"[image: a crab]".to_owned()));
        assert!(t.contains(&"line one".to_owned()) && t.contains(&"line two".to_owned()));
        assert!(t.contains(&"│ x │".to_owned()) && t.contains(&"│ y │".to_owned()));
        assert!(t.iter().any(|l| l.contains("<details>")));
    }

    #[test]
    fn md_streaming_table_is_held_back() {
        let head = "Intro\n\n| a | b |\n";
        let cuts = [
            head.to_owned(),
            format!("{head}|---|---|\n"),
            format!("{head}|---|---|\n| 1 | 2"),
            format!("{head}|---|---|\n| 1 | 2 |\n"),
        ];
        for (i, text) in cuts.iter().enumerate() {
            let held = texts(&render(text, 40, true));
            assert_eq!(held.first().map(String::as_str), Some("Intro"));
            assert!(
                held.last().unwrap().starts_with("⋯ table ("),
                "{i}: {held:?}"
            );
            assert!(held.iter().all(|l| !l.contains('|') && !l.contains('│')));
        }
        assert_eq!(texts(&render(&cuts[2], 40, true))[2], "⋯ table (3 rows)");
        // not streaming: drawn as far as it got; a header alone is a paragraph
        assert!(
            texts(&render(&cuts[2], 40, false))
                .iter()
                .any(|l| l.starts_with('┌'))
        );
        assert!(texts(&render(&cuts[0], 40, false)).contains(&"| a | b |".to_owned()));
        // a line after the table releases it
        let done = texts(&render(&format!("{}\nafter", cuts[3]), 40, true));
        assert!(done.iter().any(|l| l.starts_with('┌')) && done.last().unwrap() == "after");
        // inside a quote and a list item
        for text in [
            "> | a | b |\n> |---|---|\n> | 1 |",
            "- x\n\n  | a | b |\n  |---|",
            "- | a | b |\n  |---|",
            "> | a |\n>",
        ] {
            let held = texts(&render(text, 40, true));
            assert!(
                held.last().unwrap().starts_with("⋯ table"),
                "{text:?}: {held:?}"
            );
            assert!(
                texts(&render(text, 40, false))
                    .iter()
                    .all(|l| !l.starts_with('⋯'))
            );
        }
        // pipes inside an open fence are code, not a table
        let fence = "```\n\n| a | b |\n|---|";
        let lines = texts(&render(fence, 40, true));
        assert!(lines.contains(&"  | a | b |".to_owned()), "{lines:?}");
    }

    #[test]
    fn controls_and_bidi_are_stripped() {
        let md = "esc \x1b[2J here\x07 rtl\u{202E}x\u{200F}y\u{2028}z a\u{200D}b [l\u{202E}](http://e\u{1b}vil) ![i\u{2066}m](x.png)\n\n| c\u{202E} |\n|---|\n| d\u{7} |\n";
        for width in [80, 12] {
            let lines = render(md, width, false);
            let all = texts(&lines).join("\n");
            for bad in [
                '\x1b', '\x07', '\u{202E}', '\u{200F}', '\u{2028}', '\u{2066}',
            ] {
                assert!(!all.contains(bad), "{bad:?} in {all:?}");
            }
            assert!(all.contains('\u{200D}'));
            assert!(all.contains("[2J"));
            for l in &lines {
                let drawn: usize = line_text(l).chars().map(char_width).sum();
                assert_eq!(l.width(), drawn);
                assert!(l.width() <= width);
            }
        }
    }

    #[test]
    fn no_line_wider_than_the_width() {
        // shortcut: ASCII and box-drawing only; a 2-cell glyph cannot fit in one column
        let md = "# A heading long enough to wrap\n\nSome *text* with `code` and [a link](http://example.com/a/long/path).\n\n> quoted\n> - with a list item that wraps\n>   > and a nested quote\n\n1. one\n   - two\n     ```rust\n     let x = 1; // a comment that wraps\n     ```\n\n| Name | Average | Worst | Note |\n|:---|:---:|---:|---|\n| quicksort | n log n | n^2 | fast in practice, worst on sorted input |\n| merge | n log n | n log n | stable |\n\n- | t | u |\n  |---|---|\n  | 1 | 2 |\n\n---\n\nend";
        for width in 1..=100 {
            for streaming in [false, true] {
                for l in render(md, width, streaming) {
                    assert!(l.width() <= width, "{width}: {:?}", line_text(&l));
                }
            }
        }
    }

    #[test]
    fn water_fill() {
        assert_eq!(fit(&[3, 5], 10), Some(vec![3, 5]));
        // narrow columns keep their width, the wide ones share the rest, remainder left first
        assert_eq!(fit(&[3, 50, 40], 30), Some(vec![3, 14, 13]));
        assert_eq!(fit(&[9, 47, 5], 11), None);
    }
}
