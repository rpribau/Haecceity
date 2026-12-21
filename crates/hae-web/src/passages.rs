//! Passages (§3.6; WE3): 400-900 characters (target 700), split at sentence ends, never inside a code fence or a
//! table row (a block bigger than 900 is cut at line ends), each with its heading path and nearest anchor.

use crate::extract::{Block, BlockKind};

pub const MIN: usize = 400;
pub const TARGET: usize = 700;
pub const MAX: usize = 900;

/// One passage with where it came from in the page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Passage {
    pub text: String,
    /// "Guide › Setup › Install".
    #[serde(skip)]
    pub heading_path: String,
    /// The nearest `#id`, so a citation points at the fragment.
    pub anchor: Option<String>,
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// Pieces of at most `MAX` characters: whole sentences for prose; whole lines for code, tables and lists (a line
/// longer than `MAX` is cut at a character boundary as the last resort).
fn pieces(b: &Block) -> Vec<String> {
    let text = b.md.as_str();
    if chars(text) <= MAX {
        return vec![text.to_string()];
    }
    let units: Vec<String> = match b.kind {
        BlockKind::Para | BlockKind::Heading(_) => sentences(text),
        _ => text.lines().map(str::to_string).collect(),
    };
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let sep = if matches!(b.kind, BlockKind::Para) {
        " "
    } else {
        "\n"
    };
    for u in units.into_iter().flat_map(hard_cut) {
        if !cur.is_empty() && chars(&cur) + chars(&u) + 1 > MAX {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push_str(sep);
        }
        cur.push_str(&u);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    // a code block cut in parts keeps a fence on each part
    if b.kind == BlockKind::Code && out.len() > 1 {
        let open = out[0].lines().next().unwrap_or("```").to_string();
        let fence: String = open.chars().take_while(|c| *c == '`').collect();
        let n = out.len();
        for (i, p) in out.iter_mut().enumerate() {
            if i > 0 {
                *p = format!("{open}\n{p}");
            }
            if i + 1 < n {
                p.push('\n');
                p.push_str(&fence);
            }
        }
    }
    out
}

fn hard_cut(s: String) -> Vec<String> {
    if chars(&s) <= MAX {
        return vec![s];
    }
    let v: Vec<char> = s.chars().collect();
    v.chunks(MAX).map(|c| c.iter().collect()).collect()
}

/// Sentences: cut after `.`, `!`, `?` (or `。`) followed by whitespace.
fn sentences(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        cur.push(c);
        let end = matches!(c, '.' | '!' | '?') && it.peek().is_some_and(|n| n.is_whitespace())
            || c == '。';
        if end {
            out.push(cur.trim().to_string());
            cur.clear();
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Passages of a page's blocks. Consecutive blocks under the same heading path are joined up to `TARGET`; a block
/// is never split except at sentence or line ends, and a code fence or table row is never cut in two.
pub fn passages(blocks: &[Block]) -> Vec<Passage> {
    let mut out: Vec<Passage> = Vec::new();
    let mut cur: Option<Passage> = None;
    for b in blocks.iter().filter(|b| b.kind != BlockKind::Rule) {
        let path = b.heading_path.join(" › ");
        for piece in pieces(b) {
            let fits = cur.as_ref().is_some_and(|c| {
                c.heading_path == path
                    && chars(&c.text) < TARGET
                    && chars(&c.text) + chars(&piece) + 2 <= MAX
            });
            if fits {
                let c = cur.as_mut().expect("checked");
                c.text.push_str("\n\n");
                c.text.push_str(&piece);
                continue;
            }
            if let Some(done) = cur.take() {
                // a short passage joins the next one of the same section when it can
                out.push(done);
            }
            cur = Some(Passage {
                text: piece,
                heading_path: path.clone(),
                anchor: b.anchor.clone(),
            });
        }
    }
    out.extend(cur);
    // merge a too-short passage into its predecessor of the same section when the result fits
    let mut merged: Vec<Passage> = Vec::new();
    for p in out {
        if let Some(last) = merged.last_mut()
            && chars(&p.text) < MIN
            && last.heading_path == p.heading_path
            && chars(&last.text) + chars(&p.text) + 2 <= MAX
        {
            last.text.push_str("\n\n");
            last.text.push_str(&p.text);
            continue;
        }
        merged.push(p);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(kind: BlockKind, md: &str, path: &[&str]) -> Block {
        Block {
            kind,
            md: md.into(),
            text: md.into(),
            heading_path: path.iter().map(|s| s.to_string()).collect(),
            anchor: Some("a".into()),
        }
    }

    #[test]
    fn sizes_and_boundaries() {
        let para = "This sentence is about fifty characters in length. ".repeat(40);
        let ps = passages(&[block(BlockKind::Para, para.trim(), &["Guide", "Setup"])]);
        assert!(ps.len() >= 2);
        for p in &ps {
            assert!(chars(&p.text) <= MAX && p.text.ends_with('.'), "{}", p.text);
            assert_eq!(p.heading_path, "Guide › Setup");
        }
        let code = format!(
            "```rust\n{}\n```",
            (0..80)
                .map(|i| format!("let v{i} = compute({i});"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let ps = passages(&[block(BlockKind::Code, &code, &[])]);
        for p in &ps {
            assert!(
                p.text.starts_with("```rust\n") && p.text.ends_with("```"),
                "{}",
                p.text
            );
            assert!(
                p.text
                    .lines()
                    .all(|l| l.starts_with("let v") || l.starts_with("```"))
            );
        }
        let table = format!(
            "| a | b |\n|---|---|\n{}",
            (0..60)
                .map(|i| format!("| row{i} | value {i} |"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        for p in passages(&[block(BlockKind::Table, &table, &[])]) {
            assert!(
                p.text
                    .lines()
                    .all(|l| l.starts_with('|') && l.ends_with('|'))
            );
        }
    }
}
