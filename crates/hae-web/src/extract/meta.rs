//! Metadata (§3.6): `<title>`, `rel=canonical`, `og:*`, JSON-LD dates and author, `<time datetime>`, `<html lang>`,
//! `<base href>`, alternates, and the page signals of §3.3. Read from the raw DOM, before hidden removal (the
//! `<head>` is dropped there). Values are page text: callers treat them as data.

use hae_net::{Role, Signals, Url};
use markup5ever_rcdom::Handle;
use serde_json::Value;

use super::dom;
use crate::index::DateTime;

#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub title: String,
    pub og_title: Option<String>,
    pub description: Option<String>,
    pub og_type: Option<String>,
    pub canonical: Option<Url>,
    pub base: Option<Url>,
    pub lang: Option<String>,
    pub published: Option<DateTime>,
    pub modified: Option<DateTime>,
    pub author: Option<String>,
    pub signals: Signals,
    /// `rel=alternate` markdown or JSON, `rel=amphtml`: text twins of a JavaScript shell (§3.6).
    pub alternates: Vec<Url>,
}

/// RFC 3339, or a bare `YYYY-MM-DD` (midnight UTC).
pub fn parse_date(s: &str) -> Option<DateTime> {
    let s = s.trim();
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&chrono::Utc));
    }
    if let Ok(d) = chrono::DateTime::parse_from_rfc2822(s) {
        return Some(d.with_timezone(&chrono::Utc));
    }
    let day = chrono::NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()?;
    Some(day.and_hms_opt(0, 0, 0)?.and_utc())
}

/// Applies the tokens of a robots meta tag or `X-Robots-Tag` value to `s`.
pub fn apply_robots(value: &str, s: &mut Signals) {
    for t in value
        .split([',', ' '])
        .map(|t| t.trim().to_ascii_lowercase())
    {
        match t.as_str() {
            "noindex" | "none" => s.noindex = true,
            "nosnippet" => s.nosnippet = true,
            "noai" => s.no_ai_input = true,
            _ => {}
        }
    }
}

/// The first value of `key` in a JSON-LD object or its `@graph` (at most 2 levels: no deep walk).
fn ld<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    items.iter().find_map(|i| {
        i.get(key)
            .or_else(|| i.get("@graph")?.as_array()?.iter().find_map(|g| g.get(key)))
    })
}

fn ld_author(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("name")?.as_str().map(str::to_string),
        Value::Array(a) => a.first().and_then(ld_author),
        _ => None,
    }
}

pub fn read(doc: &Handle, url: &Url, role: Role) -> Meta {
    let mut m = Meta::default();
    let our_token = match role {
        Role::Fetch => "haecceity-fetch",
        Role::Crawl => "haecceitybot",
    };
    let mut time_attr = None;
    let mut og_published = None;
    for n in dom::descendants(doc) {
        match dom::name(&n) {
            "html" => {
                m.lang = dom::attr(&n, "lang")
                    .map(|l| dom::collapse(&l))
                    .filter(|l| !l.is_empty() && l.len() <= 35)
            }
            "title" if m.title.is_empty() => m.title = dom::collapse(&dom::text(&n)),
            "base" if m.base.is_none() => {
                m.base = dom::attr(&n, "href").and_then(|h| url.join(&h).ok())
            }
            "link" => {
                let rel = dom::attr(&n, "rel")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let href = dom::attr(&n, "href")
                    .and_then(|h| url.join(&h).ok())
                    .filter(|u| matches!(u.scheme(), "http" | "https"));
                let ty = dom::attr(&n, "type")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let rels: Vec<&str> = rel.split_whitespace().collect();
                if rels.contains(&"canonical") && m.canonical.is_none() {
                    m.canonical = href.clone();
                }
                if rels.contains(&"amphtml")
                    || (rels.contains(&"alternate")
                        && (ty.contains("markdown") || ty == "application/json"))
                {
                    m.alternates.extend(href);
                }
            }
            "meta" => {
                let key = dom::attr(&n, "name")
                    .or_else(|| dom::attr(&n, "property"))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let content = dom::attr(&n, "content").unwrap_or_default();
                match key.as_str() {
                    "og:title" => m.og_title = Some(dom::collapse(&content)),
                    "og:type" => m.og_type = Some(dom::collapse(&content)),
                    "description" | "og:description" if m.description.is_none() => {
                        m.description = Some(dom::collapse(&content))
                    }
                    "article:published_time" => og_published = parse_date(&content),
                    "robots" | "noai" => apply_robots(&content, &mut m.signals),
                    k if k == our_token => apply_robots(&content, &mut m.signals),
                    _ => {}
                }
            }
            "time" if time_attr.is_none() => {
                time_attr = dom::attr(&n, "datetime").and_then(|d| parse_date(&d))
            }
            "script"
                if dom::attr(&n, "type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("application/ld+json")) =>
            {
                let raw = dom::text(&n);
                if raw.len() > 1 << 20 {
                    continue;
                }
                // serde_json stops at depth 128: no stack risk
                let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                if m.published.is_none() {
                    m.published = ld(&v, "datePublished")
                        .and_then(Value::as_str)
                        .and_then(parse_date);
                }
                if m.modified.is_none() {
                    m.modified = ld(&v, "dateModified")
                        .and_then(Value::as_str)
                        .and_then(parse_date);
                }
                if m.author.is_none() {
                    m.author = ld(&v, "author")
                        .and_then(ld_author)
                        .map(|a| dom::collapse(&a));
                }
            }
            _ => {}
        }
    }
    m.published = m.published.or(og_published).or(time_attr);
    m
}
