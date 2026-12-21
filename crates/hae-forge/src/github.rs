//! The GitHub adapter (docs/design/KNOWLEDGE-CORE-2.md §9.2, first in 0.3.0), REST v3:
//! `GET /user`, `GET /users/{login}/ssh_signing_keys`, `GET /repos/{o}/{r}`,
//! `GET /repos/{o}/{r}/collaborators/{u}/permission` reading `role_name`,
//! `GET /orgs/{org}/teams/{slug}/memberships/{login}`, `GET /repos/{o}/{r}/issues?state=all&since=`
//! with `pull_request` marking PRs, `GET /repos/{o}/{r}/pulls/{n}`, `PATCH …/issues/{n}`,
//! `POST …/issues/{n}/comments` (verified against GitHub's REST pages on 2026-12-18; the URLs
//! are in docs/design/notes/TK3.md); TKL: `GET /orgs/{org}/repos`, `GET /users/{u}/repos`
//! (verified 2026-12-19, docs/design/notes/TKL.md).
//!
//! Every GET is conditional (`If-None-Match` from the cache at
//! `<data_dir>/forge-cache/<host>/<sha256 of URL>.json`, 0600; a 304 is not charged), `whoami`
//! is reused for an hour and `role`/`public_keys` for a day without asking; one request in
//! flight per host; 403/429 with `Retry-After`, `x-ratelimit-remaining: 0` or a reset time
//! block the host until then (answered from the cache meanwhile, never retried in a loop); no
//! redirect is followed; every URL passes [`check_url`]; a `Failed` text never holds a token or
//! a URL's credentials or query.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::auth::{self, StoredToken};
use crate::{
    Account, BODY_HEAD_MAX, CACHE_DIR, Forge, ForgeError, ForgeKind, ForgeRole, ItemState, Page,
    ROLE_TTL, RateLimit, RepoInfo, RepoSlug, WHOAMI_TTL, WorkItem,
};

/// The media type GitHub recommends.
pub const ACCEPT: &str = "application/vnd.github+json";
/// The REST API version the adapter was written against (the one GitHub's pages show,
/// 2026-12-18).
pub const API_VERSION: &str = "2026-03-10";
/// Issues per page (GitHub's maximum).
pub const PER_PAGE: u32 = 100;
/// Without `Retry-After` or a reset time, a refusal blocks the host this long (seconds;
/// GitHub: "wait at least one minute").
pub const BACKOFF_SECS: u64 = 60;
/// An access token this close to its expiry is refreshed first (seconds).
const EARLY: u64 = 60;

/// Haecceity's own OAuth app on github.com (device flow, expiring user tokens, no client secret;
/// registered 2026-12-19). Public: a client id is not a secret.
pub const GITHUB_COM_CLIENT_ID: &str = "Ov23liHO9E8RhUSHtl8X";

/// The OAuth app to sign in to `host` with: the user config's `forge.<host>.client_id` (project
/// layers never reach `forge`), else Haecceity's app for `github.com` exactly; no default for any
/// other host (a GitHub Enterprise Server registers its own app).
pub fn client_id(host: &str, config: Option<&hae_config::ForgeConfig>) -> Option<String> {
    config.and_then(|c| c.client_id.clone()).or_else(|| {
        host.eq_ignore_ascii_case("github.com")
            .then(|| GITHUB_COM_CLIENT_ID.to_owned())
    })
}

/// `api.github.com` for `github.com`; `https://<host>/api/v3` for GitHub Enterprise Server.
pub fn api_base(host: &str) -> String {
    if host.eq_ignore_ascii_case("github.com") {
        "https://api.github.com".to_owned()
    } else {
        format!("https://{host}/api/v3")
    }
}

/// HTTPS to a public name or address (`hae_net::ssrf::check_url`, T13), or plain HTTP to
/// this machine only (the fake forge in tests). Nothing else is ever sent a request.
pub fn check_url(url: &str) -> Result<url::Url, ForgeError> {
    let parsed = url::Url::parse(url)
        .map_err(|_| ForgeError::Failed(format!("not a URL: {}", auth::shown(url))))?;
    let loopback = || match parsed.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(d)) => d == "localhost",
        None => false,
    };
    let ok = match parsed.scheme() {
        "http" => loopback() && parsed.username().is_empty() && parsed.password().is_none(),
        "https" => hae_net::ssrf::check_url(&parsed, &hae_net::Lists::default()).is_ok(),
        _ => false,
    };
    if ok {
        Ok(parsed)
    } else {
        Err(ForgeError::Failed(format!(
            "{} is not a forge address Haecceity sends requests to (HTTPS to a public host only)",
            hae_protocol::text::safe_url(url)
        )))
    }
}

