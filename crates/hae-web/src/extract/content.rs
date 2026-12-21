//! Main content (§3.6, [A21]): `dom_smoothie` (a Readability port) on the DOM after hidden removal, behind this
//! one function so 0.3.1 can swap it. Fallbacks when its result is under 200 characters: `<main>`, `<article>`,
//! `[role=main]`; then the largest text block; then the whole body.

use hae_net::Url;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

use super::dom;

/// Text shorter than this is not a main content.
pub const MIN_TEXT: usize = 200;
/// `dom_smoothie` gives up above this many elements (the fallbacks then run): bounds its time.
const MAX_ELEMENTS: usize = 60_000;

/// Where the content came from, for tests and the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Readability,
    Landmark,
    LargestBlock,
    Body,
}

fn text_len(n: &Handle) -> usize {
    dom::text(n).chars().filter(|c| !c.is_whitespace()).count()
}

/// The main content: a node to emit markdown from, the DOM that owns it when it is a new one (dropping an `RcDom`
/// empties every node below its document, so it must outlive `node`), and how it was found.
pub struct Content {
    pub node: Handle,
    pub source: Source,
    pub _dom: Option<RcDom>,
}

/// The main content of the cleaned page `clean_html` (already serialised depth-capped by `dom::serialize`).
/// `body` is the cleaned DOM's body (for the fallbacks).
pub fn main_content(clean_html: &str, body: &Handle, url: &Url) -> Content {
    let cfg = dom_smoothie::Config {
        keep_classes: true,
        max_elements_to_parse: MAX_ELEMENTS,
        ..Default::default()
    };
    let article = dom_smoothie::Readability::new(clean_html, Some(url.as_str()), Some(cfg))
        .ok()
        .and_then(|mut r| r.parse().ok());
    if let Some(a) = article
        && a.text_content
            .chars()
            .filter(|c| !c.is_whitespace())
            .count()
            >= MIN_TEXT
    {
        let d = dom::parse(&a.content);
        return Content {
            node: dom::body(&d),
            source: Source::Readability,
            _dom: Some(d),
        };
    }
    let all = dom::descendants(body);
    let landmark = all.iter().find(|n| {
        (matches!(dom::name(n), "main" | "article")
            || dom::attr(n, "role").is_some_and(|r| r.eq_ignore_ascii_case("main")))
            && text_len(n) >= MIN_TEXT
    });
    if let Some(n) = landmark {
        return Content {
            node: n.clone(),
            source: Source::Landmark,
            _dom: None,
        };
    }
    // the element whose own text (direct text and `<p>` children) is largest
    let own = |n: &Handle| -> usize {
        dom::children(n)
            .iter()
            .map(|c| match &c.data {
                NodeData::Text { contents } => contents.borrow().trim().chars().count(),
                NodeData::Element { .. } if dom::name(c) == "p" => text_len(c),
                _ => 0,
            })
            .sum()
    };
    let best = all
        .iter()
        .filter(|n| matches!(n.data, NodeData::Element { .. }))
        .max_by_key(|n| own(n));
    match best {
        Some(n) if own(n) >= MIN_TEXT => Content {
            node: n.clone(),
            source: Source::LargestBlock,
            _dom: None,
        },
        _ => Content {
            node: body.clone(),
            source: Source::Body,
            _dom: None,
        },
    }
}
