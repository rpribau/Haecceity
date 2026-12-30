//! What the GitHub and Gitea adapters share (0.3.1 GT2, docs/design/V0.3.1.md §3.5), moved out of
//! `github.rs` rather than copied: the answer cache (`Entry`, `<data_dir>/forge-cache/<host>/`), the
//! token of a request (a PAT, else the stored sign-in, refreshed when about to expire), the per-host
//! gate (one request in flight per host), the 403/429 and `Retry-After` handling, and the helpers
//! `closing_refs`, `references`, `format_time` and an RFC 3339 `parse_time` that honours offsets.
//!
//! The two forges differ in their headers and in what a 403 means; `Flavour` says which one a
//! [`Rest`] speaks for. Every request goes through GT0's pinned client (`host::client`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::auth::{self, StoredToken};
use crate::host::HostRule;
use crate::{
    BODY_HEAD_MAX, BODY_MAX, CACHE_DIR, CreatedItem, ForgeError, ItemState, REFERENCES_MAX,
    RateLimit, Reference, RepoSlug, WorkItem,
};

/// A 403/429 without a usable reset time blocks the host this long (seconds;
/// GitHub: "wait at least one minute").
pub const BACKOFF_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavour {
    GitHub,
    Gitea,
}

/// One cached answer. `url` is the request's URL, or a cache name of the adapter's own (Gitea's
/// key list of one login, every page in one entry).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub url: String,
    pub etag: Option<String>,
    /// The `Link` header's `rel="next"` (GitHub's cursor; Gitea's is never used, C10).
    pub next: Option<String>,
    pub fetched_at: u64,
    pub body: Value,
}

/// Where tokens come from and where answers are cached.
#[derive(Debug, Clone, Default)]
pub(crate) struct Store {
    pub data_dir: Option<PathBuf>,
    /// The OAuth host (refresh); `https://<host>`.
    pub oauth: String,
    pub client_id: Option<String>,
}

#[derive(Debug, Default)]
struct Limits {
    seen: RateLimit,
    /// No request before this (Unix seconds).
    blocked_until: Option<u64>,
}

/// One gate per host, shared by every adapter of the process: one request in flight per host.
fn gate(host: &str) -> Arc<tokio::sync::Mutex<()>> {
    static GATES: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    GATES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(host.to_ascii_lowercase())
        .or_default()
        .clone()
}

/// The REST half of one adapter for one host.
pub(crate) struct Rest {
    pub host: String,
    /// The host rule of the API URL's host (GT0).
    pub rule: HostRule,
    /// A personal access token (`forge.<host>.token_env`); wins over a stored sign-in.
    pub pat: Option<String>,
    pub store: Store,
    flavour: Flavour,
    limits: Mutex<Limits>,
    gate: Arc<tokio::sync::Mutex<()>>,
}

impl Rest {
    pub fn new(host: &str, rule: HostRule, flavour: Flavour) -> Self {
        Self {
            host: host.to_owned(),
            rule,
            pat: None,
            store: Store {
                oauth: auth::oauth_base(host),
                ..Store::default()
            },
            flavour,
            limits: Mutex::default(),
            gate: gate(host),
        }
    }

    /// The cache file of `key` (a URL or an adapter's cache name).
    pub fn cache_path(&self, key: &str) -> Option<PathBuf> {
        let dir = self.store.data_dir.as_ref()?;
        let hash = Sha256::digest(key.as_bytes());
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        Some(
            dir.join(CACHE_DIR)
                .join(self.host.to_ascii_lowercase())
                .join(format!("{hex}.json")),
        )
    }

    pub fn cached(&self, key: &str) -> Option<Entry> {
        let path = self.cache_path(key)?;
        if !auth::private_file(&path) {
            return None;
        }
        let entry: Entry = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (entry.url == key).then_some(entry)
    }

    pub fn keep(&self, entry: &Entry) {
        let Some(path) = self.cache_path(&entry.url) else {
            return;
        };
        if let Some(dir) = &self.store.data_dir {
            crate::host::mark_cache(dir, &self.host, &self.rule);
        }
        if let Ok(bytes) = serde_json::to_vec(entry)
            && let Err(e) = auth::write_private(&path, &bytes)
        {
            tracing::warn!(error = %e, "forge cache not written");
        }
        if let Some(dir) = path.parent() {
            prune(dir);
        }
    }

