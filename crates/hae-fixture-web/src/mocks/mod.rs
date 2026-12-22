//! Search endpoints in the shapes of the registry's adapter families (§3.7.2), with synthetic answers built
//! from the query: `search.fixture.test` (a generic JSON and a generic XML search, a mapping-breaking HTML
//! answer), MediaWiki, Stack Exchange, GitHub, crates.io, npm and arXiv; `registry` (WE5) mocks the other registry
//! hosts. A registry host without a mock path answers `robots.txt` (allow) and synthetic pages.
//!
//! Every JSON endpoint answers the query `mapping-break` with a 200 HTML page (the "mapping broke" case).

pub(crate) mod mcp_registry;
mod registry;

use serde_json::{Value, json};

use crate::content::{Rng, date, esc, seed};
use crate::reply::{Reply, Req, page};

/// The registry hosts the fixture resolver answers (the certificate in `make-tls.sh` names each).
pub const REGISTRY_HOSTS: &[&str] = &[
    "en.wikipedia.org",
    "de.wikipedia.org",
    "en.wiktionary.org",
    "en.wikinews.org",
    "www.wikidata.org",
    "wiki.archlinux.org",
    "developer.mozilla.org",
    "api.github.com",
    "github.com",
    "crates.io",
    "registry.npmjs.org",
    "www.npmjs.com",
    "pypi.org",
    "rubygems.org",
    "azuresearch-usnc.nuget.org",
    "www.nuget.org",
    "packagist.org",
    "hex.pm",
    "pub.dev",
    "hub.docker.com",
    "formulae.brew.sh",
    "huggingface.co",
    "services.nvd.nist.gov",
    "nvd.nist.gov",
    "api.osv.dev",
    "osv.dev",
    "api.stackexchange.com",
    "stackoverflow.com",
    "hn.algolia.com",
    "news.ycombinator.com",
    "export.arxiv.org",
    "arxiv.org",
    "api.crossref.org",
    "api.openalex.org",
    "www.ebi.ac.uk",
    "europepmc.org",
    "archive.org",
    "datatracker.ietf.org",
    "www.rfc-editor.org",
    "www.gov.uk",
    "docs.rs",
];

/// One synthetic hit: title, slug, snippet, date.
struct Hit {
    title: String,
    slug: String,
    snippet: String,
    date: String,
}

/// `n` (1-10) deterministic hits for `q`; the query `none` has none.
fn hits(q: &str, n: Option<String>) -> Vec<Hit> {
    let n = n
        .and_then(|n| n.parse().ok())
        .unwrap_or(5usize)
        .clamp(1, 10);
    if q.trim().is_empty() || q == "none" {
        return Vec::new();
    }
    let mut rng = Rng::new(seed(q));
    (0..n)
        .map(|i| {
            let w = rng.word();
            Hit {
                title: format!("{q} {w}"),
                slug: format!(
                    "{}-{w}",
                    q.split_whitespace()
                        .collect::<Vec<_>>()
                        .join("-")
                        .to_lowercase()
                ),
                snippet: format!("{} {q} {}", rng.sentence(), rng.sentence()),
                date: date((i * 30) as u32),
            }
        })
        .collect()
}

fn broken() -> Reply {
    Reply::html(page(
        "Maintenance",
        "",
        "<p>This API now answers in HTML.</p>",
    ))
}

fn q(r: &Req, name: &str) -> String {
    r.param(name).unwrap_or_default()
}

