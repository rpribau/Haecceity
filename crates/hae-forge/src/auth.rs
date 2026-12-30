//! Forge sign-in (docs/design/KNOWLEDGE-CORE-2.md §3.5, §9.2, T12): GitHub's OAuth device flow
//! (`POST /login/device/code`, poll `POST /login/oauth/access_token` with grant
//! [`DEVICE_GRANT`], 900 s, `slow_down` adds 5 s), refresh of expiring tokens, a PAT through
//! `{env:}` (`forge.<host>.token_env`). Tokens are kept like MCP tokens: 0600 files under
//! `<data_dir>/forge-auth/<host>/<login>.json`, never in a child's environment, never logged.
//! Types: TK0, FROZEN; the flow, the files and `hae forge login|logout|status`: TK3.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `<data_dir>/forge-auth`.
pub const AUTH_DIR: &str = "forge-auth";
pub const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// GitHub's scopes (private issues need `repo`; the user guide says so).
pub const GITHUB_SCOPES: &str = "repo read:org";
/// The longest a device code is polled (seconds).
pub const DEVICE_MAX_SECS: u64 = 900;
/// The `Failed` text of a device code nobody entered in time.
pub const CODE_EXPIRED: &str = "the code expired before it was entered; sign in again";
/// Added to the interval on `slow_down` (seconds).
pub const SLOW_DOWN_SECS: u64 = 5;

/// `<data_dir>/forge-auth/<host>/<login>.json`.
pub fn token_path(data_dir: &Path, host: &str, login: &str) -> PathBuf {
    data_dir
        .join(AUTH_DIR)
        .join(host.to_ascii_lowercase())
        .join(format!("{login}.json"))
}

/// The answer to `POST /login/device/code` (RFC 8628 §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    #[serde(default = "five")]
    pub interval: u64,
}

fn five() -> u64 {
    5
}

/// A token endpoint's success (RFC 6749 §5.1; GitHub adds the refresh token's lifetime).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub refresh_token_expires_in: Option<u64>,
}

/// A device-flow poll that is not a token (RFC 8628 §3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceWait {
    AuthorizationPending,
    SlowDown,
    ExpiredToken,
    AccessDenied,
}

/// The token file (0600; the `Auth` shape of `hae-mcp` with owner `user`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredToken {
    pub host: String,
    pub login: String,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Unix seconds; `None` for a token that does not expire.
    #[serde(default)]
    pub expires_at: Option<u64>,
    #[serde(default)]
    pub refresh_expires_at: Option<u64>,
    #[serde(default)]
    pub scope: Option<String>,
    /// A 401 marked the host `needs sign-in` (the MC6 `mark_refused` pattern).
    #[serde(default)]
    pub refused: bool,
}

impl std::fmt::Display for StoredToken {
    /// Never the token itself.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.host, self.login)
    }
}

/// `https://github.com` for `github.com`; `https://<host>` for GitHub Enterprise Server: where
/// `/login/device/code` and `/login/oauth/access_token` live.
pub fn oauth_base(host: &str) -> String {
    format!("https://{}", host.to_ascii_lowercase())
}

/// A host or login safe as one path component (`[A-Za-z0-9.-]`, a `:port` for hosts).
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

/// The `Failed` text of a forge's own words: escaped, cut, URLs without credentials.
pub(crate) fn shown(text: &str) -> String {
    let cut: String = text.chars().take(200).collect();
    hae_protocol::visible(&hae_protocol::text::scrub_urls(&cut))
}

fn failed(text: impl Into<String>) -> crate::ForgeError {
    crate::ForgeError::Failed(text.into())
}

/// A reqwest error as a `ForgeError`: a certificate that is not trusted says what to set (GT0),
/// `Offline` when nothing answered.
pub(crate) fn transport(e: reqwest::Error) -> crate::ForgeError {
    if let Some(text) = crate::host::certificate_problem(&e) {
        return failed(text);
    }
    if e.is_connect() || e.is_timeout() {
        crate::ForgeError::Offline
    } else {
        failed(shown(&e.to_string()))
    }
}