    /// The token to send: the PAT, else the stored sign-in (refreshed when about to expire).
    /// `Ok(None)` without either; `NeedsLogin` for a refused or expired one.
    async fn token(&self) -> Result<Option<(String, Option<StoredToken>)>, ForgeError> {
        if let Some(pat) = &self.pat {
            return Ok(Some((pat.clone(), None)));
        }
        let Some(dir) = &self.store.data_dir else {
            return Ok(None);
        };
        // GitHub's OAuth host may differ from its API host; a Gitea's is the same host, under
        // the same rule (its opt-in and its root, audit finding 10). The refresh runs under the
        // sign-in's file lock, so two processes never spend one refresh token (GT3, [A13]).
        let oauth = match self.flavour {
            Flavour::GitHub => crate::host::github_rule_of(&self.store.oauth),
            Flavour::Gitea => self.rule.clone(),
        };
        let token = auth::fresh(
            dir,
            &self.host,
            &self.store.oauth,
            self.store.client_id.as_deref(),
            &oauth,
        )
        .await?;
        Ok(token.map(|t| (t.access_token.clone(), Some(t))))
    }

    /// The token a request would carry now, refreshed (and rotated in its file) when about to
    /// expire: for git's credential prompt (the team clone), which sends no API request.
    pub async fn current_token(&self) -> Result<Option<String>, ForgeError> {
        let _one = self.gate.lock().await;
        Ok(self.token().await?.map(|(token, _)| token))
    }

    fn note_limits(&self, headers: &reqwest::header::HeaderMap) {
        let mut limits = self.limits.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(left) = number(headers, "x-ratelimit-remaining") {
            limits.seen.remaining = Some(u32::try_from(left).unwrap_or(u32::MAX));
        }
        if let Some(reset) = number(headers, "x-ratelimit-reset") {
            limits.seen.reset_at = Some(reset);
        }
    }

    pub fn limits(&self) -> RateLimit {
        self.limits.lock().unwrap_or_else(|e| e.into_inner()).seen
    }

    /// The time a 403/429 blocks the host until, or `None` for a plain 403.
    /// `said_limit`: the answer's message names a rate limit (GitHub's secondary limits may
    /// come as a 403 with no header).
    fn throttled(
        &self,
        status: u16,
        headers: &reqwest::header::HeaderMap,
        said_limit: bool,
    ) -> Option<u64> {
        let now = auth::now();
        let exhausted = number(headers, "x-ratelimit-remaining") == Some(0);
        let until = if let Some(secs) = number(headers, "retry-after") {
            now + secs
        } else if exhausted {
            number(headers, "x-ratelimit-reset")
                .filter(|r| *r > now)
                .unwrap_or(now + BACKOFF_SECS)
        } else if status == 429 || said_limit {
            now + BACKOFF_SECS
        } else {
            return None;
        };
        self.limits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .blocked_until = Some(until);
        Some(until)
    }

    fn blocked(&self) -> Option<u64> {
        let until = self
            .limits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .blocked_until?;
        (until > auth::now()).then_some(until)
    }

    /// Sends one request through the host's gate; maps every status but 2xx and 304.
    pub async fn send(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
        etag: Option<&str>,
        anonymous_ok: bool,
    ) -> Result<reqwest::Response, ForgeError> {
        self.exchange(method, url, body, etag, anonymous_ok, false)
            .await
    }

