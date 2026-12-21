//! The source adapters (§3.7; WE5): one query to one registry source → normalised `Hit`s. Most sources are a
//! request template and a response mapping (`json`, `xml`); the families with their own rules have a module each
//! (`mediawiki`, `stackexchange`, `github`, `osv`, `feeds`, `mdn_index`). Every request goes through
//! `hae_net::Net` (robots or `api_docs` basis, SSRF, limits, cache, log) after the host's registry gate.

pub mod feeds;
pub mod github;
pub mod json;
pub mod mdn_index;
pub mod mediawiki;
pub mod osv;
pub mod remote;
pub mod stackexchange;
pub mod xml;

use std::time::Duration;

use hae_net::{
    Accept, CallId, HeaderValue, Method, Net, NetError, RedirectPolicy, Refusal, Request, Response,
    RobotsBasis, Role, SourceKey, Url,
};
use tokio::time::Instant;

use crate::DateTime;
use crate::registry::{AdapterKind, Basis, Rate, Registry, RequestSpec, Source, When};
use crate::result::Outcome;
use template::{Item, Template, Vars};

/// What the planner hands one source. Only `text` is required; the rest are the signals some sources need.
#[derive(Debug, Clone, Default)]
pub struct SourceQuery {
    /// The query text for this source (≤ 300 characters).
    pub text: String,
    /// Results wanted, 1-10 (0 = 5).
    pub n: u8,
    /// `{lang}` for the Wikimedia hosts; the registry's default when absent or malformed.
    pub lang: Option<String>,
    /// Stack Exchange site (`stackoverflow`, `superuser`, `serverfault`, `unix`, `askubuntu`, …).
    pub stack_site: Option<String>,
    /// Exact package names (PyPI, Homebrew); at most 3 are looked up.
    pub names: Vec<String>,
    pub package: Option<Package>,
    /// `CVE-YYYY-NNNN`.
    pub cve: Option<String>,
    pub rfc: Option<u32>,
    /// The `recent` class: sources that can sort by date do.
    pub recent: bool,
    /// For `wayback`.
    pub url: Option<Url>,
    /// Feed groups (`tech`, `security`, `science`, `world`, `business`, `sport`) for `feeds`.
    pub feed_groups: Vec<String>,
    /// `--no-read`: the Stack Exchange answers call (a read, not the search) is not made.
    pub no_read: bool,
    pub call: Option<CallId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// OSV ecosystem name (`crates.io`, `npm`, `PyPI`, `Go`, `Maven`, …).
    pub ecosystem: String,
    pub name: String,
    pub version: Option<String>,
}

/// One normalised result of one source. Everything here came from the network: untrusted text (WE7 frames it).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Hit {
    /// Registry id.
    pub source: String,
    pub title: String,
    pub url: Url,
    pub snippet: Option<String>,
    pub date: Option<DateTime>,
    /// More candidate pages for the read phase (docs, repository, homepage).
    pub also: Vec<Url>,
    /// Text to use as the passage instead of fetching the page (Stack Exchange question and top answers,
    /// GitHub issue bodies): markdown.
    pub body: Option<String>,
    /// Attribution line.
    pub licence: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// Not asked: disabled, no key, in backoff, rate budget, a missing signal.
    #[error("skipped: {0}")]
    Skipped(String),
    /// Asked and failed (counts toward the 3-failure skip).
    #[error("{0}")]
    Failed(String),
    /// DNS or connect failed: the machine may be offline (\[A10\]).
    #[error("{0}")]
    Offline(String),
}

impl SourceError {
    /// The coverage outcome (§3.9).
    pub fn outcome(&self) -> Outcome {
        match self {
            SourceError::Skipped(w) => Outcome::Skipped(w.clone()),
            SourceError::Failed(w) | SourceError::Offline(w) => Outcome::Failed(w.clone()),
        }
    }
}

const MAX_SNIPPET: usize = 2_000;
const MAX_BODY: usize = 20_000;

