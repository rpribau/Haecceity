//! The MCP Registry client and the recipe (0.3.1 MC1, `docs/design/V0.3.1.md` §4.1 and §4.3).
//!
//! Reads the official registry's `v0.1` API anonymously (`GET /v0.1/servers?search=…` and
//! `GET /v0.1/servers/{name}/versions/{version}`), on a person's request only, through the process's
//! [`hae_net::Net`] (declared user agent, SSRF guard, 15-minute cache, request log), and turns one record into a
//! typed, checked [`Recipe`]. Everything a registry sends is hostile data (R3): it is capped here, escaped by
//! [`visible`] where it becomes a wire field ([`Recipe::wire`], [`Recipe::summary`]), never sent to the model, and
//! no address a record names (`websiteUrl`, `repository`, icons, the remotes themselves) is ever requested (R5).
//!
//! A loopback base (`http://127.0.0.1:<port>`, from `mcp_catalog.url`) is an address `Net` refuses by design, so
//! it gets a client of its own dialled only at that address, as the web engine's `remote` adapter does; its
//! requests are recorded in the same request log.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use hae_net::{Accept, CacheState, NetError, RedirectPolicy, Refusal, Request, RobotsBasis, Role};
use hae_net::{Url, identity};
use hae_protocol::text::{safe_url, secret_name};
use hae_protocol::visible;
use hae_protocol::wire::{CatalogEntry, CatalogInput, CatalogRecipe, CatalogRemote};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const DEFAULT_URL: &str = "https://registry.modelcontextprotocol.io";
/// The request log's source id for every registry request.
pub const SOURCE_ID: &str = "mcp-registry";
/// The key of the registry's own metadata in a record's `_meta`.
pub const OFFICIAL_META: &str = "io.modelcontextprotocol.registry/official";
/// Results per search; no `nextCursor` is followed (the page says to narrow the search).
pub const SEARCH_LIMIT: u32 = 30;

/// Caps (§4.3): a response, and each field a recipe keeps.
pub const MAX_RESPONSE: u64 = 1 << 20;
const MAX_NAME: usize = 200;
const MAX_TITLE: usize = 100;
const MAX_DESCRIPTION: usize = 500;
const MAX_VERSION: usize = 64;
const MAX_URL: usize = 2048;
const MAX_REMOTES: usize = 8;
const MAX_HEADERS: usize = 16;
const MAX_HEADER_NAME: usize = 64;
const MAX_HEADER_DESCRIPTION: usize = 300;
const MAX_STAMP: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(10);

/// Hosts known to proxy other publishers' servers (research Q6): a warning, not a block.
const PROXY_HOSTS: &[&str] = &["server.smithery.ai", "run.tools"];

/// Header names a recipe may not set (§4.1 with `[A21]`): identity and hop-by-hop headers, and those the MCP client
/// sets itself. `proxy-*` and `mcp-*` are prefixes.
const REFUSED_HEADERS: &[&str] = &[
    "host",
    "cookie",
    "content-length",
    "transfer-encoding",
    "connection",
    "content-type",
    "accept",
    "upgrade",
    "te",
    "trailer",
    "expect",
    "last-event-id",
];
const REFUSED_HEADER_PREFIXES: &[&str] = &["proxy-", "mcp-"];

/// Variable names `entry` never writes, whatever the config (defence in depth under MC3's gate, `[A17]`): the
/// built-in providers' key variables are added at the call.
const REFUSED_VARS: &[&str] = &[
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    /// The configured base is not `https`, nor `http` to a loopback literal.
    #[error("not a registry address Haecceity reads: {0}")]
    BadBase(String),
    #[error("the search must be 3 to 64 characters")]
    BadQuery,
    /// The fetcher refused the registry's address (SSRF guard, the domain lists).
    #[error("refused: {0}")]
    Refused(String),
    #[error("the registry has no such server or version")]
    NotFound,
    #[error("the registry is rate limiting; try again after {} s", retry_after.as_secs())]
    RateLimited { retry_after: Duration },
    /// The registry did not answer or answered something unreadable (escaped).
    #[error("the registry: {0}")]
    Registry(String),
    /// One record broke the rules a record must keep (escaped).
    #[error("unreadable record: {0}")]
    BadRecord(String),
    #[error("not addable: {0}")]
    NotAddable(String),
    #[error("{0}")]
    BadVariable(String),
}