    /// [`Rest::send`]; with `creates`, a failure after which the forge may have done the work is
    /// [`ForgeError::Unconfirmed`] (a request that never reached it is not).
    async fn exchange(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
        etag: Option<&str>,
        anonymous_ok: bool,
        creates: bool,
    ) -> Result<reqwest::Response, ForgeError> {
        let parsed = crate::host::check_url(url, &self.rule)?;
        if let Some(until) = self.blocked() {
            return Err(ForgeError::RateLimited(until));
        }
        let _one = self.gate.lock().await;
        let token = self.token().await?;
        if token.is_none() && !anonymous_ok {
            return Err(ForgeError::NeedsLogin);
        }
        let mut request = crate::host::client(&parsed, &self.rule)
            .await?
            .request(method, parsed);
        request = match self.flavour {
            Flavour::GitHub => request
                .header("accept", crate::github::ACCEPT)
                .header("x-github-api-version", crate::github::API_VERSION),
            Flavour::Gitea => request.header("accept", "application/json"),
        };
        if let Some((secret, _)) = &token {
            request = request.bearer_auth(secret);
        }
        // Gitea's JSON API honours no `If-None-Match` (C7): never sent there.
        if let Some(tag) = etag.filter(|_| self.flavour == Flavour::GitHub) {
            request = request.header("if-none-match", tag);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|e| {
            if !creates || e.is_connect() {
                return auth::transport(e);
            }
            ForgeError::Unconfirmed(match e.is_timeout() {
                true => crate::NO_ANSWER.to_owned(),
                false => "the connection to the forge ended before its answer".to_owned(),
            })
        })?;
        self.note_limits(response.headers());
        let status = response.status().as_u16();
        let safe = hae_protocol::text::safe_url(url);
        let secret = token.as_ref().map_or("", |(s, _)| s.as_str());
        match status {
            200..=299 | 304 => Ok(response),
            300..=399 => Err(ForgeError::Failed(format!(
                "{safe} answered a redirect; redirects are not followed"
            ))),
            401 => {
                if let (Some(dir), Some((_, Some(stored)))) = (&self.store.data_dir, &token) {
                    auth::mark_refused(dir, stored).await;
                }
                Err(ForgeError::NeedsLogin)
            }
            403 | 429 => {
                let headers = response.headers().clone();
                let text = String::from_utf8_lossy(&auth::capped(response, auth::BODY_MAX).await?)
                    .into_owned();
                let said = self.flavour == Flavour::GitHub
                    && text.to_ascii_lowercase().contains("rate limit");
                if let Some(until) = self.throttled(status, &headers, said) {
                    return Err(ForgeError::RateLimited(until));
                }
                match self.flavour {
                    Flavour::GitHub => Err(ForgeError::Forbidden),
                    Flavour::Gitea => Err(gitea_forbidden(&message_of(&text), secret)),
                }
            }
            404 | 410 => Err(ForgeError::NotFound),
            // A proxy's 502 or 504 says nothing of what the forge behind it did.
            408 | 500..=599 if creates => Err(ForgeError::Unconfirmed(format!(
                "the forge answered HTTP {status}"
            ))),
            other => {
                let text = String::from_utf8_lossy(&auth::capped(response, auth::BODY_MAX).await?)
                    .into_owned();
                Err(ForgeError::Failed(format!(
                    "{safe}: HTTP {other} {}",
                    auth::forge_words(&message_of(&text), &[secret])
                )))
            }
        }
    }

    /// A GET, conditional where the forge supports it. A cached answer younger than `ttl` is
    /// used without a request; a cached one is also the answer when the host is offline or
    /// blocked.
    pub async fn get(&self, url: &str, ttl: u64, anonymous_ok: bool) -> Result<Entry, ForgeError> {
        let cached = self.cached(url);
        let now = auth::now();
        if let Some(entry) = &cached
            && ttl > 0
            && entry.fetched_at + ttl > now
        {
            return Ok(entry.clone());
        }
        let etag = cached.as_ref().and_then(|e| e.etag.clone());
        let response = match self
            .send(
                reqwest::Method::GET,
                url,
                None,
                etag.as_deref(),
                anonymous_ok,
            )
            .await
        {
            Ok(response) => response,
            Err(ForgeError::Offline | ForgeError::RateLimited(_)) if cached.is_some() => {
                return Ok(cached.expect("checked"));
            }
            Err(e) => return Err(e),
        };
        if response.status().as_u16() == 304 {
            let mut entry = cached.ok_or_else(|| {
                ForgeError::Failed("the forge answered 304 to an unconditional request".into())
            })?;
            entry.fetched_at = now;
            self.keep(&entry);
            return Ok(entry);
        }
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let etag = header("etag");
        let next = header("link").and_then(|l| next_link(&l));
        let body: Value = serde_json::from_slice(&auth::capped(response, PAGE_MAX).await?)
            .map_err(|_| {
                ForgeError::Failed(format!(
                    "{} answered without JSON",
                    hae_protocol::text::safe_url(url)
                ))
            })?;
        let entry = Entry {
            url: url.to_owned(),
            etag,
            next,
            fetched_at: now,
            body,
        };
        self.keep(&entry);
        Ok(entry)
    }

