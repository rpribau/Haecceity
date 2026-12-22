//! `hae-net`: the one fetcher of the web engine (docs/design/WEB-ENGINE.md §2.3, §3.1-§3.5).
//!
//! WE1 (this file, `ssrf`, `redirect`, `block`, `body`, `domains`, `log`): URL and address checks with pinned
//! resolution, manual redirects re-checked per hop, the declared identity and exact header set, content types,
//! size caps and decompression, block detection that stops, the global in-flight limit and the request log.
//! WE2 adds `robots.txt` (until then every page request is refused as robots-disallowed: fail closed),
//! per-host limits and backoff, and the cache. Every error is a value, never a panic.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use bytes::Bytes;
pub use reqwest::Method;
pub use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
pub use url::{Origin, Url};

mod block;
mod body;
pub mod cache;
pub mod domains;
pub mod identity;
mod limits;
pub mod log;
mod redirect;
pub mod robots;
pub mod ssrf;
#[cfg(feature = "test-support")]
pub mod test_support;

pub use cache::CacheState;
pub use domains::{DomainList, Lists};
pub use log::{LogEntry, RequestLog};
pub use robots::{Robots, RobotsDecision, SignalBlock, Signals};
pub use ssrf::Refusal;
#[cfg(feature = "test-support")]
pub use test_support::FixtureResolver;

use redirect::Next;

/// The request deadline when `Request::timeout` is zero.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// What `Accept-Encoding` advertises; `body.rs` decodes exactly these, one layer.
const ACCEPT_ENCODING: &str = "gzip, br, zstd, deflate";
/// `robots.txt`: kept at most 24 h (RFC 9309 §2.4); asked again after 30 min when it could not be read; a cached
/// copy up to 30 days old replaces an unreadable one.
const ROBOTS_TTL: Duration = Duration::from_secs(24 * 3600);
const ROBOTS_RETRY: Duration = Duration::from_secs(30 * 60);
const ROBOTS_STALE_MAX: Duration = Duration::from_secs(30 * 24 * 3600);
const ROBOTS_TIMEOUT: Duration = Duration::from_secs(10);
/// A `429` without `Retry-After`: no retry, the host pauses this long.
const NO_RETRY_AFTER: Duration = Duration::from_secs(60);
/// A pinned client is reused for this long, then the host is resolved and checked again.
const CLIENT_TTL: Duration = Duration::from_secs(60);
/// Response headers kept in `SafeHeaders` (the cache sidecar list of §3.5).
const KEPT: &[&str] = &[
    "content-type",
    "etag",
    "last-modified",
    "cache-control",
    "expires",
    "date",
    "vary",
    "x-robots-tag",
    "retry-after",
];

/// Origin (ASCII serialisation) and role.
type RobotsKey = (String, Role);

/// Host, port, role.
type ClientKey = (String, u16, Role);

/// One per process (shared by every session, subagent, `/web` command and the crawler).
#[derive(Clone)]
pub struct Net {
    inner: Arc<Inner>,
}

struct Inner {
    lists: Lists,
    log: RequestLog,
    inflight: tokio::sync::Semaphore,
    blocked: block::Blocked,
    clients: Mutex<HashMap<ClientKey, (reqwest::Client, Instant)>>,
    /// Checked answers per host, reused for a minute so no request re-resolves (no rebinding between check
    /// and connect, nor between the https attempt and the plain http one).
    resolved: Mutex<HashMap<String, (Vec<std::net::IpAddr>, Instant)>>,
    /// Test resolver (feature `test-support` only; `None` in every real build).
    limits: limits::Limits,
    cache: cache::Cache,
    /// Parsed `robots.txt` per (origin, role) with its expiry, and one fetch at a time per key.
    robots: Mutex<HashMap<RobotsKey, (Arc<Robots>, tokio::time::Instant)>>,
    robots_locks: Mutex<HashMap<RobotsKey, Arc<tokio::sync::Mutex<()>>>>,
    crawl_lane: tokio::sync::Semaphore,
    /// T45-012: `robots.txt` fetches take these slots, never the global ones: a page request holds a global slot
    /// while its gate waits for `robots.txt`, so a shared pool could be full of requests waiting on themselves.
    robots_slots: tokio::sync::Semaphore,
    test: Option<ssrf::TestDns>,
    check_robots: bool,
}

#[derive(Debug, Clone)]
pub struct NetConfig {
    pub allow: DomainList,
    pub deny: DomainList,
    pub cache_dir: PathBuf,
    pub cache_max_bytes: u64,
    /// `<state_dir>/web/log.jsonl` when `web.log` is true.
    pub log_file: Option<PathBuf>,
    /// Global requests in flight (16).
    pub global_inflight: usize,
}

/// Picks the user agent, the `robots.txt` token and the politeness profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// A person's session asked for it (`Haecceity-Fetch`).
    Fetch,
    /// The crawler and `hae-search` (`HaecceityBot`).
    Crawl,
}

/// What the caller expects back; picks the `Accept` header, the accepted content types and the size cap (§3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accept {
    /// HTML, XHTML, plain text, markdown or PDF (5 MiB; PDF 20 MiB).
    Page,
    /// `application/json` (5 MiB).
    Json,
    /// XML: sitemaps, OpenSearch descriptions, Atom APIs (10 MiB).
    Xml,
    /// RSS, Atom or JSON Feed (10 MiB).
    Feed,
    /// `robots.txt` (first 500 KiB).
    Robots,
}

/// A registry source's key, sent to that source's own host only and never stored in the cache.
#[derive(Clone)]
pub enum SourceKey {
    Param {
        name: String,
        value: String,
    },
    Header {
        name: HeaderName,
        value: HeaderValue,
    },
}

impl std::fmt::Debug for SourceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceKey::Param { name, .. } => write!(f, "SourceKey::Param({name}=<redacted>)"),
            SourceKey::Header { name, .. } => write!(f, "SourceKey::Header({name}: <redacted>)"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectPolicy {
    /// Follow when the host is equal, differs only by `www.`, or `http`→`https` of the same host.
    SameSite,
    /// Model-typed `webfetch` URLs: any other host returns `NetError::Redirected`.
    ReturnCrossHost,
    /// Engine-internal requests: follow across hosts with every check on every hop.
    FollowChecked,
}

/// Whether `robots.txt` or the operator's API terms govern the request (Q15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobotsBasis {
    Robots,
    /// Only for `Role::Fetch` (\[A1\]); a `robots.txt` group naming our token is still obeyed.
    ApiDocs,
}

