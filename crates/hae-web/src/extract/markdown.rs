//! Our own markdown emitter (§3.6): headings, heading paths, lists, pipe tables (50 rows × 12 columns), fenced code
//! with its language, inline code, the first 40 links as `[text](absolute url)`, images as their `alt` text. The
//! same walk without markup gives `format: text`. Recursion stops at [`dom::MAX_DEPTH`]; deeper nodes give text.

use hae_net::Url;
use markup5ever_rcdom::{Handle, NodeData};

use super::dom::{self, MAX_DEPTH};

pub const MAX_LINKS: usize = 40;
pub const MAX_ROWS: usize = 50;
pub const MAX_COLS: usize = 12;
/// Characters of extracted text kept per page (§3.6, S4).
pub const MAX_CHARS: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Heading(u8),
    Para,
    List,
    Code,
    Table,
    Rule,
}

/// One block of the page: markdown and plain text of the same content, with where it sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub md: String,
    pub text: String,
    /// Headings above this block, outermost first.
    pub heading_path: Vec<String>,
    /// The nearest element `id` at or before this block.
    pub anchor: Option<String>,
}

const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "center",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "html",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "ul",
];

pub struct Emitter<'a> {
    base: &'a Url,
    pub blocks: Vec<Block>,
    /// Every http(s) link of the content, resolved (the real destination, not the text).
    pub links: Vec<Url>,
    links_shown: usize,
    headings: Vec<(u8, String)>,
    anchor: Option<String>,
    md: String,
    text: String,
    chars: usize,
    quote: usize,
}

/// A line-break marker inside an inline buffer (controls were stripped from page text, so it cannot clash).
const BR: char = '\u{1}';

