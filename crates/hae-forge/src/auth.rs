//! Forge sign-in (docs/design/KNOWLEDGE-CORE-2.md §3.5, §9.2, T12): GitHub's OAuth device flow
//! (`POST /login/device/code`, poll `POST /login/oauth/access_token` with grant
//! [`DEVICE_GRANT`], 900 s, `slow_down` adds 5 s), refresh of expiring tokens, a PAT through
//! `{env:}` (`forge.<host>.token_env`). Tokens are kept like MCP tokens: 0600 files under
//! `<data_dir>/forge-auth/<host>/<login>.json`, never in a child's environment, never logged.
//! Types: TK0, FROZEN; the flow, the files and `hae forge login|logout|status`: TK3.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// `<data_dir>/forge-auth`.
pub const AUTH_DIR: &str = "forge-auth";
pub const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// GitHub's scopes (private issues need `repo`; the user guide says so).
pub const GITHUB_SCOPES: &str = "repo read:org";
/// The longest a device code is polled (seconds).
pub const DEVICE_MAX_SECS: u64 = 900;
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

/// The client of every forge request: no redirect is followed (a token never travels to
/// another address), no idle connections kept.
pub(crate) fn http() -> Result<reqwest::Client, crate::ForgeError> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> =
        std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            hae_provider::build_client(
                reqwest::Client::builder()
                    .pool_max_idle_per_host(0)
                    .redirect(reqwest::redirect::Policy::none())
                    .user_agent(concat!("hae/", env!("CARGO_PKG_VERSION")))
                    .connect_timeout(std::time::Duration::from_secs(10))
                    .timeout(std::time::Duration::from_secs(30)),
            )
        })
        .clone()
        .map_err(|e| failed(format!("cannot build the HTTP client: {e}")))
}

/// A reqwest error as a `ForgeError`: `Offline` when nothing answered.
pub(crate) fn transport(e: reqwest::Error) -> crate::ForgeError {
    if e.is_connect() || e.is_timeout() {
        crate::ForgeError::Offline
    } else {
        failed(shown(&e.to_string()))
    }
}

/// `POST <base><path>` with a form body, JSON back (`Accept: application/json`; GitHub answers
/// a form body otherwise). The OAuth endpoints answer errors as JSON with `error`.
async fn post_form(
    base: &str,
    path: &str,
    pairs: &[(&str, &str)],
) -> Result<serde_json::Value, crate::ForgeError> {
    let url = format!("{}{path}", base.trim_end_matches('/'));
    crate::github::check_url(&url)?;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish();
    let response = http()?
        .post(&url)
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
    let text = response.text().await.map_err(transport)?;
    serde_json::from_str(&text).map_err(|_| {
        failed(format!(
            "{} answered HTTP {} without JSON",
            hae_protocol::text::safe_url(&url),
            status.as_u16()
        ))
    })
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
                .unwrap_or(interval + SLOW_DOWN_SECS),
        ),
        Some("expired_token") => {
            Step::Stop("the code expired before it was entered; sign in again".to_owned())
        }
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
            return Err(failed(
                "the code expired before it was entered; sign in again",
            ));
        }
        let body = post_form(
            forge_base,
            "/login/oauth/access_token",
            &[
                ("client_id", client_id),
                ("device_code", &code.device_code),
                ("grant_type", DEVICE_GRANT),
            ],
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
/// token needs no client secret). The old refresh token stops working.
pub async fn refresh(
    forge_base: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse, crate::ForgeError> {
    let body = post_form(
        forge_base,
        "/login/oauth/access_token",
        &[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ],
    )
    .await?;
    match step(0, body) {
        Step::Token(token) => Ok(token),
        _ => Err(crate::ForgeError::NeedsLogin),
    }
}

/// The token file of a token answer, `now` in Unix seconds.
pub fn stored(host: &str, login: &str, token: TokenResponse, now: u64) -> StoredToken {
    StoredToken {
        host: host.to_ascii_lowercase(),
        login: login.to_owned(),
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        expires_at: token.expires_in.map(|s| now + s),
        refresh_expires_at: token.refresh_token_expires_in.map(|s| now + s),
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
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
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

/// Writes the token file (0600 in a 0700 directory).
pub fn save(data_dir: &Path, token: &StoredToken) -> Result<PathBuf, crate::ForgeError> {
    if !safe_name(&token.host) || !safe_name(&token.login) {
        return Err(failed("a host or login that cannot name a file"));
    }
    let path = token_path(data_dir, &token.host, &token.login);
    let bytes = serde_json::to_vec_pretty(token).map_err(|e| failed(e.to_string()))?;
    write_private(&path, &bytes).map_err(|e| failed(format!("cannot store the token: {e}")))?;
    Ok(path)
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

/// Marks the host's stored sign-in refused (the forge answered 401 to it).
pub fn mark_refused(data_dir: &Path, token: &StoredToken) {
    let mut token = token.clone();
    token.refused = true;
    let _ = save(data_dir, &token);
}

/// The personal access token of `forge.<host>.token_env`, when that variable is set.
pub fn pat(config: Option<&hae_config::ForgeConfig>) -> Option<String> {
    let var = config?.token_env.as_deref()?;
    std::env::var(var).ok().filter(|t| !t.trim().is_empty())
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
}