impl Registry {
    /// Asks one source. Records the outcome (failures, "mapping broke") for the next calls.
    pub async fn query(
        &self,
        net: &Net,
        id: &str,
        q: &SourceQuery,
    ) -> Result<Vec<Hit>, SourceError> {
        let s = self
            .get(id)
            .ok_or_else(|| SourceError::Skipped(format!("no source named {id}")))?;
        self.usable(id).map_err(SourceError::Skipped)?;
        let r = match s.kind {
            AdapterKind::Local => {
                return Err(SourceError::Skipped(
                    "answered by the engine from the local index".into(),
                ));
            }
            AdapterKind::Feeds => feeds::query(self, net, s, q).await,
            AdapterKind::MdnIndex => mdn_index::query(self, net, s, q).await,
            AdapterKind::Stackexchange => stackexchange::query(self, net, s, q).await,
            AdapterKind::Remote => remote::query(self, net, s, q).await,
            _ => self.mapped(net, s, q).await,
        };
        match &r {
            Ok(_) => self.record_success(id),
            Err(SourceError::Failed(_) | SourceError::Offline(_)) => self.record_failure(id),
            Err(SourceError::Skipped(_)) => {}
        }
        r.map(|mut hits| {
            hits.truncate(n_of(q) as usize);
            hits
        })
    }

    /// The input `hae web sources --check` sends `id`: the smallest query its first request's `when` accepts
    /// (a plain request takes the text). `None` where nothing is sent (the local index). Every adapter gets its
    /// own probe here, so a refusal of the probe is always a broken rule, never the check's generic query.
    pub fn probe(&self, id: &str) -> Option<SourceQuery> {
        let s = self.get(id)?;
        if s.kind == AdapterKind::Local {
            return None;
        }
        let mut q = SourceQuery {
            text: "hae".into(),
            n: 1,
            no_read: true,
            ..Default::default()
        };
        match s.requests.first().and_then(|r| r.when) {
            Some(When::Names) => q.names = vec!["hae".into()],
            Some(When::Package) => {
                q.package = Some(Package {
                    ecosystem: "crates.io".into(),
                    name: "time".into(),
                    version: None,
                })
            }
            Some(When::Rfc) => q.rfc = Some(2119),
            Some(When::Url) => q.url = Url::parse("https://example.com/").ok(),
            Some(When::Cve) => q.cve = Some("CVE-2021-44228".into()),
            Some(When::Recent) => q.recent = true,
            None => {}
        }
        if s.kind == AdapterKind::Feeds {
            q.feed_groups = vec!["tech".into()];
        }
        Some(q)
    }

    /// Request template → response mapping, for every kind but the ones with their own flow.
    async fn mapped(
        &self,
        net: &Net,
        s: &Source,
        q: &SourceQuery,
    ) -> Result<Vec<Hit>, SourceError> {
        let (spec, mut vars) = self.pick(s, q)?;
        let names: Vec<Option<String>> = if spec.when == Some(When::Names) {
            q.names.iter().take(3).map(|n| Some(n.clone())).collect()
        } else {
            vec![None]
        };
        let mut hits = Vec::new();
        for name in names {
            if let Some(name) = name {
                vars.insert("name", name);
            }
            let exact = matches!(spec.when, Some(When::Names | When::Rfc));
            let resp = match self.send(net, s, spec, &vars, q, None).await? {
                Sent::Ok(r) => r,
                Sent::NotFound if exact => continue,
                Sent::NotFound => return Err(SourceError::Failed("HTTP 404".into())),
            };
            let found = match s.kind {
                AdapterKind::Xml => {
                    let root = xml::parse(self, s, &resp)?;
                    if !xml::fits(&root, &s.response.items) {
                        return Err(json::broke(self, s, "the XML root is not the mapped one"));
                    }
                    map_items(self, s, &vars, &xml::items(&root, &s.response.items))
                }
                _ => {
                    let v = json::parse(self, s, &resp)?;
                    if s.kind == AdapterKind::Mediawiki {
                        mediawiki::check(&v)?;
                    }
                    if s.kind == AdapterKind::Github {
                        github::check(&v)?;
                    }
                    let items = json::items(self, s, &v)?;
                    map_items(self, s, &vars, &items)
                }
            };
            hits.extend(found);
        }
        Ok(hits)
    }

