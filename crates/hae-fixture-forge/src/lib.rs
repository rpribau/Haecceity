//! A loopback fake forge in two flavours, for the forge adapters' and the team layer's tests.
//!
//! - **GitHub** ([`FakeForge::start`], `github.rs`; docs/design/KNOWLEDGE-CORE-2.md §12 row Forge):
//!   the device flow, the token endpoint (device code and refresh grants), `/user`, repositories,
//!   the permission endpoint, team memberships, issues with pagination and `ETag`/304, pull
//!   requests, the three writes, signing keys, rate-limit headers and `Retry-After`. Its answers are
//!   GitHub's shapes (docs/design/notes/TK3.md lists the pages they were checked against).
//! - **Gitea** ([`FakeForge::start_gitea`], [`FakeForge::start_tls`], `gitea.rs`;
//!   docs/design/V0.3.1.md §3.4, docs/research/gitea-adapter.md §8.1): OAuth with PKCE and
//!   scopes, the `/api/v1` routes the adapter reads and writes, and git over HTTPS through
//!   `git http-backend` (`git_http.rs`) when [`State::git_root`] is set.
//!
//! Every server binds `127.0.0.1` on a port the OS picks, with its own [`State`], so tests run
//! side by side; [`FakeForge::down`] switches one off for offline tests. No test contacts a
//! network host. Tests read and change the served data through [`FakeForge::with`].
//!
//! Dev-only: `publish = false`, never a normal dependency.

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

mod git_http;
mod gitea;
mod github;

pub use git_http::git_http_backend;
pub use gitea::{
    FORGEJO_VERSION, GITEA_ACCESS_TOKEN, GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN, GITEA_CLIENT_ID,
    GITEA_REFRESH_TOKEN, GITEA_ROOT_URL, GITEA_VERSION, s256, ssh_fingerprint,
};
pub use github::{router, router_with};

/// Every route the fake serves, `(method, path)` in axum's syntax: the adapter's endpoint list.
pub const ROUTES: &[(&str, &str)] = &[
    ("POST", "/login/device/code"),
    ("POST", "/login/oauth/access_token"),
    ("GET", "/user"),
    ("GET", "/users/{login}/ssh_signing_keys"),
    ("GET", "/repos/{owner}/{repo}"),
    (
        "GET",
        "/repos/{owner}/{repo}/collaborators/{username}/permission",
    ),
    ("GET", "/repos/{owner}/{repo}/collaborators"),
    ("GET", "/orgs/{org}/teams/{team}/memberships/{login}"),
    ("GET", "/repos/{owner}/{repo}/issues"),
    ("POST", "/repos/{owner}/{repo}/issues"),
    ("GET", "/repos/{owner}/{repo}/pulls/{number}"),
    ("PATCH", "/repos/{owner}/{repo}/issues/{number}"),
    ("POST", "/repos/{owner}/{repo}/issues/{number}/comments"),
    ("GET", "/orgs/{org}/repos"),
    ("GET", "/users/{login}/repos"),
    // UPDATE.md §2: the page of the newest release (`HEAD`), and an installer's file, which is on
    // another host in the world.
    ("GET", "/{owner}/{repo}/releases/latest"),
    ("GET", "/{owner}/{repo}/refs/tags/{tag}/install.sh"),
];

/// The OAuth app the fake knows.
pub const CLIENT_ID: &str = "Iv1.fake-client";
/// The seeded tokens.
pub const ALICE_TOKEN: &str = "gho_alice_token";
pub const BOB_TOKEN: &str = "gho_bob_token";
/// The token the device flow hands out (then `…-2`, `…-3` after refreshes).
pub const DEVICE_TOKEN: &str = "ghu_device_token";
pub const REFRESH_TOKEN: &str = "ghr_refresh_token";
/// The primary limit the fake starts with.
pub const LIMIT: u32 = 5_000;

/// One request the fake saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub method: String,
    /// Path and query.
    pub uri: String,
    pub status: u16,
    pub if_none_match: Option<String>,
    pub authorization: Option<String>,
    pub accept: Option<String>,
    pub api_version: Option<String>,
    pub body: String,
}

