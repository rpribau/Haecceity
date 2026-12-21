//! Discovery (§3.8; WE6): find candidate pages on a host the query names, without a search engine.
//!
//! Mechanisms, cheapest first: the host's client-side search index (Sphinx `searchindex.js`, MkDocs
//! `search/search_index.json`, an MDN-style `search-index.json`), `/llms.txt`, the sitemaps named in `robots.txt`
//! (else `/sitemap.xml`), then an OpenSearch description. Every request goes through `hae-net` with the
//! `robots` basis and [`Role::Fetch`]; at most [`MAX_REQUESTS`] per call ([`Budget`]). Parsed answers are cached
//! 24 h per URL (client-side indexes: an LRU of [`INDEX_LRU`] hosts).
//!
//! S9: the engine never acts on page text. Discovery returns candidates ranked by the query; [`follow_links`] takes
//! links only from pages already read in this call, never from a page reached by a link (depth 1), only on the same
//! registrable domain, only when the anchor text shares a term with the query, and at most [`MAX_LINKS`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use hae_net::{Accept, Bytes, CallId, Net, NetError, RedirectPolicy, Request, Role};
use quick_xml::events::Event;
use tokio::time::Instant;
use url::Url;

use crate::extract::dom;
use crate::index::{DateTime, Page};
use crate::planner::terms;

/// S20: discovery requests per `web_search` call (`robots.txt`, fetched once per host by the fetcher, not counted).
pub const MAX_REQUESTS: u32 = 12;
/// Sitemap files per host per call (the index included).
pub const MAX_SITEMAP_FILES: usize = 10;
/// Cap per sitemap or index file.
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// Link-following: pages per call.
pub const MAX_LINKS: usize = 6;
/// Client-side indexes kept in memory.
pub const INDEX_LRU: usize = 8;
/// How long a parsed answer is reused.
pub const TTL: Duration = Duration::from_secs(24 * 3600);
/// `Page::source` of a page reached through [`follow_links`]: its links are never followed (depth 1).
pub const LINK_SOURCE: &str = "discovery-link";
const TIMEOUT: Duration = Duration::from_secs(6);

/// The per-call request budget, shared by every discovery host of one `web_search`.
#[derive(Debug)]
pub struct Budget {
    left: AtomicU32,
    used: AtomicU32,
}

impl Budget {
    pub fn new(n: u32) -> Budget {
        Budget {
            left: AtomicU32::new(n),
            used: AtomicU32::new(0),
        }
    }
    /// Takes one request; false when none is left.
    // `fetch_update` is deprecated for `try_update` (1.95), above the workspace MSRV 1.89.
    #[allow(deprecated)]
    pub fn take(&self) -> bool {
        let ok = self
            .left
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        if ok {
            self.used.fetch_add(1, Ordering::SeqCst);
        }
        ok
    }
    pub fn used(&self) -> u32 {
        self.used.load(Ordering::SeqCst)
    }
}

impl Default for Budget {
    fn default() -> Self {
        Budget::new(MAX_REQUESTS)
    }
}

/// How a candidate was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    ClientIndex,
    LlmsTxt,
    Sitemap,
    OpenSearch,
    Link,
}

/// A page worth reading, with what discovery knows about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub url: Url,
    pub title: String,
    pub snippet: Option<String>,
    /// `<lastmod>` of a sitemap entry.
    pub date: Option<DateTime>,
    pub via: Via,
    /// Query terms matched (higher is better).
    pub score: u32,
}

/// What to run discovery on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub root: Url,
    /// The host's client-side search index, from the alias table.
    pub index: Option<Url>,
}

/// The discovery state of the process: parsed answers by URL, client-side indexes by host.
#[derive(Default)]
pub struct Discovery {
    files: Mutex<HashMap<String, (Instant, Parsed)>>,
    indexes: Mutex<VecDeque<(String, Instant, Vec<Doc>)>>,
}

#[derive(Debug, Clone)]
enum Parsed {
    /// A sitemap: `urlset` entries and `sitemapindex` children.
    Sitemap {
        urls: Vec<(Url, Option<DateTime>)>,
        children: Vec<(Url, Option<DateTime>)>,
    },
    Llms(Vec<Doc>),
    /// The chosen OpenSearch template (`None`: no usable one).
    OpenSearch(Option<Template>),
    /// The home page's OpenSearch description URL.
    Home(Option<Url>),
    /// A definitive failure (404, refused): not asked again within the TTL.
    Nothing,
}