    /// The first request whose signal the query has, and the template variables.
    pub(crate) fn pick<'s>(
        &self,
        s: &'s Source,
        q: &SourceQuery,
    ) -> Result<(&'s RequestSpec, Vars), SourceError> {
        let vars = self.vars(q);
        let has = |w: When| match w {
            When::Cve => vars.contains_key("cve"),
            When::Rfc => vars.contains_key("num"),
            When::Names => !q.names.is_empty(),
            When::Package => q.package.is_some(),
            When::Recent => q.recent,
            When::Url => vars.contains_key("url"),
        };
        let spec = s
            .requests
            .iter()
            .find(|r| r.when.is_none_or(has))
            .ok_or_else(|| {
                let need = s
                    .requests
                    .iter()
                    .filter_map(|r| r.when.map(When::as_str))
                    .collect::<Vec<_>>()
                    .join(" or ");
                SourceError::Skipped(format!("needs {need}"))
            })?;
        Ok((spec, vars))
    }

    fn vars(&self, q: &SourceQuery) -> Vars {
        let mut v = Vars::new();
        let text: String = q.text.trim().chars().take(300).collect();
        if !text.is_empty() {
            v.insert("q", text);
        }
        v.insert("n", n_of(q).to_string());
        v.insert(
            "lang",
            q.lang
                .as_deref()
                .filter(|l| {
                    l.len() <= 12
                        && l.split('-')
                            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()))
                })
                .map_or_else(|| self.lang.clone(), str::to_ascii_lowercase),
        );
        let site = q
            .stack_site
            .as_deref()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 40
                    && s.chars().all(|c| c.is_ascii_lowercase() || c == '.')
            })
            .unwrap_or("stackoverflow");
        v.insert("site", site.to_string());
        if let Some(p) = &q.package {
            v.insert("pkg", p.name.clone());
            v.insert("eco", p.ecosystem.clone());
            if let Some(ver) = &p.version {
                v.insert("ver", ver.clone());
            }
        }
        if let Some(n) = q.rfc.filter(|n| *n > 0) {
            v.insert("num", n.to_string());
        }
        if let Some(c) = q
            .cve
            .as_deref()
            .map(str::to_ascii_uppercase)
            .filter(|c| valid_cve(c))
        {
            v.insert("cve", c);
        }
        if let Some(u) = q
            .url
            .as_ref()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
        {
            v.insert("url", u.to_string());
        }
        if let Some(s) = &self.server {
            v.insert("server", s.as_str().trim_end_matches('/').to_string());
        }
        v
    }

    /// Renders and sends one request after the host's gate. `body` overrides the POST body.
    pub(crate) async fn send(
        &self,
        net: &Net,
        s: &Source,
        spec: &RequestSpec,
        vars: &Vars,
        q: &SourceQuery,
        url_override: Option<Url>,
    ) -> Result<Sent, SourceError> {
        let missing = || SourceError::Skipped("the query lacks a value this source needs".into());
        let mut url = match url_override {
            Some(u) => u,
            None => {
                let raw = spec.url.render_url(vars).ok_or_else(missing)?;
                let mut url = Url::parse(&raw)
                    .map_err(|e| SourceError::Failed(format!("bad request url: {e}")))?;
                let mut pairs = Vec::new();
                for (k, t) in &spec.query {
                    pairs.push((k, t.render(vars, None).ok_or_else(missing)?));
                }
                if !pairs.is_empty() {
                    url.query_pairs_mut()
                        .extend_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
                }
                url
            }
        };
        url.set_fragment(None);
        let host = url.host_str().unwrap_or_default().to_string();
        let rate = s.rate.clone().unwrap_or_else(|| Rate {
            host: Template::parse(&host).unwrap_or_default(),
            rps: 1.0,
            burst: 1,
            concurrency: 1,
            daily: 0,
            timeout: Duration::from_secs(6),
        });
        let gate_host = rate.host.render(vars, None).unwrap_or_else(|| host.clone());
        let deadline = Instant::now() + rate.timeout;
        let _slot = self
            .gate(&gate_host, &rate)
            .acquire(deadline)
            .await
            .map_err(SourceError::Skipped)?;
        let source_key = self.key_value(s).and_then(|k| {
            if let Some(name) = &s.key.param {
                Some(SourceKey::Param {
                    name: name.clone(),
                    value: k,
                })
            } else {
                let mut value = HeaderValue::from_str(&format!("{}{k}", s.key.prefix)).ok()?;
                value.set_sensitive(true);
                Some(SourceKey::Header {
                    name: s.key.header.clone()?,
                    value,
                })
            }
        });
        let body = (spec.method == Method::POST)
            .then(|| osv::body(q))
            .flatten();
        if spec.method == Method::POST && body.is_none() {
            return Err(missing());
        }
        let req = Request {
            url,
            role: Role::Fetch,
            method: spec.method.clone(),
            body,
            accept: if s.kind == AdapterKind::Xml {
                Accept::Xml
            } else {
                Accept::Json
            },
            max_bytes: 0,
            timeout: deadline
                .saturating_duration_since(Instant::now())
                .max(Duration::from_secs(1)),
            source: Some(s.id.clone()),
            source_key,
            source_headers: spec.headers.clone(),
            redirects: RedirectPolicy::SameSite,
            robots_basis: if s.basis == Basis::ApiDocs {
                RobotsBasis::ApiDocs
            } else {
                RobotsBasis::Robots
            },
            call: q.call.clone(),
        };
        match net.get(req).await {
            Ok(r) => Ok(Sent::Ok(Box::new(r))),
            Err(NetError::Http { status: 404 | 410 }) => Ok(Sent::NotFound),
            Err(e) => Err(net_error(s, e)),
        }
    }
}