/// What the fake serves. Every field is public: a test changes what it needs.
#[derive(Debug, Clone)]
pub struct State {
    /// token → login.
    pub tokens: BTreeMap<String, String>,
    /// login → `/user` body.
    pub users: BTreeMap<String, Value>,
    /// login → `ssh_signing_keys` entries.
    pub signing_keys: BTreeMap<String, Vec<Value>>,
    /// `owner/repo` → `/repos/{o}/{r}` body.
    pub repos: BTreeMap<String, Value>,
    /// (`owner/repo`, login) → `role_name`.
    pub roles: BTreeMap<(String, String), String>,
    /// (`org/team`, login) → membership body.
    pub memberships: BTreeMap<(String, String), Value>,
    /// `owner/repo` → issues and pull requests in the order served.
    pub issues: BTreeMap<String, Vec<Value>>,
    /// (`owner/repo`, number) → `/pulls/{n}` body.
    pub pulls: BTreeMap<(String, u64), Value>,
    /// (`owner/repo`, number, body) of every comment written.
    pub comments: Vec<(String, u64, String)>,
    /// The device flow: the app's client id, the poll answers before the token, the interval.
    pub client_id: String,
    pub device_script: VecDeque<String>,
    pub interval: u64,
    /// Device-flow tokens expire (`expires_in`, `refresh_token`).
    pub expiring: bool,
    /// Tokens handed out by the token endpoint so far.
    pub issued: u32,
    /// The refresh token the next refresh must present.
    pub refresh_token: String,
    /// Primary rate limit left and its reset time (Unix seconds).
    pub remaining: u32,
    pub reset: u64,
    /// Answer every API request with this status (403 or 429) and an optional `Retry-After`.
    pub throttle: Option<(u16, Option<u64>)>,
    /// Answer every API request with a 403 and this message, the limits untouched (a secondary
    /// rate limit, or a plain refusal).
    pub forbid: Option<String>,
    /// Answer `/user` with a redirect here.
    pub redirect_user: Option<String>,
    /// The newest release's page: its status and its `Location`. GitHub's own answer without a
    /// release is the list of them.
    pub latest: (u16, String),
    /// The installer of every tag; `None`: 404.
    pub installer: Option<String>,
    pub seen: Vec<Seen>,
    /// The Gitea flavour's data (GT1); the GitHub routes never read it.
    pub gitea: Gitea,
}

/// What a Gitea has and GitHub lacks (docs/research/gitea-adapter.md §8.1). The Gitea routes
/// also read [`State`]'s shared fields: `tokens`, `users`, `repos`, `roles` (`none`, `read`,
/// `write`, `admin`, `owner`), `issues`, `pulls`, `comments`, `throttle`, `seen`.
#[derive(Debug, Clone, Default)]
pub struct Gitea {
    /// token → the scope string its grant holds. A token with no entry, an empty string or a
    /// string that does not parse has **full access**, as on Gitea.
    pub scopes: BTreeMap<String, String>,
    /// login → `/users/{u}/keys` entries. Add through [`State::add_key`] (fingerprints are unique
    /// across users).
    pub keys: BTreeMap<String, Vec<Value>>,
    /// Organisation teams.
    pub teams: Vec<Team>,
    /// The registered OAuth application: its client id, redirect URIs and type.
    pub client_id: String,
    pub redirect_uris: Vec<String>,
    pub confidential: bool,
    /// The login the fake's "browser" is signed in as when it approves an authorization.
    pub authorize_as: String,
    /// Authorization codes not yet exchanged (single use: removed on exchange).
    pub codes: BTreeMap<String, Code>,
    /// Refresh tokens handed out.
    pub refresh: BTreeMap<String, Grant>,
    /// `[oauth2] INVALIDATE_REFRESH_TOKENS`: a refresh token works once.
    pub invalidate_refresh_tokens: bool,
    /// `/api/v1/version`'s answer ([`GITEA_VERSION`]; [`FORGEJO_VERSION`] looks like a Forgejo).
    pub version: String,
    /// `REQUIRE_SIGNIN_VIEW`: every anonymous API call, `/version` included, answers 403.
    pub require_signin_view: bool,
    /// Every request answers 302 to this URL with the request's path and query appended.
    pub redirect_everything_to: Option<String>,
    /// `ROOT_URL`: the host of the discovery document's endpoints and of `Link` (another host
    /// than the one the request reached).
    pub root_url: String,
    /// When set, `/{owner}/{repo}.git/…` runs `git http-backend` over `<git_root>/<owner>/<repo>.git`.
    pub git_root: Option<PathBuf>,
}

/// One organisation team.
#[derive(Debug, Clone)]
pub struct Team {
    pub id: u64,
    pub org: String,
    pub name: String,
    /// `read`, `write`, `admin` or `owner`.
    pub permission: String,
    pub members: Vec<String>,
}

/// An authorization code waiting for its exchange.
#[derive(Debug, Clone)]
pub struct Code {
    pub login: String,
    pub redirect_uri: String,
    pub challenge: Option<String>,
    /// `S256` or `plain` (meaningful only with a challenge).
    pub method: String,
    pub scope: String,
}

/// A refresh token's grant.
#[derive(Debug, Clone)]
pub struct Grant {
    pub login: String,
    pub scope: String,
    pub used: bool,
}

pub(crate) type Shared = Arc<Mutex<State>>;

pub(crate) fn reply(status: u16, body: Value) -> Response {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        axum::Json(body),
    )
        .into_response()
}

pub(crate) fn message(status: u16, text: &str) -> Response {
    reply(status, json!({"message": text}))
}

