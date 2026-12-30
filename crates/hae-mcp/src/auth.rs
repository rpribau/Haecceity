//! OAuth sign-in for remote MCP servers (MC6; research `mcp-connections.md` §5.4).
//!
//! Authorization code with PKCE (S256), discovery through protected-resource metadata (RFC 9728)
//! and authorization-server metadata (RFC 8414 / OpenID), client registration in the order
//! client metadata document (CIMD) → pre-registered client → dynamic registration (RFC 7591),
//! the `resource` parameter (RFC 8707), the `iss` check (RFC 9207), a loopback redirect on
//! 127.0.0.1 that answers one request, and a paste-back of the final address for a browser on
//! another machine.
//!
//! Tokens live in `<data_dir>/mcp-auth/<issuer key>/<owner+resource key>.json`, mode 0600 in a
//! 0700 folder, one file per (owner, server URL) under its issuer. The owner is `user` for your
//! own servers and `project:<root>` for a project's, so a project server never gets a token from
//! your own sign-in. A token is only ever put in the `Authorization` header of a request to the
//! exact URL it was issued for, by a client that follows no redirect; never in an environment
//! variable, a log line, an event, an error text or a command line. Text from the authorization
//! server is untrusted: it is escaped and capped before it is shown.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::future::BoxFuture;
use reqwest::header::{HeaderName, HeaderValue};
use rmcp::model::ClientJsonRpcMessage;
use rmcp::transport::streamable_http_client::{
    AuthRequiredError, SseError, StreamableHttpClient, StreamableHttpError,
    StreamableHttpPostResponse,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The folder under the data directory.
pub const AUTH_DIR: &str = "mcp-auth";
/// Longest piece of authorization-server text shown, after escaping.
const TEXT: usize = 200;
/// Largest metadata or token answer read.
const MAX_BODY: usize = 1 << 20;
/// How long `login` waits for the browser (or a paste).
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
/// A request on the loopback listener must arrive within this.
const CALLBACK_READ: Duration = Duration::from_secs(10);
/// An access token this close to its expiry is refreshed first.
const EARLY: u64 = 60;

/// Opens a URL for the user (a browser); `false` when it could not.
pub type Opener = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Where tokens are kept and whose they are. `dir: None` turns OAuth off (tests, and managers
/// built without a data directory).
#[derive(Clone, Default)]
pub struct Auth {
    pub dir: Option<PathBuf>,
    /// `user`, or `project:<root>` for a server a project config defines.
    pub owner: String,
    /// How a sign-in started from a session opens the browser; `None`: [`open_browser`].
    pub opener: Option<Opener>,
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth")
            .field("dir", &self.dir)
            .field("owner", &self.owner)
            .finish_non_exhaustive()
    }
}

impl Auth {
    /// Your own servers' tokens under `data_dir`.
    pub fn user(data_dir: Option<&Path>) -> Self {
        Self {
            dir: data_dir.map(|d| d.join(AUTH_DIR)),
            owner: "user".to_owned(),
            opener: None,
        }
    }

    /// The tokens of the servers project `root` defines.
    pub fn project(data_dir: Option<&Path>, root: &Path) -> Self {
        Self {
            owner: format!("project:{}", root.display()),
            ..Self::user(data_dir)
        }
    }
}

/// Why a token or a sign-in is not there. The text never holds a token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// No usable token: sign in again.
    #[error("needs sign-in")]
    NeedsLogin,
    #[error("{0}")]
    Failed(String),
    /// The token was granted and could not be written here.
    #[error("{0}")]
    NotKept(String),
    /// [`Login::may_keep`] said no.
    #[error("the server's settings changed during the sign-in; nothing was saved")]
    Changed,
}

fn failed(text: impl Into<String>) -> AuthError {
    AuthError::Failed(text.into())
}

/// Server or authorization-server text as shown: escaped, cut.
pub fn untrusted(text: &str) -> String {
    let cut: String = text.chars().take(TEXT).collect();
    let more = if text.chars().count() > TEXT {
        "…"
    } else {
        ""
    };
    format!("{}{more}", hae_protocol::visible(&cut))
}

/// One stored sign-in. `Debug` hides the secrets.
#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    pub owner: String,
    pub resource: String,
    pub issuer: String,
    pub server: String,
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    /// `client metadata document`, `pre-registered` or `dynamic`.
    pub registration: String,
    pub token_endpoint: String,
    access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    /// Seconds since the epoch.
    #[serde(default)]
    pub expires_at: Option<u64>,
    #[serde(default)]
    pub scope: Option<String>,
    /// A scope the server asked for later (`insufficient_scope`); the next sign-in asks for it.
    #[serde(default)]
    pub step_up_scope: Option<String>,
    /// The token was refused or could not be refreshed: sign in again.
    #[serde(default)]
    pub needs_login: bool,
    /// [`oauth_key`] of the settings it was obtained with: a token is used only while the
    /// server's `oauth` client and scope are still those (a change needs a new sign-in).
    #[serde(default)]
    pub oauth_key: String,
}

/// What of `mcp.<name>.oauth` a sign-in depends on: the client and the scope (not the callback
/// port, which only routes the browser back).
pub fn oauth_key(oauth: &hae_config::McpOAuthConfig) -> String {
    key(&serde_json::json!([oauth.client_id, oauth.client_metadata_url, oauth.scope]).to_string())
}

/// The stored sign-in of `resource`, only when it was made with the server's current `oauth`
/// client and scope.
pub fn load_for(
    auth: &Auth,
    resource: &str,
    oauth: &hae_config::McpOAuthConfig,
) -> Option<(PathBuf, Record)> {
    load(auth, resource).filter(|(_, r)| r.oauth_key == oauth_key(oauth))
}

