//! Extraction (§3.6, WE3): `bytes → charset → DOM → metadata → hidden-content removal → main content → markdown →
//! blocks` for HTML; PDFs in a child process; JSON, XML, text and markdown passed through with the caps; feeds
//! through `feed-rs`. Every input is hostile: sizes are capped before parsing, every walk is iterative or
//! depth-capped (S26), nothing here panics on bad input, and no page text is ever executed or acted on.

pub mod charset;
pub mod content;
pub mod dom;
pub mod hidden;
pub mod jsshell;
pub mod markdown;
pub mod meta;
pub mod pdf;

use hae_net::{Role, Signals, Url};

use crate::index::{DateTime, Kind, Page};
pub use hidden::Removed;
pub use jsshell::Shell;
pub use markdown::{Block, BlockKind};
pub use pdf::{PdfError, PdfRunner};

/// HTML, text, JSON and XML read up to 5 MiB; feeds 10 MiB (§3.1, S4).
pub const MAX_HTML: usize = 5 << 20;
pub const MAX_FEED: usize = 10 << 20;
/// XML deeper than this is refused (S26).
const MAX_XML_DEPTH: usize = 512;

/// One fetched response to extract.
#[derive(Debug, Clone)]
pub struct Input<'a> {
    pub url: &'a Url,
    pub content_type: &'a str,
    pub body: &'a [u8],
    /// The response's signals (`Content-Signal`, `X-Robots-Tag`); the page's own are added.
    pub signals: Signals,
    /// `Last-Modified`, used as the date when the page states none.
    pub last_modified: Option<&'a str>,
    /// Which token's `<meta>` applies (`haecceity-fetch` or `haecceitybot`).
    pub role: Role,
    /// Registry id, `webfetch` or `crawl`.
    pub source: &'a str,
    pub fetched: DateTime,
}