fn tidy(s: &str) -> String {
    s.split(BR)
        .map(dom::collapse)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

impl<'a> Emitter<'a> {
    pub fn new(base: &'a Url) -> Self {
        Emitter {
            base,
            blocks: Vec::new(),
            links: Vec::new(),
            links_shown: 0,
            headings: Vec::new(),
            anchor: None,
            md: String::new(),
            text: String::new(),
            chars: 0,
            quote: 0,
        }
    }

    pub fn full(&self) -> bool {
        self.chars >= MAX_CHARS
    }

    fn push(&mut self, kind: BlockKind, md: String, text: String) {
        if text.trim().is_empty() && kind != BlockKind::Rule || self.full() {
            return;
        }
        let md = if self.quote > 0 {
            md.lines()
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            md
        };
        self.chars += text.chars().count();
        self.blocks.push(Block {
            kind,
            md,
            text,
            heading_path: self.headings.iter().map(|(_, h)| h.clone()).collect(),
            anchor: self.anchor.clone(),
        });
    }

    fn flush(&mut self) {
        let (md, text) = (
            tidy(&std::mem::take(&mut self.md)),
            tidy(&std::mem::take(&mut self.text)),
        );
        self.push(BlockKind::Para, md, text);
    }

    fn note_id(&mut self, node: &Handle) {
        if let Some(id) = dom::attr(node, "id")
            .map(|i| i.trim().to_string())
            .filter(|i| !i.is_empty() && i.len() <= 200)
        {
            self.anchor = Some(id);
        }
    }

    /// Walks `node` (a block container) and everything below it.
    pub fn walk(&mut self, node: &Handle) {
        self.block(node, 0);
        self.flush();
    }

    fn block(&mut self, node: &Handle, depth: usize) {
        if self.full() {
            return;
        }
        if depth > MAX_DEPTH {
            let t = dom::text(node);
            self.md.push_str(&t);
            self.text.push_str(&t);
            return;
        }
        match &node.data {
            NodeData::Text { contents } => {
                let t = contents.borrow().to_string();
                self.md.push_str(&t);
                self.text.push_str(&t);
                return;
            }
            NodeData::Element { .. } => {}
            NodeData::Document => {
                for c in dom::children(node) {
                    self.block(&c, depth + 1);
                }
                return;
            }
            _ => return,
        }
        let tag = dom::name(node).to_string();
        if !BLOCKS.contains(&tag.as_str()) {
            let (mut md, mut text) = (String::new(), String::new());
            self.inline(node, depth, &mut md, &mut text);
            self.md.push_str(&md);
            self.text.push_str(&text);
            return;
        }
        self.flush();
        self.note_id(node);
        match tag.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                // the original level, when `dom_smoothie` renumbered the heading
                let level = dom::attr(node, "class")
                    .and_then(|c| {
                        c.split_whitespace()
                            .find_map(|k| k.strip_prefix(dom::LEVEL_CLASS)?.parse::<u8>().ok())
                    })
                    .filter(|l| (1..=6).contains(l))
                    .unwrap_or(tag.as_bytes()[1] - b'0');
                let (mut md, mut text) = (String::new(), String::new());
                self.inline_children(node, depth, &mut md, &mut text);
                let (md, text) = (
                    dom::collapse(&md.replace(BR, " ")),
                    dom::collapse(&text.replace(BR, " ")),
                );
                if text.is_empty() {
                    return;
                }
                self.headings.retain(|(l, _)| *l < level);
                self.headings
                    .push((level, text.chars().take(200).collect()));
                self.push(
                    BlockKind::Heading(level),
                    format!("{} {md}", "#".repeat(level as usize)),
                    text,
                );
            }
            "pre" => self.code(node),
            "table" => self.table(node, depth),
            "ul" | "ol" => {
                let (mut md, mut text) = (Vec::new(), Vec::new());
                self.list(node, depth, 0, &mut md, &mut text);
                self.push(BlockKind::List, md.join("\n"), text.join("\n"));
            }
            "hr" => self.push(BlockKind::Rule, "---".into(), String::new()),
            "blockquote" => {
                self.quote += 1;
                self.children(node, depth);
                self.flush();
                self.quote -= 1;
            }
            _ => {
                self.children(node, depth);
                self.flush();
            }
        }
    }

    fn children(&mut self, node: &Handle, depth: usize) {
        for c in dom::children(node) {
            self.block(&c, depth + 1);
        }
    }

    fn inline_children(&mut self, node: &Handle, depth: usize, md: &mut String, text: &mut String) {
        for c in dom::children(node) {
            self.inline(&c, depth + 1, md, text);
        }
    }

    fn inline(&mut self, node: &Handle, depth: usize, md: &mut String, text: &mut String) {
        if depth > MAX_DEPTH {
            let t = dom::text(node);
            md.push_str(&t);
            text.push_str(&t);
            return;
        }
        match &node.data {
            NodeData::Text { contents } => {
                let t = contents.borrow();
                md.push_str(&t);
                text.push_str(&t);
                return;
            }
            NodeData::Element { .. } => {}
            _ => return,
        }
        self.note_id(node);
        match dom::name(node) {
            "br" => {
                md.push(BR);
                text.push(BR);
            }
            "img" => {
                if let Some(alt) = dom::attr(node, "alt")
                    .map(|a| dom::collapse(&a))
                    .filter(|a| !a.is_empty())
                {
                    md.push_str(&alt);
                    text.push_str(&alt);
                }
            }
            "a" => {
                let (mut m, mut t) = (String::new(), String::new());
                self.inline_children(node, depth, &mut m, &mut t);
                let target = dom::attr(node, "href")
                    .and_then(|h| self.base.join(h.trim()).ok())
                    .filter(|u| matches!(u.scheme(), "http" | "https"));
                let label = dom::collapse(&m.replace(BR, " "));
                match target {
                    Some(u) if !label.is_empty() => {
                        if self.links_shown < MAX_LINKS {
                            self.links_shown += 1;
                            md.push_str(&format!(
                                "[{}]({})",
                                label.replace(['[', ']'], ""),
                                u.as_str().replace(' ', "%20").replace(')', "%29")
                            ));
                        } else {
                            md.push_str(&m);
                        }
                        if !self.links.contains(&u) {
                            self.links.push(u);
                        }
                    }
                    _ => md.push_str(&m),
                }
                text.push_str(&t);
            }
            "code" | "kbd" | "samp" | "tt" => {
                let t = dom::collapse(&dom::text(node));
                if !t.is_empty() {
                    // CommonMark: a code span holding a backtick takes a longer fence and inner spaces
                    let longest = t.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                    let fence = "`".repeat(longest + 1);
                    let pad = if longest > 0 { " " } else { "" };
                    md.push_str(&format!("{fence}{pad}{t}{pad}{fence}"));
                    text.push_str(&t);
                }
            }
            "strong" | "b" | "em" | "i" => {
                let (mut m, mut t) = (String::new(), String::new());
                self.inline_children(node, depth, &mut m, &mut t);
                let mark = if matches!(dom::name(node), "strong" | "b") {
                    "**"
                } else {
                    "*"
                };
                let inner = dom::collapse(&m);
                if !inner.is_empty() {
                    md.push_str(&format!("{mark}{inner}{mark}"));
                }
                text.push_str(&t);
            }
            // cells of a table nested in a cell: separated, never glued together
            "td" | "th" => {
                self.inline_children(node, depth, md, text);
                md.push(' ');
                text.push(' ');
            }
            // a block inside an inline element: its text, on its own line
            "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre"
            | "table" => {
                md.push(BR);
                text.push(BR);
                self.inline_children(node, depth, md, text);
                md.push(BR);
                text.push(BR);
            }
            _ => self.inline_children(node, depth, md, text),
        }
    }

    fn code(&mut self, node: &Handle) {
        let lang = std::iter::once(node.clone())
            .chain(dom::find(node, "code"))
            .filter_map(|n| dom::attr(&n, "class"))
            .flat_map(|c| c.split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .find_map(|c| {
                ["language-", "lang-", "highlight-source-", "highlight-"]
                    .iter()
                    .find_map(|p| c.strip_prefix(p).map(str::to_string))
            })
            .filter(|l| {
                l.len() <= 30
                    && l.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "+-#_.".contains(c))
            })
            .unwrap_or_default();
        let body = dom::text(node);
        let body = body.trim_matches('\n').to_string();
        let mut fence = "```".to_string();
        while body.contains(&fence) {
            fence.push('`');
        }
        self.push(
            BlockKind::Code,
            format!("{fence}{lang}\n{body}\n{fence}"),
            body.clone(),
        );
    }

    /// Rows of `table` itself (not of a nested table).
    fn rows(table: &Handle) -> Vec<Handle> {
        let mut rows = Vec::new();
        for c in dom::children(table) {
            match dom::name(&c) {
                "tr" => rows.push(c),
                "thead" | "tbody" | "tfoot" => rows.extend(
                    dom::children(&c)
                        .into_iter()
                        .filter(|r| dom::name(r) == "tr"),
                ),
                _ => {}
            }
        }
        rows
    }

    fn table(&mut self, node: &Handle, depth: usize) {
        let rows = Self::rows(node);
        let mut grid: Vec<Vec<String>> = Vec::new();
        let mut header = false;
        for (i, r) in rows.iter().take(MAX_ROWS + 1).enumerate() {
            let cells: Vec<Handle> = dom::children(r)
                .into_iter()
                .filter(|c| matches!(dom::name(c), "td" | "th"))
                .collect();
            if i == 0 {
                header = cells.iter().all(|c| dom::name(c) == "th") && !cells.is_empty();
            }
            let row = cells
                .iter()
                .take(MAX_COLS)
                .map(|c| {
                    let (mut m, mut t) = (String::new(), String::new());
                    self.inline_children(c, depth + 1, &mut m, &mut t);
                    dom::collapse(&m.replace(BR, " ")).replace('|', "\\|")
                })
                .collect::<Vec<_>>();
            grid.push(row);
        }
        let shown = if header { MAX_ROWS + 1 } else { MAX_ROWS };
        grid.truncate(shown);
        let more = rows.len().saturating_sub(grid.len());
        let width = grid.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 {
            return;
        }
        let line = |r: &Vec<String>| {
            format!(
                "| {} |",
                (0..width)
                    .map(|i| r.get(i).map_or("", String::as_str))
                    .collect::<Vec<_>>()
                    .join(" | ")
            )
        };
        let mut md = Vec::new();
        let (head, body) = if header {
            (grid[0].clone(), &grid[1..])
        } else {
            (vec![String::new(); width], &grid[..])
        };
        md.push(line(&head));
        md.push(format!("|{}|", vec!["---"; width].join("|")));
        md.extend(body.iter().map(line));
        let mut text: Vec<String> = grid
            .iter()
            .map(|r| r.join(" | ").replace("\\|", "|"))
            .collect();
        let cols = rows
            .iter()
            .map(|r| {
                dom::children(r)
                    .iter()
                    .filter(|c| matches!(dom::name(c), "td" | "th"))
                    .count()
            })
            .max()
            .unwrap_or(0);
        if cols > MAX_COLS {
            md.push(format!("({} more columns)", cols - MAX_COLS));
            text.push(format!("({} more columns)", cols - MAX_COLS));
        }
        if more > 0 {
            md.push(format!("({more} more rows)"));
            text.push(format!("({more} more rows)"));
        }
        self.push(BlockKind::Table, md.join("\n"), text.join("\n"));
    }

    fn list(
        &mut self,
        node: &Handle,
        depth: usize,
        indent: usize,
        md: &mut Vec<String>,
        text: &mut Vec<String>,
    ) {
        let ordered = dom::name(node) == "ol";
        let mut n = 0;
        for li in dom::children(node)
            .into_iter()
            .filter(|c| dom::name(c) == "li")
        {
            n += 1;
            self.note_id(&li);
            let (mut m, mut t) = (String::new(), String::new());
            let mut nested = Vec::new();
            for c in dom::children(&li) {
                if matches!(dom::name(&c), "ul" | "ol") && depth < MAX_DEPTH {
                    nested.push(c);
                } else {
                    self.inline(&c, depth + 2, &mut m, &mut t);
                }
            }
            let bullet = if ordered {
                format!("{n}.")
            } else {
                "-".to_string()
            };
            let pad = "  ".repeat(indent);
            let (m, t) = (
                dom::collapse(&m.replace(BR, " ")),
                dom::collapse(&t.replace(BR, " ")),
            );
            if !t.is_empty() || !nested.is_empty() {
                md.push(format!("{pad}{bullet} {m}"));
                text.push(format!("{pad}{t}"));
            }
            for l in nested {
                self.list(&l, depth + 2, indent + 1, md, text);
            }
        }
    }
}