/// One document of a client-side index or an `llms.txt` list.
#[derive(Debug, Clone)]
struct Doc {
    url: Url,
    title: String,
    text: String,
    /// Index terms pointing at this document (Sphinx `terms`).
    keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Template {
    template: String,
    kind: TemplateKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TemplateKind {
    Feed,
    Json,
    Html,
}

impl Discovery {
    pub fn new() -> Discovery {
        Discovery::default()
    }

    /// Candidates for `query` on `target`'s host, best first, at most `want`. Never fails: a mechanism that
    /// does not answer is skipped. Stops early when `want` matching candidates were found or the budget ran out.
    pub async fn run(
        &self,
        net: &Net,
        target: &Target,
        query: &str,
        want: usize,
        budget: &Budget,
        call: Option<CallId>,
    ) -> Vec<Candidate> {
        let q = terms(query);
        let ctx = Ctx {
            net,
            budget,
            call,
            q: &q,
        };
        let root = &target.root;
        let Ok(origin) = Url::parse(&format!("{}/", root.origin().ascii_serialization())) else {
            return Vec::new();
        };
        let mut out: Vec<Candidate> = Vec::new();
        let enough = |out: &Vec<Candidate>| out.iter().filter(|c| c.score > 0).count() >= want;

        if let Some(index) = &target.index {
            out.extend(self.client_index(&ctx, index, root).await);
        }
        if !enough(&out)
            && let Ok(u) = origin.join("llms.txt")
        {
            out.extend(self.llms(&ctx, &u, root).await);
        }
        if !enough(&out) {
            out.extend(self.sitemaps(&ctx, &origin, root, want).await);
        }
        if !enough(&out) {
            out.extend(self.opensearch(&ctx, &origin, root, query).await);
        }
        rank(out, want)
    }

    fn cached(&self, key: &str) -> Option<Parsed> {
        let files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        files
            .get(key)
            .filter(|(at, _)| at.elapsed() < TTL)
            .map(|(_, p)| p.clone())
    }

    fn store(&self, key: &str, p: Parsed) {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        files.retain(|_, (at, _)| at.elapsed() < TTL);
        files.insert(key.to_owned(), (Instant::now(), p));
    }

    /// A cached parse of `url`, else one request (charged to the budget) parsed by `parse`.
    async fn load(
        &self,
        ctx: &Ctx<'_>,
        url: &Url,
        accept: Accept,
        parse: impl FnOnce(&Url, &[u8]) -> Parsed,
    ) -> Option<Parsed> {
        if let Some(p) = self.cached(url.as_str()) {
            return Some(p);
        }
        let resp = ctx.get(url, accept).await?;
        let p = match resp {
            Ok((final_url, body)) => parse(&final_url, &body),
            Err(e) if transient(&e) => return None,
            Err(_) => Parsed::Nothing,
        };
        self.store(url.as_str(), p.clone());
        Some(p)
    }

    async fn client_index(&self, ctx: &Ctx<'_>, index: &Url, root: &Url) -> Vec<Candidate> {
        let host = index.host_str().unwrap_or("").to_owned();
        let docs = {
            let mut lru = self.indexes.lock().unwrap_or_else(|e| e.into_inner());
            match lru
                .iter()
                .position(|(h, at, _)| *h == host && at.elapsed() < TTL)
            {
                Some(i) => {
                    let e = lru.remove(i).expect("position is in range");
                    let docs = e.2.clone();
                    lru.push_front(e);
                    Some(docs)
                }
                None => None,
            }
        };
        let docs = match docs {
            Some(d) => d,
            None => {
                let Some(Ok((final_url, body))) = ctx.get(index, Accept::Json).await else {
                    return Vec::new();
                };
                let docs = parse_client_index(&final_url, &body);
                let mut lru = self.indexes.lock().unwrap_or_else(|e| e.into_inner());
                lru.retain(|(h, _, _)| *h != host);
                lru.push_front((host, Instant::now(), docs.clone()));
                lru.truncate(INDEX_LRU);
                docs
            }
        };
        score_docs(&docs, ctx.q, root, Via::ClientIndex)
    }

    async fn llms(&self, ctx: &Ctx<'_>, url: &Url, root: &Url) -> Vec<Candidate> {
        match self.load(ctx, url, Accept::Page, parse_llms).await {
            Some(Parsed::Llms(docs)) => score_docs(&docs, ctx.q, root, Via::LlmsTxt),
            _ => Vec::new(),
        }
    }

    async fn sitemaps(
        &self,
        ctx: &Ctx<'_>,
        origin: &Url,
        root: &Url,
        want: usize,
    ) -> Vec<Candidate> {
        let robots = ctx.net.robots(&origin.origin(), Role::Fetch).await;
        let mut queue: VecDeque<Url> = robots
            .sitemaps()
            .iter()
            .filter_map(|s| Url::parse(s).ok())
            .filter(|u| same_registrable(u, origin))
            .collect();
        if queue.is_empty() {
            queue.extend(origin.join("sitemap.xml").ok());
        }
        let mut files = 0usize;
        let mut seen: HashSet<Url> = HashSet::new();
        let mut out = Vec::new();
        while let Some(u) = queue.pop_front() {
            if out.len() >= want {
                break;
            }
            if files >= MAX_SITEMAP_FILES || !seen.insert(u.clone()) {
                continue;
            }
            files += 1;
            let Some(Parsed::Sitemap { urls, children }) =
                self.load(ctx, &u, Accept::Xml, parse_sitemap).await
            else {
                continue;
            };
            for (url, date) in urls {
                if !url.as_str().starts_with(root.as_str()) {
                    continue;
                }
                let score = overlap(ctx.q, &terms(&path_words(&url)));
                if score > 0 {
                    out.push(Candidate {
                        title: title_from_path(&url),
                        url,
                        snippet: None,
                        date,
                        via: Via::Sitemap,
                        score,
                    });
                }
            }
            // Lazily: the child sitemaps whose own URL matches the query first, then the newest.
            let mut kids: Vec<_> = children
                .into_iter()
                .filter(|(c, _)| same_registrable(c, origin))
                .collect();
            kids.sort_by(|(a, da), (b, db)| {
                overlap(ctx.q, &terms(&path_words(b)))
                    .cmp(&overlap(ctx.q, &terms(&path_words(a))))
                    .then(db.cmp(da))
                    .then(a.as_str().cmp(b.as_str()))
            });
            queue.extend(kids.into_iter().map(|(c, _)| c));
        }
        out
    }

    async fn opensearch(
        &self,
        ctx: &Ctx<'_>,
        origin: &Url,
        root: &Url,
        query: &str,
    ) -> Vec<Candidate> {
        let Some(Parsed::Home(Some(desc))) = self.load(ctx, origin, Accept::Page, parse_home).await
        else {
            return Vec::new();
        };
        if !same_registrable(&desc, origin) {
            return Vec::new();
        }
        let robots = ctx.net.robots(&origin.origin(), Role::Fetch).await;
        let Some(Parsed::OpenSearch(Some(t))) = self
            .load(ctx, &desc, Accept::Xml, |_, body| {
                Parsed::OpenSearch(choose_template(body, &|path| robots.allows(path)))
            })
            .await
        else {
            return Vec::new();
        };
        let Some(search) = fill_template(&t.template, query) else {
            return Vec::new();
        };
        // The query goes only to the root's own host: the host the ask named and S13 judged (T45-024).
        if search.host_str() != origin.host_str() {
            return Vec::new();
        }
        let accept = match t.kind {
            TemplateKind::Feed => Accept::Feed,
            TemplateKind::Json => Accept::Json,
            TemplateKind::Html => Accept::Page,
        };
        let Some(Ok((final_url, body))) = ctx.get(&search, accept).await else {
            return Vec::new();
        };
        let docs = match t.kind {
            TemplateKind::Feed => parse_feed(&body),
            TemplateKind::Json => parse_json_results(&final_url, &body),
            TemplateKind::Html => parse_html_links(&final_url, &body),
        };
        let mut c = score_docs(&docs, ctx.q, root, Via::OpenSearch);
        // The site's own search engine matched them: keep its hits even when our term overlap is 0.
        for x in &mut c {
            x.score = x.score.max(1);
        }
        c
    }
}

struct Ctx<'a> {
    net: &'a Net,
    budget: &'a Budget,
    call: Option<CallId>,
    q: &'a [String],
}

impl Ctx<'_> {
    /// One request through the fetcher, or `None` when the budget is spent.
    async fn get(&self, url: &Url, accept: Accept) -> Option<Result<(Url, Bytes), NetError>> {
        if !self.budget.take() {
            return None;
        }
        let mut req = Request::get(url.clone(), Role::Fetch);
        req.accept = accept;
        req.max_bytes = MAX_FILE_BYTES;
        req.timeout = TIMEOUT;
        req.redirects = RedirectPolicy::SameSite;
        req.call = self.call.clone();
        Some(match self.net.get(req).await {
            Ok(r) if (200..300).contains(&r.status) => Ok((r.final_url, r.body)),
            Ok(r) => Err(NetError::Http { status: r.status }),
            Err(e) => Err(e),
        })
    }
}