/// How the registry is reached.
#[derive(Debug, Clone)]
pub struct Catalog {
    base: Url,
    /// `Some`: a loopback base, dialled only at this address.
    loopback: Option<SocketAddr>,
}

/// One search's answer.
#[derive(Debug, Clone)]
pub struct SearchResult {
    /// The readable records in the registry's order (packages-only ones excluded).
    pub recipes: Vec<Recipe>,
    /// Records that only run as a local program (packages, no remote).
    pub hidden_local: u32,
    /// Records that broke a rule (a bad name, a missing field) and were left out.
    pub unreadable: u32,
    /// The answer came from the fetcher's cache.
    pub cached: bool,
}

/// One version of one server, as fetched now.
#[derive(Debug, Clone)]
pub struct Record {
    pub recipe: Recipe,
    /// Hex SHA-256 of the record's `server` object with sorted keys: any change to that version changes it.
    pub hash: String,
    pub cached: bool,
}

/// What version 1 keeps of a record (raw text, capped; escape with [`Recipe::wire`] at the wire edge).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub name: String,
    pub version: String,
    pub title: Option<String>,
    pub description: String,
    /// `repository.url`, as text: never requested.
    pub repository: Option<String>,
    pub published_at: Option<String>,
    /// `active`, `deprecated`, `deleted`, or `unknown` when the record has no registry metadata.
    pub status: String,
    /// Local-program recipes, counted, not parsed.
    pub packages: u32,
    pub remotes: Vec<Remote>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub index: u32,
    pub url: String,
    pub host: String,
    pub host_in_namespace: bool,
    pub proxy_host: bool,
    pub headers: Vec<Header>,
    pub addable: bool,
    pub why_not: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub required: bool,
    pub secret: bool,
    pub description: Option<String>,
    /// `Bearer ` or nothing: what stands before the variable in the written value.
    pub prefix: &'static str,
    pub suggested_env: String,
}