/// `POST <base><path>` with a form body, JSON back (`Accept: application/json`; GitHub answers
/// a form body otherwise). The OAuth endpoints answer errors as JSON with `error`. Sent only
/// to `rule`'s host, through its pinned client (GT0).
async fn post_form(
    base: &str,
    path: &str,
    pairs: &[(&str, &str)],
    rule: &crate::host::HostRule,
) -> Result<serde_json::Value, crate::ForgeError> {
    let url = format!("{}{path}", base.trim_end_matches('/'));
    let parsed = crate::host::check_url(&url, rule)?;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish();
    let response = crate::host::client(&parsed, rule)
        .await?
        .post(parsed)
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(transport)?;
    let status = response.status();
    if status.is_redirection() {
        return Err(failed(format!(
            "{} answered a redirect; redirects are not followed",
            hae_protocol::text::safe_url(&url)
        )));
    }
    let text = capped(response, BODY_MAX).await?;
    serde_json::from_slice(&text).map_err(|_| {
        failed(format!(
            "{} answered HTTP {} without JSON",
            hae_protocol::text::safe_url(&url),
            status.as_u16()
        ))
    })
}

/// The most of an error or sign-in answer's body read.
pub(crate) const BODY_MAX: usize = 1 << 20;

/// The body of `response`; an answer over `max` bytes is an error, and nothing more is buffered.
pub(crate) async fn capped(
    mut response: reqwest::Response,
    max: usize,
) -> Result<Vec<u8>, crate::ForgeError> {
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        out.extend_from_slice(&chunk);
        if out.len() > max {
            return Err(failed(format!(
                "{} answered more than {} MiB",
                hae_protocol::text::safe_url(response.url().as_str()),
                max >> 20
            )));
        }
    }
    Ok(out)
}

/// What a person reads in place of a forge's words that are too long or may hold a credential.
pub(crate) const FORGE_WORDS_HIDDEN: &str = "the forge's own words are not shown";

/// `text` as [`shown`] escapes it when it is short and cannot hold one of `secrets`: a forge may
/// spell a token in JSON (already decoded by the caller), in percent escapes, in numeric HTML
/// entities, nested, or split by punctuation, so the test is on the decoded alphanumerics (T58-009).
/// A secret under 8 characters is not checked (no credential is that short). `None` otherwise.
pub(crate) fn clean_words(text: &str, secrets: &[&str]) -> Option<String> {
    const SHORT: usize = 200;
    let plain: String = unescaped(text)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let leaks = secrets.iter().any(|secret| {
        let key: Vec<char> = secret.chars().filter(|c| c.is_alphanumeric()).collect();
        key.windows(8)
            .any(|w| plain.contains(&w.iter().collect::<String>()))
    });
    (text.chars().count() <= SHORT && !leaks).then(|| shown(text))
}

/// [`clean_words`], or [`FORGE_WORDS_HIDDEN`].
pub(crate) fn forge_words(text: &str, secrets: &[&str]) -> String {
    clean_words(text, secrets).unwrap_or_else(|| FORGE_WORDS_HIDDEN.to_owned())
}

/// `text` with percent escapes and numeric entities decoded, again until nothing changes.
fn unescaped(text: &str) -> String {
    let mut cur = text.to_owned();
    loop {
        let next = entities(&percent(&cur));
        if next == cur {
            return cur;
        }
        cur = next;
    }
}

fn percent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            _ => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `&#N;` and `&#xN;` decoded; any other `&#` stays as written.
fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("&#") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 2..];
        let decoded = tail.find(';').filter(|&end| end <= 8).and_then(|end| {
            let digits = &tail[..end];
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => digits.parse::<u32>(),
            };
            code.ok().and_then(char::from_u32).map(|c| (c, end + 1))
        });
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &tail[used..];
            }
            None => {
                out.push_str("&#");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

fn oauth_error(body: &serde_json::Value) -> Option<String> {
    body.get("error")
        .and_then(|e| e.as_str())
        .map(str::to_owned)
}

/// Start a device flow (`POST /login/device/code`).
pub async fn request_code(
    forge_base: &str,
    client_id: &str,
    scopes: &str,
) -> Result<DeviceCode, crate::ForgeError> {
    let body = post_form(
        forge_base,
        "/login/device/code",
        &[("client_id", client_id), ("scope", scopes)],
        &crate::host::github_rule_of(forge_base),
    )
    .await?;
    match oauth_error(&body).as_deref() {
        None => serde_json::from_value(body)
            .map_err(|e| failed(format!("the device code answer is not usable: {e}"))),
        Some("device_flow_disabled") => Err(failed(
            "the OAuth app does not allow the device flow (enable it in the app's settings)",
        )),
        Some("incorrect_client_credentials") => Err(failed(format!(
            "the forge does not know the client id {}",
            shown(client_id)
        ))),
        Some(other) => Err(failed(format!(
            "the forge refused the sign-in: {}",
            shown(other)
        ))),
    }
}

/// What one poll answer means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Token(TokenResponse),
    /// Wait this many seconds, then poll again.
    Wait(u64),
    Stop(String),
}