fn transient(e: &NetError) -> bool {
    matches!(
        e,
        NetError::Timeout | NetError::RateLimited { .. } | NetError::Io(_)
    ) || matches!(e, NetError::Http { status } if *status >= 500)
}

fn rank(mut c: Vec<Candidate>, want: usize) -> Vec<Candidate> {
    c.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.date.cmp(&a.date))
            .then(a.url.as_str().cmp(b.url.as_str()))
    });
    let mut seen = HashSet::new();
    c.retain(|x| x.score > 0 && seen.insert(strip_fragment(&x.url)));
    c.truncate(want);
    c
}

fn strip_fragment(u: &Url) -> String {
    let mut u = u.clone();
    u.set_fragment(None);
    u.to_string()
}

/// Query terms that occur among `words` (a word equal to a term, or sharing a 4+ character prefix with it,
/// counts: `semaphores` ~ `semaphore`).
fn overlap(q: &[String], words: &[String]) -> u32 {
    q.iter()
        .filter(|t| {
            words.iter().any(|w| {
                w == *t
                    || (t.len() >= 4
                        && w.len() >= 4
                        && (w.starts_with(t.as_str()) || t.starts_with(w.as_str())))
            })
        })
        .count() as u32
}

fn path_words(u: &Url) -> String {
    u.path().replace(['/', '-', '_', '.'], " ")
}