/// A page after extraction.
#[derive(Debug, Clone)]
pub struct Extracted {
    /// `page.markdown` is the content (≤ 200,000 characters); empty for an unrecovered JavaScript shell.
    pub page: Page,
    /// The same content without markup (`format: text`).
    pub text: String,
    /// The sanitised DOM (`format: html`): hidden elements, scripts and comments removed; empty for non-HTML.
    pub html: String,
    /// The content in blocks, for passages (§3.6).
    pub blocks: Vec<Block>,
    pub removed: Removed,
    /// Embedded strings not promoted because they looked like instructions or tool calls.
    pub withheld: usize,
    /// Set when the page is a JavaScript shell.
    pub shell: Option<Shell>,
    /// Where the main content came from (HTML only).
    pub content_source: Option<content::Source>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExtractError {
    #[error("not a text page ({0})")]
    NotText(String),
    #[error(transparent)]
    Pdf(#[from] PdfError),
    #[error("document nested deeper than {MAX_XML_DEPTH} levels")]
    TooDeep,
    /// The extraction panicked on this page: contained, nothing of the page is used.
    #[error("the page could not be extracted")]
    Crashed,
}

/// The media type, lower-case, without parameters.
fn mime(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// Extracts any accepted type. PDFs go through `pdf` (a child process); everything else runs on the blocking pool,
/// so a large page does not hold the engine's task. A caller that stops waiting leaves the page to finish there.
pub async fn extract(input: &Input<'_>, pdf: &PdfRunner) -> Result<Extracted, ExtractError> {
    if mime(input.content_type) == "application/pdf" {
        let pages = pdf.pages(input.body).await?;
        return Ok(from_pdf(input, &pages));
    }
    let (url, body) = (input.url.clone(), input.body.to_vec());
    let (content_type, source) = (input.content_type.to_owned(), input.source.to_owned());
    let last_modified = input.last_modified.map(str::to_owned);
    let (signals, role, fetched) = (input.signals, input.role, input.fetched);
    tokio::task::spawn_blocking(move || {
        extract_sync(&Input {
            url: &url,
            content_type: &content_type,
            body: &body,
            signals,
            last_modified: last_modified.as_deref(),
            role,
            source: &source,
            fetched,
        })
    })
    .await
    .unwrap_or(Err(ExtractError::Crashed))
}

/// Everything but PDF, on the caller's thread.
pub fn extract_sync(input: &Input<'_>) -> Result<Extracted, ExtractError> {
    match mime(input.content_type).as_str() {
        "text/html" | "application/xhtml+xml" | "" => Ok(html(input)),
        "application/rss+xml" | "application/atom+xml" | "application/feed+json" => feed(input),
        "application/xml" | "text/xml" => {
            let body = &input.body[..input.body.len().min(MAX_FEED)];
            if body
                .windows(5)
                .take(4096)
                .any(|w| w == b"<rss " || w == b"<feed")
                && feed(input).is_ok()
            {
                return feed(input);
            }
            xml_depth_ok(body)?;
            Ok(plain(input, false))
        }
        "text/plain" | "application/json" => Ok(plain(input, false)),
        "text/markdown" | "text/x-markdown" => Ok(plain(input, true)),
        "application/pdf" => Err(ExtractError::NotText(
            "application/pdf without the PDF runner".into(),
        )),
        other => Err(ExtractError::NotText(other.to_string())),
    }
}

fn empty_page(input: &Input<'_>, title: String, kind: Kind) -> Page {
    Page {
        url: input.url.clone(),
        canonical: input.url.clone(),
        title,
        lang: None,
        kind,
        published: input.last_modified.and_then(meta::parse_date),
        fetched: input.fetched,
        headings: Vec::new(),
        markdown: String::new(),
        links: Vec::new(),
        signals: input.signals,
        source: input.source.to_string(),
        simhash: 0,
    }
}

fn finish(mut page: Page, blocks: Vec<Block>, html: String, removed: Removed) -> Extracted {
    let md: String = blocks
        .iter()
        .map(|b| b.md.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let text: String = blocks
        .iter()
        .filter(|b| b.kind != BlockKind::Rule)
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    page.markdown = cap(md);
    page.headings = blocks
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Heading(_)))
        .map(|b| b.text.clone())
        .take(200)
        .collect();
    page.simhash = simhash(&text);
    Extracted {
        page,
        text: cap(text),
        html,
        blocks,
        removed,
        withheld: 0,
        shell: None,
        content_source: None,
    }
}

/// Cut at [`markdown::MAX_CHARS`] characters.
fn cap(s: String) -> String {
    match s.char_indices().nth(markdown::MAX_CHARS) {
        Some((i, _)) => s[..i].to_string(),
        None => s,
    }
}

fn html(input: &Input<'_>) -> Extracted {
    let body = &input.body[..input.body.len().min(MAX_HTML)];
    let (src, _) = charset::decode(body, input.content_type, true);
    let dom = dom::parse(&src);
    drop(src);
    let m = meta::read(&dom.document, input.url, input.role);
    let facts = jsshell::facts(&dom.document);
    let removed = hidden::clean(&dom.document);
    let base = m.base.clone().unwrap_or_else(|| input.url.clone());
    let clean_body = dom::body(&dom);
    let sanitized = dom::serialize(&clean_body, false);
    let main = content::main_content(&dom::serialize(&clean_body, true), &clean_body, &base);
    let source = main.source;
    let mut em = markdown::Emitter::new(&base);
    em.walk(&main.node);
    let links = std::mem::take(&mut em.links);
    let mut blocks = em.blocks;
    // dom_smoothie's wrapper id is not the page's
    for b in &mut blocks {
        if b.anchor
            .as_deref()
            .is_some_and(|a| a.starts_with("readability-"))
        {
            b.anchor = None;
        }
    }
    let main_len: usize = blocks
        .iter()
        .map(|b| b.text.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    let mut shell = jsshell::shell(&facts, main_len, input.url, &m.alternates);
    if let Some(s) = shell.as_mut() {
        blocks = match jsshell::recover(&facts) {
            Some((how, paras)) => {
                s.recovered = Some(how);
                paras
                    .into_iter()
                    .map(|p| Block {
                        kind: BlockKind::Para,
                        md: p.clone(),
                        text: p,
                        heading_path: Vec::new(),
                        anchor: None,
                    })
                    .collect()
            }
            // the shell's boilerplate is not the page: report the shell instead
            None => Vec::new(),
        };
    }
    let title = [Some(m.title.clone()), m.og_title.clone()]
        .into_iter()
        .flatten()
        .find(|t| !t.is_empty())
        .or_else(|| {
            blocks
                .iter()
                .find(|b| matches!(b.kind, BlockKind::Heading(_)))
                .map(|b| b.text.clone())
        })
        .unwrap_or_default();
    let mut page = empty_page(input, title.chars().take(500).collect(), Kind::Other);
    // T45-011: a canonical on another host is page text claiming another site's URL (S9); never honoured.
    page.canonical = m
        .canonical
        .clone()
        .filter(|c| crate::index::same_host(c, input.url))
        .unwrap_or_else(|| input.url.clone());
    page.lang = m.lang.clone();
    page.published = m.published.or(m.modified).or(page.published);
    page.signals = merge(input.signals, m.signals);
    page.links = links;
    let mut ex = finish(page, blocks, sanitized, removed);
    ex.withheld = facts.withheld;
    ex.shell = shell;
    ex.content_source = Some(source);
    ex
}

fn merge(a: Signals, b: Signals) -> Signals {
    Signals {
        no_ai_input: a.no_ai_input || b.no_ai_input,
        no_search: a.no_search || b.no_search,
        noindex: a.noindex || b.noindex,
        nosnippet: a.nosnippet || b.nosnippet,
    }
}

/// Text, JSON, markdown and generic XML: passed through with the caps, one block per paragraph; markdown headings
/// give the heading path.
fn plain(input: &Input<'_>, markdown_headings: bool) -> Extracted {
    let body = &input.body[..input.body.len().min(MAX_HTML)];
    let mut removed = Removed::default();
    let text = hidden::strip_controls(
        &charset::decode(body, input.content_type, false).0,
        &mut removed.controls,
    );
    let mut blocks = Vec::new();
    let mut path: Vec<(usize, String)> = Vec::new();
    for para in text
        .split("\n\n")
        .map(str::trim_end)
        .filter(|p| !p.trim().is_empty())
    {
        let level = para.chars().take_while(|c| *c == '#').count();
        let heading = markdown_headings
            && (1..=6).contains(&level)
            && para.chars().nth(level) == Some(' ')
            && !para.contains('\n');
        if heading {
            path.retain(|(l, _)| *l < level);
            path.push((level, para[level..].trim().to_string()));
        }
        blocks.push(Block {
            kind: if heading {
                BlockKind::Heading(level as u8)
            } else {
                BlockKind::Para
            },
            md: para.to_string(),
            text: if heading {
                para[level..].trim().to_string()
            } else {
                para.to_string()
            },
            heading_path: path.iter().map(|(_, h)| h.clone()).collect(),
            anchor: None,
        });
    }
    let title = blocks
        .iter()
        .find(|b| matches!(b.kind, BlockKind::Heading(_)))
        .map(|b| b.text.clone())
        .unwrap_or_default();
    let page = empty_page(input, title, Kind::Other);
    finish(page, blocks, String::new(), removed)
}

/// Refuses XML nested deeper than [`MAX_XML_DEPTH`] (counted by a streaming reader, no recursion).
fn xml_depth_ok(bytes: &[u8]) -> Result<(), ExtractError> {
    let mut r = quick_xml::Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(_)) => {
                depth += 1;
                if depth > MAX_XML_DEPTH {
                    return Err(ExtractError::TooDeep);
                }
            }
            Ok(quick_xml::events::Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(quick_xml::events::Event::Eof) | Err(_) => return Ok(()),
            _ => {}
        }
        buf.clear();
    }
}

/// RSS, Atom and JSON Feed: one block per item (title, date, link, summary as text).
fn feed(input: &Input<'_>) -> Result<Extracted, ExtractError> {
    let body = &input.body[..input.body.len().min(MAX_FEED)];
    if mime(input.content_type) != "application/feed+json" {
        xml_depth_ok(body)?;
    }
    let f = feed_rs::parser::parse(body)
        .map_err(|e| ExtractError::NotText(format!("unreadable feed: {e}")))?;
    let mut removed = Removed::default();
    let mut clean =
        |s: &str| hidden::strip_controls(&dom::collapse(&jsshell_plain(s)), &mut removed.controls);
    let title = f
        .title
        .as_ref()
        .map(|t| clean(&t.content))
        .unwrap_or_default();
    let mut links = Vec::new();
    let mut blocks = Vec::new();
    for e in f.entries.iter().take(500) {
        let t = e
            .title
            .as_ref()
            .map(|t| clean(&t.content))
            .unwrap_or_default();
        let link = e
            .links
            .first()
            .and_then(|l| input.url.join(&l.href).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"));
        let date = e
            .published
            .as_ref()
            .or(e.updated.as_ref())
            .and_then(|d| chrono::DateTime::from_timestamp(d.timestamp().as_second(), 0))
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let summary = e
            .summary
            .as_ref()
            .map(|s| clean(&s.content))
            .or_else(|| {
                e.content
                    .as_ref()
                    .and_then(|c| c.body.as_deref())
                    .map(&mut clean)
            })
            .unwrap_or_default();
        let head = match &link {
            Some(u) => format!("[{}]({})", t.replace(['[', ']'], ""), u),
            None => t.clone(),
        };
        let md = [head, date.clone(), summary.clone()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let text = [t, date, summary]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        links.extend(link);
        blocks.push(Block {
            kind: BlockKind::Para,
            md,
            text,
            heading_path: Vec::new(),
            anchor: None,
        });
    }
    let mut page = empty_page(input, title, Kind::News);
    page.links = links;
    page.published = f
        .updated
        .as_ref()
        .and_then(|d| chrono::DateTime::from_timestamp(d.timestamp().as_second(), 0))
        .or(page.published);
    Ok(finish(page, blocks, String::new(), removed))
}

/// Tags stripped from a feed field (summaries are often HTML).
fn jsshell_plain(s: &str) -> String {
    dom::text(&dom::body(&dom::parse(dom::cut(s, 1 << 20))))
}

fn from_pdf(input: &Input<'_>, pages: &[String]) -> Extracted {
    let mut removed = Removed::default();
    let mut blocks = Vec::new();
    for (i, p) in pages.iter().enumerate() {
        let p = hidden::strip_controls(p, &mut removed.controls);
        let path = vec![format!("p. {}", i + 1)];
        let mut first = true;
        for para in p
            .split("\n\n")
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
        {
            let md = if first {
                format!("[p. {}]\n{para}", i + 1)
            } else {
                para.clone()
            };
            first = false;
            blocks.push(Block {
                kind: BlockKind::Para,
                md,
                text: para,
                heading_path: path.clone(),
                anchor: Some(format!("page={}", i + 1)),
            });
        }
    }
    let title = blocks
        .first()
        .map(|b| b.text.chars().take(120).collect())
        .unwrap_or_default();
    finish(
        empty_page(input, title, Kind::Paper),
        blocks,
        String::new(),
        removed,
    )
}

/// 64-bit SimHash over 3-word shingles (FNV-1a), for near-duplicate detection (WE8 compares).
pub fn simhash(text: &str) -> u64 {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .take(20_000)
        .collect();
    if words.is_empty() {
        return 0;
    }
    let mut v = [0i64; 64];
    for sh in words.windows(3.min(words.len())) {
        let h = sh
            .iter()
            .flat_map(|w| w.bytes().chain(std::iter::once(b' ')))
            .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
            });
        for (i, x) in v.iter_mut().enumerate() {
            *x += if h >> i & 1 == 1 { 1 } else { -1 };
        }
    }
    v.iter()
        .enumerate()
        .fold(0, |acc, (i, x)| if *x > 0 { acc | 1 << i } else { acc })
}