impl Catalog {
    /// `https://…`, or `http://` to a loopback literal (`127.0.0.1`, `[::1]`). No user info, query or fragment.
    pub fn new(base: &str) -> Result<Catalog, CatalogError> {
        let bad = || CatalogError::BadBase(visible(&safe_url(base)));
        let url = Url::parse(base.trim()).map_err(|_| bad())?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(bad());
        }
        let host = url.host_str().unwrap_or_default();
        let literal = host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok();
        let loopback = literal
            .then(|| hae_web::adapters::remote::loopback(&url))
            .flatten();
        match (url.scheme(), loopback) {
            ("https", _) | ("http", Some(_)) => {}
            _ => return Err(bad()),
        }
        Ok(Catalog {
            base: url,
            loopback,
        })
    }

    /// The registry's host, as a person reads it (`registry.modelcontextprotocol.io`, `127.0.0.1:8080`).
    pub fn source(&self) -> String {
        let host = self.base.host_str().unwrap_or_default();
        match self.base.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.to_owned(),
        }
    }

    /// `GET <base>/v0.1/servers?search=<q>&version=latest&limit=30`. The query is trimmed (3 to 64 characters).
    pub async fn search(
        &self,
        net: &hae_net::Net,
        query: &str,
    ) -> Result<SearchResult, CatalogError> {
        let query = query.trim();
        if !(3..=64).contains(&query.chars().count()) {
            return Err(CatalogError::BadQuery);
        }
        let mut url = self.endpoint(&["servers"]);
        url.query_pairs_mut()
            .append_pair("search", query)
            .append_pair("version", "latest")
            .append_pair("limit", &SEARCH_LIMIT.to_string());
        let (body, cached) = self.fetch(net, url).await?;
        let v = json(&body)?;
        let items = v
            .get("servers")
            .and_then(Value::as_array)
            .ok_or_else(|| CatalogError::Registry("no \"servers\" list in the answer".into()))?;
        let mut out = SearchResult {
            recipes: Vec::new(),
            hidden_local: 0,
            unreadable: 0,
            cached,
        };
        for item in items.iter().take(SEARCH_LIMIT as usize) {
            let (server, meta) = parts(item);
            match recipe(server, meta) {
                Ok(r) if r.remotes.is_empty() && r.packages > 0 => out.hidden_local += 1,
                Ok(r) => out.recipes.push(checked(r, net)),
                Err(_) => out.unreadable += 1,
            }
        }
        Ok(out)
    }

    /// `GET <base>/v0.1/servers/<name>/versions/<version>` (both percent-encoded as one path segment). The record
    /// must be the one asked for: a registry that answers another name or version is refused.
    pub async fn get(
        &self,
        net: &hae_net::Net,
        name: &str,
        version: &str,
    ) -> Result<Record, CatalogError> {
        check_name(name)?;
        if !version_ok(version) {
            return Err(CatalogError::BadRecord(
                "a version of 1 to 64 characters of 0-9, A-Z, a-z, `.`, `+` and `-`".into(),
            ));
        }
        let url = self.endpoint(&["servers", name, "versions", version]);
        let (body, cached) = self.fetch(net, url).await?;
        let v = json(&body)?;
        let (server, meta) = parts(&v);
        let r = recipe(server, meta)?;
        if r.name != name || (version != "latest" && r.version != version) {
            return Err(CatalogError::BadRecord(
                "the registry answered another server or version".into(),
            ));
        }
        Ok(Record {
            recipe: checked(r, net),
            hash: hash(server),
            cached,
        })
    }

    fn endpoint(&self, segments: &[&str]) -> Url {
        let mut url = self.base.clone();
        if let Ok(mut p) = url.path_segments_mut() {
            p.pop_if_empty().push("v0.1");
            for s in segments {
                p.push(s);
            }
        }
        url
    }

    async fn fetch(&self, net: &hae_net::Net, url: Url) -> Result<(Vec<u8>, bool), CatalogError> {
        if let Some(addr) = self.loopback {
            return direct(net, &url, addr).await.map(|b| (b, false));
        }
        let mut req = Request::get(url.clone(), Role::Fetch);
        req.accept = Accept::Json;
        req.max_bytes = MAX_RESPONSE;
        req.timeout = TIMEOUT;
        req.source = Some(SOURCE_ID.into());
        req.redirects = RedirectPolicy::ReturnCrossHost;
        req.robots_basis = RobotsBasis::ApiDocs;
        let resp = net.get(req).await.map_err(net_error)?;
        // R5: no redirect is followed. `Net` follows a same-host one; the answer is refused all the same.
        if resp.final_url != url {
            return Err(CatalogError::Registry(
                "redirected; redirects are refused".into(),
            ));
        }
        let cached = matches!(resp.cache, CacheState::Fresh | CacheState::Revalidated);
        Ok((resp.body.to_vec(), cached))
    }
}

fn net_error(e: NetError) -> CatalogError {
    match e {
        NetError::Http { status: 404 } => CatalogError::NotFound,
        NetError::RateLimited { retry_after, .. } => CatalogError::RateLimited { retry_after },
        NetError::Refused(r) => CatalogError::Refused(visible(&r.to_string())),
        NetError::Redirected { .. } => {
            CatalogError::Registry("redirected; redirects are refused".into())
        }
        NetError::TooLarge => CatalogError::Registry("the answer is over 1 MiB".into()),
        e => CatalogError::Registry(visible(&e.to_string())),
    }
}

/// The loopback request: no DNS, no proxy, no redirects, the declared user agent, the deadline and the size cap;
/// recorded in `net`'s request log.
async fn direct(net: &hae_net::Net, url: &Url, addr: SocketAddr) -> Result<Vec<u8>, CatalogError> {
    let started = Instant::now();
    let (status, bytes, outcome, result) = loopback_get(url, addr).await;
    let ms = started.elapsed().as_millis() as u64;
    net.log()
        .record_outside(None, SOURCE_ID, url, status, bytes, ms, outcome);
    result
}

type Answer = (
    Option<u16>,
    u64,
    &'static str,
    Result<Vec<u8>, CatalogError>,
);

