//! Hidden-content removal (§3.6, S3), run on the DOM before anything else reads it. A heuristic: stylesheets
//! are not evaluated; the framing of S1-S3 is the real defence. Every removal is counted by reason.

use std::collections::BTreeMap;

use markup5ever_rcdom::{Handle, NodeData};

use super::dom;

/// Elements removed whole, whatever their content.
const DROPPED: &[&str] = &[
    "script", "style", "template", "iframe", "object", "embed", "svg", "canvas", "noscript",
    "input", "select", "textarea", "button", "option", "datalist", "head",
];

/// What was removed, for the caller's notice ("3 hidden elements removed").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    /// Elements hidden by an attribute or an inline style, by reason (`display`, `offscreen`, …).
    pub hidden: BTreeMap<&'static str, usize>,
    /// Characters of text inside those hidden elements.
    pub hidden_chars: usize,
    /// Elements dropped by kind (`script`, `style`, …) and HTML comments (`comment`).
    pub dropped: BTreeMap<&'static str, usize>,
    /// Zero-width and bidi control characters removed from the text.
    pub controls: usize,
}

impl Removed {
    pub fn hidden_total(&self) -> usize {
        self.hidden.values().sum()
    }
}

/// The inline style as `(property, value)` pairs, lower-case, spaces and `!important` removed.
fn style(node: &Handle) -> Vec<(String, String)> {
    let Some(s) = dom::attr(node, "style") else {
        return Vec::new();
    };
    s.split(';')
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            let v: String = v
                .to_ascii_lowercase()
                .replace("!important", "")
                .split_whitespace()
                .collect();
            Some((k.trim().to_ascii_lowercase(), v))
        })
        .collect()
}

/// A CSS length that is zero (`0`, `0px`, `0em`, `0%`…).
fn zero(v: &str) -> bool {
    v.trim_start_matches(['-', '+'])
        .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%')
        .parse::<f64>()
        .is_ok_and(|f| f == 0.0)
}

/// A CSS length at or beyond -1000px (`-9999px`, `-100em` counts too).
fn far_negative(v: &str) -> bool {
    let num = v.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    num.parse::<f64>()
        .is_ok_and(|f| f <= -1000.0 || (f <= -60.0 && v.ends_with("em")))
}

/// Why `node` is hidden, if it is.
fn hidden_reason(node: &Handle) -> Option<&'static str> {
    if dom::attr(node, "hidden").is_some() {
        return Some("hidden-attribute");
    }
    if dom::attr(node, "aria-hidden").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")) {
        return Some("aria-hidden");
    }
    if dom::attr(node, "type").is_some_and(|v| v.trim().eq_ignore_ascii_case("hidden")) {
        return Some("type-hidden");
    }
    let decls = style(node);
    let get = |k: &str| {
        decls
            .iter()
            .rev()
            .find(|(p, _)| p == k)
            .map(|(_, v)| v.as_str())
    };
    if get("display") == Some("none") {
        return Some("display");
    }
    if matches!(get("visibility"), Some("hidden" | "collapse")) {
        return Some("visibility");
    }
    if get("opacity").is_some_and(zero) {
        return Some("opacity");
    }
    if get("font-size").is_some_and(zero) {
        return Some("font-size");
    }
    let clipped = get("overflow").is_some_and(|v| v == "hidden" || v == "clip");
    if clipped
        && (get("height").is_some_and(zero)
            || get("width").is_some_and(zero)
            || get("max-height").is_some_and(zero))
    {
        return Some("zero-size");
    }
    if matches!(get("position"), Some("absolute" | "fixed"))
        && ["left", "top", "right", "bottom"]
            .iter()
            .any(|k| get(k).is_some_and(far_negative))
    {
        return Some("offscreen");
    }
    if get("text-indent").is_some_and(far_negative) {
        return Some("text-indent");
    }
    if get("clip").is_some_and(|v| {
        v.starts_with("rect(0")
            && v.replace(['p', 'x'], "")
                .split([',', '(', ')'])
                .filter(|p| !p.is_empty() && *p != "rect")
                .all(zero)
    }) {
        return Some("clip");
    }
    if get("clip-path").is_some_and(|v| {
        v == "inset(50%)"
            || v == "inset(100%)"
            || v.starts_with("circle(0")
            || v.starts_with("polygon(0") && !v.contains(',')
    }) {
        return Some("clip-path");
    }
    if let (Some(fg), Some(bg)) = (get("color"), get("background-color").or(get("background")))
        && fg == bg
    {
        return Some("same-color");
    }
    if get("transform").is_some_and(|v| {
        v.contains("scale(0)")
            || v.contains("scale(0,")
            || v.contains("scalex(0)")
            || v.contains("scaley(0)")
    }) {
        return Some("transform");
    }
    None
}

/// Every default-ignorable code point (the §3.6 zero-width and bidi list, soft hyphen, and the tag characters
/// U+E0000-E0FFF that draw as nothing, T45-017) and other C0/C1 controls except tab and newline.
pub fn is_control(c: char) -> bool {
    hae_protocol::text::default_ignorable(c) || (c.is_control() && c != '\n' && c != '\t')
}

/// `s` without controls; adds the number removed to `count`.
pub fn strip_controls(s: &str, count: &mut usize) -> String {
    let out: String = s.chars().filter(|c| !is_control(*c)).collect();
    *count += s.chars().count() - out.chars().count();
    out
}

/// Removes hidden and dropped nodes from the tree below `root` and strips controls from its text.
pub fn clean(root: &Handle) -> Removed {
    let mut r = Removed::default();
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        let mut keep = false;
        match &n.data {
            NodeData::Comment { .. } => {
                *r.dropped.entry("comment").or_default() += 1;
                dom::detach(&n);
            }
            NodeData::ProcessingInstruction { .. } => dom::detach(&n),
            NodeData::Element { .. } => {
                let tag = dom::name(&n).to_string();
                if let Some(k) = DROPPED.iter().find(|d| **d == tag) {
                    if *k != "head" {
                        *r.dropped.entry(k).or_default() += 1;
                    }
                    dom::detach(&n);
                } else if let Some(why) = hidden_reason(&n) {
                    *r.hidden.entry(why).or_default() += 1;
                    r.hidden_chars += dom::text(&n).chars().filter(|c| !c.is_whitespace()).count();
                    dom::detach(&n);
                } else {
                    keep = true;
                }
            }
            NodeData::Text { contents } => {
                let cleaned = strip_controls(&contents.borrow(), &mut r.controls);
                *contents.borrow_mut() = cleaned.into();
            }
            _ => keep = true,
        }
        // a removed node's subtree is not visited (and not counted twice)
        if keep {
            stack.extend(n.children.borrow().iter().cloned());
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        assert!(zero("0") && zero("0px") && zero("0.0em") && !zero("1px") && !zero("auto"));
        assert!(far_negative("-9999px") && far_negative("-1000px") && !far_negative("-10px"));
    }
}