impl std::fmt::Debug for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Record")
            .field("owner", &self.owner)
            .field("resource", &self.resource)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("registration", &self.registration)
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .field("needs_login", &self.needs_login)
            .finish_non_exhaustive()
    }
}

/// T92-008: when a lifetime of the server's ends; at most ten years from now.
fn ends(seconds: u64) -> u64 {
    now().saturating_add(seconds.min(10 * 365 * 24 * 3600))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn key(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The server URL a token is bound to: as configured, without a fragment.
pub fn resource_of(url: &str) -> String {
    url.split('#').next().unwrap_or(url).to_owned()
}

fn file_name(owner: &str, resource: &str) -> String {
    format!("{}.json", key(&format!("{owner}\0{resource}")))
}

/// The files of `(owner, resource)`, under any issuer.
fn files(auth: &Auth, resource: &str) -> Vec<PathBuf> {
    let Some(dir) = &auth.dir else {
        return Vec::new();
    };
    let name = file_name(&auth.owner, resource);
    let Ok(issuers) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = issuers
        .flatten()
        .map(|e| e.path().join(&name))
        .filter(|p| p.is_file())
        .collect();
    out.sort();
    out
}

/// The stored sign-in of `resource` for `auth`'s owner. A file that is a link, readable by
/// others, or for another owner or URL is not used.
pub fn load(auth: &Auth, resource: &str) -> Option<(PathBuf, Record)> {
    files(auth, resource).into_iter().find_map(|path| {
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if !meta.file_type().is_file() || loose(&meta) {
            tracing::warn!(file = %path.display(), "MCP token file ignored: a link or readable by others");
            return None;
        }
        let record: Record = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        hold(&record);
        (record.owner == auth.owner && record.resource == resource).then_some((path, record))
    })
}

#[cfg(unix)]
fn loose(meta: &std::fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o077 != 0
}

#[cfg(not(unix))]
fn loose(_: &std::fs::Metadata) -> bool {
    false
}

/// T92-009: a sign-in's secrets are hidden from results from the moment they are stored or read.
fn hold(record: &Record) {
    let secrets = [&record.refresh_token, &record.client_secret];
    (secrets.into_iter().flatten())
        .chain([&record.access_token])
        .for_each(|s| hae_protocol::text::hold(s));
}

/// Writes `record` (0600, through a temporary file renamed over the old one).
fn save(auth: &Auth, record: &Record) -> Result<PathBuf, AuthError> {
    hold(record);
    let dir = auth
        .dir
        .as_ref()
        .ok_or_else(|| failed("no data directory to keep the token in"))?
        .join(key(&record.issuer));
    let io = |e: std::io::Error| failed(format!("cannot store the token: {e}"));
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir).map_err(io)?;
    let path = dir.join(file_name(&record.owner, &record.resource));
    let tmp = dir.join(format!(".{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    {
        use std::io::Write;
        let mut file = options.open(&tmp).map_err(io)?;
        file.write_all(&serde_json::to_vec_pretty(record).map_err(|e| failed(e.to_string()))?)
            .map_err(io)?;
    }
    std::fs::rename(&tmp, &path).map_err(io)?;
    Ok(path)
}

/// Deletes every stored sign-in of `resource` for `auth`'s owner; the number removed.
pub fn logout(auth: &Auth, resource: &str) -> std::io::Result<usize> {
    let found = files(auth, resource);
    for path in &found {
        std::fs::remove_file(path)?;
    }
    Ok(found.len())
}

/// Marks the stored sign-in as refused (the server answered 401 to its token).
pub fn mark_refused(auth: &Auth, resource: &str) {
    if let Some((_, mut record)) = load(auth, resource) {
        record.needs_login = true;
        let _ = save(auth, &record);
    }
}

/// Records a scope the server asked for (`insufficient_scope`), for the next sign-in.
pub fn note_step_up(auth: &Auth, resource: &str, scope: &str) {
    if let Some((_, mut record)) = load(auth, resource) {
        record.step_up_scope = Some(union(record.step_up_scope.as_deref(), Some(scope)));
        record.needs_login = true;
        let _ = save(auth, &record);
    }
}

fn union(a: Option<&str>, b: Option<&str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    for word in a.into_iter().chain(b).flat_map(str::split_whitespace) {
        if !out.contains(&word) {
            out.push(word);
        }
    }
    out.join(" ")
}

/// The HTTP client of every OAuth request and of every request that carries a token: no
/// redirect is followed (a token or a code never travels to another address).
pub fn http_client() -> Result<reqwest::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            hae_provider::build_client(
                reqwest::Client::builder()
                    .pool_max_idle_per_host(0)
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(Duration::from_secs(15))
                    .timeout(Duration::from_secs(30)),
            )
            .map_err(|e| format!("cannot build the HTTP client: {e}"))
        })
        .clone()
}

/// HTTPS, or plain HTTP to this machine only (a local development server).
fn allowed(url: &reqwest::Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => loopback(url),
        _ => false,
    }
}

fn loopback(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    host == "localhost"
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Every spelling of this computer: [`loopback`], the unspecified address, an IPv4 address written
/// as IPv6, `localhost.`, `x.localhost` (T92-003) and the hosts-file names of common Linux
/// systems (T118-005). For what is refused; plain HTTP stays with
/// [`loopback`].
// shortcut: a public name whose record is 127.0.0.1 passes; nothing here resolves names.
pub fn this_computer(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let name = host.trim_end_matches('.');
    let v4 = |a: std::net::Ipv4Addr| a.is_loopback() || a.is_unspecified();
    const HOSTS_NAMES: &[&str] = &[
        "localhost",
        "ip6-localhost",
        "ip6-loopback",
        "localhost.localdomain",
        "localhost4",
        "localhost4.localdomain4",
        "localhost6",
        "localhost6.localdomain6",
    ];
    HOSTS_NAMES.contains(&name)
        || name.ends_with(".localhost")
        || match host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
        {
            Ok(std::net::IpAddr::V4(a)) => v4(a),
            Ok(std::net::IpAddr::V6(a)) => {
                a.is_loopback() || a.is_unspecified() || a.to_ipv4().is_some_and(v4)
            }
            Err(_) => false,
        }
}

/// T92-001: `host[:port]` of the token endpoint, when it is neither the sign-in page's nor the
/// server's: the person is told before the code goes there.
pub fn receiver(opening: &Opening<'_>, server: &str) -> Option<String> {
    let authority = |text: &str| {
        let url = reqwest::Url::parse(text).ok()?;
        let host = url.host_str()?;
        Some(match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        })
    };
    let token = authority(opening.token_endpoint)?;
    let known = [authority(opening.url), authority(server)];
    (!known.contains(&Some(token.clone()))).then_some(token)
}