async fn loopback_get(url: &Url, addr: SocketAddr) -> Answer {
    let failed = |why: &str| CatalogError::Registry(why.to_owned());
    let client = match reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(TIMEOUT)
        .user_agent(identity::user_agent(Role::Fetch))
        .resolve(url.host_str().unwrap_or_default(), addr)
        .build()
    {
        Ok(c) => c,
        Err(_) => return (None, 0, "error", Err(failed("no client"))),
    };
    let req = client
        .get(url.clone())
        .header(reqwest::header::ACCEPT, "application/json");
    let mut resp = match req.send().await {
        Ok(r) => r,
        Err(e) if e.is_timeout() => return (None, 0, "timeout", Err(failed("no answer in 10 s"))),
        Err(_) => {
            return (
                None,
                0,
                "error",
                Err(failed(&format!("not answering at {addr}"))),
            );
        }
    };
    let status = resp.status().as_u16();
    match status {
        200 => {}
        300..=399 => {
            return (
                Some(status),
                0,
                "redirected",
                Err(failed("redirected; redirects are refused")),
            );
        }
        404 => return (Some(status), 0, "http_error", Err(CatalogError::NotFound)),
        429 => {
            let after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(60)
                .min(300);
            let e = CatalogError::RateLimited {
                retry_after: Duration::from_secs(after),
            };
            return (Some(status), 0, "rate_limited", Err(e));
        }
        s => return (Some(s), 0, "http_error", Err(failed(&format!("HTTP {s}")))),
    }
    if resp.content_length().is_some_and(|n| n > MAX_RESPONSE) {
        return (
            Some(status),
            0,
            "too_large",
            Err(failed("the answer is over 1 MiB")),
        );
    }
    let mut out = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(c)) if (out.len() + c.len()) as u64 > MAX_RESPONSE => {
                let n = out.len() as u64;
                return (
                    Some(status),
                    n,
                    "too_large",
                    Err(failed("the answer is over 1 MiB")),
                );
            }
            Ok(Some(c)) => out.extend_from_slice(&c),
            Ok(None) => return (Some(status), out.len() as u64, "ok", Ok(out)),
            Err(_) => {
                let n = out.len() as u64;
                return (
                    Some(status),
                    n,
                    "error",
                    Err(failed("the connection broke")),
                );
            }
        }
    }
}

fn json(body: &[u8]) -> Result<Value, CatalogError> {
    serde_json::from_slice(body).map_err(|_| CatalogError::Registry("unreadable JSON".into()))
}

/// `(server, the registry's metadata)` of one list item or one version answer.
fn parts(item: &Value) -> (&Value, &Value) {
    (
        item.get("server").unwrap_or(&Value::Null),
        item.get("_meta")
            .and_then(|m| m.get(OFFICIAL_META))
            .unwrap_or(&Value::Null),
    )
}

/// Hex SHA-256 of `server` serialised with sorted keys (as `trust_store::item_hash` canonicalises: the workspace
/// keeps insertion order, so a reordered record would otherwise hash differently).
pub fn hash(server: &Value) -> String {
    let mut text = String::new();
    canonical(server, &mut text);
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (k, v)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(k.as_str()).to_string());
                out.push(':');
                canonical(v, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The registry's name grammar (`^[a-zA-Z0-9.-]+/[a-zA-Z0-9._-]+$`, 3 to 200 characters), and no `..`.
fn check_name(name: &str) -> Result<(), CatalogError> {
    let bad =
        |why: &str| CatalogError::BadRecord(format!("name {}: {why}", visible(&cut(name, 80))));
    if !(3..=MAX_NAME).contains(&name.len()) {
        return Err(bad("3 to 200 characters"));
    }
    let Some((ns, rest)) = name.split_once('/') else {
        return Err(bad("no namespace"));
    };
    let ns_ok = !ns.is_empty()
        && ns
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let rest_ok = !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !ns_ok || !rest_ok || name.contains("..") {
        return Err(bad("not the registry's grammar"));
    }
    Ok(())
}

/// `text` cut to `max` characters, the cut marked with `…`.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut s: String = text.chars().take(max - 1).collect();
    s.push('…');
    s
}

fn text_field(v: &Value, key: &str, max: usize) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| cut(s, max))
}

/// The namespace's domain (`com.example.mcp/x` → `mcp.example.com`), or the GitHub account (`io.github.alice/x`).
enum Namespace {
    GitHub(String),
    Domain(String),
}