pub fn handle(r: &Req) -> Reply {
    let query = [
        "q",
        "srsearch",
        "search",
        "text",
        "query",
        "search_query",
        "keywordSearch",
        "title__icontains",
    ]
    .iter()
    .find_map(|k| r.param(k))
    .map(|v| v.strip_prefix("all:").map(str::to_string).unwrap_or(v))
    .unwrap_or_default();
    if query == "mapping-break" && r.path != "/robots.txt" {
        return broken();
    }
    match r.host.as_str() {
        _ if let Some(reply) = registry::handle(r) => reply,
        "search.fixture.test" => generic(r),
        "en.wikipedia.org" | "de.wikipedia.org" | "en.wiktionary.org" | "en.wikinews.org"
        | "wiki.archlinux.org" | "www.wikidata.org" => mediawiki(r),
        "api.stackexchange.com" => stackexchange(r),
        "api.github.com" => github(r),
        "crates.io" => crates(r),
        "registry.npmjs.org" => npm(r),
        "export.arxiv.org" => arxiv(r),
        "arxiv.org" => match r.path.as_str() {
            "/robots.txt" => {
                Reply::text("User-agent: *\nCrawl-delay: 15\nAllow: /abs/\nDisallow: /\n")
            }
            p if p.starts_with("/abs/") => Reply::html(page(
                &format!("Abstract {}", &p[5..]),
                "",
                &format!(
                    "<main><h1>Abstract</h1><p>{}</p></main>",
                    Rng::new(seed(p)).paragraph(4)
                ),
            )),
            _ => Reply::not_found(),
        },
        _ => match r.path.as_str() {
            "/robots.txt" => Reply::text(crate::hosts::sites::ALLOW_ALL),
            // a result link of any mock: a plain synthetic page
            p if p != "/" => Reply::html(page(
                &format!("{} {p}", r.host),
                "",
                &format!(
                    "<main><h1>{}</h1><p>{}</p></main>",
                    esc(p),
                    Rng::new(seed(p)).paragraph(4)
                ),
            )),
            _ => Reply::new(
                404,
                "application/json",
                json!({"error": "no mock for this host yet"}).to_string(),
            ),
        },
    }
}

/// `search.fixture.test`: `/api/search?q=&n=` (JSON), `/api/search.xml?q=` (RSS), `/api/broken?q=` (HTML),
/// `/api/empty?q=`, `/api/slow?q=` (answers after 8 s on the tokio clock).
fn generic(r: &Req) -> Reply {
    let (qv, n) = (q(r, "q"), r.param("n"));
    let json_hits = |hs: Vec<Hit>| json!({"query": qv, "results": hs.iter().map(|h| json!({"title": h.title, "url": format!("https://docs.fixture.test/guide/{}", h.slug), "snippet": h.snippet, "date": h.date})).collect::<Vec<_>>()});
    match r.path.as_str() {
        "/robots.txt" => Reply::text(crate::hosts::sites::ALLOW_ALL),
        "/api/search" => Reply::json(&json_hits(hits(&qv, n))),
        "/api/slow" => {
            Reply::json(&json_hits(hits(&qv, n))).delayed(std::time::Duration::from_secs(8))
        }
        "/api/empty" => Reply::json(&json!({"query": qv, "results": []})),
        "/api/broken" => broken(),
        "/api/search.xml" => {
            let items: String = hits(&qv, n)
                .iter()
                .map(|h| format!("<item><title>{}</title><link>https://docs.fixture.test/guide/{}</link><description>{}</description><pubDate>{}</pubDate></item>\n", esc(&h.title), h.slug, esc(&h.snippet), h.date))
                .collect();
            Reply::xml(
                "application/rss+xml",
                format!(
                    "<?xml version=\"1.0\"?>\n<rss version=\"2.0\"><channel><title>Results for {}</title>\n{items}</channel></rss>\n",
                    esc(&qv)
                ),
            )
        }
        _ => Reply::not_found(),
    }
}

/// MediaWiki `api.php` (`list=search`, `wbsearchentities`) and `/wiki/<title>` pages. Robots disallows
/// `/w/` like a real wiki (the source's basis is `api_docs`).
fn mediawiki(r: &Req) -> Reply {
    let host = r.host.clone();
    match r.path.as_str() {
        // ArchWiki's API path is allowed (§3.7.2 basis R); the Wikimedia wikis disallow `/w/` (basis `api_docs`).
        "/robots.txt" if host == "wiki.archlinux.org" => {
            Reply::text("User-agent: *\nDisallow: /index.php\n")
        }
        "/robots.txt" => {
            Reply::text("User-agent: *\nDisallow: /w/\nAllow: /w/load.php\nDisallow: /api.php\n")
        }
        "/w/api.php" | "/api.php" if r.param("action").as_deref() == Some("wbsearchentities") => {
            let hs = hits(&q(r, "search"), r.param("limit"));
            Reply::json(
                &json!({"searchinfo": {"search": q(r, "search")}, "search": hs.iter().enumerate().map(|(i, h)| json!({"id": format!("Q{}", 100 + i), "label": h.title, "description": h.snippet, "url": format!("//{host}/wiki/Q{}", 100 + i)})).collect::<Vec<_>>(), "success": 1}),
            )
        }
        "/w/api.php" | "/api.php" => {
            let hs = hits(&q(r, "srsearch"), r.param("srlimit"));
            let search: Vec<Value> = hs.iter().enumerate().map(|(i, h)| json!({"ns": 0, "title": h.title, "pageid": 1000 + i, "snippet": highlight(&h.snippet), "timestamp": format!("{}T12:00:00Z", h.date)})).collect();
            Reply::json(
                &json!({"batchcomplete": true, "query": {"searchinfo": {"totalhits": search.len()}, "search": search}}),
            )
        }
        p if p.starts_with("/wiki/") || p.starts_with("/title/") => {
            let title = p
                .split_once('/')
                .map_or(p, |x| x.1)
                .split_once('/')
                .map_or("", |x| x.1)
                .replace('_', " ");
            let mut rng = Rng::new(seed(p));
            Reply::html(page(
                &format!("{title} - Fixture wiki"),
                "",
                &format!(
                    "<main><h1 id=\"firstHeading\">{}</h1><p>{}</p><h2 id=\"History\">History</h2><p>{}</p></main>",
                    esc(&title),
                    rng.paragraph(4),
                    rng.paragraph(3)
                ),
            ))
        }
        _ => Reply::not_found(),
    }
}

