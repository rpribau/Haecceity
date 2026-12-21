//! The `/v1` API (§3.13): `GET /v1/search`, `GET /v1/stats`, `POST /v1/seed`. The server answers only from its own
//! index; **no endpoint fetches a URL a client names** (a seed is queued for the crawler, which fetches it later
//! under the same SSRF, robots and politeness rules as any URL, \[A18\]).
//!
//! Before any work (`guard`): request line ≤ 8 KiB, no body except on `/v1/seed` (≤ 64 KiB JSON); then the key.
//! With keys configured every request needs `Authorization: Bearer <key>`: a missing or wrong key is answered `401`
//! from a per-source-address bucket (10 a minute, then `429`); a right key spends its own per-minute quota
//! (`429` + `Retry-After`, `X-RateLimit-*` on every answer). Without keys the server only ever listens on
//! loopback (`main.rs` refuses anything else) and also refuses a `Host` that is not loopback, so a web page that
//! rebinds its name to 127.0.0.1 cannot read it; `/v1/seed` needs an operator key and is closed in that mode.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, RawQuery, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hae_index::{Crawler, LocalIndex, crawl, dedup};
use hae_net::{Lists, ssrf};
use hae_web::{DateTime, Index, IndexQuery, Kind, Page, Url, planner, rank};
use serde_json::{Value, json};

use crate::keys::{Keys, Quota};

pub const MAX_REQUEST_LINE: usize = 8 * 1024;
pub const MAX_BODY: usize = 64 * 1024;
pub const MAX_QUERY_CHARS: usize = 300;
pub const MAX_N: usize = 20;
/// Passages per result and characters per passage (§4.4): never a page body.
pub const PASSAGES: usize = 2;
pub const PASSAGE_CHARS: usize = 700;

pub struct App {
    pub index: Arc<LocalIndex>,
    /// `None` only in tests that do not seed.
    pub crawler: Option<Arc<Crawler>>,
    pub keys: Keys,
    /// `allow_domains`/`deny_domains` of `search.toml`: seeds and answers.
    pub lists: Lists,
    pub withheld: Withheld,
    pub operator_contact: Option<String>,
}

/// What `hae-search remove` took down (`<data>/removed.txt`: one URL or host per line).
#[derive(Debug, Default)]
pub struct Withheld {
    urls: Vec<Url>,
    keys: HashSet<String>,
    hosts: Vec<String>,
}

impl Withheld {
    pub fn parse(text: &str) -> Withheld {
        let mut w = Withheld::default();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            match Url::parse(line) {
                Ok(u) if line.contains("://") => {
                    w.keys.insert(dedup::key(&u));
                    w.urls.push(u);
                }
                _ => w.hosts.push(dedup::fold_host(line)),
            }
        }
        w
    }

    pub fn urls(&self) -> &[Url] {
        &self.urls
    }

    /// The removed hosts as deny patterns (the host and its subdomains), so the crawler never fetches them again.
    pub fn deny_patterns(&self) -> Vec<String> {
        self.hosts
            .iter()
            .flat_map(|h| [h.clone(), format!("*.{h}")])
            .collect()
    }

    pub fn host(&self, host: &str) -> bool {
        let h = dedup::fold_host(host);
        self.hosts
            .iter()
            .any(|w| h == *w || h.ends_with(&format!(".{w}")))
    }
}

impl App {
    /// Never served: removed pages and hosts, hosts outside the lists, and arXiv e-prints (their terms, §4.4).
    pub fn withheld(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return true;
        };
        let h = host.to_ascii_lowercase();
        self.withheld.host(host)
            || self.withheld.keys.contains(&dedup::key(url))
            || self.lists.deny.matches(host, None)
            || (!self.lists.allow.0.is_empty() && !self.lists.allow.matches(host, None))
            || h == "arxiv.org"
            || h.ends_with(".arxiv.org")
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/v1/search", get(search))
        .route("/v1/stats", get(stats))
        .route("/v1/seed", post(seed))
        .fallback(|| async { error(StatusCode::NOT_FOUND, "no such endpoint") })
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// The key a request came with (`None`: the no-key loopback mode).
#[derive(Clone, Copy)]
struct Caller(Option<usize>);

fn error(status: StatusCode, msg: &str) -> Response {
    (status, axum::Json(json!({ "error": msg }))).into_response()
}

fn rate_headers(h: &mut HeaderMap, q: Quota) {
    h.insert("x-ratelimit-limit", HeaderValue::from(q.limit));
    h.insert("x-ratelimit-remaining", HeaderValue::from(q.remaining));
    h.insert("x-ratelimit-reset", HeaderValue::from(q.reset));
}

fn too_many(retry_after: u64, msg: &str) -> Response {
    let mut r = error(StatusCode::TOO_MANY_REQUESTS, msg);
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(retry_after));
    r
}