/// The tool call a request belongs to, for the request log and per-call counters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CallId {
    pub session: String,
    pub call: String,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub url: Url,
    pub role: Role,
    /// `GET`, or `POST` for a registry source that declares it.
    pub method: Method,
    pub body: Option<Bytes>,
    pub accept: Accept,
    /// A tighter cap than the type's (0 = the type's cap).
    pub max_bytes: u64,
    /// The whole request, redirects included (0 = `DEFAULT_TIMEOUT`).
    pub timeout: Duration,
    /// Registry source id, when the request is for a source.
    pub source: Option<String>,
    pub source_key: Option<SourceKey>,
    pub source_headers: Vec<(HeaderName, HeaderValue)>,
    pub redirects: RedirectPolicy,
    pub robots_basis: RobotsBasis,
    pub call: Option<CallId>,
}

impl Request {
    /// A plain page `GET` for `role`: no source, `SameSite` redirects, robots basis, default caps and deadline.
    pub fn get(url: Url, role: Role) -> Request {
        Request {
            url,
            role,
            method: Method::GET,
            body: None,
            accept: Accept::Page,
            max_bytes: 0,
            timeout: DEFAULT_TIMEOUT,
            source: None,
            source_key: None,
            source_headers: Vec::new(),
            redirects: RedirectPolicy::SameSite,
            robots_basis: RobotsBasis::Robots,
            call: None,
        }
    }
}

/// The response headers that are kept (cache sidecar list, §3.5); nothing else reaches callers.
#[derive(Debug, Clone, Default)]
pub struct SafeHeaders(pub HeaderMap);

#[derive(Debug, Clone)]
pub struct Response {
    pub final_url: Url,
    pub status: u16,
    pub content_type: String,
    pub headers: SafeHeaders,
    /// Decoded body, within the cap.
    pub body: Bytes,
    pub cache: CacheState,
    pub robots: RobotsDecision,
    pub signals: Signals,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum NetError {
    #[error("refused: {0}")]
    Refused(Refusal),
    #[error("blocked by robots.txt: {host} asks bots not to fetch {path}")]
    Robots { host: String, path: String },
    #[error("{0}")]
    Signals(SignalBlock),
    #[error("blocked by the site's bot protection: {host}")]
    Blocked { host: String },
    #[error("rate-limited by {host}; try again after {} s", retry_after.as_secs())]
    RateLimited { host: String, retry_after: Duration },
    #[error("redirected to {to}")]
    Redirected { to: Url },
    #[error("over the size cap")]
    TooLarge,
    #[error("timed out")]
    Timeout,
    #[error("HTTP {status}")]
    Http { status: u16 },
    #[error("{0}")]
    Io(String),
}

impl NetError {
    fn outcome(&self) -> &'static str {
        match self {
            NetError::Refused(_) => "refused",
            NetError::Robots { .. } => "robots",
            NetError::Signals(_) => "signals",
            NetError::Blocked { .. } => "blocked",
            NetError::RateLimited { .. } => "rate_limited",
            NetError::Redirected { .. } => "redirected",
            NetError::TooLarge => "too_large",
            NetError::Timeout => "timeout",
            NetError::Http { .. } => "http_error",
            NetError::Io(_) => "error",
        }
    }
}

/// One hop's result inside `get`.
enum Step {
    Done(Response),
    /// Target, status, and the URL that answered.
    Redirect(Url, u16, Url),
}

enum Fail {
    /// DNS answered but the connection (TCP or TLS) failed: the only case where `http` falls back from `https`.
    Connect(String),
    /// A `429`, or a `503` with `Retry-After`: `attempt` decides whether it is retried once.
    Retry {
        after: Option<Duration>,
        status: u16,
        host: String,
    },
    Net(NetError),
}

/// What stays the same across the attempts of one hop.
struct Hop<'a> {
    method: &'a Method,
    keyed: bool,
    robots_fetch: bool,
    deadline: tokio::time::Instant,
}

/// The robots gate's answer for one URL.
struct Gate {
    decision: RobotsDecision,
    log: &'static str,
    /// `Crawl-delay` for the host's bucket.
    delay: Option<Duration>,
    /// Crawler and `api_docs` requests take the host in series.
    serial: bool,
    signals: Signals,
}

impl From<NetError> for Fail {
    fn from(e: NetError) -> Self {
        Fail::Net(e)
    }
}

/// What a hop is doing, for the record written when the deadline cuts it.
struct Current {
    url: Option<Url>,
    started: Instant,
    /// The current hop put a request on the wire: an error after this is the host's (or the network's) answer,
    /// an error before it is ours (the lists, our bucket, our slots, our deadline while queued).
    sent: bool,
}

impl Net {
    pub fn new(cfg: NetConfig) -> anyhow::Result<Net> {
        Ok(Net::build(cfg, None, true))
    }

    fn build(cfg: NetConfig, test: Option<ssrf::TestDns>, check_robots: bool) -> Net {
        let inflight = cfg.global_inflight.max(1);
        Net {
            inner: Arc::new(Inner {
                lists: Lists {
                    allow: cfg.allow,
                    deny: cfg.deny,
                },
                log: RequestLog::new(cfg.log_file),
                inflight: tokio::sync::Semaphore::new(inflight),
                crawl_lane: tokio::sync::Semaphore::new((inflight / 2).max(1)),
                robots_slots: tokio::sync::Semaphore::new(inflight),
                blocked: block::Blocked::default(),
                clients: Mutex::default(),
                resolved: Mutex::default(),
                limits: limits::Limits::default(),
                cache: cache::Cache::new(cfg.cache_dir, cfg.cache_max_bytes),
                robots: Mutex::default(),
                robots_locks: Mutex::default(),
                test,
                check_robots,
            }),
        }
    }