/// One poll answer at `interval` (RFC 8628 §3.5; GitHub's `slow_down` carries the new interval,
/// else 5 s are added).
pub(crate) fn step(interval: u64, body: serde_json::Value) -> Step {
    match oauth_error(&body).as_deref() {
        None => match serde_json::from_value::<TokenResponse>(body) {
            Ok(token) => Step::Token(token),
            Err(e) => Step::Stop(format!("the token answer is not usable: {e}")),
        },
        Some("authorization_pending") => Step::Wait(interval),
        Some("slow_down") => Step::Wait(
            body.get("interval")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(interval.saturating_add(SLOW_DOWN_SECS)),
        ),
        Some("expired_token") => Step::Stop(CODE_EXPIRED.to_owned()),
        Some("access_denied") => Step::Stop("the sign-in was cancelled".to_owned()),
        Some(other) => Step::Stop(format!("the forge refused the sign-in: {}", shown(other))),
    }
}

/// Poll until a token, an error or [`DEVICE_MAX_SECS`] (or the code's own `expires_in`).
pub async fn poll(
    forge_base: &str,
    client_id: &str,
    code: &DeviceCode,
) -> Result<TokenResponse, crate::ForgeError> {
    let deadline = tokio::time::Instant::now()
        + std::time::Duration::from_secs(code.expires_in.min(DEVICE_MAX_SECS));
    let mut interval = code.interval;
    loop {
        // At least a second between polls, whatever the server says.
        tokio::time::sleep(std::time::Duration::from_secs(interval.max(1))).await;
        if tokio::time::Instant::now() >= deadline {
            return Err(failed(CODE_EXPIRED));
        }
        let body = post_form(
            forge_base,
            "/login/oauth/access_token",
            &[
                ("client_id", client_id),
                ("device_code", &code.device_code),
                ("grant_type", DEVICE_GRANT),
            ],
            &crate::host::github_rule_of(forge_base),
        )
        .await?;
        match step(interval, body) {
            Step::Token(token) => return Ok(token),
            Step::Wait(next) => interval = next,
            Step::Stop(why) => return Err(failed(why)),
        }
    }
}

/// Trade a refresh token for a new access token (`grant_type=refresh_token`; a device-flow
/// token needs no client secret). The old refresh token stops working. Sent only to `rule`'s
/// host (GT0).
pub async fn refresh(
    forge_base: &str,
    client_id: &str,
    refresh_token: &str,
    rule: &crate::host::HostRule,
) -> Result<TokenResponse, crate::ForgeError> {
    let body = post_form(
        forge_base,
        "/login/oauth/access_token",
        &[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ],
        rule,
    )
    .await?;
    match step(0, body) {
        Step::Token(token) => Ok(token),
        _ => Err(crate::ForgeError::NeedsLogin),
    }
}

/// The token file of a token answer, `now` in Unix seconds.
pub fn stored(host: &str, login: &str, token: TokenResponse, now: u64) -> StoredToken {
    hold(&token.access_token, token.refresh_token.as_deref());
    // T92-008: at most ten years, whatever the forge says.
    let ends = |s: u64| now.saturating_add(s.min(10 * 365 * 24 * 3600));
    StoredToken {
        host: host.to_ascii_lowercase(),
        login: login.to_owned(),
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        expires_at: token.expires_in.map(ends),
        refresh_expires_at: token.refresh_token_expires_in.map(ends),
        scope: token.scope,
        refused: false,
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Creates `dir` (0700) and writes `path` (0600) through a temporary file renamed over it.
/// `dir` and its parents, made 0700 when new.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    private_dir(dir)?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        std::process::id(),
        path.file_name().and_then(|n| n.to_str()).unwrap_or("f")
    ));
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    {
        use std::io::Write;
        options.open(&tmp)?.write_all(bytes)?;
    }
    std::fs::rename(&tmp, path)
}