async fn guard(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: Request,
    next: Next,
) -> Response {
    let line =
        req.method().as_str().len() + req.uri().path_and_query().map_or(0, |p| p.as_str().len());
    if line > MAX_REQUEST_LINE {
        return error(StatusCode::URI_TOO_LONG, "request line over 8 KiB");
    }
    let h = req.headers();
    let body = h.contains_key(header::TRANSFER_ENCODING)
        || h.get(header::CONTENT_LENGTH)
            .is_some_and(|v| v.to_str().ok() != Some("0"));
    if body && req.uri().path() != "/v1/seed" {
        return error(StatusCode::BAD_REQUEST, "no request body is accepted here");
    }
    if app.keys.is_empty() {
        let host_ok = h
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| Url::parse(&format!("http://{v}/")).ok())
            .is_some_and(|u| match u.host() {
                Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
                Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
                None => false,
            });
        if !host_ok {
            return error(
                StatusCode::FORBIDDEN,
                "without API keys this server answers only requests addressed to 127.0.0.1 or localhost",
            );
        }
        req.extensions_mut().insert(Caller(None));
        return next.run(req).await;
    }
    let now = Instant::now();
    let key = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .and_then(|k| app.keys.find(k.trim()));
    let Some(i) = key else {
        return match app.keys.take_unauth(peer.ip(), now) {
            Err(after) => too_many(after, "too many requests without a valid key"),
            Ok(()) => {
                let mut r = error(StatusCode::UNAUTHORIZED, "a valid API key is required");
                r.headers_mut()
                    .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
                r
            }
        };
    };
    match app.keys.take(i, now) {
        Err(q) => {
            let mut r = too_many(q.reset, "rate limit of this key reached");
            rate_headers(r.headers_mut(), q);
            r
        }
        Ok(q) => {
            req.extensions_mut().insert(Caller(Some(i)));
            let mut r = next.run(req).await;
            rate_headers(r.headers_mut(), q);
            r
        }
    }
}

/// `GET /v1/search?q=&n=&category=&recency=`.
async fn search(State(app): State<Arc<App>>, RawQuery(raw): RawQuery) -> Response {
    let (mut q, mut n, mut kind, mut since) = (None, 5, None, None);
    for (k, v) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        match k.as_ref() {
            "q" => q = Some(v.trim().to_string()),
            "n" => match v.parse::<usize>() {
                Ok(x) if (1..=MAX_N).contains(&x) => n = x,
                _ => return error(StatusCode::BAD_REQUEST, "n must be between 1 and 20"),
            },
            "category" => {
                kind = match v.as_ref() {
                    "reference" => Some(Kind::Wiki),
                    "docs" => Some(Kind::Docs),
                    "code" => Some(Kind::Code),
                    "qa" => Some(Kind::Qa),
                    "papers" => Some(Kind::Paper),
                    "news" => Some(Kind::News),
                    "packages" | "security" | "standards" => None,
                    _ => return error(StatusCode::BAD_REQUEST, "unknown category"),
                }
            }
            "recency" => {
                let days = match v.as_ref() {
                    "day" => 1,
                    "week" => 7,
                    "month" => 30,
                    "year" => 365,
                    _ => return error(StatusCode::BAD_REQUEST, "unknown recency"),
                };
                since = Some(chrono::Utc::now() - chrono::Duration::days(days));
            }
            _ => {}
        }
    }
    let Some(q) = q.filter(|q| !q.is_empty()) else {
        return error(StatusCode::BAD_REQUEST, "q is required");
    };
    if q.chars().count() > MAX_QUERY_CHARS {
        return error(StatusCode::BAD_REQUEST, "q is over 300 characters");
    }
    match tokio::task::spawn_blocking(move || answer(&app, &q, n, kind, since)).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "search failed"),
    }
}

/// The `/v1/search` answer (the `SearchResult::to_json` item schema): index order, at most `n` results, at most
/// 2 passages of at most 700 characters each, chosen by BM25 within the page; a `nosnippet` page gives none.
pub fn answer(app: &App, q: &str, n: usize, kind: Option<Kind>, since: Option<DateTime>) -> Value {
    let iq = IndexQuery {
        terms: planner::terms(q),
        phrases: q
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect(),
        host: None,
        kind,
        since,
        limit: (n * 3).min(100),
    };
    let mut results = Vec::new();
    for hit in app.index.search(&iq) {
        if results.len() >= n {
            break;
        }
        if app.withheld(&hit.url) {
            continue;
        }
        let Some(p) = app.index.get(&hit.url) else {
            continue;
        };
        let passages: Vec<Value> = if p.signals.nosnippet {
            Vec::new()
        } else {
            best(q, &p)
        };
        results.push(json!({
            "url": p.url.as_str(),
            "title": p.title,
            "host": p.url.host_str().unwrap_or_default(),
            "date": p.published,
            "fetched": p.fetched,
            "source": p.source,
            "licence": Value::Null,
            "passages": passages,
        }));
    }
    json!({ "query": q, "results": results })
}