/// [`parse_url`] of an address `server` named. ST7b: a server elsewhere does not send Haecceity,
/// or the browser, to a program of this computer.
fn named_url(server: &reqwest::Url, text: &str, what: &str) -> Result<reqwest::Url, AuthError> {
    let url = parse_url(text, what)?;
    if this_computer(&url) && !this_computer(server) {
        return Err(failed(format!(
            "{what} is on this computer, and {} is not; refused",
            host(server)
        )));
    }
    Ok(url)
}

fn parse_url(text: &str, what: &str) -> Result<reqwest::Url, AuthError> {
    // The server's own address may hold a token (T109-001).
    let shown = || untrusted(&hae_protocol::text::hide_server_url(text));
    let url = reqwest::Url::parse(text)
        .map_err(|_| failed(format!("{what} is not a URL: {}", shown())))?;
    if !allowed(&url) {
        return Err(failed(format!("{what} must use HTTPS: {}", shown())));
    }
    Ok(url)
}

/// Reads a body up to [`MAX_BODY`].
async fn body(mut response: reqwest::Response) -> Result<Vec<u8>, AuthError> {
    let mut out = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| failed(format!("reading the answer failed: {}", net(&e))))?
    {
        if out.len() + chunk.len() > MAX_BODY {
            return Err(failed("the answer is too large"));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// A network error without its URL (which reqwest's text names).
fn net(error: &reqwest::Error) -> String {
    let root: &(dyn std::error::Error + 'static) = error;
    let cause = std::iter::successors(Some(root), |e| e.source())
        .last()
        .map(|e| e.to_string())
        .unwrap_or_default();
    untrusted(&cause)
}

fn host(url: &reqwest::Url) -> String {
    untrusted(url.host_str().unwrap_or("?"))
}

/// GET `url` as JSON; `None` for a 404 or another client error (the next candidate is tried).
async fn get_json(
    http: &reqwest::Client,
    url: &reqwest::Url,
) -> Result<Option<serde_json::Value>, AuthError> {
    let response = http
        .get(url.clone())
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| failed(format!("cannot reach {}: {}", host(url), net(&e))))?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let bytes = body(response).await?;
    Ok(serde_json::from_slice(&bytes).ok())
}

fn string(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

/// `name="value"` (or `name=value`) of a `WWW-Authenticate` challenge.
fn challenge_param(header: &str, name: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let mut at = 0;
    while let Some(found) = lower[at..].find(name) {
        let start = at + found;
        at = start + name.len();
        let before = lower[..start].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let rest = header[at..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        return Some(match rest.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or_default().to_owned(),
            None => rest.split([',', ' ']).next().unwrap_or_default().to_owned(),
        });
    }
    None
}

/// What discovery found.
#[derive(Debug, Clone)]
pub struct Discovered {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
    pub cimd: bool,
    pub iss_required: bool,
    /// Scopes the server advertises or its challenge names.
    pub scope: Option<String>,
}

/// Discovery for the server at `resource` (RFC 9728, RFC 8414).
pub async fn discover(http: &reqwest::Client, resource: &str) -> Result<Discovered, AuthError> {
    let server = parse_url(resource, "the server URL")?;
    // 1. The server's own challenge names its metadata (and maybe the scope).
    let probe = http
        .post(server.clone())
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .body(
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"hae","version":"0"}}}"#,
        )
        .send()
        .await
        .map_err(|e| failed(format!("cannot reach {}: {}", host(&server), net(&e))))?;
    let challenge = probe
        .headers()
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    drop(probe);
    let mut candidates = Vec::new();
    if let Some(url) = challenge
        .as_deref()
        .and_then(|c| challenge_param(c, "resource_metadata"))
    {
        candidates.push(named_url(
            &server,
            &url,
            "the protected-resource metadata URL",
        )?);
    }
    let path = server.path().trim_end_matches('/');
    let mut well_known = server.clone();
    well_known.set_query(None);
    well_known.set_fragment(None);
    if !path.is_empty() {
        well_known.set_path(&format!("/.well-known/oauth-protected-resource{path}"));
        candidates.push(well_known.clone());
    }
    well_known.set_path("/.well-known/oauth-protected-resource");
    candidates.push(well_known);
    let mut prm = None;
    for url in &candidates {
        if let Some(found) = get_json(http, url).await? {
            prm = Some(found);
            break;
        }
    }
    let prm = prm.ok_or_else(|| {
        failed(format!(
            "{} does not say where to sign in (no protected-resource metadata)",
            host(&server)
        ))
    })?;
    // RFC 9728 §3.3: the metadata is about this server.
    let named = string(&prm, "resource").unwrap_or_default();
    if named.trim_end_matches('/') != resource.trim_end_matches('/') {
        return Err(failed(format!(
            "the protected-resource metadata is for {}, not this server; refused",
            untrusted(&named)
        )));
    }
    let issuer = prm
        .get("authorization_servers")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .ok_or_else(|| failed("the protected-resource metadata names no authorization server"))?
        .to_owned();
    let issuer_url = named_url(&server, &issuer, "the authorization server")?;
    let advertised = prm
        .get("scopes_supported")
        .and_then(|s| s.as_array())
        .map(|s| {
            s.iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.is_empty());
    let scope = challenge
        .as_deref()
        .and_then(|c| challenge_param(c, "scope"))
        .or(advertised);
    // 2. The authorization server's metadata (RFC 8414 path insertion, then OpenID).
    let ipath = issuer_url.path().trim_end_matches('/').to_owned();
    let mut base = issuer_url.clone();
    base.set_query(None);
    base.set_fragment(None);
    let mut urls = Vec::new();
    for name in ["oauth-authorization-server", "openid-configuration"] {
        let mut url = base.clone();
        url.set_path(&format!("/.well-known/{name}{ipath}"));
        urls.push(url);
    }
    if !ipath.is_empty() {
        let mut url = base.clone();
        url.set_path(&format!("{ipath}/.well-known/openid-configuration"));
        urls.push(url);
    }
    let mut meta = None;
    for url in &urls {
        if let Some(found) = get_json(http, url).await? {
            meta = Some(found);
            break;
        }
    }
    let meta = meta.ok_or_else(|| {
        failed(format!(
            "no authorization-server metadata at {}",
            host(&issuer_url)
        ))
    })?;
    let named = string(&meta, "issuer").unwrap_or_default();
    if named != issuer {
        return Err(failed(format!(
            "the authorization server calls itself {}, not {}; refused",
            untrusted(&named),
            untrusted(&issuer)
        )));
    }
    let s256 = meta
        .get("code_challenge_methods_supported")
        .and_then(|m| m.as_array())
        .is_some_and(|m| m.iter().any(|v| v.as_str() == Some("S256")));
    if !s256 {
        return Err(failed(
            "the authorization server does not offer PKCE (S256); refused",
        ));
    }
    let endpoint = |key: &str| -> Result<Option<String>, AuthError> {
        match string(&meta, key) {
            Some(url) => {
                named_url(&server, &url, key)?;
                Ok(Some(url))
            }
            None => Ok(None),
        }
    };
    Ok(Discovered {
        authorization_endpoint: endpoint("authorization_endpoint")?
            .ok_or_else(|| failed("the metadata has no authorization_endpoint"))?,
        token_endpoint: endpoint("token_endpoint")?
            .ok_or_else(|| failed("the metadata has no token_endpoint"))?,
        registration_endpoint: endpoint("registration_endpoint")?,
        cimd: meta
            .get("client_id_metadata_document_supported")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        iss_required: meta
            .get("authorization_response_iss_parameter_supported")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        issuer,
        scope,
    })
}

/// `bytes` random bytes, URL-safe base64 (a `state`, a verifier). Public for GT3's Gitea sign-in.
pub fn random(bytes: usize) -> Result<String, AuthError> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| failed(format!("no random numbers: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// The PKCE pair: `(verifier, S256 challenge)`.
pub fn pkce() -> Result<(String, String), AuthError> {
    let verifier = random(32)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Ok((verifier, challenge))
}

/// A client id and how it was obtained, plus a secret when the server issued one.
struct Client {
    id: String,
    secret: Option<String>,
    how: &'static str,
}

async fn register(
    http: &reqwest::Client,
    found: &Discovered,
    oauth: &hae_config::McpOAuthConfig,
    redirect: &str,
) -> Result<Client, AuthError> {
    if let Some(url) = &oauth.client_metadata_url
        && found.cimd
    {
        let parsed = parse_url(url, "oauth.client_metadata_url")?;
        if parsed.scheme() != "https" {
            return Err(failed("oauth.client_metadata_url must be an HTTPS URL"));
        }
        return Ok(Client {
            id: url.clone(),
            secret: None,
            how: "client metadata document",
        });
    }
    if let Some(id) = &oauth.client_id {
        return Ok(Client {
            id: id.clone(),
            secret: None,
            how: "pre-registered",
        });
    }
    let Some(endpoint) = &found.registration_endpoint else {
        return Err(failed(
            "the authorization server takes no client registration; set mcp.<name>.oauth.client_id \
             to a client you registered with it",
        ));
    };
    let response = http
        .post(endpoint)
        .json(&serde_json::json!({
            "client_name": "Haecceity",
            "redirect_uris": [redirect],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
            "application_type": "native",
        }))
        .send()
        .await
        .map_err(|e| failed(format!("client registration failed: {}", net(&e))))?;
    let status = response.status();
    let value: serde_json::Value = serde_json::from_slice(&body(response).await?)
        .map_err(|_| failed(format!("client registration failed (HTTP {status})")))?;
    if !status.is_success() {
        return Err(failed(format!(
            "client registration refused (HTTP {status}): {}",
            oauth_error(&value)
        )));
    }
    Ok(Client {
        id: string(&value, "client_id")
            .ok_or_else(|| failed("client registration returned no client_id"))?,
        secret: string(&value, "client_secret"),
        how: "dynamic",
    })
}

fn oauth_error(value: &serde_json::Value) -> String {
    let error = string(value, "error").unwrap_or_else(|| "error".to_owned());
    match string(value, "error_description") {
        Some(d) => format!("{}: {}", untrusted(&error), untrusted(&d)),
        None => untrusted(&error),
    }
}

/// What the browser (or a paste) brought back. Public for GT3's Gitea sign-in; its `Debug`
/// never prints the code or the state.
#[derive(Default)]
pub struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub iss: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

impl std::fmt::Debug for Callback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hidden = |v: &Option<String>| v.as_ref().map(|_| "<redacted>");
        f.debug_struct("Callback")
            .field("code", &hidden(&self.code))
            .field("state", &hidden(&self.state))
            .field("iss", &self.iss)
            .field("error", &self.error)
            .field("error_description", &self.error_description)
            .finish()
    }
}

fn callback_from(url: &reqwest::Url) -> Callback {
    let mut out = Callback::default();
    for (k, v) in url.query_pairs() {
        let v = Some(v.into_owned());
        match k.as_ref() {
            "code" => out.code = v,
            "state" => out.state = v,
            "iss" => out.iss = v,
            "error" => out.error = v,
            "error_description" => out.error_description = v,
            _ => {}
        }
    }
    out
}

/// A pasted address (the one the browser ended on), or just its query.
pub fn pasted(text: &str) -> Option<Callback> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let url = reqwest::Url::parse(text)
        .or_else(|_| {
            reqwest::Url::parse(&format!("http://pasted/?{}", text.trim_start_matches('?')))
        })
        .ok()?;
    Some(callback_from(&url))
}