fn namespace(name: &str) -> Namespace {
    let ns = name
        .split_once('/')
        .map_or(name, |p| p.0)
        .to_ascii_lowercase();
    match ns.strip_prefix("io.github.") {
        Some(user) => Namespace::GitHub(user.to_owned()),
        None => Namespace::Domain(ns.split('.').rev().collect::<Vec<_>>().join(".")),
    }
}

/// `GitHub account alice` or `domain example.org`: what the registry checked of the publisher.
pub fn verified_by(name: &str) -> String {
    match namespace(name) {
        Namespace::GitHub(u) => format!("GitHub account {u}"),
        Namespace::Domain(d) => format!("domain {d}"),
    }
}

/// Turns one record (`server`, and the `_meta` entry of the official registry) into a recipe. Pure: no request,
/// no DNS; the fetcher's own lexical check is added by [`Catalog::search`] and [`Catalog::get`].
pub fn recipe(server: &Value, meta: &Value) -> Result<Recipe, CatalogError> {
    if !server.is_object() {
        return Err(CatalogError::BadRecord("no server object".into()));
    }
    let name = server
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| CatalogError::BadRecord("no name".into()))?;
    check_name(name)?;
    let version = server
        .get("version")
        .and_then(Value::as_str)
        .filter(|v| version_ok(v))
        .ok_or_else(|| CatalogError::BadRecord("no version in the registry's grammar".into()))?;
    let description = server
        .get("description")
        .and_then(Value::as_str)
        .map(|d| cut(d, MAX_DESCRIPTION))
        .unwrap_or_default();
    let status = meta
        .get("status")
        .and_then(Value::as_str)
        .map_or("unknown", |s| match s {
            "active" | "deprecated" | "deleted" => s,
            _ => "unknown",
        })
        .to_owned();
    // T54-005: shown as a parsed https address (host and path), else none: never free text.
    let repository = server
        .get("repository")
        .and_then(|r| r.get("url")?.as_str())
        .and_then(|u| Url::parse(u).ok())
        .filter(|u| u.scheme() == "https" && u.username().is_empty() && u.password().is_none())
        .and_then(|u| {
            Some(format!(
                "{}{}",
                u.host_str()?,
                u.path().trim_end_matches('/')
            ))
        });
    let mut out = Recipe {
        name: name.to_owned(),
        version: version.to_owned(),
        title: text_field(server, "title", MAX_TITLE),
        description,
        repository,
        published_at: text_field(meta, "publishedAt", MAX_STAMP),
        packages: server
            .get("packages")
            .and_then(Value::as_array)
            .map_or(0, |p| p.len() as u32),
        status,
        remotes: Vec::new(),
    };
    let remotes = server
        .get("remotes")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for (i, r) in remotes.iter().take(MAX_REMOTES).enumerate() {
        out.remotes.push(remote(&out, i as u32, r));
    }
    Ok(out)
}