fn title_from_path(u: &Url) -> String {
    let seg = u
        .path_segments()
        .and_then(|mut s| s.rfind(|s| !s.is_empty()))
        .unwrap_or("");
    let seg = seg
        .strip_suffix(".html")
        .or_else(|| seg.strip_suffix(".htm"))
        .unwrap_or(seg);
    seg.replace(['-', '_'], " ")
}

fn score_docs(docs: &[Doc], q: &[String], root: &Url, via: Via) -> Vec<Candidate> {
    docs.iter()
        .filter(|d| d.url.as_str().starts_with(root.as_str()))
        .filter_map(|d| {
            let title = terms(&d.title);
            let mut words = title.clone();
            words.extend(terms(&d.text));
            words.extend(d.keys.iter().cloned());
            words.extend(terms(&path_words(&d.url)));
            // Title matches weigh double.
            let score = overlap(q, &words) + overlap(q, &title);
            (score > 0 || via == Via::OpenSearch).then(|| Candidate {
                url: d.url.clone(),
                title: d.title.clone(),
                snippet: (!d.text.is_empty()).then(|| dom::cut(&d.text, 300).to_owned()),
                date: None,
                via,
                score,
            })
        })
        .collect()
}

/// `a` and `b` share a registrable domain (`docs.rs` and `www.docs.rs`; an unknown suffix like `fixture.test`
/// counts as one label, so `docs.fixture.test` ≠ `blog.fixture.test`).
pub fn same_registrable(a: &Url, b: &Url) -> bool {
    match (a.host_str(), b.host_str()) {
        (Some(x), Some(y)) => registrable(x) == registrable(y),
        _ => false,
    }
}

fn registrable(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    match psl::domain_str(&host) {
        Some(d) => {
            let known = psl::suffix(host.as_bytes()).is_some_and(|s| s.is_known());
            if known {
                d.to_owned()
            } else {
                // Unknown suffix (`.test`): psl's `*` rule makes `fixture.test` the domain; treat the next label
                // as part of it so hosts under a private test suffix stay apart.
                let labels: Vec<&str> = host.rsplitn(4, '.').collect();
                labels
                    .iter()
                    .take(3)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(".")
            }
        }
        None => host,
    }
}

/// Page URLs and child sitemaps of a sitemap or sitemap index (the crawler's sitemap pass, WE10).
pub fn sitemap_entries(base: &Url, body: &[u8]) -> SitemapEntries {
    match parse_sitemap(base, body) {
        Parsed::Sitemap { urls, children } => (urls, children),
        _ => (Vec::new(), Vec::new()),
    }
}

/// `(urls, children)`, each with its `lastmod`.
pub type SitemapEntries = (Vec<(Url, Option<DateTime>)>, Vec<(Url, Option<DateTime>)>);

// ---------------------------------------------------------------- parsers

/// A sitemap or sitemap index (sitemaps.org protocol): `urlset/url/{loc,lastmod}`,
/// `sitemapindex/sitemap/{loc,lastmod}`. Streaming, so depth is not a concern (S26); at most 50,000 entries.
fn parse_sitemap(base: &Url, body: &[u8]) -> Parsed {
    let mut reader = quick_xml::Reader::from_reader(body);
    reader.config_mut().trim_text(true);
    let mut urls = Vec::new();
    let mut children = Vec::new();
    let mut buf = Vec::new();
    let (mut in_entry, mut is_child) = (false, false);
    let mut field: Option<&'static str> = None;
    let (mut loc, mut lastmod) = (String::new(), String::new());
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                "url" => (in_entry, is_child) = (true, false),
                "sitemap" => (in_entry, is_child) = (true, true),
                "loc" if in_entry => field = Some("loc"),
                "lastmod" if in_entry => field = Some("lastmod"),
                _ => field = None,
            },
            Ok(ev @ (Event::Text(_) | Event::GeneralRef(_))) => {
                let s = match ev {
                    Event::Text(t) => t.into_inner().into_owned(),
                    Event::GeneralRef(r) => {
                        quick_xml::escape::unescape(&format!("&{};", r.into_inner()))
                            .map(|c| c.into_owned())
                            .unwrap_or_default()
                    }
                    _ => String::new(),
                };
                match field {
                    Some("loc") => loc.push_str(s.trim()),
                    Some("lastmod") => lastmod.push_str(s.trim()),
                    _ => {}
                }
            }
            Ok(Event::CData(t)) => {
                if field == Some("loc") {
                    loc.push_str(t.into_inner().trim());
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                "url" | "sitemap" => {
                    if let Ok(u) = base.join(&loc)
                        && matches!(u.scheme(), "http" | "https")
                    {
                        let entry = (u, parse_date(&lastmod));
                        if is_child {
                            children.push(entry);
                        } else {
                            urls.push(entry);
                        }
                    }
                    loc.clear();
                    lastmod.clear();
                    in_entry = false;
                    field = None;
                    if urls.len() + children.len() >= 50_000 {
                        break;
                    }
                }
                _ => field = None,
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Parsed::Sitemap { urls, children }
}

/// W3C Datetime as sitemaps use it: a full RFC 3339 time or a bare `YYYY-MM-DD`.
fn parse_date(s: &str) -> Option<DateTime> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&chrono::Utc))
        .ok()
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
                .map(|d| d.and_utc())
        })
}