/// A regular file readable by its owner only (not a link).
pub(crate) fn private_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    let loose = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o077 != 0;
    #[cfg(not(unix))]
    let loose = false;
    meta.file_type().is_file() && !loose
}

/// T92-009: a sign-in's secrets are hidden from results from the moment they are stored or read.
fn hold(access: &str, refresh: Option<&str>) {
    hae_protocol::text::hold(access);
    refresh.into_iter().for_each(hae_protocol::text::hold);
}

/// Writes the token file (0600 in a 0700 directory).
pub fn save(data_dir: &Path, token: &StoredToken) -> Result<PathBuf, crate::ForgeError> {
    if !safe_name(&token.host) || !safe_name(&token.login) {
        return Err(failed("a host or login that cannot name a file"));
    }
    hold(&token.access_token, token.refresh_token.as_deref());
    let path = token_path(data_dir, &token.host, &token.login);
    let bytes = serde_json::to_vec_pretty(token).map_err(|e| failed(e.to_string()))?;
    write_private(&path, &bytes).map_err(|e| failed(format!("cannot store the token: {e}")))?;
    Ok(path)
}

/// [`save`] for a new sign-in, under the sign-in lock: a sign-in that lands while another process
/// refreshes the same file waits for that refresh, so the file keeps the newer token (T58-011).
pub async fn save_signed_in(
    data_dir: &Path,
    token: &StoredToken,
) -> Result<PathBuf, crate::ForgeError> {
    if !safe_name(&token.host) || !safe_name(&token.login) {
        return save(data_dir, token);
    }
    if let Some(dir) = token_path(data_dir, &token.host, &token.login).parent() {
        private_dir(dir).map_err(|e| failed(format!("cannot store the token: {e}")))?;
    }
    let _lock = lock(data_dir, &token.host, &token.login).await?;
    save(data_dir, token)
}

/// The stored sign-ins of `host`, newest first. A file that is a link, readable by others, or
/// for another host is not used.
pub fn load_all(data_dir: &Path, host: &str) -> Vec<StoredToken> {
    let dir = data_dir.join(AUTH_DIR).join(host.to_ascii_lowercase());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, StoredToken)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|path| {
            if !private_file(&path) {
                tracing::warn!(file = %path.display(), "forge token file ignored: a link or readable by others");
                return None;
            }
            let token: StoredToken = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            hold(&token.access_token, token.refresh_token.as_deref());
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            token
                .host
                .eq_ignore_ascii_case(host)
                .then_some((modified, token))
        })
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().map(|(_, t)| t).collect()
}

/// The newest stored sign-in of `host`.
pub fn load(data_dir: &Path, host: &str) -> Option<StoredToken> {
    load_all(data_dir, host).into_iter().next()
}