    pub async fn get(&self, req: Request) -> Result<Response, NetError> {
        self.get_traced(req).await.0
    }

    /// `get`, and whether the hop that ended it sent a request (see `Current::sent`).
    async fn get_traced(&self, req: Request) -> (Result<Response, NetError>, bool) {
        let budget = if req.timeout.is_zero() {
            DEFAULT_TIMEOUT
        } else {
            req.timeout
        };
        let deadline = tokio::time::Instant::now() + budget;
        let cur = Mutex::new(Current {
            url: None,
            started: Instant::now(),
            sent: false,
        });
        let r = match tokio::time::timeout_at(deadline, self.run(&req, &cur, deadline)).await {
            Ok(r) => r,
            Err(_) => {
                let c = cur.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(url) = &c.url {
                    self.record(
                        &req,
                        url,
                        None,
                        0,
                        c.started,
                        "unchecked",
                        "timeout",
                        "miss",
                    );
                }
                Err(NetError::Timeout)
            }
        };
        let sent = cur.lock().unwrap_or_else(|e| e.into_inner()).sent;
        (r, sent)
    }

    /// The parsed `robots.txt` of `origin` for `role`'s token (§3.3): fetched once per origin and role and kept
    /// 24 h; 4xx (other than 429) allows all; 5xx, 429, a timeout, a network error or a block disallow all and are
    /// asked again after 30 min, unless a copy at most 30 days old is in the cache, which is used instead.
    pub async fn robots(&self, origin: &Origin, role: Role) -> Arc<Robots> {
        if !origin.is_tuple() {
            return Arc::new(Robots::disallow_all());
        }
        let key = (origin.ascii_serialization(), role);
        if let Some(r) = self.cached_robots(&key) {
            return r;
        }
        let lock = self
            .inner
            .robots_locks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(key.clone())
            .or_default()
            .clone();
        let _one_fetch = lock.lock().await;
        if let Some(r) = self.cached_robots(&key) {
            return r;
        }
        let Ok(url) = Url::parse(&format!("{}/robots.txt", key.0)) else {
            return Arc::new(Robots::disallow_all());
        };
        let mut req = Request::get(url.clone(), role);
        req.accept = Accept::Robots;
        req.redirects = RedirectPolicy::FollowChecked;
        req.timeout = ROBOTS_TIMEOUT;
        // Taken before `get` starts the deadline: a wait in our own queue is never the site's timeout (T45-012).
        let Ok(_slot) = self.inner.robots_slots.acquire().await else {
            return Arc::new(Robots::refused(NetError::Io("fetcher closed".into())));
        };
        let (result, sent) = Box::pin(self.get_traced(req)).await;
        let (robots, ttl) = match self.robots_answer(&url, role, result, sent) {
            Ok(answer) => answer,
            Err(ours) => return Arc::new(Robots::refused(ours)),
        };
        let robots = Arc::new(robots);
        self.inner
            .robots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, (robots.clone(), tokio::time::Instant::now() + ttl));
        robots
    }

    /// The one place that decides what a `robots.txt` fetch's outcome means (T45-012, T45-016, T45-020). Only an
    /// answer from the host, or RFC 9309's "unreachable" (5xx, 429, a block, a network error or timeout once the
    /// request was sent), becomes a robots answer to keep; `Err` is a refusal of ours (the lists, a private
    /// address, our host bucket or penalty box, our slots, our deadline while queued): the page fails with it and
    /// nothing is cached. `Unresolved` (DNS or connect) is the network's answer, kept as a refusal (§3.1 fallback).
    fn robots_answer(
        &self,
        url: &Url,
        role: Role,
        result: Result<Response, NetError>,
        sent: bool,
    ) -> Result<(Robots, Duration), NetError> {
        match result {
            Ok(resp) => Ok((Robots::parse(&resp.body, role), ROBOTS_TTL)),
            Err(NetError::Http { status }) if (400..500).contains(&status) && status != 429 => {
                Ok((Robots::allow_all(), ROBOTS_TTL))
            }
            Err(NetError::Refused(Refusal::Unresolved(_))) => Ok((
                Robots::refused(NetError::Refused(Refusal::Unresolved(
                    url.host_str().unwrap_or_default().to_owned(),
                ))),
                ROBOTS_RETRY,
            )),
            // A refused redirect target of `robots.txt` is the host's answer (it sent the redirect).
            Err(NetError::Refused(r)) if names_origin(&r, url.host_str().unwrap_or_default()) => {
                Err(NetError::Refused(r))
            }
            Err(e) if !sent && !matches!(e, NetError::Refused(_)) => Err(e),
            Err(e) => {
                let key =
                    cache::Cache::key("GET", url.as_str(), body::accept_header(Accept::Robots));
                Ok(match self.inner.cache.get(&key) {
                    Some((side, body)) if self.inner.cache.age(side.stored) <= ROBOTS_STALE_MAX => {
                        tracing::info!("{url}: {e}; using the cached copy");
                        (Robots::parse(&body, role), ROBOTS_RETRY)
                    }
                    _ => {
                        tracing::info!("{url}: {e}; disallow all for 30 min");
                        (Robots::disallow_all(), ROBOTS_RETRY)
                    }
                })
            }
        }
    }

    fn cached_robots(&self, key: &RobotsKey) -> Option<Arc<Robots>> {
        let map = self.inner.robots.lock().unwrap_or_else(|e| e.into_inner());
        map.get(key)
            .filter(|(_, until)| *until > tokio::time::Instant::now())
            .map(|(r, _)| r.clone())
    }

    /// The lexical check every request gets first (scheme, user info, a reserved name or private literal, the
    /// port, the domain lists), with this `Net`'s rules: under `for_tests` the `*.fixture.test` names pass, as
    /// they do for a request (MC1 \[A18\]). No DNS.
    pub fn check(&self, url: &Url) -> Result<(), Refusal> {
        ssrf::check_url_with(url, &self.inner.lists, self.inner.test.is_some())
    }

    /// `url`'s host resolves, with this `Net`'s resolver (the fixture's under `for_tests`, DNS otherwise), to
    /// public addresses only: every answer is checked, an empty answer is `Unresolved`. The addresses are
    /// dropped: a caller that connects later resolves again (MC1 \[A18\]).
    pub async fn resolves_public(&self, url: &Url) -> Result<(), Refusal> {
        ssrf::resolve_checked(url, self.inner.test.as_ref())
            .await
            .map(|_| ())
    }

    /// Ring of recent requests, mirrored to `NetConfig::log_file`.
    pub fn log(&self) -> &RequestLog {
        &self.inner.log
    }

    /// Test fetcher over the fixture web (S24): names resolve through `fixture.lookup`, the answers pass the
    /// same address checks as DNS answers, only `fixture.dial`'s mapping is connected to, the fixture root is
    /// trusted, and `*.fixture.test` names pass the name rules. Robots are checked as in a real build.
    #[cfg(feature = "test-support")]
    pub fn for_tests(cfg: NetConfig, fixture: FixtureResolver) -> Net {
        Net::for_tests_with(cfg, fixture, true)
    }

    /// `for_tests` with the robots gate switchable, for tests of rules that are not about robots.
    #[cfg(feature = "test-support")]
    pub fn for_tests_with(cfg: NetConfig, fixture: FixtureResolver, check_robots: bool) -> Net {
        let (l, d) = (fixture.clone(), fixture.clone());
        let dns = ssrf::TestDns {
            lookup: Arc::new(move |h: &str| l.lookup(h)),
            dial: Arc::new(move |ip, port| d.dial(ip, port)),
            root_pem: fixture.root_pem().to_vec(),
        };
        Net::build(cfg, Some(dns), check_robots)
    }

    /// Drop every parsed `robots.txt` held in memory (the 24 h and 30 min expiries, without waiting).
    #[cfg(feature = "test-support")]
    pub fn forget_robots(&self) {
        self.inner
            .robots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Move the cache's clock forward (the 15-minute floor and the 30-day `robots.txt` copy are wall-clock rules).
    #[cfg(feature = "test-support")]
    pub fn advance_cache_clock(&self, d: Duration) {
        self.inner.cache.advance(d);
    }

    async fn run(
        &self,
        req: &Request,
        cur: &Mutex<Current>,
        deadline: tokio::time::Instant,
    ) -> Result<Response, NetError> {
        let declared_post = req.method == Method::POST && req.source.is_some();
        if req.method != Method::GET && !declared_post {
            let e = NetError::Refused(Refusal::Method(req.method.to_string()));
            self.record(
                req,
                &req.url,
                None,
                0,
                Instant::now(),
                "unchecked",
                e.outcome(),
                "bypass",
            );
            return Err(e);
        }
        // A robots.txt fetch is exempt from the robots gate on every hop of its redirect chain (RFC 9309 §2.3.1.2),
        // and from the global slots: `Net::robots` holds one of `robots_slots` for it (T45-012).
        let robots_fetch = req.accept == Accept::Robots && req.url.path() == "/robots.txt";
        // The crawler takes a lower-priority lane: at most half of the global slots.
        let _lane = match req.role {
            _ if robots_fetch => None,
            Role::Crawl => Some(
                self.inner
                    .crawl_lane
                    .acquire()
                    .await
                    .map_err(|_| NetError::Io("fetcher closed".into()))?,
            ),
            Role::Fetch => None,
        };
        let _permit = if robots_fetch {
            None
        } else {
            Some(
                self.inner
                    .inflight
                    .acquire()
                    .await
                    .map_err(|_| NetError::Io("fetcher closed".into()))?,
            )
        };
        let origin_host = req.url.host_str().unwrap_or_default().to_owned();
        let mut url = req.url.clone();
        let mut method = req.method.clone();
        let mut keyed = true;
        let mut hops = 0;
        loop {
            let h = Hop {
                method: &method,
                keyed,
                robots_fetch,
                deadline,
            };
            let step = if url.scheme() == "http" && url.port().is_none() {
                // §3.1: `http` is tried as `https` first; plain `http` only when the https connection fails.
                let mut https = url.clone();
                let _ = https.set_scheme("https");
                match self.attempt(req, &https, &h, cur, false).await {
                    Err(Fail::Connect(_)) => self.attempt(req, &url, &h, cur, true).await,
                    other => other,
                }
            } else {
                self.attempt(req, &url, &h, cur, true).await
            };
            let (to, status, from) = match step {
                Ok(Step::Done(resp)) => return Ok(resp),
                Ok(Step::Redirect(to, status, from)) => (to, status, from),
                Err(Fail::Net(e)) => return Err(e),
                Err(Fail::Connect(host)) => {
                    return Err(NetError::Refused(Refusal::Unresolved(host)));
                }
                Err(Fail::Retry { .. }) => unreachable!("attempt resolves retries"),
            };
            hops += 1;
            if hops > redirect::MAX_HOPS {
                return Err(NetError::Io(format!(
                    "more than {} redirects",
                    redirect::MAX_HOPS
                )));
            }
            match redirect::decide(req.redirects, &from, to) {
                Next::Return(to) => return Err(NetError::Redirected { to }),
                Next::Follow(to) => {
                    // A source key or source header never goes to a different host, even if the chain comes back.
                    if !to
                        .host_str()
                        .is_some_and(|h| h.eq_ignore_ascii_case(&origin_host))
                    {
                        keyed = false;
                    }
                    if status == 303 || (method == Method::POST && matches!(status, 301 | 302)) {
                        method = Method::GET;
                    }
                    url = to;
                }
            }
        }
    }

    /// One hop with the retry rules of §3.4 \[A3\]: a `429` or `503` with `Retry-After` that fits the deadline is
    /// retried **once** after that wait; a `429` without it pauses the host for 60 s and is not retried; a connect
    /// failure is retried once after about 1 s (±25 %) when `retry_connect`. Nothing else is retried.
    async fn attempt(
        &self,
        req: &Request,
        url: &Url,
        h: &Hop<'_>,
        cur: &Mutex<Current>,
        retry_connect: bool,
    ) -> Result<Step, Fail> {
        let mut retried = false;
        loop {
            match self.hop(req, url, h, cur).await {
                Err(Fail::Retry {
                    after,
                    status,
                    host,
                }) => {
                    let fits = after.is_some_and(|a| tokio::time::Instant::now() + a < h.deadline);
                    if !retried && fits {
                        tokio::time::sleep(after.unwrap_or_default()).await;
                        retried = true;
                        continue;
                    }
                    return Err(Fail::Net(if status == 429 {
                        if after.is_none() {
                            self.inner.limits.pause(&host, NO_RETRY_AFTER);
                        }
                        NetError::RateLimited {
                            host,
                            retry_after: after.unwrap_or(NO_RETRY_AFTER),
                        }
                    } else {
                        NetError::Http { status }
                    }));
                }
                Err(Fail::Connect(host)) if retry_connect && !retried => {
                    let wait = jitter(Duration::from_secs(1));
                    if tokio::time::Instant::now() + wait >= h.deadline {
                        return Err(Fail::Connect(host));
                    }
                    tokio::time::sleep(wait).await;
                    retried = true;
                }
                other => return other,
            }
        }
    }

    /// One request to one URL: every check, the host's bucket, the cache, then the response's status, headers
    /// and body rules.
    async fn hop(
        &self,
        req: &Request,
        url: &Url,
        h: &Hop<'_>,
        cur: &Mutex<Current>,
    ) -> Result<Step, Fail> {
        let started = Instant::now();
        *cur.lock().unwrap_or_else(|e| e.into_inner()) = Current {
            url: Some(url.clone()),
            started,
            sent: false,
        };
        let fail = |e: NetError, robots: &'static str| {
            self.record(req, url, None, 0, started, robots, e.outcome(), "bypass");
            Fail::Net(e)
        };
        if let Err(r) = ssrf::check_url_with(url, &self.inner.lists, self.inner.test.is_some()) {
            return Err(fail(NetError::Refused(r), "unchecked"));
        }
        let host = url.host_str().unwrap_or_default().to_owned();
        if self.inner.blocked.is_blocked(&host, req.role) {
            return Err(fail(NetError::Blocked { host }, "unchecked"));
        }
        let gate = match self.robots_gate(req, url, h.robots_fetch).await {
            Ok(g) => g,
            Err(e @ NetError::Signals(_)) => return Err(fail(e, "allow")),
            Err(NetError::Refused(Refusal::Unresolved(h))) => {
                self.record(req, url, None, 0, started, "unreachable", "error", "bypass");
                return Err(Fail::Connect(h));
            }
            Err(e @ NetError::Robots { .. }) => return Err(fail(e, "disallow")),
            Err(e) => return Err(fail(e, "unchecked")),
        };
        let robots_log = gate.log;

        // The cache: only a GET that carries no source key and no source header (§3.5 "Never stored").
        let secret = h.keyed && (req.source_key.is_some() || !req.source_headers.is_empty());
        let accept = body::accept_header(req.accept);
        let cache_key = (self.inner.cache.enabled() && *h.method == Method::GET && !secret)
            .then(|| cache::Cache::key("GET", url.as_str(), accept));
        let req_parts = cache_request(url, accept);
        let mut stale: Option<(cache::Sidecar, Vec<u8>)> = None;
        let mut conditional: Vec<(HeaderName, HeaderValue)> = Vec::new();
        if let (Some(key), Some(parts)) = (&cache_key, &req_parts)
            && let Some((side, cached)) = self.inner.cache.get(key)
        {
            let now = self.inner.cache.now();
            let within_floor = self.inner.cache.age(side.stored) < cache::FLOOR;
            match side.policy.before_request(parts, now) {
                http_cache_semantics::BeforeRequest::Fresh(_) => {
                    return Ok(self.cached_step(
                        req,
                        url,
                        side,
                        cached,
                        &gate,
                        started,
                        CacheState::Fresh,
                    ));
                }
                _ if within_floor => {
                    return Ok(self.cached_step(
                        req,
                        url,
                        side,
                        cached,
                        &gate,
                        started,
                        CacheState::Fresh,
                    ));
                }
                http_cache_semantics::BeforeRequest::Stale { request, .. } => {
                    for name in [
                        reqwest::header::IF_NONE_MATCH,
                        reqwest::header::IF_MODIFIED_SINCE,
                    ] {
                        if let Some(v) = request.headers.get(&name) {
                            conditional.push((name, v.clone()));
                        }
                    }
                    stale = Some((side, cached));
                }
            }
        }

        let _permit = match self
            .inner
            .limits
            .acquire(&host, req.role, gate.delay, gate.serial, h.deadline)
            .await
        {
            Ok(p) => p,
            Err(e) => return Err(fail(e, robots_log)),
        };
        let client = match self.client(url, req.role).await {
            Ok(c) => c,
            Err(r) => return Err(fail(NetError::Refused(r), robots_log)),
        };

        let mut target = url.clone();
        if h.keyed
            && let Some(SourceKey::Param { name, value }) = &req.source_key
        {
            target.query_pairs_mut().append_pair(name, value);
        }
        let mut rb = client
            .request(h.method.clone(), target)
            .header(reqwest::header::ACCEPT, accept)
            .header(reqwest::header::ACCEPT_ENCODING, ACCEPT_ENCODING);
        for (k, v) in &conditional {
            rb = rb.header(k, v);
        }
        if h.keyed {
            for (k, v) in &req.source_headers {
                rb = rb.header(k, v);
            }
            if let Some(SourceKey::Header { name, value }) = &req.source_key {
                rb = rb.header(name, value);
            }
        }
        if *h.method == Method::POST
            && let Some(b) = &req.body
        {
            rb = rb
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(b.clone());
        }
        let cache_log = if cache_key.is_some() {
            "miss"
        } else {
            "bypass"
        };
        cur.lock().unwrap_or_else(|e| e.into_inner()).sent = true;
        let mut resp = match rb.send().await {
            Ok(r) => r,
            Err(e) => {
                // A refused connection or failed handshake does not load the server: only timeouts count toward
                // the penalty box (and 429/5xx below).
                if !e.is_connect() {
                    self.inner.limits.failure(&host);
                }
                let (err, connect) = if e.is_timeout() {
                    (NetError::Timeout, false)
                } else if e.is_connect() {
                    (
                        NetError::Io(format!(
                            "no network: {host} is unreachable (DNS or connect failed)"
                        )),
                        true,
                    )
                } else {
                    (NetError::Io(format!("{host}: request failed")), false)
                };
                self.record(
                    req,
                    url,
                    None,
                    0,
                    started,
                    robots_log,
                    err.outcome(),
                    cache_log,
                );
                return Err(if connect {
                    Fail::Connect(host)
                } else {
                    Fail::Net(err)
                });
            }
        };
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        if status == 429 || status >= 500 {
            self.inner.limits.failure(&host);
        } else {
            self.inner.limits.success(&host);
        }
        let done = |e: NetError, bytes: u64| {
            self.record(
                req,
                url,
                Some(status),
                bytes,
                started,
                robots_log,
                e.outcome(),
                cache_log,
            );
            Fail::Net(e)
        };

        if let Some(marker) = block::from_head(status, &headers) {
            self.inner.blocked.mark(&host, req.role);
            tracing::info!("blocked by {host}: {marker}");
            return Err(done(NetError::Blocked { host }, 0));
        }
        if status == 304
            && let (Some((mut side, cached)), Some(key), Some(parts)) =
                (stale, &cache_key, &req_parts)
        {
            let now = self.inner.cache.now();
            let res_parts = response_parts(status, &headers);
            if let http_cache_semantics::AfterResponse::NotModified(policy, _) =
                side.policy.after_response(parts, &res_parts, now)
            {
                side.policy = policy;
                side.stored = self.inner.cache.secs(now);
                self.inner.cache.put(key, &side, &cached);
                self.record(
                    req,
                    url,
                    Some(status),
                    0,
                    started,
                    robots_log,
                    "not_modified",
                    "revalidated",
                );
                return Ok(Step::Done(self.response(
                    url,
                    side,
                    cached,
                    &gate,
                    CacheState::Revalidated,
                )));
            }
            return Err(done(NetError::Http { status }, 0));
        }
        if (300..400).contains(&status) {
            let to = headers
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|l| url.join(l).ok());
            return match to {
                Some(to) => {
                    self.record(
                        req,
                        url,
                        Some(status),
                        0,
                        started,
                        robots_log,
                        "redirected",
                        cache_log,
                    );
                    Ok(Step::Redirect(to, status, url.clone()))
                }
                None => Err(done(NetError::Http { status }, 0)),
            };
        }
        let enc = body::encoding(
            headers
                .get(reqwest::header::CONTENT_ENCODING)
                .and_then(|v| v.to_str().ok()),
        )
        .map_err(|e| done(e, 0))?;
        if !(200..300).contains(&status) {
            // Look at the start of the body for a challenge page before calling it a plain HTTP error.
            let raw = read_raw(&mut resp, block::SNIFF as u64, true)
                .await
                .unwrap_or_default();
            let sniff = body::decode(&raw, enc, block::SNIFF as u64, true).unwrap_or_default();
            if let Some(marker) =
                block::body_marker(&sniff).filter(|_| matches!(status, 403 | 429 | 503 | 401 | 407))
            {
                self.inner.blocked.mark(&host, req.role);
                tracing::info!("blocked by {host}: {marker}");
                return Err(done(NetError::Blocked { host }, raw.len() as u64));
            }
            if matches!(status, 401 | 403 | 407) {
                // A declared bot that is refused does not knock again for an hour.
                self.inner.blocked.mark(&host, req.role);
            }
            let after = retry_after(&headers);
            if status == 429 || (status == 503 && after.is_some()) {
                let retry = NetError::RateLimited {
                    host: host.clone(),
                    retry_after: after.unwrap_or(NO_RETRY_AFTER),
                };
                self.record(
                    req,
                    url,
                    Some(status),
                    raw.len() as u64,
                    started,
                    robots_log,
                    retry.outcome(),
                    cache_log,
                );
                return Err(Fail::Retry {
                    after,
                    status,
                    host,
                });
            }
            return Err(done(NetError::Http { status }, raw.len() as u64));
        }
        let content_type = headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let mut cap =
            body::cap_for(req.accept, &content_type).map_err(|r| done(NetError::Refused(r), 0))?;
        if req.max_bytes > 0 {
            cap = cap.min(req.max_bytes);
        }
        let truncate = req.accept == Accept::Robots;
        let raw = read_raw(&mut resp, cap, truncate)
            .await
            .map_err(|e| done(e, 0))?;
        let decoded =
            body::decode(&raw, enc, cap, truncate).map_err(|e| done(e, raw.len() as u64))?;
        if let Some(marker) = block::short_challenge(&decoded) {
            self.inner.blocked.mark(&host, req.role);
            tracing::info!("blocked by {host}: {marker} in a short 200 page");
            return Err(done(NetError::Blocked { host }, raw.len() as u64));
        }
        let side = cache::Sidecar {
            policy: http_cache_semantics::CachePolicy::new_options(
                req_parts.as_ref().unwrap_or(&cache_request_fallback()),
                &response_parts(status, &headers),
                self.inner.cache.now(),
                http_cache_semantics::CacheOptions {
                    shared: false,
                    ..Default::default()
                },
            ),
            status,
            content_type,
            headers: kept(&headers)
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), v.to_owned())))
                .collect(),
            stored: self.inner.cache.secs(self.inner.cache.now()),
        };
        let mut cache_state = CacheState::Bypass;
        if let Some(key) = &cache_key
            && status == 200
            && req_parts.is_some()
            && side.policy.is_storable()
            && cache::vary_ok(&headers)
        {
            self.inner.cache.put(key, &side, &decoded);
            cache_state = CacheState::Miss;
        }
        self.record(
            req,
            url,
            Some(status),
            raw.len() as u64,
            started,
            robots_log,
            "ok",
            cache_log,
        );
        Ok(Step::Done(self.response(
            url,
            side,
            decoded,
            &gate,
            cache_state,
        )))
    }

    #[allow(clippy::too_many_arguments)]
    fn cached_step(
        &self,
        req: &Request,
        url: &Url,
        side: cache::Sidecar,
        body: Vec<u8>,
        gate: &Gate,
        started: Instant,
        state: CacheState,
    ) -> Step {
        self.record(
            req,
            url,
            Some(side.status),
            0,
            started,
            gate.log,
            "ok",
            "fresh",
        );
        Step::Done(self.response(url, side, body, gate, state))
    }

    fn response(
        &self,
        url: &Url,
        side: cache::Sidecar,
        body: Vec<u8>,
        gate: &Gate,
        cache: CacheState,
    ) -> Response {
        let mut headers = HeaderMap::new();
        for (k, v) in &side.headers {
            if let (Ok(k), Ok(v)) = (HeaderName::try_from(k.as_str()), HeaderValue::from_str(v)) {
                headers.append(k, v);
            }
        }
        let mut signals = x_robots_tag(&headers);
        signals.no_ai_input |= gate.signals.no_ai_input;
        signals.no_search |= gate.signals.no_search;
        Response {
            final_url: url.clone(),
            status: side.status,
            content_type: side.content_type,
            headers: SafeHeaders(headers),
            body: Bytes::from(body),
            cache,
            robots: gate.decision,
            signals,
        }
    }

    /// `robots.txt` itself (and its redirect chain) is exempt. An `api_docs` source is the Fetch role's only (the
    /// crawler never calls one, \[A1\]) and obeys a group that names our token (Q15). Everything else obeys
    /// `Net::robots`: the path, `Crawl-delay` in full, and Content Signals (`ai-input=no` refuses a Fetch,
    /// `search=no` refuses a Crawl).
    async fn robots_gate(
        &self,
        req: &Request,
        url: &Url,
        robots_fetch: bool,
    ) -> Result<Gate, NetError> {
        let serial = req.role == Role::Crawl || req.robots_basis == RobotsBasis::ApiDocs;
        let gate = |decision, log, delay, signals| Gate {
            decision,
            log,
            delay,
            serial,
            signals,
        };
        if robots_fetch {
            return Ok(gate(
                RobotsDecision::Exempt,
                "exempt",
                None,
                Signals::default(),
            ));
        }
        let host = url.host_str().unwrap_or_default().to_owned();
        let disallowed = || NetError::Robots {
            host: host.clone(),
            path: url.path().to_owned(),
        };
        if req.robots_basis == RobotsBasis::ApiDocs && req.role == Role::Crawl {
            return Err(disallowed());
        }
        if !self.inner.check_robots {
            return Ok(gate(
                RobotsDecision::Allowed,
                "unchecked",
                None,
                Signals::default(),
            ));
        }
        let robots = self.robots(&url.origin(), req.role).await;
        let mut path = url.path().to_owned();
        if let Some(q) = url.query() {
            path.push('?');
            path.push_str(q);
        }
        if let Some(why) = robots.refusal() {
            // The origin itself was not reached: for `Unresolved`, a connect failure for this attempt (the `https`
            // attempt of an `http` URL falls back to plain http; anything else says "no network"); for a refusal
            // of ours (the lists, our bucket, our slots), that refusal.
            return Err(why.clone());
        }
        if req.robots_basis == RobotsBasis::ApiDocs && !robots.names_us() {
            return Ok(gate(
                RobotsDecision::ApiDocs,
                "api_docs",
                None,
                Signals::default(),
            ));
        }
        if !robots.allows(&path) {
            return Err(disallowed());
        }
        let signals = robots.signals();
        let blocked = match req.role {
            Role::Fetch if signals.no_ai_input => Some("ai-input=no"),
            Role::Crawl if signals.no_search => Some("search=no"),
            _ => None,
        };
        if let Some(signal) = blocked {
            return Err(NetError::Signals(SignalBlock {
                host,
                signal: signal.into(),
            }));
        }
        Ok(gate(
            RobotsDecision::Allowed,
            "allow",
            robots.crawl_delay(),
            signals,
        ))
    }

    /// A client pinned to the checked addresses of `url`'s host, reused for a minute per host, port and role.
    async fn client(&self, url: &Url, role: Role) -> Result<reqwest::Client, Refusal> {
        let host = url.host_str().unwrap_or_default().to_owned();
        let port = url.port_or_known_default().unwrap_or(443);
        let key = (host, port, role);
        {
            let mut map = self.inner.clients.lock().unwrap_or_else(|e| e.into_inner());
            match map.get(&key) {
                Some((c, at)) if at.elapsed() < CLIENT_TTL => return Ok(c.clone()),
                Some(_) => {
                    map.remove(&key);
                }
                None => {}
            }
        }
        let ips = self.resolve(url).await?;
        let client = ssrf::client_for(
            url,
            &ips,
            port,
            &identity::user_agent(role),
            self.inner.test.as_ref(),
        )?;
        self.inner
            .clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, (client.clone(), Instant::now()));
        Ok(client)
    }

    /// The checked addresses of `url`'s host, resolved at most once a minute per host.
    async fn resolve(&self, url: &Url) -> Result<Vec<std::net::IpAddr>, Refusal> {
        let host = url.host_str().unwrap_or_default().to_owned();
        {
            let mut map = self
                .inner
                .resolved
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match map.get(&host) {
                Some((a, at)) if at.elapsed() < CLIENT_TTL => return Ok(a.clone()),
                Some(_) => {
                    map.remove(&host);
                }
                None => {}
            }
        }
        let a = ssrf::resolve_checked(url, self.inner.test.as_ref()).await?;
        self.inner
            .resolved
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(host, (a.clone(), Instant::now()));
        Ok(a)
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        req: &Request,
        url: &Url,
        status: Option<u16>,
        bytes: u64,
        started: Instant,
        robots: &'static str,
        outcome: &'static str,
        cache: &'static str,
    ) {
        let key_param = match &req.source_key {
            Some(SourceKey::Param { name, .. }) => Some(name.as_str()),
            _ => None,
        };
        self.inner.log.push(LogEntry {
            t: log::now_utc(),
            session: req
                .call
                .as_ref()
                .map(|c| hae_protocol::text::visible(&c.session)),
            call: req
                .call
                .as_ref()
                .map(|c| hae_protocol::text::visible(&c.call)),
            role: match req.role {
                Role::Fetch => "fetch",
                Role::Crawl => "crawl",
            },
            source: req.source.as_deref().map(hae_protocol::text::visible),
            method: req.method.to_string(),
            host: hae_protocol::text::visible(url.host_str().unwrap_or_default()),
            path: log::redacted_path(url, key_param),
            status,
            bytes,
            ms: started.elapsed().as_millis() as u64,
            cache,
            robots,
            outcome,
        });
    }
}