fn best(q: &str, p: &Page) -> Vec<Value> {
    let input = hae_web::extract::Input {
        url: &p.url,
        content_type: "text/markdown",
        body: p.markdown.as_bytes(),
        signals: Default::default(),
        last_modified: None,
        role: hae_net::Role::Crawl,
        source: "",
        fetched: p.fetched,
    };
    let Ok(x) = hae_web::extract::extract_sync(&input) else {
        return Vec::new();
    };
    let all = hae_web::passages::passages(&x.blocks);
    let docs: Vec<rank::Doc<'_>> = all
        .iter()
        .map(|a| rank::Doc {
            text: &a.text,
            heading: &a.heading_path,
            title: &p.title,
        })
        .collect();
    let scores = rank::bm25(q, &docs);
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then(a.cmp(b)));
    order
        .into_iter()
        .take(PASSAGES)
        .map(|i| {
            json!({
                "text": hae_web::result::clip(&all[i].text, PASSAGE_CHARS),
                "anchor": all[i].anchor,
            })
        })
        .collect()
}

/// `GET /v1/stats`.
async fn stats(State(app): State<Arc<App>>) -> Response {
    let s = app.index.stats();
    axum::Json(json!({
        "pages": s.pages,
        "hosts": s.hosts,
        "bytes": s.bytes,
        "oldest": s.oldest,
        "newest": s.newest,
        "operator_contact": app.operator_contact,
    }))
    .into_response()
}

/// A seed as the operator typed it (a URL, or a bare host meaning `https://<host>/`), checked before it is
/// stored (\[A18\]): `ssrf::check_url` (scheme, credentials, private or reserved names and addresses), the
/// domain lists, the trap rules. A public name that resolves to a private address is refused later, at the
/// crawler's resolution, never fetched.
pub fn check_seed(raw: &str, lists: &Lists) -> Result<Url, String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 2048 || s.chars().any(char::is_control) {
        return Err("not a URL or host".into());
    }
    let text = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}/")
    };
    let mut url = Url::parse(&text).map_err(|e| e.to_string())?;
    url.set_fragment(None);
    ssrf::check_url(&url, lists).map_err(|r| r.to_string())?;
    if let Some(why) = crawl::trap(&url) {
        return Err(format!("never crawled: {why}"));
    }
    Ok(url)
}

/// `POST /v1/seed` with `{"seeds": ["https://…", "host.example"]}` (1-100 entries). All or nothing: one refused
/// seed refuses the request and nothing is queued.
async fn seed(
    State(app): State<Arc<App>>,
    axum::Extension(caller): axum::Extension<Caller>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(i) = caller.0.filter(|i| app.keys.get(*i).seed) else {
        return error(
            StatusCode::FORBIDDEN,
            "seeding needs an operator key (seed = true in search.toml)",
        );
    };
    if !headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"))
    {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "send application/json");
    }
    let seeds: Vec<String> = match serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v.get("seeds").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
    {
        Some(s) => s,
        None => return error(StatusCode::BAD_REQUEST, "expected {\"seeds\": [\"…\"]}"),
    };
    if seeds.is_empty() || seeds.len() > crate::keys::SEEDS_PER_DAY as usize {
        return error(StatusCode::BAD_REQUEST, "send 1 to 100 seeds");
    }
    let name = &app.keys.get(i).name;
    let mut urls = Vec::new();
    for s in &seeds {
        match check_seed(s, &app.lists) {
            Ok(u) => urls.push(u),
            Err(why) => {
                tracing::warn!(key = %name, "seed refused: {}: {why}", s.escape_debug());
                return error(
                    StatusCode::BAD_REQUEST,
                    &format!(
                        "seed refused: {}: {why}; nothing was queued",
                        s.escape_debug()
                    ),
                );
            }
        }
    }
    let Some(crawler) = &app.crawler else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "this server runs no crawler",
        );
    };
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    if !app.keys.take_seeds(i, urls.len() as u32, &today) {
        return too_many(3600, "this key's 100 seeds for today are used");
    }
    match crawler.seed(&urls) {
        Ok(new) => {
            let list: Vec<&str> = urls.iter().map(Url::as_str).collect();
            tracing::info!(key = %name, queued = new, "seeds {list:?}");
            axum::Json(json!({ "queued": new, "known": urls.len() - new })).into_response()
        }
        Err(e) => {
            tracing::warn!("crawl frontier: {e:#}");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the frontier could not store the seeds",
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn withheld_list() {
        let w = Withheld::parse(
            "https://docs.example.org/a#x\n\n  www.gone.example.org \nnot a url://\n",
        );
        assert_eq!(w.urls().len(), 1);
        assert!(w.host("gone.example.org") && w.host("a.gone.example.org"));
        assert!(!w.host("notgone.example.org"));
        let deny = hae_net::DomainList(w.deny_patterns());
        assert!(deny.matches("gone.example.org", None) && deny.matches("x.gone.example.org", None));
        assert!(!deny.matches("docs.example.org", None));
    }
}