/// Deletes every stored sign-in of `host` and its response cache; the number of token files
/// removed.
pub fn logout(data_dir: &Path, host: &str) -> std::io::Result<usize> {
    if !safe_name(host) {
        return Ok(0);
    }
    let host = host.to_ascii_lowercase();
    let n = load_all(data_dir, &host).len();
    for dir in [
        data_dir.join(AUTH_DIR).join(&host),
        data_dir.join(crate::CACHE_DIR).join(&host),
    ] {
        match std::fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(n)
}

/// Marks the sign-in `token` refused (the forge answered 401 to it), but only while the file still holds
/// that token: under the sign-in lock, so a newer sign-in written meanwhile is left alone (T58-008).
pub async fn mark_refused(data_dir: &Path, token: &StoredToken) {
    if !safe_name(&token.host) || !safe_name(&token.login) {
        return;
    }
    let Ok(_lock) = lock(data_dir, &token.host, &token.login).await else {
        return;
    };
    if load_one(data_dir, &token.host, &token.login)
        .is_some_and(|on_disk| on_disk.access_token == token.access_token)
    {
        mark_refused_locked(data_dir, token);
    }
}

/// [`mark_refused`] for a caller that holds the sign-in lock already (`fresh`).
fn mark_refused_locked(data_dir: &Path, token: &StoredToken) {
    let mut token = token.clone();
    token.refused = true;
    let _ = save(data_dir, &token);
}

/// The personal access token of `forge.<host>.token_env`, when that variable is set.
pub fn pat(config: Option<&hae_config::ForgeConfig>) -> Option<String> {
    let var = config?.token_env.as_deref()?;
    let token = std::env::var(var).ok().filter(|t| !t.trim().is_empty())?;
    hae_protocol::text::hold(&token);
    Some(token)
}

/// The token git may use for `host` (the team clone's `GIT_ASKPASS`, audit F13): the PAT of
/// `forge.<host>.token_env`, else a stored sign-in that is neither refused nor expired at `now`.
/// Never printed or logged by any caller.
pub fn git_token(
    host: &str,
    config: Option<&hae_config::ForgeConfig>,
    data_dir: Option<&Path>,
    now: u64,
) -> Option<String> {
    pat(config).or_else(|| {
        let token = load(data_dir?, host)?;
        (!token.refused && token.expires_at.is_none_or(|t| t > now)).then_some(token.access_token)
    })
}

// ---- Gitea: the authorization code with PKCE on a loopback listener, and the refresh lock ----
// (docs/design/V0.3.1.md §3.6, GT3). MC6's listener, paste parser, PKCE pair and random source
// are reused from `hae_mcp::auth`; its discovery, registration and `iss` are not (a Gitea has none).

/// The scopes a Gitea sign-in asks for (D3): nothing narrower can push.
pub const GITEA_SCOPES: &str =
    "read:user read:organization read:issue write:issue read:repository write:repository";
/// The longest a sign-in waits for the browser or a paste.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
/// The longest a refresh waits for another process's refresh of the same sign-in.
pub const LOCK_WAIT: Duration = Duration::from_secs(30);
/// A token this close to its expiry (seconds) is refreshed first.
const EARLY: u64 = 60;

/// A line typed by the person: the address a browser on another machine ended on.
pub type Paste = std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send>>;

/// Why a Gitea's version cannot sign in with OAuth (D8, granular scopes since 1.23): `None` when
/// it can. `version` is the forge's own text.
pub fn gitea_refusal(version: &str) -> Option<String> {
    let advice = "sign in with a scoped personal access token instead \
                  (hae forge login <host> --pat-env VAR)";
    if version.contains("+gitea-") {
        return Some(format!(
            "this is a Forgejo ({}): its OAuth tokens reach the whole account, so Haecceity does not \
             sign in to it with OAuth; {advice}",
            shown(version)
        ));
    }
    let mut parts = version.trim().split(['.', '-', '+']);
    let number = |p: Option<&str>| p.and_then(|p| p.parse::<u64>().ok());
    match (number(parts.next()), number(parts.next())) {
        (Some(major), Some(minor)) if major > 1 || (major == 1 && minor >= 23) => None,
        (Some(_), Some(_)) => Some(format!(
            "this Gitea is {}, older than 1.23: it has no scoped tokens, so a sign-in would reach the \
             whole account; {advice}",
            shown(version)
        )),
        _ => Some(format!(
            "the forge's version {} is not one Haecceity can read; {advice}",
            shown(version)
        )),
    }
}

/// `GET <base>/api/v1/version`, with `token` when given: `Ok(None)` when the instance answers 401
/// or 403 to a request without a token (it requires sign-in to view).
pub async fn gitea_version(
    base: &str,
    rule: &crate::host::HostRule,
    token: Option<&str>,
) -> Result<Option<String>, crate::ForgeError> {
    let url = format!("{}/api/v1/version", base.trim_end_matches('/'));
    let parsed = crate::host::check_url(&url, rule)?;
    let mut request = crate::host::client(&parsed, rule)
        .await?
        .get(parsed)
        .header("accept", "application/json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(transport)?;
    let status = response.status().as_u16();
    if token.is_none() && matches!(status, 401 | 403) {
        return Ok(None);
    }
    let where_ = hae_protocol::text::safe_url(&url);
    match status {
        200 => {}
        300..=399 => {
            return Err(failed(format!(
                "{where_} answered a redirect; redirects are not followed"
            )));
        }
        404 => {
            return Err(failed(format!(
                "{where_} was not found: this is not a Gitea at the root of {} (a Gitea under a \
                 sub-path is not supported)",
                shown(&rule.host)
            )));
        }
        other => return Err(failed(format!("{where_} answered HTTP {other}"))),
    }
    let body: serde_json::Value = serde_json::from_slice(&capped(response, BODY_MAX).await?)
        .map_err(|_| failed(format!("{where_} answered without JSON")))?;
    body.get("version")
        .and_then(serde_json::Value::as_str)
        .map(|v| Some(v.to_owned()))
        .ok_or_else(|| failed(format!("{where_} answered no version")))
}

/// What a Gitea sign-in needs: the web root (`https://<host>`, or the fake's loopback URL in
/// tests; never an address a server named), the application's client id, the host's rule.
pub struct PkceLogin {
    pub base: String,
    pub client_id: String,
    pub rule: crate::host::HostRule,
    pub timeout: Duration,
}

fn revoke(host: &str) -> String {
    format!(
        " The grant just made is still listed under Settings › Applications of your account on {}: \
         revoke it there (dropping the token here does not revoke it).",
        shown(host)
    )
}

/// The token answer grants no scope beyond [`GITEA_SCOPES`] (an answer without `scope`, as
/// Gitea's, is taken as asked).
fn scope_extra(scope: Option<&str>) -> Option<String> {
    let asked: Vec<&str> = GITEA_SCOPES.split(' ').collect();
    let extra: Vec<&str> = scope?
        .split([' ', ','])
        .filter(|s| !s.is_empty() && !asked.contains(s))
        .collect();
    (!extra.is_empty()).then(|| extra.join(" "))
}

/// The authorization code flow with PKCE as a public client: the version checked before the
/// browser opens (\[A16\]), a listener on `127.0.0.1:<port the OS picks>`, the address given to
/// `show` (to print and open), one callback or `paste`, the `state` compared, the code exchanged
/// on the configured host, the version checked again with the token when it was not known. The
/// token is returned, not saved; the verifier and the state never leave this function.
pub async fn gitea_login(
    login: &PkceLogin,
    show: impl FnOnce(&str),
    paste: Option<Paste>,
) -> Result<TokenResponse, crate::ForgeError> {
    use hae_mcp::auth as mcp;
    let base = login.base.trim_end_matches('/');
    let host = &login.rule.host;
    let known = gitea_version(base, &login.rule, None).await?;
    if let Some(why) = known.as_deref().and_then(gitea_refusal) {
        return Err(failed(format!("{}: {why}", shown(host))));
    }
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| failed(format!("cannot listen on 127.0.0.1 for the sign-in: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| failed(e.to_string()))?
        .port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let random = |e: hae_mcp::auth::AuthError| failed(e.to_string());
    let (verifier, challenge) = mcp::pkce().map_err(random)?;
    let state = mcp::random(24).map_err(random)?;
    let mut address =
        crate::host::check_url(&format!("{base}/login/oauth/authorize"), &login.rule)?;
    address
        .query_pairs_mut()
        .append_pair("client_id", &login.client_id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("response_type", "code")
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("scope", GITEA_SCOPES)
        .append_pair("state", &state);
    show(address.as_str());
    let callback = tokio::time::timeout(login.timeout, async {
        let listen = mcp::one_request(&listener);
        tokio::pin!(listen);
        if let Some(paste) = paste {
            tokio::select! {
                got = &mut listen => return got,
                text = paste => if let Some(c) = text.as_deref().and_then(mcp::pasted) {
                    return Ok(c);
                },
            }
        }
        listen.await
    })
    .await
    .map_err(|_| failed("no answer from the browser in time; nothing was saved"))?
    .map_err(|e| failed(e.to_string()))?;
    drop(listener);
    if let Some(error) = &callback.error {
        let description = callback
            .error_description
            .as_deref()
            .map(|d| format!(": {}", shown(d)))
            .unwrap_or_default();
        return Err(failed(format!(
            "{} refused the sign-in: {}{description}",
            shown(host),
            shown(error)
        )));
    }
    if callback.state.as_deref() != Some(state.as_str()) {
        return Err(failed(
            "the answer's state does not match this sign-in (another sign-in or a forged answer); \
             nothing was sent and nothing was saved",
        ));
    }
    let code = callback
        .code
        .ok_or_else(|| failed("the answer has no authorization code; nothing was saved"))?;
    let body = post_form(
        base,
        "/login/oauth/access_token",
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &login.client_id),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
        ],
        &login.rule,
    )
    .await?;
    if let Some(error) = oauth_error(&body) {
        // The code and the verifier are the secrets of this exchange: neither field may echo them (T58-009).
        let secrets = [code.as_str(), verifier.as_str()];
        let description = body
            .get("error_description")
            .and_then(serde_json::Value::as_str)
            .map(|d| format!(": {}", forge_words(d, &secrets)))
            .unwrap_or_default();
        return Err(failed(format!(
            "{} refused the code: {}{description}; nothing was saved",
            shown(host),
            forge_words(&error, &secrets)
        )));
    }
    let token: TokenResponse = serde_json::from_value(body)
        .map_err(|_| failed("the token answer is not usable; nothing was saved"))?;
    if let Some(extra) = scope_extra(token.scope.as_deref()) {
        return Err(failed(format!(
            "{} granted scopes Haecceity did not ask for ({}); nothing was saved.{}",
            shown(host),
            shown(&extra),
            revoke(host)
        )));
    }
    if known.is_none() {
        let version = gitea_version(base, &login.rule, Some(&token.access_token))
            .await?
            .unwrap_or_default();
        if let Some(why) = gitea_refusal(&version) {
            return Err(failed(format!(
                "{}: {why}; nothing was saved.{}",
                shown(host),
                revoke(host)
            )));
        }
    }
    Ok(token)
}

/// The sign-in file of `login` on `host`, when it is a private regular file of that host.
fn load_one(data_dir: &Path, host: &str, login: &str) -> Option<StoredToken> {
    let path = token_path(data_dir, host, login);
    if !private_file(&path) {
        return None;
    }
    let token: StoredToken = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    (token.host.eq_ignore_ascii_case(host) && token.login == login).then_some(token)
}

/// Opens (creating it 0600) the lock file without following a link: a new file is created
/// exclusively; an existing one must be a regular file and the very file that was looked at.
fn open_lock(path: &Path) -> std::io::Result<std::fs::File> {
    let mut create = std::fs::OpenOptions::new();
    create.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut create, 0o600);
    match create.open(path) {
        Ok(file) => return Ok(file),
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
        Err(_) => {}
    }
    let before = std::fs::symlink_metadata(path)?;
    if !before.file_type().is_file() {
        return Err(std::io::Error::other("it is a link or not a regular file"));
    }
    let file = std::fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata()?;
        if (opened.dev(), opened.ino()) != (before.dev(), before.ino()) {
            return Err(std::io::Error::other("it changed while it was opened"));
        }
    }
    Ok(file)
}

/// Takes the exclusive lock of `forge-auth/<host>/<login>.lock`, waiting at most [`LOCK_WAIT`]
/// (then `Offline`). Released when the file is dropped.
async fn lock(
    data_dir: &Path,
    host: &str,
    login: &str,
) -> Result<std::fs::File, crate::ForgeError> {
    let path = token_path(data_dir, host, login).with_extension("lock");
    let file = open_lock(&path).map_err(|e| {
        failed(format!(
            "cannot use the sign-in lock {}: {e}",
            path.display()
        ))
    })?;
    let deadline = tokio::time::Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(std::fs::TryLockError::WouldBlock) => return Err(crate::ForgeError::Offline),
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(failed(format!("cannot take the sign-in lock: {e}")));
            }
        }
    }
}