pub(crate) enum Sent {
    Ok(Box<Response>),
    NotFound,
}

pub(crate) fn net_error(s: &Source, e: NetError) -> SourceError {
    match e {
        NetError::Refused(Refusal::Unresolved(h)) => {
            SourceError::Offline(format!("no network: {h} unreachable"))
        }
        NetError::RateLimited { retry_after, .. } => SourceError::Failed(format!(
            "rate-limited by {}; try again after {} s",
            s.title,
            retry_after.as_secs()
        )),
        NetError::Blocked { .. } if s.kind == AdapterKind::Github => SourceError::Failed(
            "GitHub refused the search (rate limit: 10 searches a minute without a token)".into(),
        ),
        other => SourceError::Failed(other.to_string()),
    }
}

/// Maps items with the source's `[response]` templates; an item without a usable http(s) URL is dropped.
pub(crate) fn map_items(reg: &Registry, s: &Source, vars: &Vars, items: &[&dyn Item]) -> Vec<Hit> {
    let _ = reg;
    let r = &s.response;
    let first =
        |ts: &[Template], item: &dyn Item| ts.iter().find_map(|t| t.render(vars, Some(item)));
    items
        .iter()
        .filter_map(|item| {
            let url = http_url(&first(&r.url, *item)?)?;
            let title = first(&r.title, *item)
                .map(|t| template::collapse(&t))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| url.to_string());
            Some(Hit {
                source: s.id.clone(),
                title,
                snippet: first(&r.snippet, *item)
                    .map(|t| cut(&template::collapse(&t), MAX_SNIPPET))
                    .filter(|t| !t.is_empty()),
                date: first(&r.date, *item).and_then(|d| parse_date(&d)),
                also: r
                    .also
                    .iter()
                    .filter_map(|t| http_url(&t.render(vars, Some(*item))?))
                    .filter(|u| *u != url)
                    .take(4)
                    .collect(),
                body: first(&r.body, *item)
                    .map(|b| cut(b.trim(), MAX_BODY))
                    .filter(|b| !b.is_empty()),
                licence: first(&r.licence, *item)
                    .map(|l| template::collapse(&l))
                    .or_else(|| s.licence.clone()),
                url,
            })
        })
        .collect()
}

fn n_of(q: &SourceQuery) -> u8 {
    if q.n == 0 { 5 } else { q.n.min(10) }
}

fn valid_cve(c: &str) -> bool {
    let mut p = c.splitn(3, '-');
    p.next() == Some("CVE")
        && p.next()
            .is_some_and(|y| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit()))
        && p.next()
            .is_some_and(|n| (4..=8).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

fn http_url(s: &str) -> Option<Url> {
    let u = Url::parse(s.trim()).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.username().is_empty())
        .then_some(u)
}