    /// One JSON answer of `url`, read up to `max` bytes and cached nowhere: the caller keeps what
    /// it needs (a key page; T58-012).
    pub async fn uncached(&self, url: &str, max: usize) -> Result<Value, ForgeError> {
        let response = self
            .send(reqwest::Method::GET, url, None, None, false)
            .await?;
        serde_json::from_slice(&auth::capped(response, max).await?).map_err(|_| {
            ForgeError::Failed(format!(
                "{} answered without JSON",
                hae_protocol::text::safe_url(url)
            ))
        })
    }

    pub async fn write(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Value,
    ) -> Result<(), ForgeError> {
        self.send(method, url, Some(&body), None, false)
            .await
            .map(drop)
    }

    /// `POST …/issues` (GitHub and Gitea take and answer the same shape): one request, never
    /// repeated. The answer is hostile: its number, and its page when that is on this host.
    pub async fn create_issue(
        &self,
        url: &str,
        title: &str,
        body: &str,
    ) -> Result<CreatedItem, ForgeError> {
        let sent = serde_json::json!({"title": title, "body": body});
        let response = self
            .exchange(reqwest::Method::POST, url, Some(&sent), None, false, true)
            .await?;
        let answer = auth::capped(response, PAGE_MAX).await.unwrap_or_default();
        let v: Value = serde_json::from_slice(&answer).unwrap_or_default();
        let number = v["number"].as_u64().filter(|n| *n > 0).ok_or_else(|| {
            ForgeError::Unconfirmed("the forge's answer names no issue".to_owned())
        })?;
        let url = v["html_url"].as_str().and_then(|u| own_page(&self.host, u));
        Ok(CreatedItem {
            number,
            url: url.unwrap_or_default(),
        })
    }

    /// `/repos/<owner>/<name>` of a repository on this adapter's host; a slug on any other
    /// host is refused, so no read or write meant for one forge reaches another (T48-011). A
    /// repository key never carries a port (\[A11\]): the slug's host may be the forge host
    /// without its `:port`.
    pub fn repo_path(&self, slug: &RepoSlug) -> Result<String, ForgeError> {
        let bare = match self.host.rsplit_once(':') {
            Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
                name
            }
            _ => self.host.as_str(),
        };
        if !(slug.host.eq_ignore_ascii_case(&self.host) || slug.host.eq_ignore_ascii_case(bare)) {
            return Err(ForgeError::Failed(format!(
                "{} is on {}, not {}",
                auth::shown(&format!("{}/{}", slug.owner, slug.name)),
                auth::shown(&slug.host),
                self.host
            )));
        }
        Ok(format!("/repos/{}/{}", seg(&slug.owner), seg(&slug.name)))
    }
}