/// `llms.txt` (llmstxt.org): markdown list items `- [name](url): notes`; relative URLs against the file.
fn parse_llms(base: &Url, body: &[u8]) -> Parsed {
    let text = String::from_utf8_lossy(body);
    let mut docs = Vec::new();
    for line in text.lines().take(10_000) {
        let line = line.trim_start();
        let Some(rest) = line
            .strip_prefix("- [")
            .or_else(|| line.strip_prefix("* ["))
        else {
            continue;
        };
        let Some((name, rest)) = rest.split_once("](") else {
            continue;
        };
        let Some((href, notes)) = rest.split_once(')') else {
            continue;
        };
        let Ok(url) = base.join(href.trim()) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https") || !same_registrable(&url, base) {
            continue;
        }
        docs.push(Doc {
            url,
            title: name.trim().to_owned(),
            text: notes.trim_start_matches(':').trim().to_owned(),
            keys: Vec::new(),
        });
    }
    Parsed::Llms(docs)
}

/// A client-side search index, by shape: Sphinx `Search.setIndex({...})` (`docnames`, `titles`, `terms`: a term
/// maps to one document index or a list), MkDocs `{"docs": [{"location", "title", "text"}]}`, or an MDN-style
/// array of `{"title", "url"}`. URLs resolve against the index file's directory (Sphinx: `docname` + `.html`,
/// or the docname itself when it ends in `/`, the `dirhtml` builder).
fn parse_client_index(index_url: &Url, body: &[u8]) -> Vec<Doc> {
    let text = String::from_utf8_lossy(body);
    let t = text.trim();
    let json = t
        .strip_prefix("Search.setIndex(")
        .and_then(|r| r.trim_end_matches(';').trim_end().strip_suffix(')'))
        .unwrap_or(t);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let base = index_url.join("./").unwrap_or_else(|_| index_url.clone());
    let base = if index_url.path().ends_with("/search/search_index.json") {
        index_url.join("../").unwrap_or(base)
    } else {
        base
    };
    let s = |x: &serde_json::Value| x.as_str().unwrap_or("").to_owned();
    if let (Some(names), Some(titles)) = (v["docnames"].as_array(), v["titles"].as_array()) {
        let mut docs: Vec<Doc> = names
            .iter()
            .zip(titles)
            .filter_map(|(n, t)| {
                let n = n.as_str()?;
                let href = if n.ends_with('/') || n.is_empty() {
                    n.to_owned()
                } else {
                    format!("{n}.html")
                };
                Some(Doc {
                    url: base.join(&href).ok()?,
                    title: s(t),
                    text: String::new(),
                    keys: Vec::new(),
                })
            })
            .collect();
        for field in ["terms", "titleterms"] {
            if let Some(map) = v[field].as_object() {
                for (term, ids) in map {
                    let ids: Vec<u64> = match ids {
                        serde_json::Value::Array(a) => {
                            a.iter().filter_map(|x| x.as_u64()).collect()
                        }
                        x => x.as_u64().into_iter().collect(),
                    };
                    for i in ids {
                        if let Some(d) = docs.get_mut(i as usize)
                            && d.keys.len() < 200
                        {
                            d.keys.push(term.to_lowercase());
                        }
                    }
                }
            }
        }
        return docs;
    }
    let items = v["docs"].as_array().or_else(|| v.as_array());
    items
        .into_iter()
        .flatten()
        .take(100_000)
        .filter_map(|d| {
            let href = d["location"].as_str().or_else(|| d["url"].as_str())?;
            Some(Doc {
                url: base.join(href).ok()?,
                title: s(&d["title"]),
                text: dom::cut(d["text"].as_str().unwrap_or(""), 2_000).to_owned(),
                keys: Vec::new(),
            })
        })
        .collect()
}