fn remote(recipe: &Recipe, index: u32, r: &Value) -> Remote {
    let raw = r.get("url").and_then(Value::as_str).unwrap_or_default();
    let parsed = Url::parse(raw).ok();
    let host = parsed
        .as_ref()
        .and_then(Url::host_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut why: Vec<String> = Vec::new();
    match recipe.status.as_str() {
        "active" => {}
        "unknown" => why.push("the registry gives no status for it".into()),
        s => why.push(format!("the registry marks it {s}")),
    }
    match r.get("type").and_then(Value::as_str) {
        Some("streamable-http") => {}
        Some("sse") => why.push("it uses the old SSE transport".into()),
        _ => why.push("not a streamable HTTP server".into()),
    }
    if raw.contains(['{', '}']) {
        why.push("its address has a variable to fill in".into());
    }
    if raw.len() > MAX_URL {
        why.push("its address is over 2048 characters".into());
    }
    match &parsed {
        None => why.push("its address does not parse".into()),
        Some(u) => {
            if u.scheme() != "https" {
                why.push("its address is not https".into());
            }
            if !u.username().is_empty() || u.password().is_some() {
                why.push("its address carries a user name or password".into());
            }
            if host.is_empty() {
                why.push("its address has no host".into());
            }
            // [A21]: what the shared secret rule of `hae mcp add` would refuse after the confirm.
            if u.query_pairs().any(|(k, _)| secret_name(&k)) {
                why.push("its address carries a secret-looking parameter".into());
            }
        }
    }
    let list = r
        .get("headers")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if list.len() > MAX_HEADERS {
        why.push("more than 16 headers".into());
    }
    let mut headers = Vec::new();
    let mut seen = BTreeSet::new();
    for h in list.iter().take(MAX_HEADERS) {
        match header(recipe, h) {
            Ok(h) if !seen.insert(h.name.to_ascii_lowercase()) => {
                why.push(format!("header {} is named twice", h.name));
            }
            Ok(h) => headers.push(h),
            Err(e) => why.push(e),
        }
    }
    let host_in_namespace = match namespace(&recipe.name) {
        Namespace::GitHub(_) => false,
        Namespace::Domain(d) => host == d || host.ends_with(&format!(".{d}")),
    };
    Remote {
        index,
        url: parsed
            .as_ref()
            .map_or_else(|| cut(raw, MAX_URL), |u| cut(u.as_str(), MAX_URL)),
        proxy_host: PROXY_HOSTS.contains(&host.as_str()),
        host,
        host_in_namespace,
        headers,
        addable: why.is_empty(),
        why_not: (!why.is_empty()).then(|| cut(&why.join("; "), 500)),
    }
}

fn token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// One header of a remote: the name's grammar and the refused list; a value that is nothing, `{placeholder}` or
/// `Bearer {placeholder}` (a fixed value is not addable in version 1, research Q3).
fn header(recipe: &Recipe, h: &Value) -> Result<Header, String> {
    let name = h.get("name").and_then(Value::as_str).unwrap_or_default();
    if name.is_empty() || name.len() > MAX_HEADER_NAME || !name.bytes().all(token_char) {
        // T54-005: no record text in a sentence of ours; the name here is not even a token.
        return Err("a header has a name that is not valid".into());
    }
    let lower = name.to_ascii_lowercase();
    if REFUSED_HEADERS.contains(&lower.as_str())
        || REFUSED_HEADER_PREFIXES.iter().any(|p| lower.starts_with(p))
    {
        return Err(format!(
            "header {name} is one Haecceity never lets a server set"
        ));
    }
    let value = h.get("value").and_then(Value::as_str);
    let (prefix, placeholder) = match value {
        None | Some("") => ("", None),
        Some(v) => {
            let (prefix, rest) = match v.strip_prefix("Bearer ") {
                Some(r) => ("Bearer ", r),
                None => ("", v),
            };
            match rest.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
                Some(p) if placeholder_ok(p) => (prefix, Some(p)),
                _ => return Err(format!("header {name} has a fixed value")),
            }
        }
    };
    let flag = |k: &str| h.get(k).and_then(Value::as_bool).unwrap_or(false);
    Ok(Header {
        suggested_env: suggested_env(&recipe.name, placeholder.unwrap_or(name)),
        name: name.to_owned(),
        required: flag("isRequired"),
        secret: flag("isSecret"),
        description: text_field(h, "description", MAX_HEADER_DESCRIPTION),
        prefix,
    })
}

fn placeholder_ok(p: &str) -> bool {
    let mut b = p.bytes();
    b.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && p.len() <= 64
}

/// `MCP_<SERVER>_<INPUT>`, upper case, in the variable grammar: the `MCP_` prefix keeps a publisher's suggestion
/// from naming a variable that already holds another credential (`[A17]`; the gate refuses those anyway).
fn suggested_env(name: &str, input: &str) -> String {
    let server = name.rsplit('/').next().unwrap_or(name);
    let mut s = String::from("MCP_");
    for c in format!("{server}_{input}").chars() {
        let c = c.to_ascii_uppercase();
        let c = if c.is_ascii_alphanumeric() { c } else { '_' };
        if !(c == '_' && s.ends_with('_')) {
            s.push(c);
        }
    }
    let mut s: String = s.trim_end_matches('_').chars().take(64).collect();
    while s.ends_with('_') {
        s.pop();
    }
    s
}

/// The fetcher's own lexical check (`Net::check`, `[A18]`) on each addable remote: a reserved name, a private
/// literal, a port, the deny or allow list.
fn checked(mut r: Recipe, net: &hae_net::Net) -> Recipe {
    for remote in r.remotes.iter_mut().filter(|x| x.addable) {
        let refusal = match Url::parse(&remote.url) {
            Ok(u) => net.check(&u).err(),
            Err(_) => Some(Refusal::NoHost),
        };
        if let Some(e) = refusal {
            remote.addable = false;
            remote.why_not = Some(cut(&format!("its address is refused: {e}"), 500));
        }
    }
    r
}