/// Keeps `dir`'s cached answers within [`CACHE_MAX_AGE`] and [`CACHE_MAX_BYTES`], the oldest
/// first; run on every write, since `since` pages are cached under a new URL each sync (T58-012).
fn prune(dir: &std::path::Path) {
    const CACHE_MAX_AGE: u64 = 30 * 86_400;
    const CACHE_MAX_BYTES: u64 = 32 << 20;
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(u64, u64, PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let meta = std::fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || path.extension().is_none_or(|x| x != "json") {
                return None;
            }
            let modified = meta
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs();
            Some((modified, meta.len(), path))
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let now = auth::now();
    let mut total = 0u64;
    for (modified, len, path) in files {
        total += len;
        if now.saturating_sub(modified) > CACHE_MAX_AGE || total > CACHE_MAX_BYTES {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `url` when it is a page on `host` itself (HTTPS, the same port), without what a URL hides.
fn own_page(host: &str, url: &str) -> Option<String> {
    let want = url::Url::parse(&format!("https://{host}/")).ok()?;
    let got = url::Url::parse(url).ok()?;
    let page = hae_protocol::text::safe_url(got.as_str());
    (got.origin() == want.origin() && page.len() <= BODY_HEAD_MAX).then_some(page)
}

fn number(headers: &reqwest::header::HeaderMap, name: &str) -> Option<u64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
}

/// The most of a success answer read: a page of fifty items is far below it (T58-002).
const PAGE_MAX: usize = 8 << 20;

/// The `message` of a JSON error answer (empty when there is none).
fn message_of(text: &str) -> String {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v["message"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A Gitea 403 (research §7.2): a missing scope is not "you may not", a sign-in wall is a
/// sign-in, an account state is said; anything else (another person's role) is `Forbidden`.
/// `secret` is the token the request carried: no forge words that may hold it are shown (T58-009).
fn gitea_forbidden(message: &str, secret: &str) -> ForgeError {
    if let Some((_, rest)) = message.split_once("required scope(s), required=[") {
        let scope = rest.split(']').next().unwrap_or_default();
        return ForgeError::Failed(match auth::clean_words(scope, &[secret]) {
            Some(scope) => format!("the token lacks scope {scope}; sign in again"),
            None => "the token lacks a scope; sign in again".to_owned(),
        });
    }
    if message.contains("Only signed in user is allowed") {
        return ForgeError::NeedsLogin;
    }
    let lower = message.to_ascii_lowercase();
    if [
        "not activated",
        "prohibited from signing in",
        "change your password",
    ]
    .iter()
    .any(|m| lower.contains(m))
    {
        return ForgeError::Failed(auth::forge_words(message, &[secret]));
    }
    ForgeError::Forbidden
}

/// One path segment, percent-encoded.
pub(crate) fn seg(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

/// The `rel="next"` URL of a `Link` header.
pub(crate) fn next_link(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (target, params) = part.split_once(';')?;
        params
            .split(';')
            .any(|p| p.trim() == "rel=\"next\"")
            .then(|| {
                target
                    .trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_owned()
            })
    })
}

pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// RFC 3339 (`…Z` or `…±hh:mm`, an optional fraction) → Unix seconds (Gitea serialises times in
/// the server's zone, C8). `None` for anything else or a time before 1970.
pub fn parse_time(text: &str) -> Option<u64> {
    let b = text.as_bytes();
    let digits = |s: Option<&str>| -> Option<i64> {
        let s = s?;
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    let num = |r: std::ops::Range<usize>| digits(text.get(r));
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let mut rest = text.get(19..)?;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &frac[digits..];
    }
    let offset = match rest.as_bytes() {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let (oh, om) = (digits(rest.get(1..3))?, digits(rest.get(4..6))?);
            if oh > 23 || om > 59 {
                return None;
            }
            let secs = oh * 3_600 + om * 60;
            if *sign == b'+' { secs } else { -secs }
        }
        _ => return None,
    };
    let secs = days_from_civil(y, m, d) * 86_400 + hh * 3_600 + mm * 60 + ss - offset;
    u64::try_from(secs).ok()
}

/// Unix seconds → `YYYY-MM-DDTHH:MM:SSZ` (GitHub's and Gitea's `since`).
pub fn format_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // civil_from_days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

/// The issues a pull request's text closes in its own repository (GitHub's and Gitea's
/// default closing keywords: close(s/d), fix(es/ed), resolve(s/d) before `#N` or
/// `owner/repo#N`).
pub fn closing_refs(text: &str, slug: &RepoSlug) -> Vec<u64> {
    references(text, slug)
        .into_iter()
        .filter(|r| r.closes && r.repository.eq_ignore_ascii_case(&slug.key()))
        .map(|r| r.number)
        .collect()
}

/// The issues and pull requests `text` names, in order, each once (T97-002): `#N` of its own
/// repository, `owner/name#N` of another one on the same host (`!N`, Gitea's pull requests, as
/// well), and a page's address on that host. `closes`: a closing keyword stands right before.
/// Code (a fenced block, `between backticks`) names nothing, as on the forge.
pub fn references(text: &str, slug: &RepoSlug) -> Vec<Reference> {
    const KEYWORDS: &[&str] = &[
        "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
    ];
    let mut out: Vec<Reference> = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut before = "";
        for word in line.split('`').step_by(2).flat_map(str::split_whitespace) {
            let keyword = before.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            let closes = KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(keyword));
            for (repository, number) in named(word, slug) {
                match (out.iter_mut())
                    .find(|r| r.number == number && r.repository.eq_ignore_ascii_case(&repository))
                {
                    Some(r) => r.closes |= closes,
                    None => out.push(Reference {
                        repository,
                        number,
                        closes,
                    }),
                }
            }
            before = word;
        }
    }
    out
}

/// The `(repository key, number)`s one word names.
fn named(word: &str, slug: &RepoSlug) -> Vec<(String, u64)> {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let key = |owner: &str, name: &str| format!("repo:{}/{owner}/{name}", slug.host);
    let number = |s: &str| -> Option<u64> {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let ends = !s[end..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        (ends && (1..=9).contains(&end)).then(|| s[..end].parse().ok())?
    };
    if let Some(at) = word.find("https://").or_else(|| word.find("http://")) {
        // `<scheme>://<host>[:<port>]/<owner>/<name>/(issues|pull|pulls)/<n>`
        let path: Vec<&str> = word[at..].splitn(8, '/').collect();
        let [
            "http:" | "https:",
            "",
            host,
            owner,
            name,
            "issues" | "pull" | "pulls",
            n,
            ..,
        ] = path[..]
        else {
            return Vec::new();
        };
        let ours = crate::host::serves(host, &slug.host) || crate::host::serves(&slug.host, host);
        let plain = |s: &str| !s.is_empty() && s.chars().all(part);
        return (number(n).filter(|_| ours && plain(owner) && plain(name)))
            .map(|n| (key(owner, name), n))
            .into_iter()
            .collect();
    }
    let mut out = Vec::new();
    for (at, _) in word.match_indices(['#', '!']) {
        let Some(n) = number(&word[at + 1..]) else {
            continue;
        };
        let start = (word[..at].char_indices().rev())
            .take_while(|(_, c)| part(*c) || *c == '/')
            .last()
            .map_or(at, |(i, _)| i);
        match word[start..at].split_once('/') {
            Some((owner, name)) if !owner.is_empty() && !name.is_empty() && !name.contains('/') => {
                out.push((key(owner, name), n));
            }
            // `&#39;` is a character, not a card.
            None if start == at && !word[..at].ends_with('&') => {
                out.push((key(&slug.owner, &slug.name), n));
            }
            _ => {}
        }
    }
    out
}

fn names(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().or_else(|| v[key].as_str()).map(str::to_owned))
        .collect()
}

/// The cards the title and the whole body of a list's entry name, its own left out.
pub(crate) fn item_references(v: &Value, slug: &RepoSlug) -> Vec<Reference> {
    let of = |k: &str| v[k].as_str().unwrap_or("").to_owned();
    let mut out = references(&format!("{}\n{}", of("title"), of("body")), slug);
    let own = (slug.key(), v["number"].as_u64());
    out.retain(|r| !(r.repository.eq_ignore_ascii_case(&own.0) && Some(r.number) == own.1));
    out.truncate(REFERENCES_MAX);
    out
}

/// One entry of an issues list (no pull-request details yet); times read with `parse`. An
/// entry without `number` or `title` (Gitea's `{}`) is `None`.
pub(crate) fn work_item(v: &Value, parse: fn(&str) -> Option<u64>) -> Option<WorkItem> {
    let whole = v["body"].as_str().unwrap_or("");
    let mut body: String = whole.chars().take(BODY_MAX).collect();
    if body.len() < whole.len() {
        let url = v["html_url"].as_str().unwrap_or("");
        body.push_str(&format!(
            "… (cut at {BODY_MAX} characters; the rest is on the forge: {})",
            url.chars().take(BODY_HEAD_MAX).collect::<String>()
        ));
    }
    let pull = &v["pull_request"];
    Some(WorkItem {
        number: v["number"].as_u64()?,
        title: v["title"].as_str()?.to_owned(),
        body_head: body,
        state: if v["state"] == "closed" {
            ItemState::Closed
        } else {
            ItemState::Open
        },
        labels: names(&v["labels"], "name"),
        assignees: names(&v["assignees"], "login"),
        milestone: v["milestone"]["title"].as_str().map(str::to_owned),
        updated_at: v["updated_at"].as_str().and_then(parse).unwrap_or(0),
        url: v["html_url"].as_str().unwrap_or("").to_owned(),
        is_pull: pull.is_object(),
        linked_issues: Vec::new(),
        references: Vec::new(),
        head_branch: None,
        // Gitea's list says `merged`; GitHub's only `merged_at`.
        merged: pull["merged"]
            .as_bool()
            .unwrap_or_else(|| pull["merged_at"].is_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_with_offsets() {
        let utc = parse_time("2026-12-12T09:00:00Z").unwrap();
        assert_eq!(utc, 1_797_066_000);
        assert_eq!(parse_time("2026-12-12T10:00:00+01:00"), Some(utc));
        assert_eq!(parse_time("2026-12-12T04:30:00-04:30"), Some(utc));
        assert_eq!(parse_time("2026-12-12T09:00:00.123456Z"), Some(utc));
        assert_eq!(parse_time("2026-12-12t09:00:00z"), Some(utc));
        for t in [0, 951_782_400, 1_765_530_000, 1_798_761_599] {
            assert_eq!(parse_time(&format_time(t)), Some(t), "{t}");
        }
        for bad in [
            "yesterday",
            "2026-12-12T09:00:00",
            "2026-12-12T09:00:00+0100",
            "2026-12-12T09:00:00+01:00x",
            "2026-13-12T09:00:00Z",
            "2026-12-12T09:00:00.Z",
            "1969-12-31T23:59:59Z",
            "2026-12-12T09:00:00+1:000",
        ] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn t97_002_the_cards_a_text_names() {
        let slug = RepoSlug::parse("git.home.arpa/hae-lab/inventory").unwrap();
        let of = |text: &str| -> Vec<String> {
            references(text, &slug)
                .into_iter()
                .map(|r| {
                    let id = r.repository.trim_start_matches("repo:git.home.arpa/");
                    format!("{}{id}#{}", if r.closes { "closes " } else { "" }, r.number)
                })
                .collect()
        };
        assert_eq!(
            of(
                "Bodies are the contract shapes (hae-lab/contracts#1). Used by hae-lab/orders#2 and\n\
                hae-lab/storefront#1. Builds on #1."
            ),
            [
                "hae-lab/contracts#1",
                "hae-lab/orders#2",
                "hae-lab/storefront#1",
                "hae-lab/inventory#1"
            ]
        );
        assert_eq!(
            of("Closes #4, fixes hae-lab/contracts#2; see #4 and hae-lab/web!7."),
            [
                "closes hae-lab/inventory#4",
                "closes hae-lab/contracts#2",
                "hae-lab/web#7"
            ]
        );
        assert_eq!(
            of(
                "https://git.home.arpa:3000/hae-lab/orders/pulls/8#issuecomment-3 and \
                https://github.com/hae-lab/orders/issues/9"
            ),
            ["hae-lab/orders#8"],
            "an address on this host only"
        );
        for none in [
            "```\n#1\n```",
            "the `#1` priority",
            "it&#39;s",
            "colour #123abc",
            "a/b/c#1",
            "contracts#1",
            "wow!1",
            "#",
            "#12345678901",
        ] {
            assert_eq!(of(none), Vec::<String>::new(), "{none}");
        }
    }

    #[test]
    fn gitea_403s() {
        let token = "gta_PLANTEDSECRET0123456789";
        let scope = gitea_forbidden(
            "token does not have at least one of required scope(s), required=[read:issue], token scope=read:user",
            token,
        );
        assert!(
            matches!(&scope, ForgeError::Failed(t) if t == "the token lacks scope read:issue; sign in again"),
            "{scope:?}"
        );
        assert!(matches!(
            gitea_forbidden("Only signed in user is allowed to call APIs.", token),
            ForgeError::NeedsLogin
        ));
        assert!(matches!(
            gitea_forbidden("This account is not activated.", token),
            ForgeError::Failed(t) if t.contains("not activated")
        ));
        assert!(matches!(
            gitea_forbidden("Only admins can query all permissions", token),
            ForgeError::Forbidden
        ));
        assert!(matches!(gitea_forbidden("", token), ForgeError::Forbidden));
        // T58-009: a scope or account text that holds the token is not shown.
        let echo = "not activated: gta_PLANTEDSECRET0123456789";
        assert!(
            matches!(gitea_forbidden(echo, token), ForgeError::Failed(t) if !t.contains("PLANTED")),
        );
    }

    #[test]
    fn a_slug_on_the_forge_host_without_its_port() {
        let rest =
            |host: &str| Rest::new(host, crate::host::rule(host, None).unwrap(), Flavour::Gitea);
        let slug = |id: &str| RepoSlug::parse(id).unwrap();
        let with_port = rest("localhost:3000");
        assert!(with_port.repo_path(&slug("localhost/alice/r")).is_ok());
        assert!(with_port.repo_path(&slug("LOCALHOST:3000/alice/r")).is_ok());
        assert!(
            with_port
                .repo_path(&slug("localhost:3001/alice/r"))
                .is_err()
        );
        assert!(with_port.repo_path(&slug("otherhost/alice/r")).is_err());
        let plain = rest("git.home.arpa");
        assert!(plain.repo_path(&slug("git.home.arpa:3000/a/r")).is_err());
        assert!(plain.repo_path(&slug("git.home/a/r")).is_err());
    }
}