/// The request as the cache policy sees it (method GET, the URL, our `Accept` and `Accept-Encoding`).
fn cache_request(url: &Url, accept: &str) -> Option<http::request::Parts> {
    let req = http::Request::builder()
        .method(http::Method::GET)
        .uri(url.as_str())
        .header(http::header::ACCEPT, accept)
        .header(http::header::ACCEPT_ENCODING, ACCEPT_ENCODING)
        .body(())
        .ok()?;
    Some(req.into_parts().0)
}

/// A placeholder request for building a policy when the URL does not parse as an `http::Uri` (never stored).
fn cache_request_fallback() -> http::request::Parts {
    http::Request::new(()).into_parts().0
}

fn response_parts(status: u16, headers: &HeaderMap) -> http::response::Parts {
    let mut res = http::Response::new(());
    *res.status_mut() = http::StatusCode::from_u16(status).unwrap_or(http::StatusCode::OK);
    *res.headers_mut() = headers.clone();
    res.into_parts().0
}

/// The kept response headers (`KEPT`).
fn kept(headers: &HeaderMap) -> HeaderMap {
    let mut out = HeaderMap::new();
    for name in KEPT {
        for v in headers.get_all(*name) {
            out.append(*name, v.clone());
        }
    }
    out
}

/// `base` ±25 %, from the clock's nanoseconds (no randomness source needed for politeness jitter).
fn jitter(base: Duration) -> Duration {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let frac = 0.75 + f64::from(n % 1000) / 2000.0;
    base.mul_f64(frac)
}

