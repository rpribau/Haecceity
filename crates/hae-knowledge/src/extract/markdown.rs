//! Markdown (§2.1, §3.1) with `pulldown-cmark`: a `Document` (title = the first `#` heading or the
//! file name, text = the first paragraph), `Heading`s nested by level (`Document contains`
//! top ones, `Heading contains` deeper ones), links (`Document references Document` for a
//! project Markdown file, `Heading references File` for another project file; 1.0), and inline
//! code spans that look like a symbol name as `references` refs from their heading (resolved by
//! the store, §3.1). At most [`super::MAX_NODES_PER_FILE`] headings (F13).

use super::{Context, ExtractConfig, FileOut, Language, cap, parent, resolve_rel};
use crate::types::{NodeKind, Relation};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;

pub(crate) fn extract(cfg: &ExtractConfig, ctx: &Context, text: &str, out: &mut FileOut) {
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_of = |byte: usize| line_starts.partition_point(|s| *s <= byte) as u32;
    let last_line = line_starts.len() as u32;
    let doc = format!("doc:{}", out.path);
    let file_name = out.path.rsplit('/').next().unwrap_or(&out.path).to_owned();

    let mut sections: Vec<Section> = Vec::new();
    let mut slugs: HashMap<String, u32> = HashMap::new();
    let mut title: Option<String> = None;
    let mut first_paragraph: Option<String> = None;
    let mut in_heading: Option<(u8, u32, String)> = None;
    let mut in_paragraph: Option<String> = None;
    let mut links: Vec<(String, u32, Option<String>)> = Vec::new();
    let mut codes: Vec<(String, u32, String)> = Vec::new();

    for (event, range) in Parser::new_ext(text, Options::empty()).into_offset_iter() {
        let line = line_of(range.start);
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                in_heading = Some((level as u8, line, String::new()));
            }
            Event::End(TagEnd::Heading(_)) => {
                let Some((level, start, label)) = in_heading.take() else {
                    continue;
                };
                let label = label.trim().to_owned();
                if level == 1 && title.is_none() && !label.is_empty() {
                    title = Some(label.clone());
                }
                let base = slug(&label);
                let n = slugs.entry(base.clone()).or_insert(0);
                let slug = if *n == 0 {
                    base.clone()
                } else {
                    format!("{base}-{n}")
                };
                *n += 1;
                sections.push(Section {
                    key: format!("head:{}#{slug}", out.path),
                    level,
                    label,
                    start,
                    text: String::new(),
                });
            }
            Event::Start(Tag::Paragraph) if first_paragraph.is_none() => {
                in_paragraph = Some(String::new());
            }
            Event::End(TagEnd::Paragraph) => {
                if let Some(p) = in_paragraph.take() {
                    first_paragraph = Some(p.trim().to_owned());
                }
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                links.push((
                    dest_url.to_string(),
                    line,
                    sections.last().map(|s| s.key.clone()),
                ));
            }
            Event::Code(code) => {
                if in_heading.is_none()
                    && let Some(section) = sections.last()
                    && let Some(name) = symbol_name(&code)
                {
                    codes.push((section.key.clone(), line, name));
                }
                append(&mut in_heading, &mut in_paragraph, &mut sections, &code);
            }
            Event::Text(t) => append(&mut in_heading, &mut in_paragraph, &mut sections, &t),
            Event::SoftBreak | Event::HardBreak => {
                append(&mut in_heading, &mut in_paragraph, &mut sections, " ");
            }
            _ => {}
        }
    }

    for name in super::elsewhere::repositories(&cfg.scrub(text)) {
        out.reference(&doc, &name, Relation::References, 1);
    }
    let label = title.unwrap_or(file_name);
    let doc_text = cap(first_paragraph.as_deref().unwrap_or(""), 300);
    out.node(
        doc.clone(),
        NodeKind::Document,
        &cap(&label, 120),
        &doc_text,
        "markdown",
        Some((1, last_line)),
        serde_json::json!({}),
    );
    out.edge(
        &format!("docarea:{}", parent(&out.path)),
        &doc,
        Relation::Contains,
        "markdown",
        None,
    );
    // Nesting: the nearest earlier heading of a smaller level contains this one.
    let mut stack: Vec<(u8, String)> = Vec::new();
    for (i, s) in sections.iter().enumerate() {
        let end = sections
            .get(i + 1)
            .map_or(last_line, |n| n.start.saturating_sub(1).max(s.start));
        let made = out.node(
            s.key.clone(),
            NodeKind::Heading,
            &cap(&s.label, 120),
            &cap(s.text.trim(), 600),
            "markdown",
            Some((s.start, end)),
            serde_json::json!({ "heading_level": s.level }),
        );
        if !made {
            continue;
        }
        while stack.last().is_some_and(|(l, _)| *l >= s.level) {
            stack.pop();
        }
        let parent_key = stack.last().map_or(doc.clone(), |(_, k)| k.clone());
        out.edge(
            &parent_key,
            &s.key,
            Relation::Contains,
            "markdown",
            Some(s.start),
        );
        stack.push((s.level, s.key.clone()));
    }
    let dir = parent(&out.path);
    for (dest, line, heading) in links {
        let Some(target) = link_target(&dir, &dest) else {
            continue;
        };
        if target == out.path || !ctx.exists(cfg, &target) {
            continue;
        }
        if cfg.language(&target) == Some(Language::Markdown) {
            out.edge(
                &doc,
                &format!("doc:{target}"),
                Relation::References,
                "markdown",
                Some(line),
            );
        } else if let Some(h) = heading.filter(|h| out.has_key(h)) {
            out.edge(
                &h,
                &format!("file:{target}"),
                Relation::References,
                "markdown",
                Some(line),
            );
        }
    }
    for (heading, line, name) in codes {
        if out.has_key(&heading) {
            out.reference(&heading, &name, Relation::References, line);
        }
    }
}

