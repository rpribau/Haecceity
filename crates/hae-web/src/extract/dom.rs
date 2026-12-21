//! The DOM (html5ever + `markup5ever_rcdom`) and the walks over it. Every walk is iterative or stops at
//! [`MAX_DEPTH`] (S26): an untrusted document can never overflow the stack.

use std::rc::Rc;

use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, parse_document};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// Depth at which a walk stops descending; deeper elements contribute their text only.
pub const MAX_DEPTH: usize = 512;

pub fn parse(html: &str) -> RcDom {
    parse_document(RcDom::default(), ParseOpts::default()).one(html.to_string())
}

/// The lower-case local name of an element, or `""`.
pub fn name(node: &Handle) -> &str {
    match &node.data {
        NodeData::Element { name, .. } => &name.local,
        _ => "",
    }
}

pub fn attr(node: &Handle, key: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| &*a.name.local == key)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

pub fn children(node: &Handle) -> Vec<Handle> {
    node.children.borrow().clone()
}

/// Every node in document order (iterative pre-order), `node` included.
pub fn descendants(node: &Handle) -> Vec<Handle> {
    let mut out = Vec::new();
    let mut stack = vec![node.clone()];
    while let Some(n) = stack.pop() {
        stack.extend(n.children.borrow().iter().rev().cloned());
        out.push(n);
    }
    out
}

/// The first element named `tag`, in document order.
pub fn find(node: &Handle, tag: &str) -> Option<Handle> {
    descendants(node).into_iter().find(|n| name(n) == tag)
}

/// All text below `node` (iterative), as written.
pub fn text(node: &Handle) -> String {
    let mut s = String::new();
    for n in descendants(node) {
        if let NodeData::Text { contents } = &n.data {
            s.push_str(&contents.borrow());
        }
    }
    s
}

/// Text below `node` with a line break between text nodes (for short fragments such as `<noscript>`).
pub fn lines(node: &Handle) -> String {
    let mut s = String::new();
    for n in descendants(node) {
        if let NodeData::Text { contents } = &n.data {
            let t = collapse(&contents.borrow());
            if !t.is_empty() {
                s.push_str(&t);
                s.push('\n');
            }
        }
    }
    s
}

/// `s` cut to at most `n` bytes at a character boundary.
pub fn cut(s: &str, n: usize) -> &str {
    let mut i = n.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    &s[..i]
}

/// Whitespace collapsed to single spaces, trimmed.
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

fn escape(s: &str, attr: bool) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' if attr => o.push_str("&quot;"),
            '\u{a0}' => o.push_str("&nbsp;"),
            c => o.push(c),
        }
    }
    o
}

/// Class carrying a heading's original level through `dom_smoothie` (which turns `h1` into `h2`).
pub const LEVEL_CLASS: &str = "hae-level-";

/// Serialises `node` as HTML without recursion. Elements below [`MAX_DEPTH`] are dropped and only their
/// text is kept, so the output is never deeper than the cap. Comments and doctypes are not written. With
/// `mark_levels`, each heading gets the class `hae-level-N` of its level.
pub fn serialize(node: &Handle, mark_levels: bool) -> String {
    enum Step {
        Open(Handle, usize),
        Close(String),
    }
    let mut out = String::new();
    let mut stack = vec![Step::Open(node.clone(), 0)];
    while let Some(step) = stack.pop() {
        let (n, depth) = match step {
            Step::Close(tag) => {
                out.push_str("</");
                out.push_str(&tag);
                out.push('>');
                continue;
            }
            Step::Open(n, d) => (n, d),
        };
        match &n.data {
            NodeData::Text { contents } => out.push_str(&escape(&contents.borrow(), false)),
            NodeData::Element { name, attrs, .. } if depth < MAX_DEPTH => {
                let tag = name.local.to_string();
                out.push('<');
                out.push_str(&tag);
                let level = matches!(tag.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
                    .then(|| &tag[1..])
                    .filter(|_| mark_levels);
                if let Some(l) = level {
                    out.push_str(&format!(" class=\"{LEVEL_CLASS}{l}\""));
                }
                for a in attrs
                    .borrow()
                    .iter()
                    .filter(|a| level.is_none() || &*a.name.local != "class")
                {
                    out.push(' ');
                    out.push_str(&a.name.local);
                    out.push_str("=\"");
                    out.push_str(&escape(&a.value, true));
                    out.push('"');
                }
                out.push('>');
                if VOID.contains(&tag.as_str()) {
                    continue;
                }
                stack.push(Step::Close(tag));
                for c in n.children.borrow().iter().rev() {
                    stack.push(Step::Open(c.clone(), depth + 1));
                }
            }
            NodeData::Element { .. } => out.push_str(&escape(&text(&n), false)),
            NodeData::Document => {
                for c in n.children.borrow().iter().rev() {
                    stack.push(Step::Open(c.clone(), depth));
                }
            }
            _ => {}
        }
    }
    out
}

/// Removes `node` from its parent.
pub fn detach(node: &Handle) {
    let Some(parent) = node.parent.take().and_then(|w| w.upgrade()) else {
        return;
    };
    parent
        .children
        .borrow_mut()
        .retain(|c| !Rc::ptr_eq(c, node));
}

/// The `<body>` of a parsed document (html5ever always makes one).
pub fn body(dom: &RcDom) -> Handle {
    find(&dom.document, "body").unwrap_or_else(|| dom.document.clone())
}