/// The stored sign-in of `host`, refreshed first when it is about to expire: under the
/// exclusive lock of its file, re-read after the lock is taken (another process may have
/// refreshed meanwhile), refreshed at `oauth` with `client_id`, saved with the refresh token the
/// answer returned. `Ok(None)` without a sign-in; `NeedsLogin` for a refused one or a dead
/// refresh token (then marked, so no later request tries it).
pub async fn fresh(
    data_dir: &Path,
    host: &str,
    oauth: &str,
    client_id: Option<&str>,
    rule: &crate::host::HostRule,
) -> Result<Option<StoredToken>, crate::ForgeError> {
    let live = |t: &StoredToken, now: u64| t.expires_at.is_none_or(|at| at > now + EARLY);
    let Some(token) = load(data_dir, host) else {
        return Ok(None);
    };
    if token.refused {
        return Err(crate::ForgeError::NeedsLogin);
    }
    if live(&token, now()) {
        return Ok(Some(token));
    }
    if !safe_name(&token.login) {
        return Err(crate::ForgeError::NeedsLogin);
    }
    let _lock = lock(data_dir, host, &token.login).await?;
    let Some(token) = load_one(data_dir, host, &token.login) else {
        return Err(crate::ForgeError::NeedsLogin);
    };
    let now = now();
    if token.refused {
        return Err(crate::ForgeError::NeedsLogin);
    }
    if live(&token, now) {
        return Ok(Some(token));
    }
    let (Some(client_id), Some(refresh_token)) = (client_id, &token.refresh_token) else {
        return Err(crate::ForgeError::NeedsLogin);
    };
    if token.refresh_expires_at.is_some_and(|at| at <= now) {
        mark_refused_locked(data_dir, &token);
        return Err(crate::ForgeError::NeedsLogin);
    }
    let answer = match refresh(oauth, client_id, refresh_token, rule).await {
        Err(crate::ForgeError::NeedsLogin) => {
            mark_refused_locked(data_dir, &token);
            return Err(crate::ForgeError::NeedsLogin);
        }
        other => other?,
    };
    let renewed = stored(host, &token.login, answer, now);
    save(data_dir, &renewed)?;
    Ok(Some(renewed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn poll_steps() {
        assert_eq!(
            step(5, json!({"error": "authorization_pending"})),
            Step::Wait(5)
        );
        assert_eq!(step(5, json!({"error": "slow_down"})), Step::Wait(10));
        assert_eq!(
            step(5, json!({"error": "slow_down", "interval": 12})),
            Step::Wait(12)
        );
        assert!(matches!(
            step(5, json!({"error": "expired_token"})),
            Step::Stop(_)
        ));
        assert!(matches!(
            step(5, json!({"error": "access_denied"})),
            Step::Stop(_)
        ));
        assert!(
            matches!(step(5, json!({"error": "bad\nthing"})), Step::Stop(t) if t.contains("bad\\nthing"))
        );
        match step(5, json!({"access_token": "t", "expires_in": 28800})) {
            Step::Token(t) => assert_eq!(t.expires_in, Some(28_800)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn names_that_name_one_file() {
        assert!(safe_name("github.com") && safe_name("ghe.corp:8443") && safe_name("alice-b"));
        for bad in ["", "..", "../x", "a/b", ".hidden", "a\\b"] {
            assert!(!safe_name(bad), "{bad}");
        }
    }
    #[test]
    fn gitea_versions_that_may_sign_in() {
        for ok in ["1.23.0", "1.24.3+dev-12-gabc", "28.5.0", "2.0.0"] {
            assert_eq!(gitea_refusal(ok), None, "{ok}");
        }
        assert!(gitea_refusal("1.22.6").unwrap().contains("older than 1.23"));
        assert!(
            gitea_refusal("17.0.0-178-4e13368+gitea-1.22.0")
                .unwrap()
                .contains("Forgejo")
        );
        assert!(
            gitea_refusal("development")
                .unwrap()
                .contains("not one Haecceity can read")
        );
        assert!(gitea_refusal("1.2\n3").unwrap().contains("\\n"));
    }

    #[test]
    fn a_scope_beyond_the_asked_is_named() {
        assert_eq!(scope_extra(None), None);
        assert_eq!(scope_extra(Some("")), None);
        assert_eq!(scope_extra(Some(GITEA_SCOPES)), None);
        assert_eq!(
            scope_extra(Some("read:user,write:admin all")).as_deref(),
            Some("write:admin all")
        );
    }
}