/// One cached answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    url: String,
    etag: Option<String>,
    /// The `Link` header's `rel="next"`.
    next: Option<String>,
    fetched_at: u64,
    body: Value,
}

/// Where tokens come from and where answers are cached.
#[derive(Debug, Clone, Default)]
struct Store {
    data_dir: Option<PathBuf>,
    /// The OAuth host (refresh); `https://<host>`.
    oauth: String,
    client_id: Option<String>,
}

#[derive(Debug, Default)]
struct Limits {
    seen: RateLimit,
    /// No request before this (Unix seconds).
    blocked_until: Option<u64>,
}

/// A GitHub adapter for one host.
pub struct GitHub {
    host: String,
    /// The API root (tests: the fake forge's loopback URL).
    pub api: String,
    /// A personal access token (`forge.<host>.token_env`); wins over a stored sign-in.
    pat: Option<String>,
    store: Store,
    limits: Mutex<Limits>,
    gate: Arc<tokio::sync::Mutex<()>>,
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

impl GitHub {
    pub fn new(host: &str, api: Option<String>) -> Self {
        Self {
            host: host.to_owned(),
            api: api
                .unwrap_or_else(|| api_base(host))
                .trim_end_matches('/')
                .to_owned(),
            pat: None,
            store: Store {
                oauth: auth::oauth_base(host),
                ..Store::default()
            },
            limits: Mutex::default(),
            gate: gate(host),
        }
    }

    /// Use this personal access token (never stored, never shown).
    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.pat = token;
        self
    }

    /// Read (and refresh) the stored sign-in under `data_dir` and cache answers there. `oauth`
    /// is the OAuth host (`None`: `https://<host>`); `client_id` the app's, for refresh.
    pub fn with_store(
        mut self,
        data_dir: Option<&Path>,
        oauth: Option<String>,
        client_id: Option<String>,
    ) -> Self {
        self.store = Store {
            data_dir: data_dir.map(Path::to_path_buf),
            oauth: oauth.unwrap_or_else(|| auth::oauth_base(&self.host)),
            client_id,
        };
        self
    }

    fn cache_path(&self, url: &str) -> Option<PathBuf> {
        let dir = self.store.data_dir.as_ref()?;
        let hash = Sha256::digest(url.as_bytes());
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        Some(
            dir.join(CACHE_DIR)
                .join(self.host.to_ascii_lowercase())
                .join(format!("{hex}.json")),
        )
    }

    fn cached(&self, url: &str) -> Option<Entry> {
        let path = self.cache_path(url)?;
        if !auth::private_file(&path) {
            return None;
        }
        let entry: Entry = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (entry.url == url).then_some(entry)
    }