const PAGE_OK: &str = "<!doctype html><title>Haecceity</title><p>Signed in. You can close this window and go back to Haecceity.";
const PAGE_FAIL: &str =
    "<!doctype html><title>Haecceity</title><p>Sign-in did not complete. Go back to Haecceity.";

/// Accepts connections on `listener` until one sends a full request within [`CALLBACK_READ`];
/// answers that one request and returns its target. A connection that sends nothing is closed.
pub async fn one_request(listener: &tokio::net::TcpListener) -> Result<Callback, AuthError> {
    loop {
        let (mut stream, _) = listener
            .accept()
            .await
            .map_err(|e| failed(format!("the sign-in listener failed: {e}")))?;
        let mut buf = Vec::new();
        let read = tokio::time::timeout(CALLBACK_READ, async {
            let mut chunk = [0u8; 1024];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 8192 {
                let n = stream.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            Ok::<_, std::io::Error>(())
        })
        .await;
        if !matches!(read, Ok(Ok(()))) || buf.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(&buf);
        let target = line
            .lines()
            .next()
            .and_then(|l| {
                let mut words = l.split(' ');
                (words.next() == Some("GET"))
                    .then(|| words.next())
                    .flatten()
            })
            .unwrap_or("")
            .to_owned();
        let callback = reqwest::Url::parse(&format!("http://127.0.0.1{target}"))
            .ok()
            .filter(|u| u.path() == "/callback")
            .map(|u| callback_from(&u));
        let page = match &callback {
            Some(c) if c.code.is_some() && c.error.is_none() => PAGE_OK,
            _ => PAGE_FAIL,
        };
        let status = if callback.is_some() {
            "200 OK"
        } else {
            "404 Not Found"
        };
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(reply.as_bytes()).await;
        let _ = stream.shutdown().await;
        return callback.ok_or_else(|| {
            failed("the sign-in listener got a request that is not the sign-in callback; nothing was saved")
        });
    }
}

/// The sign-in page a flow is about to open.
pub struct Opening<'a> {
    /// The whole address to open.
    pub url: &'a str,
    /// Its start as the server wrote it, its own query included: what Haecceity appends is not in
    /// it, and no name Haecceity appends is (T92-002).
    pub theirs: &'a str,
    /// Where the code and the token are traded.
    pub token_endpoint: &'a str,
}