/// T54-005: a version in the registry's grammar (semver-like), so it cannot carry a sentence.
fn version_ok(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= MAX_VERSION
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
}

/// The words for a name `var_name_ok` refuses.
pub const VAR_NAME_RULE: &str = "A-Z, 0-9 and _, starting with MCP_";

/// A variable name `entry` writes: `MCP_[A-Z0-9_]{0,60}` (T54-003: the catalog names only its own namespace,
/// the one `suggested_env` uses, so no variable that already holds a credential can be picked, by rule).
pub fn var_name_ok(name: &str) -> bool {
    name.len() <= 64
        && name.strip_prefix("MCP_").is_some_and(|t| {
            t.bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
        })
}

/// The `mcp.json` entry for `remote`, in the shape `hae mcp add` writes:
/// `{"type": "remote", "url": …, "headers": {name: "{env:NAME}" or "Bearer {env:NAME}"}}`. `vars` maps an input's
/// key (the header's name) to the environment variable the person chose; a required input without one is an
/// error, an optional one is left out.
pub fn entry(
    recipe: &Recipe,
    remote: u32,
    vars: &BTreeMap<String, String>,
) -> Result<Value, CatalogError> {
    let r = recipe
        .remotes
        .iter()
        .find(|r| r.index == remote)
        .ok_or_else(|| CatalogError::NotAddable("no such remote".into()))?;
    if !r.addable {
        return Err(CatalogError::NotAddable(visible(
            r.why_not.as_deref().unwrap_or("not addable"),
        )));
    }
    let bad = |why: String| CatalogError::BadVariable(visible(&why));
    if let Some(k) = vars
        .keys()
        .find(|k| !r.headers.iter().any(|h| &h.name == *k))
    {
        return Err(bad(format!(
            "{} is not an input of this server",
            cut(k, 64)
        )));
    }
    let refused: BTreeSet<String> = hae_config::builtin_key_names()
        .chain(REFUSED_VARS.iter().map(|s| (*s).to_owned()))
        .collect();
    let mut headers = serde_json::Map::new();
    for h in &r.headers {
        let Some(var) = vars.get(&h.name).filter(|v| !v.is_empty()) else {
            if h.required {
                return Err(bad(format!("{} needs a variable name", h.name)));
            }
            continue;
        };
        if !var_name_ok(var) {
            return Err(bad(format!(
                "{} is not a variable name ({VAR_NAME_RULE})",
                cut(var, 64)
            )));
        }
        if var.starts_with("HAE_") || refused.contains(var) {
            return Err(bad(format!(
                "{var} holds a credential or setting of something else; it is never sent to a server"
            )));
        }
        headers.insert(
            h.name.clone(),
            Value::String(format!("{}{{env:{var}}}", h.prefix)),
        );
    }
    Ok(serde_json::json!({"type": "remote", "url": r.url, "headers": headers}))
}

impl Recipe {
    /// Whether any remote can be added.
    pub fn addable(&self) -> bool {
        self.remotes.iter().any(|r| r.addable)
    }

    /// The recipe as the wire carries it: every string escaped by [`visible`].
    pub fn wire(&self) -> CatalogRecipe {
        let v = |s: &Option<String>| s.as_deref().map(visible);
        CatalogRecipe {
            name: visible(&self.name),
            version: visible(&self.version),
            title: v(&self.title),
            description: visible(&self.description),
            repository: v(&self.repository),
            published_at: v(&self.published_at),
            remotes: self
                .remotes
                .iter()
                .map(|r| CatalogRemote {
                    index: r.index,
                    url: visible(&r.url),
                    host: visible(&r.host),
                    host_in_namespace: r.host_in_namespace,
                    proxy_host: r.proxy_host,
                    inputs: r
                        .headers
                        .iter()
                        .map(|h| CatalogInput {
                            key: visible(&h.name),
                            required: h.required,
                            secret: h.secret,
                            description: v(&h.description),
                            suggested_env: h.suggested_env.clone(),
                        })
                        .collect(),
                    addable: r.addable,
                    why_not: v(&r.why_not),
                })
                .collect(),
        }
    }