pub(crate) fn cut(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

/// RFC 3339, RFC 2822, `YYYY-MM-DD…`, `YYYY-M-D` (Crossref date parts), `YYYY`, `YYYYMMDDhhmmss` (Wayback),
/// `Month YYYY` (RFC Editor).
pub fn parse_date(s: &str) -> Option<DateTime> {
    let s = s.trim();
    if let Some(d) = crate::extract::meta::parse_date(s) {
        return Some(d);
    }
    let ymd = |y: i32, m: u32, d: u32| {
        chrono::NaiveDate::from_ymd_opt(y, m, d)?
            .and_hms_opt(0, 0, 0)
            .map(|t| t.and_utc())
    };
    if s.len() == 14 && s.bytes().all(|b| b.is_ascii_digit()) {
        return chrono::NaiveDateTime::parse_from_str(s, "%Y%m%d%H%M%S")
            .ok()
            .map(|t| t.and_utc());
    }
    let parts: Vec<&str> = s.split('-').collect();
    if (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()))
    {
        let n: Vec<u32> = parts.iter().filter_map(|p| p.parse().ok()).collect();
        if parts[0].len() == 4 {
            return ymd(
                n[0] as i32,
                *n.get(1).unwrap_or(&1),
                *n.get(2).unwrap_or(&1),
            );
        }
    }
    chrono::NaiveDate::parse_from_str(&format!("1 {s}"), "%d %B %Y")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc())
}

/// Templates of the registry format (§3.7.1): literal text with `{var}` (a request variable) and `{/path|filter}`
/// (a value of the item: a JSON pointer, or an element path with `@attr` for XML).
pub(crate) mod template {
    use std::collections::BTreeMap;

    use serde_json::Value;

    pub type Vars = BTreeMap<&'static str, String>;

    /// The request variables a template may name.
    pub const VARS: &[&str] = &[
        "q", "n", "lang", "site", "name", "pkg", "eco", "ver", "num", "cve", "url", "server", "ids",
    ];

    /// A value lookup inside one result item.
    pub trait Item {
        /// `path` starts with `/` (`""` = the item itself).
        fn get(&self, path: &str) -> Option<Value>;
    }