/// The OpenSearch description link of a home page (`<link rel="search"
/// type="application/opensearchdescription+xml" href>`).
fn parse_home(base: &Url, body: &[u8]) -> Parsed {
    let html = String::from_utf8_lossy(&body[..body.len().min(512 * 1024)]);
    let doc = dom::parse(&html);
    let found = dom::descendants(&doc.document).into_iter().find_map(|n| {
        (dom::name(&n) == "link"
            && dom::attr(&n, "rel").is_some_and(|r| {
                r.split_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("search"))
            })
            && dom::attr(&n, "type")
                .is_some_and(|t| t.eq_ignore_ascii_case("application/opensearchdescription+xml")))
        .then(|| dom::attr(&n, "href").and_then(|h| base.join(&h).ok()))
        .flatten()
    });
    Parsed::Home(found.filter(|u| matches!(u.scheme(), "http" | "https")))
}

/// OpenSearch 1.1: the `Url` elements (`template`, `type`, `rel` default `results`). Preference: RSS/Atom, then
/// JSON, then `text/html` only when `allowed(path)` (robots); templates with a `rel` other than `results` or a
/// required parameter other than `searchTerms` are not usable.
fn choose_template(body: &[u8], allowed: &dyn Fn(&str) -> bool) -> Option<Template> {
    let mut reader = quick_xml::Reader::from_reader(body);
    let mut buf = Vec::new();
    let mut found: Vec<Template> = Vec::new();
    loop {
        let event = reader.read_event_into(&mut buf);
        match event {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e))
                if e.local_name().as_ref() == "Url" =>
            {
                let (mut template, mut ty, mut rel) =
                    (None, String::new(), String::from("results"));
                for a in e.attributes().flatten() {
                    let v = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map(|c| c.into_owned())
                        .unwrap_or_default();
                    match a.key.local_name().as_ref() {
                        "template" => template = Some(v),
                        "type" => ty = v.to_ascii_lowercase(),
                        "rel" => rel = v.to_ascii_lowercase(),
                        _ => {}
                    }
                }
                let kind = match ty.split(';').next().unwrap_or("").trim() {
                    "application/rss+xml" | "application/atom+xml" => Some(TemplateKind::Feed),
                    "application/json" => Some(TemplateKind::Json),
                    "text/html" | "application/xhtml+xml" => Some(TemplateKind::Html),
                    _ => None,
                };
                if let (Some(kind), Some(template)) = (kind, template) {
                    let probe = fill_template(&template, "x");
                    let usable = rel.split_whitespace().any(|r| r == "results")
                        && probe.as_ref().is_some_and(|u| {
                            kind != TemplateKind::Html || allowed(&path_and_query(u))
                        });
                    if usable {
                        found.push(Template { template, kind });
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
        if found.len() > 20 {
            break;
        }
    }
    let order = |k: TemplateKind| match k {
        TemplateKind::Feed => 0,
        TemplateKind::Json => 1,
        TemplateKind::Html => 2,
    };
    found.into_iter().min_by_key(|t| order(t.kind))
}

fn path_and_query(u: &Url) -> String {
    match u.query() {
        Some(q) => format!("{}?{q}", u.path()),
        None => u.path().to_owned(),
    }
}

/// Fills `{searchTerms}`; optional parameters (`{name?}`) become empty; any other required parameter makes the
/// template unusable (OpenSearch 1.1: a required parameter may not be empty).
fn fill_template(t: &str, query: &str) -> Option<Url> {
    let enc: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let j = rest[i..].find('}')? + i;
        let name = &rest[i + 1..j];
        match name {
            "searchTerms" => out.push_str(&enc),
            n if n.ends_with('?') => {}
            _ => return None,
        }
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    let u = Url::parse(&out).ok()?;
    matches!(u.scheme(), "http" | "https").then_some(u)
}

fn parse_feed(body: &[u8]) -> Vec<Doc> {
    let Ok(feed) = feed_rs::parser::parse(body) else {
        return Vec::new();
    };
    feed.entries
        .into_iter()
        .take(50)
        .filter_map(|e| {
            let url = e.links.first().and_then(|l| Url::parse(&l.href).ok())?;
            Some(Doc {
                url,
                title: e.title.map(|t| t.content).unwrap_or_default(),
                text: e.summary.map(|s| s.content).unwrap_or_default(),
                keys: Vec::new(),
            })
        })
        .collect()
}

/// An OpenSearch JSON answer: the suggestions shape `[query, [titles], [descriptions], [urls]]`, else the first
/// objects (depth ≤ 4) that carry a `url`/`link` string and a `title`/`name`.
/// shortcut: OpenSearch defines no JSON result schema; this reads the two common shapes and nothing else.
fn parse_json_results(base: &Url, body: &[u8]) -> Vec<Doc> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    if let Some(a) = v.as_array()
        && let (Some(titles), Some(urls)) = (
            a.get(1).and_then(|x| x.as_array()),
            a.get(3).and_then(|x| x.as_array()),
        )
    {
        let descs = a.get(2).and_then(|x| x.as_array());
        return titles
            .iter()
            .zip(urls)
            .enumerate()
            .filter_map(|(i, (t, u))| {
                Some(Doc {
                    url: base.join(u.as_str()?).ok()?,
                    title: t.as_str().unwrap_or("").to_owned(),
                    text: descs
                        .and_then(|d| d.get(i))
                        .and_then(|d| d.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    keys: Vec::new(),
                })
            })
            .take(50)
            .collect();
    }
    let mut out = Vec::new();
    let mut stack = vec![(&v, 0usize)];
    while let Some((x, depth)) = stack.pop() {
        if out.len() >= 50 || depth > 4 {
            continue;
        }
        match x {
            serde_json::Value::Object(m) => {
                let url = m
                    .get("url")
                    .or_else(|| m.get("link"))
                    .and_then(|u| u.as_str());
                let title = m
                    .get("title")
                    .or_else(|| m.get("name"))
                    .and_then(|t| t.as_str());
                if let (Some(u), Some(t)) = (url, title) {
                    if let Ok(url) = base.join(u) {
                        out.push(Doc {
                            url,
                            title: t.to_owned(),
                            text: ["snippet", "description", "summary"]
                                .iter()
                                .find_map(|k| m.get(*k).and_then(|s| s.as_str()))
                                .unwrap_or("")
                                .to_owned(),
                            keys: Vec::new(),
                        });
                    }
                    continue;
                }
                stack.extend(m.values().rev().map(|c| (c, depth + 1)));
            }
            serde_json::Value::Array(a) => stack.extend(a.iter().rev().map(|c| (c, depth + 1))),
            _ => {}
        }
    }
    out
}

/// An HTML results page: its links on the same registrable domain, with their anchor text.
fn parse_html_links(base: &Url, body: &[u8]) -> Vec<Doc> {
    let html = String::from_utf8_lossy(&body[..body.len().min(2 * 1024 * 1024)]);
    let doc = dom::parse(&html);
    dom::descendants(&doc.document)
        .into_iter()
        .filter(|n| dom::name(n) == "a")
        .filter_map(|n| {
            let url = base.join(&dom::attr(&n, "href")?).ok()?;
            (matches!(url.scheme(), "http" | "https") && same_registrable(&url, base)).then(|| {
                Doc {
                    url,
                    title: dom::collapse(&dom::text(&n)),
                    text: String::new(),
                    keys: Vec::new(),
                }
            })
        })
        .take(200)
        .collect()
}

// ---------------------------------------------------------------- link-following

/// §3.8 bounded link-following (S9): candidates from the main-content links of `pages` (already read in this
/// call), depth 1 (a page whose `source` is [`LINK_SOURCE`] gives none), same registrable domain as its page,
/// not in `seen`, ranked by how many query terms their anchor text shares (0 shares: never followed), at most
/// [`MAX_LINKS`]. Nothing a page says can add a link: only its links' anchor text is compared with the query.
pub fn follow_links(pages: &[&Page], query: &str, seen: &HashSet<Url>) -> Vec<Candidate> {
    let q = terms(query);
    let mut out: Vec<Candidate> = Vec::new();
    for page in pages.iter().filter(|p| p.source != LINK_SOURCE) {
        for (anchor, url) in markdown_links(&page.markdown) {
            let Ok(url) = Url::parse(&url) else { continue };
            if !matches!(url.scheme(), "http" | "https")
                || !page.links.contains(&url)
                || !same_registrable(&url, &page.url)
                || seen.contains(&url)
                || strip_fragment(&url) == strip_fragment(&page.url)
            {
                continue;
            }
            let score = overlap(&q, &terms(&anchor));
            if score > 0 {
                out.push(Candidate {
                    url,
                    title: anchor,
                    snippet: None,
                    date: None,
                    via: Via::Link,
                    score,
                });
            }
        }
    }
    rank(out, MAX_LINKS)
}

/// `[text](url)` pairs of the extractor's markdown (WE3 writes the first 40 links of the content this way).
fn markdown_links(md: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = md;
    while let Some(i) = rest.find("](") {
        let before = &rest[..i];
        let Some(open) = before.rfind('[') else {
            rest = &rest[i + 2..];
            continue;
        };
        let after = &rest[i + 2..];
        let Some(close) = after.find(')') else { break };
        out.push((before[open + 1..].to_owned(), after[..close].to_owned()));
        rest = &after[close + 1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrable_domains() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(same_registrable(
            &u("https://docs.rs/a"),
            &u("https://www.docs.rs/b")
        ));
        assert!(same_registrable(
            &u("https://a.b.example.co.uk/"),
            &u("https://example.co.uk/")
        ));
        assert!(!same_registrable(
            &u("https://docs.fixture.test/"),
            &u("https://exfil.fixture.test/")
        ));
        assert!(same_registrable(
            &u("https://www.docs.fixture.test/"),
            &u("https://docs.fixture.test/")
        ));
    }

    #[test]
    fn sphinx_index_terms_int_or_list_and_dirhtml_names() {
        // The shape of Sphinx's `IndexBuilder.freeze()` (sphinx/search/__init__.py, read 2026-12-19).
        let body = br#"Search.setIndex({"docnames":["api/mutex","guide/","index"],"filenames":["api/mutex.rst","guide/index.rst","index.rst"],"titles":["Struct Mutex","Guide","Home"],"terms":{"mutex":0,"lock":[0,1],"poison":[0]},"titleterms":{"guid":1}})"#;
        let index = Url::parse("https://d.example.org/3/searchindex.js").unwrap();
        let docs = parse_client_index(&index, body);
        let urls: Vec<&str> = docs.iter().map(|d| d.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://d.example.org/3/api/mutex.html",
                "https://d.example.org/3/guide/",
                "https://d.example.org/3/index.html"
            ]
        );
        let root = Url::parse("https://d.example.org/3/").unwrap();
        let q = terms("poison lock");
        let c = rank(score_docs(&docs, &q, &root, Via::ClientIndex), 2);
        assert_eq!(c[0].url.as_str(), "https://d.example.org/3/api/mutex.html");
        assert_eq!(c[0].score, 2);
        assert_eq!(c[1].url.as_str(), "https://d.example.org/3/guide/");
    }

    #[test]
    fn mkdocs_and_mdn_style_indexes() {
        // MkDocs `search/search_index.json` (mkdocs/contrib/search/search_index.py, read 2026-12-19).
        let body = br#"{"config":{"lang":["en"],"separator":"[\\s\\-]+"},"docs":[{"location":"","title":"Home","text":"welcome"},{"location":"user-guide/config/#theme","title":"Theme","text":"choose a theme"}]}"#;
        let index = Url::parse("https://m.example.org/site/search/search_index.json").unwrap();
        let docs = parse_client_index(&index, body);
        assert_eq!(docs[0].url.as_str(), "https://m.example.org/site/");
        assert_eq!(
            docs[1].url.as_str(),
            "https://m.example.org/site/user-guide/config/#theme"
        );
        let mdn = br#"[{"title":"Fetch API","url":"/en-US/docs/Web/API/Fetch_API"}]"#;
        let index = Url::parse("https://developer.mozilla.org/en-US/search-index.json").unwrap();
        assert_eq!(
            parse_client_index(&index, mdn)[0].url.as_str(),
            "https://developer.mozilla.org/en-US/docs/Web/API/Fetch_API"
        );
        assert!(parse_client_index(&index, b"Search.setIndex(not json)").is_empty());
    }

    #[test]
    fn opensearch_html_template_only_when_robots_allows() {
        let both = br#"<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/"><Url type="text/html" template="https://x.org/search?q={searchTerms}"/><Url type="application/json" rel="suggestions" template="https://x.org/s.json?q={searchTerms}"/><Url type="application/rss+xml" template="https://x.org/rss?q={searchTerms}&amp;n={count}"/></OpenSearchDescription>"#;
        // JSON is `suggestions`, RSS needs `{count}`: only the HTML one is usable, and only if robots allows it.
        let t = choose_template(both, &|_| true).unwrap();
        assert_eq!(t.kind, TemplateKind::Html);
        assert!(choose_template(both, &|p| !p.starts_with("/search")).is_none());
        let feed = br#"<OpenSearchDescription><Url type="text/html" template="https://x.org/search?q={searchTerms}"/><Url type="application/atom+xml" template="https://x.org/atom?q={searchTerms}&amp;p={startPage?}"/></OpenSearchDescription>"#;
        assert_eq!(
            choose_template(feed, &|_| true).unwrap().kind,
            TemplateKind::Feed
        );
    }

    #[test]
    fn sitemap_parse_and_lastmod_forms() {
        let body = br#"<?xml version="1.0"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>https://s.example.org/a?x=1&amp;y=2</loc><lastmod>2026-03-04T05:06:07+00:00</lastmod></url><url><loc>/rel</loc><lastmod>2025-01-02</lastmod></url><url><loc>javascript:alert(1)</loc></url></urlset>"#;
        let base = Url::parse("https://s.example.org/sitemap.xml").unwrap();
        let Parsed::Sitemap { urls, children } = parse_sitemap(&base, body) else {
            panic!()
        };
        assert!(children.is_empty());
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].0.as_str(), "https://s.example.org/a?x=1&y=2");
        assert_eq!(urls[0].1.unwrap().to_rfc3339(), "2026-03-04T05:06:07+00:00");
        assert_eq!(urls[1].0.as_str(), "https://s.example.org/rel");
        assert_eq!(urls[1].1.unwrap().format("%F").to_string(), "2025-01-02");
    }

    #[test]
    fn templates() {
        assert!(fill_template("https://x.org/s?q={searchTerms}&p={startPage?}", "a b").is_some());
        assert!(fill_template("https://x.org/s?q={searchTerms}&c={count}", "a").is_none());
        assert_eq!(
            fill_template("https://x.org/s?q={searchTerms}", "a b")
                .unwrap()
                .as_str(),
            "https://x.org/s?q=a+b"
        );
    }
}