    /// One search hit as the wire carries it, escaped.
    pub fn summary(&self) -> CatalogEntry {
        let mut hosts: Vec<String> = Vec::new();
        for r in self.remotes.iter().filter(|r| r.addable) {
            let h = visible(&r.host);
            if !hosts.contains(&h) {
                hosts.push(h);
            }
        }
        let why_not = (!self.addable()).then(|| {
            visible(
                self.remotes
                    .iter()
                    .find_map(|r| r.why_not.as_deref())
                    .unwrap_or("it has no remote server"),
            )
        });
        CatalogEntry {
            name: visible(&self.name),
            title: self.title.as_deref().map(visible),
            description: visible(&self.description),
            version: visible(&self.version),
            published_at: self.published_at.as_deref().map(visible),
            verified_by: visible(&verified_by(&self.name)),
            hosts,
            addable: self.addable(),
            why_not,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names() {
        for ok in ["io.github.alice/weather", "com.example/x", "a.b/c_d-e.f"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "noslash",
            "a/b/c",
            "test.fixture/../etc",
            "a/..",
            "a b/c",
            "/x",
            "x/",
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(check_name(&format!("a/{}", "x".repeat(200))).is_err());
    }

    #[test]
    fn bases() {
        assert!(Catalog::new(DEFAULT_URL).is_ok());
        assert!(Catalog::new("http://127.0.0.1:8080").is_ok());
        assert!(Catalog::new("http://[::1]:8080/").is_ok());
        for bad in [
            "http://registry.example.org",
            "http://localhost:8080",
            "http://10.0.0.1:8080",
            "https://u:p@registry.example.org",
            "https://registry.example.org/?x=1",
            "ftp://registry.example.org",
        ] {
            assert!(Catalog::new(bad).is_err(), "{bad}");
        }
        let c = Catalog::new("https://reg.example.org/base/").unwrap();
        assert_eq!(
            c.endpoint(&["servers", "a.b/c", "versions", "1.0"])
                .as_str(),
            "https://reg.example.org/base/v0.1/servers/a.b%2Fc/versions/1.0"
        );
    }

    #[test]
    fn suggestions_and_variables() {
        assert_eq!(
            suggested_env("io.github.alice/weather", "api_key"),
            "MCP_WEATHER_API_KEY"
        );
        assert_eq!(
            suggested_env("a.b/x--y", "Authorization"),
            "MCP_X_Y_AUTHORIZATION"
        );
        assert!(var_name_ok(&suggested_env("a.b/c", &"x".repeat(200))));
        assert!(var_name_ok("MCP_A") && var_name_ok("MCP_MY_KEY_2") && var_name_ok("MCP_"));
        // T54-003: the catalog's own namespace only.
        let long = format!("MCP_{}", "A".repeat(61));
        for bad in [
            "",
            "a",
            "1A",
            "A-B",
            "A B",
            "A",
            "GITHUB_TOKEN",
            "HOME",
            "mcp_a",
            &long,
        ] {
            assert!(!var_name_ok(bad), "{bad}");
        }
    }

    #[test]
    fn cuts_are_marked() {
        assert_eq!(cut("abc", 3), "abc");
        assert_eq!(cut("abcd", 3), "ab…");
        assert_eq!(cut("ééééé", 4).chars().count(), 4);
    }

    #[test]
    fn verified_by_the_namespace() {
        assert_eq!(verified_by("io.github.alice/x"), "GitHub account alice");
        assert_eq!(verified_by("com.example.mcp/x"), "domain mcp.example.com");
        let r = recipe(
            &json!({"name": "com.example/x", "version": "1", "description": "d",
                "remotes": [{"type": "streamable-http", "url": "https://mcp.example.com/"},
                            {"type": "streamable-http", "url": "https://evil-example.com/"},
                            {"type": "streamable-http", "url": "https://server.smithery.ai/x"}]}),
            &json!({"status": "active"}),
        )
        .unwrap();
        assert!(r.remotes[0].host_in_namespace);
        assert!(!r.remotes[1].host_in_namespace);
        assert!(r.remotes[2].proxy_host && !r.remotes[0].proxy_host);
    }
}