    impl Item for Value {
        fn get(&self, path: &str) -> Option<Value> {
            self.pointer(path).cloned()
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Filter {
        StripTags,
        UnixDate,
        First,
        Join,
        Path,
        Wiki,
        True,
        InvertedIndex,
    }

    #[derive(Debug, Clone)]
    enum Piece {
        Lit(String),
        Var { name: String, filters: Vec<Filter> },
    }

    #[derive(Debug, Clone, Default)]
    pub struct Template(Vec<Piece>);

    impl Template {
        pub fn parse(s: &str) -> Result<Template, String> {
            let mut pieces = Vec::new();
            let mut rest = s;
            while let Some(open) = rest.find('{') {
                if open > 0 {
                    pieces.push(Piece::Lit(rest[..open].to_string()));
                }
                let close = rest[open..]
                    .find('}')
                    .ok_or_else(|| format!("unclosed {{ in {s:?}"))?
                    + open;
                let mut parts = rest[open + 1..close].split('|');
                let name = parts.next().unwrap_or("").trim().to_string();
                if !name.starts_with('/') && !VARS.contains(&name.as_str()) {
                    return Err(format!("unknown variable {{{name}}} in {s:?}"));
                }
                let filters = parts
                    .map(|f| {
                        Ok(match f.trim() {
                            "strip_tags" => Filter::StripTags,
                            "unix_date" => Filter::UnixDate,
                            "first" => Filter::First,
                            "join" => Filter::Join,
                            "path" => Filter::Path,
                            "wiki" => Filter::Wiki,
                            "true" => Filter::True,
                            "inverted_index" => Filter::InvertedIndex,
                            other => return Err(format!("unknown filter |{other} in {s:?}")),
                        })
                    })
                    .collect::<Result<_, String>>()?;
                pieces.push(Piece::Var { name, filters });
                rest = &rest[close + 1..];
            }
            if rest.contains('}') {
                return Err(format!("stray }} in {s:?}"));
            }
            if !rest.is_empty() {
                pieces.push(Piece::Lit(rest.to_string()));
            }
            Ok(Template(pieces))
        }

        /// `None` when a variable or item value is missing or empty (so the next alternative is tried).
        pub fn render(&self, vars: &Vars, item: Option<&dyn Item>) -> Option<String> {
            self.render_with(vars, item, false)
        }

        /// A request URL: request variables are percent-encoded as path text, except `server` and `lang`
        /// (validated before) which build the origin.
        pub fn render_url(&self, vars: &Vars) -> Option<String> {
            self.render_with(vars, None, true)
        }

        fn render_with(&self, vars: &Vars, item: Option<&dyn Item>, url: bool) -> Option<String> {
            let mut out = String::new();
            for p in &self.0 {
                match p {
                    Piece::Lit(s) => out.push_str(s),
                    Piece::Var { name, filters } if name.starts_with('/') => {
                        let mut v = item?.get(name)?;
                        let mut guard = false;
                        for f in filters {
                            v = apply(*f, v)?;
                            guard |= *f == Filter::True;
                        }
                        let s = text(&v)?;
                        if s.is_empty() && !guard {
                            return None;
                        }
                        out.push_str(&s);
                    }
                    Piece::Var { name, filters } => {
                        let raw = vars.get(name.as_str()).filter(|v| !v.is_empty())?;
                        let mut v = Value::String(raw.clone());
                        for f in filters {
                            v = apply(*f, v)?;
                        }
                        let s = text(&v)?;
                        if url && !matches!(name.as_str(), "server" | "lang") {
                            out.push_str(&escape(&s));
                        } else {
                            out.push_str(&s);
                        }
                    }
                }
            }
            Some(out)
        }
    }

    fn text(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }

    fn apply(f: Filter, v: Value) -> Option<Value> {
        Some(match f {
            Filter::True => (v == Value::Bool(true)).then(|| Value::String(String::new()))?,
            Filter::First => match v {
                Value::Array(a) => a.into_iter().next()?,
                other => other,
            },
            Filter::Join => match v {
                Value::Array(a) => {
                    Value::String(a.iter().filter_map(text).collect::<Vec<_>>().join("-"))
                }
                other => other,
            },
            Filter::StripTags => Value::String(strip_tags(&text(&v)?)),
            Filter::Path => Value::String(escape(&text(&v)?)),
            Filter::Wiki => Value::String(escape(&text(&v)?.replace(' ', "_"))),
            Filter::UnixDate => {
                let secs = v.as_i64().or_else(|| text(&v)?.trim().parse().ok())?;
                Value::String(chrono::DateTime::from_timestamp(secs, 0)?.to_rfc3339())
            }
            Filter::InvertedIndex => {
                let Value::Object(m) = v else { return None };
                let mut words: Vec<(u64, &str)> = m
                    .iter()
                    .flat_map(|(w, pos)| {
                        pos.as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|p| p.as_u64())
                            .filter(|p| *p < 2_000)
                            .map(move |p| (p, w.as_str()))
                    })
                    .collect();
                words.sort();
                Value::String(words.iter().map(|(_, w)| *w).collect::<Vec<_>>().join(" "))
            }
        })
    }