/// What a sign-in needs besides the server.
pub struct Login {
    /// The server's name, for messages and the record.
    pub server: String,
    /// The server URL (the resource the token is for).
    pub url: String,
    pub oauth: hae_config::McpOAuthConfig,
    pub auth: Auth,
    /// Opens the authorization URL (the browser); called once with it.
    pub open: Box<dyn Fn(&Opening<'_>) + Send + Sync>,
    /// Asked once the token is here: `false` keeps nothing and leaves an earlier sign-in.
    pub may_keep: Box<dyn Fn() -> bool + Send + Sync>,
    /// The address the user pastes back, when a browser elsewhere could not reach the
    /// listener; `None` or a future ending with `None`: wait for the listener only.
    pub paste: Option<BoxFuture<'static, Option<String>>>,
    pub timeout: Duration,
}

/// What a finished sign-in stored.
#[derive(Debug, Clone)]
pub struct Signed {
    pub issuer: String,
    pub registration: String,
    pub path: PathBuf,
    pub scope: Option<String>,
}

/// The whole sign-in: discovery, registration, the browser, the code, the token, the file.
pub async fn login(mut login: Login) -> Result<Signed, AuthError> {
    // T118-006: every way in (the page, a chat, `hae mcp login`) keeps tokens by the typed
    // secret's place rule; said before the person signs in.
    if let Some(dir) = &login.auth.dir {
        let root = login.auth.owner.strip_prefix("project:").map(Path::new);
        hae_config::secrets::private_folder(dir, root.as_slice()).map_err(|e| {
            failed(format!(
                "the sign-in is not kept in {}: {e}; nothing was saved",
                dir.display()
            ))
        })?;
    }
    let http = http_client().map_err(AuthError::Failed)?;
    let resource = resource_of(&login.url);
    let found = discover(&http, &resource).await?;
    let previous = load(&login.auth, &resource).map(|(_, r)| r);
    let listener = tokio::net::TcpListener::bind((
        std::net::Ipv4Addr::LOCALHOST,
        login.oauth.callback_port.unwrap_or(0),
    ))
    .await
    .map_err(|e| failed(format!("cannot listen on 127.0.0.1 for the sign-in: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| failed(e.to_string()))?
        .port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let client = register(&http, &found, &login.oauth, &redirect).await?;
    let scope = union(
        login.oauth.scope.as_deref().or(found.scope.as_deref()),
        previous.as_ref().and_then(|r| r.step_up_scope.as_deref()),
    );
    let (verifier, challenge) = pkce()?;
    let state = random(24)?;
    let mut url = reqwest::Url::parse(&found.authorization_endpoint)
        .map_err(|_| failed("bad authorization_endpoint"))?;
    // T92-002: a value of the server's under a name Haecceity sets would be read first.
    let ours = [
        "response_type",
        "client_id",
        "redirect_uri",
        "code_challenge",
        "code_challenge_method",
        "state",
        "resource",
        // T118-004: a request object replaces every parameter above (RFC 9101 §5, RFC 9126).
        "request",
        "request_uri",
        if scope.is_empty() { "" } else { "scope" },
    ];
    if url.fragment().is_some() || url.query_pairs().any(|(k, _)| ours.contains(&&*k)) {
        return Err(failed(
            "the authorization_endpoint already sets a value that Haecceity sets; nothing was saved",
        ));
    }
    let theirs = url.as_str().to_owned();
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", &resource);
        if !scope.is_empty() {
            q.append_pair("scope", &scope);
        }
    }
    (login.open)(&Opening {
        url: url.as_str(),
        theirs: &theirs,
        token_endpoint: &found.token_endpoint,
    });
    let paste = login.paste.take();
    let callback = tokio::time::timeout(login.timeout, async {
        let listen = one_request(&listener);
        tokio::pin!(listen);
        if let Some(paste) = paste {
            tokio::select! {
                got = &mut listen => return got,
                text = paste => if let Some(c) = text.as_deref().and_then(pasted) {
                    return Ok(c);
                },
            }
        }
        listen.await
    })
    .await
    .map_err(|_| failed("no answer from the browser in time; nothing was saved"))??;
    drop(listener);
    if let Some(error) = &callback.error {
        let description = callback
            .error_description
            .as_deref()
            .map(|d| format!(": {}", untrusted(d)))
            .unwrap_or_default();
        return Err(failed(format!(
            "the authorization server refused: {}{description}",
            untrusted(error)
        )));
    }
    if callback.state.as_deref() != Some(state.as_str()) {
        return Err(failed(
            "the answer's state does not match this sign-in (another sign-in or a forged answer); \
             nothing was saved",
        ));
    }
    match &callback.iss {
        Some(iss) if *iss != found.issuer => {
            return Err(failed(format!(
                "the answer comes from issuer {}, not {}; nothing was saved",
                untrusted(iss),
                untrusted(&found.issuer)
            )));
        }
        None if found.iss_required => {
            return Err(failed(
                "the answer has no iss although the authorization server promises one; nothing was saved",
            ));
        }
        _ => {}
    }
    let code = callback
        .code
        .ok_or_else(|| failed("the answer has no authorization code"))?;
    let mut form = vec![
        ("grant_type", "authorization_code".to_owned()),
        ("code", code),
        ("redirect_uri", redirect),
        ("client_id", client.id.clone()),
        ("code_verifier", verifier),
        ("resource", resource.clone()),
    ];
    if let Some(secret) = &client.secret {
        form.push(("client_secret", secret.clone()));
    }
    let token = token_request(&http, &found.token_endpoint, &form).await?;
    let record = Record {
        owner: login.auth.owner.clone(),
        resource: resource.clone(),
        issuer: found.issuer.clone(),
        server: login.server.clone(),
        client_id: client.id,
        client_secret: client.secret,
        registration: client.how.to_owned(),
        token_endpoint: found.token_endpoint.clone(),
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        expires_at: token.expires_in.map(ends),
        scope: token.scope.or((!scope.is_empty()).then_some(scope)),
        step_up_scope: None,
        needs_login: false,
        oauth_key: oauth_key(&login.oauth),
    };
    if !(login.may_keep)() {
        return Err(AuthError::Changed);
    }
    let path = save(&login.auth, &record).map_err(|e| AuthError::NotKept(e.to_string()))?;
    // One sign-in per (owner, server): an older one under another issuer goes, after the new one
    // is safe (T92-004).
    for other in files(&login.auth, &resource) {
        if other != path {
            let _ = std::fs::remove_file(other);
        }
    }
    Ok(Signed {
        issuer: record.issuer,
        registration: record.registration,
        path,
        scope: record.scope,
    })
}

struct Token {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    scope: Option<String>,
}

/// A token request. On a refusal the error carries the server's `error` code first, so a
/// caller can tell `invalid_grant`.
async fn token_request(
    http: &reqwest::Client,
    endpoint: &str,
    form: &[(&str, String)],
) -> Result<Token, AuthError> {
    let url = parse_url(endpoint, "token_endpoint")?;
    let response = http
        .post(url.clone())
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_body(form))
        .send()
        .await
        .map_err(|e| failed(format!("cannot reach {}: {}", host(&url), net(&e))))?;
    let status = response.status();
    let value: serde_json::Value = serde_json::from_slice(&body(response).await?)
        .map_err(|_| failed(format!("the token answer is not JSON (HTTP {status})")))?;
    if !status.is_success() {
        return Err(failed(format!(
            "the token request was refused (HTTP {status}): {}",
            oauth_error(&value)
        )));
    }
    let kind = string(&value, "token_type").unwrap_or_default();
    if !kind.eq_ignore_ascii_case("bearer") {
        return Err(failed(format!(
            "unsupported token type {}",
            untrusted(&kind)
        )));
    }
    Ok(Token {
        access_token: string(&value, "access_token")
            .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
            .ok_or_else(|| failed("the token answer has no usable access_token"))?,
        refresh_token: string(&value, "refresh_token"),
        expires_in: value.get("expires_in").and_then(|v| v.as_u64()),
        scope: string(&value, "scope"),
    })
}

/// `application/x-www-form-urlencoded` of `form` (reqwest's `form` feature is off).
fn form_body(form: &[(&str, String)]) -> String {
    let mut url = reqwest::Url::parse("http://form/").expect("static URL");
    url.query_pairs_mut()
        .extend_pairs(form.iter().map(|(k, v)| (*k, v.as_str())));
    url.query().unwrap_or_default().to_owned()
}

/// One refresh at a time per process (a rotated refresh token must not be used twice).
fn refresh_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// A usable access token for `resource`: the stored one, refreshed first when it is about to
/// expire. `Ok(None)`: no sign-in stored. `Err(NeedsLogin)`: refused, expired without a refresh
/// token, or the refresh was refused.
pub async fn access_token(
    http: &reqwest::Client,
    auth: &Auth,
    resource: &str,
) -> Result<Option<String>, AuthError> {
    if auth.dir.is_none() {
        return Ok(None);
    }
    let Some((_, record)) = load(auth, resource) else {
        return Ok(None);
    };
    if let Some(token) = usable(&record)? {
        return Ok(Some(token));
    }
    let _guard = refresh_lock().lock().await;
    // Another task may have refreshed while this one waited.
    let Some((_, mut record)) = load(auth, resource) else {
        return Ok(None);
    };
    if let Some(token) = usable(&record)? {
        return Ok(Some(token));
    }
    let Some(refresh) = record.refresh_token.clone() else {
        return Err(AuthError::NeedsLogin);
    };
    let mut form = vec![
        ("grant_type", "refresh_token".to_owned()),
        ("refresh_token", refresh),
        ("client_id", record.client_id.clone()),
        ("resource", record.resource.clone()),
    ];
    if let Some(secret) = &record.client_secret {
        form.push(("client_secret", secret.clone()));
    }
    match token_request(http, &record.token_endpoint, &form).await {
        Ok(token) => {
            record.access_token = token.access_token;
            if token.refresh_token.is_some() {
                record.refresh_token = token.refresh_token;
            }
            record.expires_at = token.expires_in.map(ends);
            if token.scope.is_some() {
                record.scope = token.scope;
            }
            save(auth, &record)?;
            Ok(Some(record.access_token))
        }
        Err(AuthError::Failed(text)) if text.starts_with("the token request was refused") => {
            tracing::warn!(error = %text, "MCP token refresh refused");
            record.needs_login = true;
            let _ = save(auth, &record);
            Err(AuthError::NeedsLogin)
        }
        Err(e) => Err(e),
    }
}

fn usable(record: &Record) -> Result<Option<String>, AuthError> {
    if record.needs_login {
        return Err(AuthError::NeedsLogin);
    }
    let fresh = record.expires_at.is_none_or(|at| at > now() + EARLY);
    Ok(fresh.then(|| record.access_token.clone()))
}

/// Opens `url` with `$BROWSER` (a program, given the URL as its one argument), else the
/// system's opener. No shell. `false` when nothing could be started. SB0 (SANDBOX-CHILDREN.md
/// §4.4): an opener starts a GUI application, so it runs outside the isolation, and the system's
/// opener only by its fixed path (`/usr/bin/open`; `xdg-open` from `/usr/bin` or `/bin`).
pub fn open_browser(url: &str) -> bool {
    use hae_config::child::{Class, std_command_as};
    let program = std::env::var("BROWSER")
        .ok()
        .filter(|b| !b.trim().is_empty());
    let mut command = match program {
        Some(program) => {
            let mut c = std_command_as(program.trim(), Class::Outside);
            c.arg(url);
            c
        }
        None if cfg!(target_os = "macos") => {
            let mut c = std_command_as("/usr/bin/open", Class::Outside);
            c.arg(url);
            c
        }
        None if cfg!(windows) => {
            let mut c = std_command_as("rundll32", Class::Outside);
            c.args(["url.dll,FileProtocolHandler", url]);
            c
        }
        None => {
            let Some(opener) = hae_config::child::system_xdg_open() else {
                return false;
            };
            let mut c = std_command_as(opener, Class::Outside);
            c.arg(url);
            c
        }
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

/// The transport's HTTP client for a signed-in server: every request gets a fresh token, and
/// only a request to the exact URL the token was issued for carries one.
#[derive(Clone)]
pub(crate) struct AuthedClient {
    pub(crate) http: reqwest::Client,
    pub(crate) auth: Auth,
    pub(crate) resource: String,
}

type HttpError = StreamableHttpError<reqwest::Error>;

impl AuthedClient {
    async fn token(&self, uri: &str) -> Result<Option<String>, HttpError> {
        if resource_of(uri) != self.resource {
            return Ok(None);
        }
        match access_token(&self.http, &self.auth, &self.resource).await {
            Ok(Some(token)) => Ok(Some(token)),
            Ok(None) | Err(AuthError::NeedsLogin) => Err(StreamableHttpError::AuthRequired(
                AuthRequiredError::new("Bearer".to_owned()),
            )),
            Err(e) => Err(StreamableHttpError::UnexpectedServerResponse(Cow::Owned(
                format!("token refresh failed: {e}"),
            ))),
        }
    }
}

impl StreamableHttpClient for AuthedClient {
    type Error = reqwest::Error;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        _auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        let token = self.token(&uri).await?;
        self.http
            .post_message(uri, message, session_id, token, custom_headers)
            .await
    }

    async fn post_message_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        _auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
        max_sse_event_size: usize,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        let token = self.token(&uri).await?;
        self.http
            .post_message_with_max_sse_event_size(
                uri,
                message,
                session_id,
                token,
                custom_headers,
                max_sse_event_size,
            )
            .await
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        _auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<(), HttpError> {
        let token = self.token(&uri).await?;
        self.http
            .delete_session(uri, session_id, token, custom_headers)
            .await
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        _auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<futures::stream::BoxStream<'static, Result<sse_stream::Sse, SseError>>, HttpError>
    {
        let token = self.token(&uri).await?;
        self.http
            .get_stream(uri, session_id, last_event_id, token, custom_headers)
            .await
    }

    async fn get_stream_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        _auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
        max_sse_event_size: usize,
    ) -> Result<futures::stream::BoxStream<'static, Result<sse_stream::Sse, SseError>>, HttpError>
    {
        let token = self.token(&uri).await?;
        self.http
            .get_stream_with_max_sse_event_size(
                uri,
                session_id,
                last_event_id,
                token,
                custom_headers,
                max_sse_event_size,
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_elsewhere_names_no_program_of_this_computer() {
        let url = |u: &str| reqwest::Url::parse(u).unwrap();
        let away = url("https://mcp.example.com/mcp");
        let here = url("http://127.0.0.1:4000/mcp");
        for local in [
            "http://127.0.0.1:3000/a",
            "http://localhost/a",
            "https://[::1]/a",
        ] {
            assert!(named_url(&away, local, "x").is_err(), "{local}");
            assert!(named_url(&here, local, "x").is_ok(), "{local}");
        }
        assert!(named_url(&away, "https://login.example.net/a", "x").is_ok());
    }

    /// T92: an address of this computer in a spelling the rule does not read.
    #[test]
    fn t92_no_spelling_of_this_computer_is_named_by_a_server_elsewhere() {
        let url = |u: &str| reqwest::Url::parse(u).unwrap();
        let away = url("https://mcp.example.com/mcp");
        let taken: Vec<&str> = [
            "https://2130706433/a",
            "https://0177.0.0.1/a",
            "https://0x7f.1/a",
            "https://127.1/a",
            "https://127.9.9.9/a",
            "https://LOCALHOST/a",
            "https://0.0.0.0/a",
            "https://0/a",
            "https://[::]/a",
            "https://[::ffff:127.0.0.1]/a",
            "https://[::ffff:7f00:1]/a",
            "https://[::127.0.0.1]/a",
            "https://localhost./a",
            "https://app.localhost/a",
        ]
        .into_iter()
        .filter(|local| named_url(&away, local, "x").is_ok())
        .collect();
        assert!(taken.is_empty(), "taken: {taken:?}");
    }

    #[test]
    fn challenge_params() {
        let h = r#"Bearer error="insufficient_scope", scope="read write", resource_metadata="https://a.example/.well-known/oauth-protected-resource""#;
        assert_eq!(challenge_param(h, "scope").as_deref(), Some("read write"));
        assert_eq!(
            challenge_param(h, "resource_metadata").as_deref(),
            Some("https://a.example/.well-known/oauth-protected-resource")
        );
        assert_eq!(challenge_param("Bearer realm=x", "scope"), None);
        assert_eq!(
            challenge_param("Bearer myscope=1, scope=a", "scope").as_deref(),
            Some("a")
        );
    }

    #[test]
    fn pkce_is_s256_of_the_verifier() {
        let (verifier, challenge) = pkce().unwrap();
        assert_eq!(verifier.len(), 43);
        assert_eq!(
            challenge,
            URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
        );
        assert_ne!(pkce().unwrap().0, verifier);
    }

    #[test]
    fn only_https_or_loopback_http() {
        for (url, ok) in [
            ("https://a.example/x", true),
            ("http://127.0.0.1:9/x", true),
            ("http://localhost/x", true),
            ("http://[::1]/x", true),
            ("http://a.example/x", false),
            ("http://10.0.0.1/x", false),
            ("file:///etc/passwd", false),
        ] {
            assert_eq!(allowed(&reqwest::Url::parse(url).unwrap()), ok, "{url}");
        }
    }

    #[test]
    fn a_record_never_prints_its_secrets() {
        let record = Record {
            owner: "user".into(),
            resource: "https://a.example/mcp".into(),
            issuer: "https://as.example".into(),
            server: "a".into(),
            client_id: "c".into(),
            client_secret: Some("SECRET-1".into()),
            registration: "dynamic".into(),
            token_endpoint: "https://as.example/token".into(),
            access_token: "SECRET-2".into(),
            refresh_token: Some("SECRET-3".into()),
            expires_at: None,
            scope: None,
            step_up_scope: None,
            needs_login: false,
            oauth_key: String::new(),
        };
        assert!(!format!("{record:?}").contains("SECRET"));
    }

    #[test]
    fn pasted_addresses() {
        let c = pasted("http://127.0.0.1:5555/callback?code=abc&state=xyz&iss=https%3A%2F%2Fas")
            .unwrap();
        assert_eq!(c.code.as_deref(), Some("abc"));
        assert_eq!(c.state.as_deref(), Some("xyz"));
        assert_eq!(c.iss.as_deref(), Some("https://as"));
        let c = pasted("?code=1&state=2").unwrap();
        assert_eq!(c.code.as_deref(), Some("1"));
        assert!(pasted("   ").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private_and_keyed_by_owner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let user = Auth::user(Some(dir.path()));
        let project = Auth::project(Some(dir.path()), Path::new("/w"));
        let mut record = Record {
            owner: "user".into(),
            resource: "https://a.example/mcp".into(),
            issuer: "https://as.example".into(),
            server: "a".into(),
            client_id: "c".into(),
            client_secret: None,
            registration: "dynamic".into(),
            token_endpoint: "https://as.example/token".into(),
            access_token: "t".into(),
            refresh_token: None,
            expires_at: None,
            scope: None,
            step_up_scope: None,
            needs_login: false,
            oauth_key: String::new(),
        };
        let path = save(&user, &record).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert!(load(&user, "https://a.example/mcp").is_some());
        // Another owner (a project) and another URL see nothing.
        assert!(load(&project, "https://a.example/mcp").is_none());
        assert!(load(&user, "https://a.example/other").is_none());
        // A file others can read is not used.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load(&user, "https://a.example/mcp").is_none());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        record.owner = "project:/w".into();
        save(&project, &record).unwrap();
        assert_eq!(logout(&user, "https://a.example/mcp").unwrap(), 1);
        assert!(load(&project, "https://a.example/mcp").is_some());
    }
}