/// MediaWiki's search highlighting: the second word wrapped in `<span class="searchmatch">`.
fn highlight(s: &str) -> String {
    let mut w = s.splitn(3, ' ');
    let (a, b, rest) = (
        w.next().unwrap_or(""),
        w.next().unwrap_or(""),
        w.next().unwrap_or(""),
    );
    format!("{a} <span class=\"searchmatch\">{b}</span> {rest}")
}

/// Stack Exchange 2.3: `/search/advanced` and `/questions/{ids}/answers`, with `quota_remaining`; the query
/// `backoff` adds `backoff: 10`, the query `quota` answers with `quota_remaining: 0`. Robots answers 400.
fn stackexchange(r: &Req) -> Reply {
    let p = r.path.as_str();
    if p == "/robots.txt" {
        return Reply::status(400);
    }
    let qv = q(r, "q");
    let wrap = |items: Vec<Value>| {
        let mut v = json!({"items": items, "has_more": false, "quota_max": 300, "quota_remaining": if qv == "quota" { 0 } else { 297 }});
        if qv == "backoff" {
            v["backoff"] = json!(10);
        }
        Reply::json(&v)
    };
    if p == "/2.3/search/advanced" {
        let items = hits(&qv, r.param("pagesize")).iter().enumerate().map(|(i, h)| json!({
            "question_id": 5000 + i, "title": esc(&h.title), "link": format!("https://stackoverflow.com/questions/{}/{}", 5000 + i, h.slug),
            "body": format!("<p>{}</p><pre><code>let x = {i};</code></pre>", esc(&h.snippet)), "score": 10 - i as i64, "is_answered": true,
            "last_activity_date": 1_767_225_600 + i as i64 * 86_400, "content_license": "CC BY-SA 4.0", "tags": ["rust"]
        })).collect();
        return wrap(items);
    }
    if let Some(ids) = p
        .strip_prefix("/2.3/questions/")
        .and_then(|s| s.strip_suffix("/answers"))
    {
        let items = ids.split(';').enumerate().map(|(i, id)| json!({
            "answer_id": 9000 + i, "question_id": id.parse::<u64>().unwrap_or(0), "score": 5, "is_accepted": i == 0,
            "body": format!("<p>{}</p>", esc(&Rng::new(seed(id)).paragraph(2))), "content_license": "CC BY-SA 4.0",
            "last_activity_date": 1_767_225_600
        })).collect();
        return wrap(items);
    }
    Reply::not_found()
}

/// GitHub `/search/repositories` and `/search/issues` with the rate headers; the query `ratelimited`
/// answers 403 with `X-RateLimit-Remaining: 0`. Robots answers 404.
fn github(r: &Req) -> Reply {
    let qv = q(r, "q");
    let rate = |reply: Reply, left: &str| {
        reply
            .header("x-ratelimit-limit", "10")
            .header("x-ratelimit-remaining", left)
            .header("x-ratelimit-reset", "1767225660")
            .header("x-ratelimit-resource", "search")
    };
    if qv == "ratelimited" {
        return rate(
            Reply::new(
                403,
                "application/json",
                json!({"message": "API rate limit exceeded"}).to_string(),
            ),
            "0",
        );
    }
    let hs = hits(&qv, r.param("per_page"));
    match r.path.as_str() {
        "/robots.txt" => Reply::not_found(),
        "/search/repositories" => rate(
            Reply::json(
                &json!({"total_count": hs.len(), "incomplete_results": false, "items": hs.iter().map(|h| json!({"full_name": format!("fixture/{}", h.slug), "html_url": format!("https://github.com/fixture/{}", h.slug), "description": h.snippet, "updated_at": format!("{}T08:00:00Z", h.date), "stargazers_count": 42})).collect::<Vec<_>>()}),
            ),
            "9",
        ),
        "/search/issues" => rate(
            Reply::json(
                &json!({"total_count": hs.len(), "incomplete_results": false, "items": hs.iter().enumerate().map(|(i, h)| json!({"title": h.title, "html_url": format!("https://github.com/fixture/{}/issues/{}", h.slug, i + 1), "body": format!("## Steps\n\n{}\n\n```rust\nfn main() {{}}\n```", h.snippet), "updated_at": format!("{}T08:00:00Z", h.date), "state": "open"})).collect::<Vec<_>>()}),
            ),
            "9",
        ),
        _ => Reply::not_found(),
    }
}