    /// Percent-encodes everything but RFC 3986 unreserved characters.
    pub fn escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    /// Whitespace runs → one space, trimmed.
    pub fn collapse(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Snippet HTML → text: tags removed, the common entities decoded, whitespace collapsed.
    pub fn strip_tags(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut in_tag = false;
        for c in s.chars() {
            match c {
                '<' => in_tag = true,
                '>' if in_tag => {
                    in_tag = false;
                    out.push(' ');
                }
                _ if !in_tag => out.push(c),
                _ => {}
            }
        }
        collapse(&decode_entities(&out))
            .replace(" ,", ",")
            .replace(" .", ".")
    }

    pub fn decode_entities(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find('&') {
            out.push_str(&rest[..i]);
            rest = &rest[i..];
            let end = rest.bytes().take(12).position(|b| b == b';');
            let decoded = end.and_then(|e| {
                let name = &rest[1..e];
                let c = match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    "nbsp" => ' ',
                    n if n.starts_with("#x") || n.starts_with("#X") => {
                        char::from_u32(u32::from_str_radix(&n[2..], 16).ok()?)?
                    }
                    n if n.starts_with('#') => char::from_u32(n[1..].parse().ok()?)?,
                    _ => return None,
                };
                Some((c, e))
            });
            match decoded {
                Some((c, e)) => {
                    out.push(c);
                    rest = &rest[e + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        /// T52-001: a multi-byte char within 12 bytes of an `&` must not split a char.
        #[test]
        fn decode_entities_takes_multibyte_text_after_an_ampersand() {
            assert_eq!(decode_entities("a &中中中中中中 b"), "a &中中中中中中 b");
            assert_eq!(decode_entities("&amp;：&lt;😀&"), "&：<😀&");
            assert_eq!(decode_entities("x&é"), "x&é");
        }

        #[test]
        fn render_and_alternatives() {
            let mut vars = Vars::new();
            vars.insert("lang", "de".into());
            let item = json!({"title": "Rust (Sprache)", "n": 3, "official": true, "no": false, "parts": [[2024, 5, 3]], "ts": 1767225600, "s": "a <span class=\"x\">b</span> &amp; c&#39;s"});
            let t = |s| Template::parse(s).unwrap();
            assert_eq!(
                t("https://{lang}.wikipedia.org/wiki/{/title|wiki}")
                    .render(&vars, Some(&item))
                    .unwrap(),
                "https://de.wikipedia.org/wiki/Rust_%28Sprache%29"
            );
            assert_eq!(t("{/n}").render(&vars, Some(&item)).unwrap(), "3");
            assert_eq!(
                t("x{/official|true}y").render(&vars, Some(&item)).unwrap(),
                "xy"
            );
            assert!(t("x{/no|true}y").render(&vars, Some(&item)).is_none());
            assert!(t("{/missing}").render(&vars, Some(&item)).is_none());
            assert_eq!(
                t("{/parts/0|join}").render(&vars, Some(&item)).unwrap(),
                "2024-5-3"
            );
            assert_eq!(
                t("{/ts|unix_date}").render(&vars, Some(&item)).unwrap(),
                "2026-01-01T00:00:00+00:00"
            );
            assert_eq!(
                t("{/s|strip_tags}").render(&vars, Some(&item)).unwrap(),
                "a b & c's"
            );
            assert!(t("{q}").render(&vars, None).is_none());
            for bad in ["{nope}", "{/a|nofilter}", "{/a", "a}"] {
                assert!(Template::parse(bad).is_err(), "{bad}");
            }
        }

        #[test]
        fn url_vars_are_escaped() {
            let mut vars = Vars::new();
            vars.insert("name", "../a b?c".into());
            vars.insert("server", "https://s.example".into());
            assert_eq!(
                Template::parse("{server}/p/{name}/json")
                    .unwrap()
                    .render_url(&vars)
                    .unwrap(),
                "https://s.example/p/..%2Fa%20b%3Fc/json"
            );
        }

        #[test]
        fn inverted_index() {
            let v = json!({"abs": {"world": [1], "hello": [0, 2]}});
            assert_eq!(
                Template::parse("{/abs|inverted_index}")
                    .unwrap()
                    .render(&Vars::new(), Some(&v))
                    .unwrap(),
                "hello world hello"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let d = |s| parse_date(s).map(|d| d.format("%Y-%m-%d").to_string());
        assert_eq!(d("2024-05-03T10:00:00Z").as_deref(), Some("2024-05-03"));
        assert_eq!(d("2024-5-3").as_deref(), Some("2024-05-03"));
        assert_eq!(d("2024").as_deref(), Some("2024-01-01"));
        assert_eq!(d("20240503101010").as_deref(), Some("2024-05-03"));
        assert_eq!(d("May 2024").as_deref(), Some("2024-05-01"));
        assert_eq!(d("2024-01-01T00:00:00.000").as_deref(), Some("2024-01-01"));
        assert!(d("soon").is_none());
    }

    #[test]
    fn cve_ids() {
        assert!(valid_cve("CVE-2024-3094"));
        assert!(!valid_cve("CVE-24-3094") && !valid_cve("CVE-2024-3094x") && !valid_cve("cve"));
    }
}