/// `POST …/issues` of both flavours: the issue is served from then on, one above the highest
/// number of `repo`, its page under `root`.
pub(crate) fn open_issue(s: &mut State, repo: &str, who: &str, root: &str, body: &str) -> Response {
    let sent: Value = serde_json::from_str(body).unwrap_or_default();
    let Some(title) = sent["title"].as_str().filter(|t| !t.trim().is_empty()) else {
        return message(422, "[Title]: Required");
    };
    let list = s.issues.entry(repo.to_owned()).or_default();
    let last = list.iter().filter_map(|i| i["number"].as_u64()).max();
    let number = last.unwrap_or(0) + 1;
    let now = now_time();
    let item = json!({
        "id": 1000 + number, "number": number, "title": title,
        "body": sent["body"].as_str().unwrap_or(""), "state": "open", "labels": [],
        "assignees": [], "milestone": null, "created_at": now, "updated_at": now,
        "html_url": format!("{root}{repo}/issues/{number}"),
        "user": {"login": who}, "comments": 0,
    });
    list.push(item.clone());
    reply(201, item)
}

/// Now, as `YYYY-MM-DDTHH:MM:SSZ` (Howard Hinnant's `civil_from_days`).
fn now_time() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (z, rem) = (secs / 86_400 + 719_468, secs % 86_400);
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + z / 146_097 * 400 + u64::from(m <= 2);
    let (hh, mm, ss) = (rem / 3_600, rem % 3_600 / 60, rem % 60);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

pub(crate) fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// `application/x-www-form-urlencoded` decoding (`+` and `%XX`).
pub(crate) fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match std::str::from_utf8(&bytes[i + 1..i + 3]).map(|h| u8::from_str_radix(h, 16)) {
                    Ok(Ok(b)) => {
                        out.push(b);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub(crate) fn form(body: &str) -> BTreeMap<String, String> {
    body.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect()
}

pub(crate) fn encode_form<'a>(pairs: impl IntoIterator<Item = (&'a String, String)>) -> String {
    pairs
        .into_iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(&v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// A running fake forge on 127.0.0.1. Dropping it stops the listener.
pub struct FakeForge {
    url: String,
    state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

async fn loopback() -> (tokio::net::TcpListener, SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    (listener, addr)
}

impl FakeForge {
    /// The fake GitHub: binds a loopback port on the current tokio runtime and serves [`router`].
    pub async fn start() -> FakeForge {
        let (listener, addr) = loopback().await;
        let state: Arc<Mutex<State>> = Arc::default();
        let app = router_with(state.clone(), format!("http://{addr}"));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        FakeForge {
            url: format!("http://{addr}"),
            state,
            task,
        }
    }

    /// The fake GitHub on `127.0.0.1:<port>` (TS1: a test that must name the address in a child
    /// process's environment, `HAE_FORGE_TEST_URL`, before the fake starts there).
    pub async fn start_at(port: u16) -> FakeForge {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("bind the named loopback port");
        let addr = listener.local_addr().expect("local addr");
        let state: Arc<Mutex<State>> = Arc::default();
        let app = router_with(state.clone(), format!("http://{addr}"));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        FakeForge {
            url: format!("http://{addr}"),
            state,
            task,
        }
    }

    /// The fake Gitea on plain HTTP, over [`State::gitea`]: `http://127.0.0.1:<port>`.
    pub async fn start_gitea() -> FakeForge {
        let (listener, addr) = loopback().await;
        let state = Arc::new(Mutex::new(State::gitea()));
        let app = gitea::router(state.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        FakeForge {
            url: format!("http://{addr}"),
            state,
            task,
        }
    }

    /// The fake Gitea on TLS with the `localhost` leaf of `crates/hae-tools/tests/fixtures/`
    /// (issued by [`FakeForge::root_pem_path`]): `https://localhost:<port>`, still bound to
    /// 127.0.0.1 only.
    pub async fn start_tls() -> FakeForge {
        let (listener, addr) = loopback().await;
        let state = Arc::new(Mutex::new(State::gitea()));
        let app = gitea::router(state.clone());
        let task = tokio::spawn(gitea::serve_tls(listener, app));
        FakeForge {
            url: format!("https://localhost:{}", addr.port()),
            state,
            task,
        }
    }

    /// The test root that issued [`FakeForge::start_tls`]'s leaf, for `ca_file` and
    /// `GIT_SSL_CAINFO`.
    pub fn root_pem_path() -> PathBuf {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../hae-tools/tests/fixtures/tls-root.pem"
        ))
    }

    /// `http://127.0.0.1:<port>` (or `https://localhost:<port>` for TLS): the API root of the
    /// GitHub flavour, the web root of the Gitea flavour (its API is under `/api/v1`), and the
    /// OAuth host of both.
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// Reads or changes the served data.
    pub fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().expect("fake forge state"))
    }

    /// Every request seen so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.with(|s| s.seen.clone())
    }

    /// Stops listening: every later connection is refused (the offline case).
    pub fn down(&self) {
        self.task.abort();
    }
}

impl Drop for FakeForge {
    fn drop(&mut self) {
        self.task.abort();
    }
}