struct Section {
    key: String,
    level: u8,
    label: String,
    start: u32,
    text: String,
}

/// Text goes to the heading being read, else to the current section (and the first paragraph);
/// each buffer stops growing a little past its cap so a huge file costs no memory.
fn append(
    heading: &mut Option<(u8, u32, String)>,
    paragraph: &mut Option<String>,
    sections: &mut [Section],
    t: &str,
) {
    let push = |buf: &mut String, limit: usize| {
        if buf.len() < limit {
            buf.push_str(t);
        }
    };
    if let Some((_, _, label)) = heading {
        push(label, 4 * 120);
        return;
    }
    if let Some(p) = paragraph {
        push(p, 4 * 300);
    }
    if let Some(s) = sections.last_mut() {
        push(&mut s.text, 4 * 600);
    }
}

/// GitHub-style: lower case, letters, digits, `-` and `_` kept, spaces to `-`, the rest dropped.
pub(crate) fn slug(text: &str) -> String {
    let s: String = text
        .trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    if s.is_empty() { "section".into() } else { s }
}

/// A relative link to a project path: no scheme, no pure anchor, the anchor and query dropped.
fn link_target(dir: &str, dest: &str) -> Option<String> {
    if dest.contains("://") || dest.starts_with('#') || dest.starts_with("mailto:") {
        return None;
    }
    let path = dest.split(['#', '?']).next()?;
    if path.is_empty() || path.contains(':') {
        return None;
    }
    resolve_rel(dir, path)
}

/// An inline code span that names a symbol: `name`, `name()`, `Type::name`, `obj.name` → `name`.
pub(crate) fn symbol_name(code: &str) -> Option<String> {
    let code = code.trim().trim_end_matches("()");
    let last = code.rsplit(['.', ':']).next()?;
    let ok = last.len() >= 2
        && last.len() <= 100
        && last
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
        && last.chars().all(|c| c.is_alphanumeric() || c == '_');
    ok.then(|| last.to_owned())
}