    fn keep(&self, entry: &Entry) {
        if let Some(path) = self.cache_path(&entry.url)
            && let Ok(bytes) = serde_json::to_vec(entry)
            && let Err(e) = auth::write_private(&path, &bytes)
        {
            tracing::warn!(error = %e, "forge cache not written");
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
        let Some(token) = auth::load(dir, &self.host) else {
            return Ok(None);
        };
        if token.refused {
            return Err(ForgeError::NeedsLogin);
        }
        let now = auth::now();
        if token.expires_at.is_none_or(|at| at > now + EARLY) {
            return Ok(Some((token.access_token.clone(), Some(token))));
        }
        // shortcut: the refresh is serialized by the host's gate (held by the caller) within
        // this process only; another process's rotation is picked up below on a refusal.
        let (Some(client_id), Some(refresh)) = (&self.store.client_id, &token.refresh_token) else {
            return Err(ForgeError::NeedsLogin);
        };
        if token.refresh_expires_at.is_some_and(|at| at <= now) {
            auth::mark_refused(dir, &token);
            return Err(ForgeError::NeedsLogin);
        }
        let fresh = match auth::refresh(&self.store.oauth, client_id, refresh).await {
            Ok(fresh) => fresh,
            Err(ForgeError::NeedsLogin) => {
                // Another process may have rotated the refresh token since it was read.
                if let Some(rotated) = auth::load(dir, &self.host).filter(|t| {
                    t.refresh_token != token.refresh_token
                        && !t.refused
                        && t.expires_at.is_none_or(|at| at > now)
                }) {
                    return Ok(Some((rotated.access_token.clone(), Some(rotated))));
                }
                // A dead refresh token: marked, so no later request tries it again.
                auth::mark_refused(dir, &token);
                return Err(ForgeError::NeedsLogin);
            }
            Err(e) => return Err(e),
        };
        let renewed = auth::stored(&self.host, &token.login, fresh, now);
        auth::save(dir, &renewed)?;
        Ok(Some((renewed.access_token.clone(), Some(renewed))))
    }

    /// The token a request would carry now, refreshed (and rotated in its file) when about to
    /// expire: for git's credential prompt (the team clone), which sends no API request.
    pub async fn current_token(&self) -> Result<Option<String>, ForgeError> {
        let _one = self.gate.lock().await;
        Ok(self.token().await?.map(|(token, _)| token))
    }

    fn note_limits(&self, headers: &reqwest::header::HeaderMap) {
        let number = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        let mut limits = self.limits.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(left) = number("x-ratelimit-remaining") {
            limits.seen.remaining = Some(u32::try_from(left).unwrap_or(u32::MAX));
        }
        if let Some(reset) = number("x-ratelimit-reset") {
            limits.seen.reset_at = Some(reset);
        }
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
        let number = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        let now = auth::now();
        let exhausted = number("x-ratelimit-remaining") == Some(0);
        let until = if let Some(secs) = number("retry-after") {
            now + secs
        } else if exhausted {
            number("x-ratelimit-reset")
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
    async fn send(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
        etag: Option<&str>,
        anonymous_ok: bool,
    ) -> Result<reqwest::Response, ForgeError> {
        check_url(url)?;
        if let Some(until) = self.blocked() {
            return Err(ForgeError::RateLimited(until));
        }
        let _one = self.gate.lock().await;
        let token = self.token().await?;
        if token.is_none() && !anonymous_ok {
            return Err(ForgeError::NeedsLogin);
        }
        let mut request = auth::http()?
            .request(method, url)
            .header("accept", ACCEPT)
            .header("x-github-api-version", API_VERSION);
        if let Some((secret, _)) = &token {
            request = request.bearer_auth(secret);
        }
        if let Some(tag) = etag {
            request = request.header("if-none-match", tag);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(auth::transport)?;
        self.note_limits(response.headers());
        let status = response.status().as_u16();
        let safe = hae_protocol::text::safe_url(url);
        match status {
            200..=299 | 304 => Ok(response),
            300..=399 => Err(ForgeError::Failed(format!(
                "{safe} answered a redirect; redirects are not followed"
            ))),
            401 => {
                if let (Some(dir), Some((_, Some(stored)))) = (&self.store.data_dir, &token) {
                    auth::mark_refused(dir, stored);
                }
                Err(ForgeError::NeedsLogin)
            }
            403 | 429 => {
                let headers = response.headers().clone();
                let text = response.text().await.unwrap_or_default();
                let said = text.to_ascii_lowercase().contains("rate limit");
                match self.throttled(status, &headers, said) {
                    Some(until) => Err(ForgeError::RateLimited(until)),
                    None => Err(ForgeError::Forbidden),
                }
            }
            404 | 410 => Err(ForgeError::NotFound),
            other => {
                let text = response.text().await.unwrap_or_default();
                let message = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v["message"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                Err(ForgeError::Failed(format!(
                    "{safe}: HTTP {other} {}",
                    auth::shown(&message)
                )))
            }
        }
    }

    /// A conditional GET. A cached answer younger than `ttl` is used without a request; a
    /// cached one is also the answer when the host is offline or blocked.
    async fn get(&self, url: &str, ttl: u64, anonymous_ok: bool) -> Result<Entry, ForgeError> {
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
        let body: Value = response.json().await.map_err(auth::transport)?;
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

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api)
    }

    /// Whether `login` is an active member of `org`'s team `team` (`read:org`).
    pub async fn team_member(
        &self,
        org: &str,
        team: &str,
        login: &str,
    ) -> Result<bool, ForgeError> {
        let url = self.url(&format!(
            "/orgs/{}/teams/{}/memberships/{}",
            seg(org),
            seg(team),
            seg(login)
        ));
        match self.get(&url, ROLE_TTL, false).await {
            Ok(entry) => Ok(entry.body["state"] == "active"),
            Err(ForgeError::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn keys_url(&self, login: &str) -> String {
        self.url(&format!(
            "/users/{}/ssh_signing_keys?per_page={PER_PAGE}",
            seg(login)
        ))
    }

    /// Drops the cached signing keys of `login`: the next [`Forge::public_keys`] asks the forge
    /// (the one forced refresh after a signature failed against the cached list, audit F4).
    pub fn forget_keys(&self, login: &str) {
        if let Some(path) = self.cache_path(&self.keys_url(login)) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// `/repos/<owner>/<name>` of a repository on this adapter's host; a slug on any other
    /// host is refused, so no read or write meant for one forge reaches another (T48-011).
    fn repo_path(&self, slug: &RepoSlug) -> Result<String, ForgeError> {
        if !slug.host.eq_ignore_ascii_case(&self.host) {
            return Err(ForgeError::Failed(format!(
                "{} is on {}, not {}",
                auth::shown(&format!("{}/{}", slug.owner, slug.name)),
                auth::shown(&slug.host),
                self.host
            )));
        }
        Ok(format!("/repos/{}/{}", seg(&slug.owner), seg(&slug.name)))
    }

    async fn pull(&self, slug: &RepoSlug, number: u64) -> Result<Option<Value>, ForgeError> {
        let url = self.url(&format!("{}/pulls/{number}", self.repo_path(slug)?));
        match self.get(&url, 0, false).await {
            Ok(entry) => Ok(Some(entry.body)),
            Err(ForgeError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn write(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Value,
    ) -> Result<(), ForgeError> {
        self.send(method, url, Some(&body), None, false)
            .await
            .map(drop)
    }
}

/// One path segment, percent-encoded.
fn seg(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

/// The `rel="next"` URL of a `Link` header.
fn next_link(link: &str) -> Option<String> {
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

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DDTHH:MM:SSZ` → Unix seconds.
pub fn parse_time(text: &str) -> Option<u64> {
    let b = text.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[10] != b'T' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| text.get(r)?.parse::<i64>().ok();
    let days = days_from_civil(n(0..4)?, n(5..7)?, n(8..10)?);
    let secs = days * 86_400 + n(11..13)? * 3_600 + n(14..16)? * 60 + n(17..19)?;
    u64::try_from(secs).ok()
}

/// Unix seconds → `YYYY-MM-DDTHH:MM:SSZ` (GitHub's `since`).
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

/// The issues a pull request's text closes in its own repository (GitHub's closing keywords:
/// close(s/d), fix(es/ed), resolve(s/d) before `#N` or `owner/repo#N`).
pub fn closing_refs(text: &str, slug: &RepoSlug) -> Vec<u64> {
    const KEYWORDS: &[&str] = &[
        "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
    ];
    let own = format!("{}/{}", slug.owner, slug.name).to_ascii_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::new();
    for pair in words.windows(2) {
        let keyword = pair[0].trim_end_matches(':').to_ascii_lowercase();
        if !KEYWORDS.contains(&keyword.as_str()) {
            continue;
        }
        let target = pair[1].trim_end_matches(|c: char| !c.is_ascii_digit());
        let Some((repo, number)) = target.rsplit_once('#') else {
            continue;
        };
        if (repo.is_empty() || repo.eq_ignore_ascii_case(&own))
            && let Ok(n) = number.parse::<u64>()
            && !out.contains(&n)
        {
            out.push(n);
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

/// One entry of the issues list (no pull-request details yet).
fn work_item(v: &Value) -> Option<WorkItem> {
    let body: String = v["body"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(BODY_HEAD_MAX)
        .collect();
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
        updated_at: v["updated_at"].as_str().and_then(parse_time).unwrap_or(0),
        url: v["html_url"].as_str().unwrap_or("").to_owned(),
        is_pull: v.get("pull_request").is_some_and(Value::is_object),
        linked_issues: Vec::new(),
        head_branch: None,
        merged: v["pull_request"]["merged_at"].is_string(),
    })
}

/// `role_name` first (exact), the legacy `permission` for a custom role (§8.1).
fn role_of(body: &Value) -> ForgeRole {
    let by = |name: &str| match name {
        "admin" | "maintain" => Some(ForgeRole::Lead),
        "write" => Some(ForgeRole::Member),
        "read" | "triage" => Some(ForgeRole::Reader),
        "none" => Some(ForgeRole::None),
        _ => None,
    };
    body["role_name"]
        .as_str()
        .and_then(by)
        .or_else(|| body["permission"].as_str().and_then(by))
        .unwrap_or(ForgeRole::None)
}

#[async_trait::async_trait]
impl Forge for GitHub {
    fn forget_keys(&self, login: &str) {
        GitHub::forget_keys(self, login);
    }
    fn kind(&self) -> ForgeKind {
        ForgeKind::GitHub
    }
    fn host(&self) -> &str {
        &self.host
    }
    async fn whoami(&self) -> Result<Account, ForgeError> {
        let v = self.get(&self.url("/user"), WHOAMI_TTL, false).await?.body;
        Ok(Account {
            login: v["login"]
                .as_str()
                .ok_or_else(|| ForgeError::Failed("/user has no login".into()))?
                .to_owned(),
            id: v["id"].as_u64().map(|id| id.to_string()),
            display: v["name"].as_str().map(str::to_owned),
        })
    }
    async fn repository(&self, slug: &RepoSlug) -> Result<RepoInfo, ForgeError> {
        let v = self
            .get(&self.url(&self.repo_path(slug)?), 0, false)
            .await?
            .body;
        Ok(RepoInfo {
            slug: slug.clone(),
            id: v["id"].as_u64().map(|id| id.to_string()),
            default_branch: v["default_branch"].as_str().unwrap_or("main").to_owned(),
            organization: v["organization"]["login"].as_str().map(str::to_owned),
            has_issues: v["has_issues"].as_bool().unwrap_or(true),
            size_kib: v["size"].as_u64(),
        })
    }
    async fn role(&self, slug: &RepoSlug, login: &str) -> Result<ForgeRole, ForgeError> {
        let url = self.url(&format!(
            "{}/collaborators/{}/permission",
            self.repo_path(slug)?,
            seg(login)
        ));
        match self.get(&url, ROLE_TTL, false).await {
            Ok(entry) => Ok(role_of(&entry.body)),
            Err(ForgeError::NotFound) => Ok(ForgeRole::None),
            Err(e) => Err(e),
        }
    }
    async fn public_keys(&self, login: &str) -> Result<Vec<String>, ForgeError> {
        // shortcut: the first 100 signing keys only; a person with more is not expected.
        let entry = self.get(&self.keys_url(login), ROLE_TTL, true).await?;
        Ok(entry
            .body
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| k["key"].as_str().map(str::to_owned))
            .collect())
    }
    async fn items(
        &self,
        slug: &RepoSlug,
        since: Option<u64>,
        cursor: Option<String>,
    ) -> Result<Page<WorkItem>, ForgeError> {
        let path = self.repo_path(slug)?;
        let url = match cursor {
            // A cursor is a `Link` URL the forge gave: only ever under the same API root.
            Some(next) if next.starts_with(&format!("{}/", self.api)) => next,
            Some(_) => {
                return Err(ForgeError::Failed(
                    "a page cursor for another address".into(),
                ));
            }
            None => {
                let mut url = self.url(&format!("{}/issues?state=all&per_page={PER_PAGE}", path));
                if let Some(since) = since {
                    url.push_str(&format!("&since={}", format_time(since)));
                }
                url
            }
        };
        let entry = self.get(&url, 0, false).await?;
        let mut items = Vec::new();
        for raw in entry.body.as_array().into_iter().flatten() {
            let Some(mut item) = work_item(raw) else {
                continue;
            };
            if item.is_pull
                && let Some(pull) = self.pull(slug, item.number).await?
            {
                item.head_branch = pull["head"]["ref"].as_str().map(str::to_owned);
                item.merged = pull["merged"].as_bool().unwrap_or(item.merged);
                item.linked_issues = closing_refs(pull["body"].as_str().unwrap_or(""), slug);
            }
            items.push(item);
        }
        Ok(Page {
            items,
            next: entry.next,
        })
    }
    async fn close_item(
        &self,
        slug: &RepoSlug,
        number: u64,
        comment: Option<&str>,
    ) -> Result<(), ForgeError> {
        let url = self.url(&format!("{}/issues/{number}", self.repo_path(slug)?));
        if let Some(text) = comment {
            self.comment(slug, number, text).await?;
        }
        self.write(
            reqwest::Method::PATCH,
            &url,
            json!({"state": "closed", "state_reason": "completed"}),
        )
        .await
    }
    async fn comment(&self, slug: &RepoSlug, number: u64, text: &str) -> Result<(), ForgeError> {
        let url = self.url(&format!(
            "{}/issues/{number}/comments",
            self.repo_path(slug)?
        ));
        self.write(reqwest::Method::POST, &url, json!({"body": text}))
            .await
    }
    fn limits(&self) -> RateLimit {
        self.limits.lock().unwrap_or_else(|e| e.into_inner()).seen
    }
    /// `GET /orgs/{org}/repos?type=all`, and for an owner that is no organization (404)
    /// `GET /users/{username}/repos?type=owner` (both `per_page` ≤ 100, `Link` pages;
    /// https://docs.github.com/en/rest/repos/repos, read 2026-12-19).
    async fn repositories(
        &self,
        owner: &str,
        cursor: Option<String>,
    ) -> Result<Page<RepoSlug>, ForgeError> {
        let entry = match cursor {
            Some(next) if next.starts_with(&format!("{}/", self.api)) => {
                self.get(&next, 0, false).await?
            }
            Some(_) => {
                return Err(ForgeError::Failed(
                    "a page cursor for another address".into(),
                ));
            }
            None => {
                let org = format!("/orgs/{}/repos?type=all&per_page={PER_PAGE}", seg(owner));
                match self.get(&self.url(&org), 0, false).await {
                    Err(ForgeError::NotFound) => {
                        let user =
                            format!("/users/{}/repos?type=owner&per_page={PER_PAGE}", seg(owner));
                        self.get(&self.url(&user), 0, false).await?
                    }
                    other => other?,
                }
            }
        };
        let items = (entry.body.as_array().into_iter().flatten())
            .filter(|r| !r["archived"].as_bool().unwrap_or(false))
            .filter_map(|r| {
                Some(RepoSlug {
                    host: self.host.clone(),
                    owner: r["owner"]["login"].as_str()?.to_owned(),
                    name: r["name"].as_str()?.to_owned(),
                })
            })
            .collect();
        Ok(Page {
            items,
            next: entry.next,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip() {
        for t in [0, 951_782_400, 1_765_530_000, 1_798_761_599] {
            assert_eq!(parse_time(&format_time(t)), Some(t), "{t}");
        }
        assert_eq!(format_time(1_765_530_000), "2025-12-12T09:00:00Z");
        assert_eq!(parse_time("2026-12-12T09:00:00Z"), Some(1_797_066_000));
        assert_eq!(parse_time("yesterday"), None);
    }

    #[test]
    fn links_and_closing_keywords() {
        let link = r#"<https://api.github.com/x?page=2>; rel="next", <https://api.github.com/x?page=5>; rel="last""#;
        assert_eq!(
            next_link(link).as_deref(),
            Some("https://api.github.com/x?page=2")
        );
        assert_eq!(next_link(r#"<https://a/x?page=1>; rel="prev""#), None);
        let slug = RepoSlug::parse("github.com/acme/billing").unwrap();
        assert_eq!(
            closing_refs(
                "Closes #1. Also fixes #7, resolves acme/billing#9 and fixes other/repo#3; see #4",
                &slug
            ),
            vec![1, 7, 9]
        );
    }

    #[test]
    fn roles_from_role_name_then_permission() {
        let r = |v: Value| role_of(&v);
        assert_eq!(
            r(json!({"permission": "write", "role_name": "maintain"})),
            ForgeRole::Lead
        );
        assert_eq!(
            r(json!({"permission": "admin", "role_name": "admin"})),
            ForgeRole::Lead
        );
        assert_eq!(
            r(json!({"permission": "write", "role_name": "write"})),
            ForgeRole::Member
        );
        assert_eq!(
            r(json!({"permission": "read", "role_name": "triage"})),
            ForgeRole::Reader
        );
        assert_eq!(
            r(json!({"permission": "write", "role_name": "auditor"})),
            ForgeRole::Member
        );
        assert_eq!(
            r(json!({"permission": "none", "role_name": "none"})),
            ForgeRole::None
        );
    }

    #[test]
    fn only_https_public_or_loopback_http() {
        assert!(check_url("https://api.github.com/user").is_ok());
        assert!(check_url("http://127.0.0.1:9/user").is_ok());
        for bad in [
            "http://api.github.com/user",
            "https://10.0.0.1/user",
            "https://localhost/user",
            "http://user:pw@127.0.0.1/x",
            "file:///etc/passwd",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }
}