/// Read the raw (still encoded) body up to `cap` bytes. Over the cap: `TooLarge`, or cut there when `truncate`.
async fn read_raw(
    resp: &mut reqwest::Response,
    cap: u64,
    truncate: bool,
) -> Result<Vec<u8>, NetError> {
    if resp.content_length().is_some_and(|n| n > cap) && !truncate {
        return Err(NetError::TooLarge);
    }
    let mut out = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if (out.len() + chunk.len()) as u64 > cap {
                    if truncate {
                        out.extend_from_slice(&chunk[..cap as usize - out.len()]);
                        return Ok(out);
                    }
                    return Err(NetError::TooLarge);
                }
                out.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(out),
            Err(e) if e.is_timeout() => return Err(NetError::Timeout),
            Err(_) => {
                return Err(NetError::Io(
                    "the connection broke while reading the body".into(),
                ));
            }
        }
    }
}

/// `Retry-After` as seconds or an HTTP date, capped at 300 s.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let v = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    let d = match v.parse::<u64>() {
        Ok(s) => Duration::from_secs(s),
        Err(_) => httpdate::parse_http_date(v)
            .ok()?
            .duration_since(std::time::SystemTime::now())
            .unwrap_or_default(),
    };
    Some(d.min(Duration::from_secs(300)))
}