/// crates.io `/api/v1/crates?q=&per_page=`.
fn crates(r: &Req) -> Reply {
    match r.path.as_str() {
        "/robots.txt" => {
            Reply::text("User-agent: *\nDisallow: /api/v1/crates/*/download\nAllow: /\n")
        }
        "/api/v1/crates" => {
            let hs = hits(&q(r, "q"), r.param("per_page"));
            Reply::json(
                &json!({"crates": hs.iter().map(|h| json!({"name": h.slug, "description": h.snippet, "updated_at": format!("{}T00:00:00.000000Z", h.date), "documentation": format!("https://docs.rs/{}", h.slug), "repository": format!("https://github.com/fixture/{}", h.slug), "max_version": "1.0.0"})).collect::<Vec<_>>(), "meta": {"total": hs.len()}}),
            )
        }
        p if p.starts_with("/crates/") => Reply::html(page(
            &format!("{} - crates.io", &p[8..]),
            "",
            "<div id=\"main\"></div><noscript>For full functionality of this site it is necessary to enable JavaScript.</noscript>",
        )),
        _ => Reply::not_found(),
    }
}

/// npm `/-/v1/search?text=&size=`.
fn npm(r: &Req) -> Reply {
    match r.path.as_str() {
        "/robots.txt" => Reply::text(crate::hosts::sites::ALLOW_ALL),
        "/-/v1/search" => {
            let hs = hits(&q(r, "text"), r.param("size"));
            Reply::json(
                &json!({"objects": hs.iter().map(|h| json!({"package": {"name": h.slug, "version": "2.0.0", "description": h.snippet, "date": format!("{}T00:00:00.000Z", h.date), "links": {"npm": format!("https://www.npmjs.com/package/{}", h.slug), "homepage": format!("https://docs.fixture.test/{}", h.slug), "repository": format!("https://github.com/fixture/{}", h.slug)}}, "score": {"final": 0.5}})).collect::<Vec<_>>(), "total": hs.len()}),
            )
        }
        _ => Reply::not_found(),
    }
}

/// arXiv `/api/query?search_query=all:<q>&max_results=` (Atom). Robots disallows `/api` (basis `api_docs`).
fn arxiv(r: &Req) -> Reply {
    match r.path.as_str() {
        "/robots.txt" => Reply::text("User-agent: *\nDisallow: /api\n"),
        "/api/query" => {
            let qv = q(r, "search_query");
            let qv = qv.strip_prefix("all:").unwrap_or(&qv);
            let entries: String = hits(qv, r.param("max_results")).iter().enumerate().map(|(i, h)| format!(
                "<entry><id>http://arxiv.org/abs/2601.{:05}v1</id><published>{d}T00:00:00Z</published><updated>{d}T00:00:00Z</updated><title>{}</title><summary>{}</summary><author><name>Fixture Author</name></author><link href=\"http://arxiv.org/abs/2601.{:05}v1\" rel=\"alternate\" type=\"text/html\"/><link title=\"pdf\" href=\"http://arxiv.org/pdf/2601.{:05}v1\" rel=\"related\" type=\"application/pdf\"/></entry>\n",
                i + 1, esc(&h.title), esc(&h.snippet), i + 1, i + 1, d = h.date)).collect();
            Reply::xml(
                "application/atom+xml; charset=utf-8",
                format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\" xmlns:opensearch=\"http://a9.com/-/spec/opensearch/1.1/\">\n<title type=\"html\">ArXiv Query: {}</title>\n<id>http://arxiv.org/api/fixture</id>\n<updated>2026-01-01T00:00:00Z</updated>\n{entries}</feed>\n",
                    esc(qv)
                ),
            )
        }
        _ => Reply::not_found(),
    }
}
