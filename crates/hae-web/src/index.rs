//! The `Index` trait and the extracted `Page` (§2.3, §3.11). Final in WE0: WE3 produces `Page`, WE8 implements
//! `Index` in `hae-index`, WE9 consumes both, WE11 serves them.

use url::Url;

pub type DateTime = chrono::DateTime<chrono::Utc>;

/// The page's signals after extraction: the response's (`Content-Signal`, `X-Robots-Tag`) combined with the
/// page's `<meta name="robots">`, `haecceity-fetch`, `haecceitybot` and `noai` (folded into `no_ai_input`).
pub type PageSignals = hae_net::Signals;

/// An index never touches the network; `search` answers in milliseconds.
pub trait Index: Send + Sync {
    fn search(&self, q: &IndexQuery) -> Vec<IndexHit>;
    /// Applies the record policy itself (§3.11).
    fn record(&self, page: &Page);
    /// A stored copy for the read phase (the caller uses it when ≤ 7 days old); only a copy fetched from `url`'s
    /// own host ([`same_host`], T45-011).
    fn get(&self, url: &Url) -> Option<Page>;
    fn stats(&self) -> IndexStats;
}

/// T45-011: `a` and `b` name the same host (case and a leading `www.` folded, scheme and port ignored). A page's
/// `rel=canonical` is honoured, and a stored copy served for a URL, only when this holds: page text never decides
/// which host's URL a page is filed or cited under (S9).
pub fn same_host(a: &Url, b: &Url) -> bool {
    let fold = |u: &Url| {
        let h = u.host_str().unwrap_or("").to_ascii_lowercase();
        h.strip_prefix("www.").map(str::to_owned).unwrap_or(h)
    };
    !fold(a).is_empty() && fold(a) == fold(b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Docs,
    Qa,
    Paper,
    News,
    Wiki,
    Code,
    Other,
}

#[derive(Debug, Clone)]
pub struct Page {
    pub url: Url,
    pub canonical: Url,
    pub title: String,
    pub lang: Option<String>,
    pub kind: Kind,
    pub published: Option<DateTime>,
    pub fetched: DateTime,
    pub headings: Vec<String>,
    /// Extracted main content, ≤ 200,000 characters.
    pub markdown: String,
    pub links: Vec<Url>,
    pub signals: PageSignals,
    /// Registry id (or `webfetch`, `crawl`) that produced the page.
    pub source: String,
    pub simhash: u64,
}

/// Terms only: the index builds its own query and never parses query syntax (§3.11).
#[derive(Debug, Clone, Default)]
pub struct IndexQuery {
    pub terms: Vec<String>,
    /// Exact phrases from the query.
    pub phrases: Vec<String>,
    /// Restrict to one host (`site`).
    pub host: Option<String>,
    pub kind: Option<Kind>,
    /// Only pages published or fetched at or after this time.
    pub since: Option<DateTime>,
    pub limit: usize,
}

#[derive(Debug, Clone)]
pub struct IndexHit {
    pub url: Url,
    pub title: String,
    pub score: f32,
    pub fetched: DateTime,
    pub published: Option<DateTime>,
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexStats {
    pub pages: u64,
    pub hosts: u64,
    pub bytes: u64,
    pub oldest: Option<DateTime>,
    pub newest: Option<DateTime>,
}