/// `X-Robots-Tag`: directives for everyone, or scoped to one of our tokens (`haecceity-fetch: noindex`).
fn x_robots_tag(headers: &HeaderMap) -> Signals {
    let mut s = Signals::default();
    for v in headers.get_all("x-robots-tag") {
        let Ok(v) = v.to_str() else { continue };
        let v = v.to_ascii_lowercase();
        let directives = match v.split_once(':') {
            Some((scope, rest))
                if !scope.contains(',') && !scope.trim().starts_with("unavailable_after") =>
            {
                let scope = scope.trim();
                if scope != identity::FETCH_TOKEN.to_ascii_lowercase()
                    && scope != identity::CRAWL_TOKEN.to_ascii_lowercase()
                {
                    continue;
                }
                rest.to_owned()
            }
            _ => v.clone(),
        };
        for d in directives.split(',').map(str::trim) {
            match d {
                "noindex" => s.noindex = true,
                "none" => s.noindex = true,
                "nosnippet" => s.nosnippet = true,
                "noai" => s.no_ai_input = true,
                _ => {}
            }
        }
    }
    s
}

/// The refusal is about `host` itself (`Private` reads `<host> (<address>)` for a name, the address for a literal).
fn names_origin(r: &Refusal, host: &str) -> bool {
    match r {
        Refusal::Private(s) => {
            s == host || s.strip_prefix(host).is_some_and(|r| r.starts_with(" ("))
        }
        Refusal::Reserved(s) | Refusal::Denied(s) | Refusal::NotAllowed(s) => s == host,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_names_its_origin() {
        let h = "private.fixture.test";
        assert!(names_origin(
            &Refusal::Private(format!("{h} (10.0.0.1)")),
            h
        ));
        assert!(names_origin(
            &Refusal::Private("10.0.0.1".into()),
            "10.0.0.1"
        ));
        assert!(names_origin(&Refusal::Denied(h.into()), h));
        assert!(!names_origin(&Refusal::Private("10.0.0.1".into()), h));
        assert!(!names_origin(
            &Refusal::Private(format!("{h}x (10.0.0.1)")),
            h
        ));
        assert!(!names_origin(&Refusal::Unresolved(h.into()), h));
    }

    #[test]
    fn x_robots_tag_scopes() {
        let mut h = HeaderMap::new();
        h.append("x-robots-tag", "noindex, nofollow".parse().unwrap());
        h.append("x-robots-tag", "googlebot: nosnippet".parse().unwrap());
        h.append("x-robots-tag", "Haecceity-Fetch: noai".parse().unwrap());
        let s = x_robots_tag(&h);
        assert!(s.noindex && !s.nosnippet && s.no_ai_input);
    }

    #[test]
    fn retry_after_forms() {
        let mut h = HeaderMap::new();
        h.insert("retry-after", "7".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(7)));
        h.insert("retry-after", "99999".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(300)));
    }
}
