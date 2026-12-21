//! MC6: OAuth sign-in against a mock authorization server (wiremock) and a mock MCP resource
//! server (the rmcp fixture behind a bearer check). Every branch of the scope row: PKCE, each
//! registration path, issuer and state mismatches, refresh, expired refresh, step-up, paste-back;
//! and the token's limits (owner, URL, no redirect, never in a status).
#![cfg(unix)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use common::fixture::Fixture;
use hae_config::{McpOAuthConfig, McpServerConfig};
use hae_mcp::McpManager;
use hae_mcp::auth::{self, Auth, AuthError, Login};
use hae_protocol::McpStatus;
use sha2::Digest;
use tokio::sync::mpsc;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// What the mock authorization server saw and decides.
#[derive(Default)]
struct AsState {
    /// `code` → (code_challenge, redirect_uri, client_id, resource, scope)
    codes: BTreeMap<String, (String, String, String, String, String)>,
    /// Valid access tokens and whether each has the wide scope.
    tokens: BTreeMap<String, bool>,
    refresh: BTreeSet<String>,
    next: u32,
    /// Answers of the token endpoint: lifetime of new access tokens.
    expires_in: u64,
    /// Clients the authorize endpoint saw.
    clients: Vec<String>,
    /// The `iss` the authorize redirect carries (None: none).
    iss: Option<String>,
    /// A different `state` in the redirect (a forged answer).
    forge_state: bool,
    /// Grants the token endpoint got.
    grants: Vec<String>,
}

type Shared = Arc<Mutex<AsState>>;

fn form(request: &Request) -> BTreeMap<String, String> {
    let body = String::from_utf8_lossy(&request.body);
    reqwest::Url::parse(&format!("http://form/?{body}"))
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

struct Authorize(Shared, String);

impl Respond for Authorize {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let q: BTreeMap<String, String> = request.url.query_pairs().into_owned().collect();
        let mut s = self.0.lock().unwrap();
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["code_challenge_method"], "S256");
        s.next += 1;
        let code = format!("code-{}", s.next);
        s.clients.push(q["client_id"].clone());
        s.codes.insert(
            code.clone(),
            (
                q["code_challenge"].clone(),
                q["redirect_uri"].clone(),
                q["client_id"].clone(),
                q["resource"].clone(),
                q.get("scope").cloned().unwrap_or_default(),
            ),
        );
        let state = if s.forge_state {
            "forged".to_owned()
        } else {
            q["state"].clone()
        };
        let mut location = reqwest::Url::parse(&q["redirect_uri"]).unwrap();
        location
            .query_pairs_mut()
            .append_pair("code", &code)
            .append_pair("state", &state);
        if let Some(iss) = &s.iss {
            location.query_pairs_mut().append_pair("iss", iss);
        }
        let _ = &self.1;
        ResponseTemplate::new(302).insert_header("Location", location.as_str())
    }
}

struct Token(Shared);

impl Respond for Token {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let f = form(request);
        let mut s = self.0.lock().unwrap();
        s.grants.push(f["grant_type"].clone());
        let refuse = || {
            ResponseTemplate::new(400).set_body_json(
                serde_json::json!({"error": "invalid_grant", "error_description": "no\u{1b}[2J"}),
            )
        };
        let wide = match f["grant_type"].as_str() {
            "authorization_code" => {
                let Some((challenge, redirect, client, resource, scope)) =
                    s.codes.remove(&f["code"])
                else {
                    return refuse();
                };
                let digest = sha2::Sha256::digest(f["code_verifier"].as_bytes());
                let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
                if expected != challenge
                    || redirect != f["redirect_uri"]
                    || client != f["client_id"]
                    || resource != f["resource"]
                {
                    return refuse();
                }
                scope.contains("admin")
            }
            "refresh_token" => {
                if !s.refresh.remove(&f["refresh_token"]) {
                    return refuse();
                }
                true
            }
            _ => return refuse(),
        };
        s.next += 1;
        let access = format!("AT-{}", s.next);
        let refresh = format!("RT-{}", s.next);
        s.tokens.insert(access.clone(), wide);
        s.refresh.insert(refresh.clone());
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": access, "token_type": "Bearer", "expires_in": s.expires_in,
            "refresh_token": refresh, "scope": if wide { "read admin" } else { "read" },
        }))
    }
}

struct Env {
    authz: MockServer,
    state: Shared,
    /// The resource server's URL (`http://127.0.0.1:<port>/mcp`).
    mcp: String,
    /// Authorization headers the resource server got.
    seen: Arc<Mutex<Vec<String>>>,
    /// The token must also carry the wide scope.
    need_wide: Arc<Mutex<bool>>,
    data: tempfile::TempDir,
}

impl Env {
    async fn new() -> Self {
        Self::with_meta(|_| {}).await
    }

    /// `edit` changes the authorization-server metadata.
    async fn with_meta(edit: impl FnOnce(&mut serde_json::Value)) -> Self {
        let authz = MockServer::start().await;
        let state: Shared = Arc::default();
        state.lock().unwrap().expires_in = 3600;
        let issuer = authz.uri();
        state.lock().unwrap().iss = Some(issuer.clone());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let need_wide = Arc::new(Mutex::new(false));
        let mcp = resource_server(state.clone(), seen.clone(), need_wide.clone(), &issuer).await;
        let mut meta = serde_json::json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"),
            "registration_endpoint": format!("{issuer}/register"),
            "code_challenge_methods_supported": ["S256"],
            "authorization_response_iss_parameter_supported": true,
        });
        edit(&mut meta);
        Mock::given(method("GET"))
            .and(path("/prm"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "resource": mcp, "authorization_servers": [issuer], "scopes_supported": ["read"],
            })))
            .mount(&authz)
            .await;
        Mock::given(method("GET"))
            .and(path("/.well-known/oauth-authorization-server"))
            .respond_with(ResponseTemplate::new(200).set_body_json(meta))
            .mount(&authz)
            .await;
        Mock::given(method("GET"))
            .and(path("/authorize"))
            .respond_with(Authorize(state.clone(), issuer.clone()))
            .mount(&authz)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(Token(state.clone()))
            .mount(&authz)
            .await;
        Self {
            authz,
            state,
            mcp,
            seen,
            need_wide,
            data: tempfile::tempdir().unwrap(),
        }
    }

    async fn dcr(&self, expect: u64) {
        Mock::given(method("POST"))
            .and(path("/register"))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(serde_json::json!({"client_id": "dyn-1"})),
            )
            .expect(expect)
            .mount(&self.authz)
            .await;
    }

    fn auth(&self) -> Auth {
        Auth::user(Some(self.data.path()))
    }

    fn login(&self, oauth: McpOAuthConfig) -> Login {
        Login {
            server: "docs".into(),
            url: self.mcp.clone(),
            oauth,
            auth: self.auth(),
            open: Box::new(browser),
            paste: None,
            timeout: Duration::from_secs(20),
        }
    }

    fn remote(&self) -> McpServerConfig {
        McpServerConfig::Remote {
            url: self.mcp.clone(),
            headers: BTreeMap::new(),
            enabled: true,
            timeout_ms: Some(10_000),
            options: Default::default(),
        }
    }

    fn start(&self, auth: Auth) -> (McpManager, mpsc::UnboundedReceiver<(String, McpStatus)>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let manager = McpManager::start_with_auth(
            BTreeMap::from([("docs".to_owned(), self.remote())]),
            Vec::new(),
            Vec::new(),
            tx,
            None,
            auth,
        );
        (manager, rx)
    }
}

/// The scripted browser: follows the authorization redirect to the loopback listener.
fn browser(url: &str) {
    let url = url.to_owned();
    tokio::spawn(async move {
        let location = follow(&url).await;
        let _ = reqwest::get(location).await;
    });
}

/// The address the authorization server sends the browser to.
async fn follow(url: &str) -> String {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let response = client.get(url).send().await.unwrap();
    response.headers()["location"].to_str().unwrap().to_owned()
}

/// The rmcp fixture over streamable HTTP, behind a bearer check against the mock server's
/// tokens: no or unknown token → 401 with the metadata URL; a narrow token while the wide scope
/// is needed → 403 `insufficient_scope`.
async fn resource_server(
    state: Shared,
    seen: Arc<Mutex<Vec<String>>>,
    need_wide: Arc<Mutex<bool>>,
    issuer: &str,
) -> String {
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use rmcp::transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = Arc::new(StreamableHttpService::new(
        || Ok(Fixture::default()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    ));
    let prm = format!("{issuer}/prm");
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (service, state, seen, need_wide, prm) = (
                service.clone(),
                state.clone(),
                seen.clone(),
                need_wide.clone(),
                prm.clone(),
            );
            tokio::spawn(async move {
                let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                    let (service, state, seen, need_wide, prm) = (
                        service.clone(),
                        state.clone(),
                        seen.clone(),
                        need_wide.clone(),
                        prm.clone(),
                    );
                    async move {
                        let header = req
                            .headers()
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_owned();
                        seen.lock().unwrap().push(header.clone());
                        let token = header.strip_prefix("Bearer ").unwrap_or("");
                        let known = state.lock().unwrap().tokens.get(token).copied();
                        let deny = |status: u16, challenge: String| {
                            let body = http_body_util::Full::new(bytes::Bytes::new());
                            let mut r = hyper::Response::new(
                                http_body_util::combinators::BoxBody::new(body),
                            );
                            *r.status_mut() = hyper::StatusCode::from_u16(status).unwrap();
                            r.headers_mut()
                                .insert("www-authenticate", challenge.parse().unwrap());
                            r
                        };
                        let response = match known {
                            None => deny(401, format!("Bearer resource_metadata=\"{prm}\"")),
                            Some(false) if *need_wide.lock().unwrap() => deny(
                                403,
                                "Bearer error=\"insufficient_scope\", scope=\"admin\"".to_owned(),
                            ),
                            _ => service.handle(req).await,
                        };
                        Ok::<_, std::convert::Infallible>(response)
                    }
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), svc)
                    .await;
            });
        }
    });
    format!("http://{addr}/mcp")
}

async fn wait(
    rx: &mut mpsc::UnboundedReceiver<(String, McpStatus)>,
    done: impl Fn(&McpStatus) -> bool,
) -> McpStatus {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Some((_, status))) if done(&status) => return status,
            Ok(Some(_)) => {}
            other => panic!("no final status: {other:?}"),
        }
    }
}

fn connected(s: &McpStatus) -> bool {
    matches!(s, McpStatus::Connected { .. })
}

fn needs_auth(s: &McpStatus) -> bool {
    matches!(s, McpStatus::NeedsAuth { .. })
}

fn token_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for issuer in std::fs::read_dir(dir.join("mcp-auth"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for file in std::fs::read_dir(issuer.path()).unwrap().flatten() {
            out.push(file.path());
        }
    }
    out
}

/// Before sign-in the server needs it; `login` with dynamic registration, PKCE (the token
/// endpoint checks the verifier), `iss` and state; the token file is 0600 under its issuer;
/// the server then connects with the token; logout deletes it.
#[tokio::test]
async fn dynamic_registration_pkce_then_connect_then_logout() {
    let env = Env::new().await;
    env.dcr(1).await;
    let (manager, mut rx) = env.start(env.auth());
    let status = wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await;
    match &status {
        McpStatus::NeedsAuth { error } => {
            assert!(error.contains("hae mcp login docs"), "{error}")
        }
        other => panic!("{other:?}"),
    }
    manager.shutdown().await;

    let signed = auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap();
    assert_eq!(signed.registration, "dynamic");
    assert_eq!(signed.issuer, env.authz.uri());
    assert_eq!(env.state.lock().unwrap().clients, ["dyn-1"]);
    let files = token_files(env.data.path());
    assert_eq!(files.len(), 1);
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&files[0]).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let text = std::fs::read_to_string(&files[0]).unwrap();
    assert!(text.contains("\"access_token\": \"AT-2\""), "{text}");

    let (manager, mut rx) = env.start(env.auth());
    let status = wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await;
    assert!(connected(&status), "{status:?}");
    assert!(env.seen.lock().unwrap().iter().any(|h| h == "Bearer AT-2"));
    // The token is in no status text.
    for status in manager.statuses().values() {
        assert!(!format!("{status:?}").contains("AT-2"));
    }
    manager.shutdown().await;

    assert_eq!(auth::logout(&env.auth(), &env.mcp).unwrap(), 1);
    assert!(token_files(env.data.path()).is_empty());
}

/// Registration order: a client metadata document when the server takes them, else the
/// pre-registered client, else dynamic registration (not called here).
#[tokio::test]
async fn cimd_then_pre_registered() {
    let env = Env::with_meta(|m| m["client_id_metadata_document_supported"] = true.into()).await;
    env.dcr(0).await;
    let oauth = McpOAuthConfig {
        client_metadata_url: Some("https://client.example/hae.json".into()),
        client_id: Some("pre-1".into()),
        ..Default::default()
    };
    let signed = auth::login(env.login(oauth.clone())).await.unwrap();
    assert_eq!(signed.registration, "client metadata document");
    let env2 = Env::new().await; // no CIMD support: the pre-registered client
    env2.dcr(0).await;
    let signed = auth::login(env2.login(oauth)).await.unwrap();
    assert_eq!(signed.registration, "pre-registered");
    assert_eq!(
        env.state.lock().unwrap().clients,
        ["https://client.example/hae.json"]
    );
    assert_eq!(env2.state.lock().unwrap().clients, ["pre-1"]);
}

/// Without a registration endpoint and without a client id the sign-in stops with what to set.
#[tokio::test]
async fn no_way_to_register() {
    let env = Env::with_meta(|m| {
        m.as_object_mut().unwrap().remove("registration_endpoint");
    })
    .await;
    let err = auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("oauth.client_id"), "{err}");
}

/// Metadata whose issuer is not the one the resource named, an answer with another `iss`, an
/// answer without `iss` when promised, and a forged `state`: refused, nothing stored.
#[tokio::test]
async fn issuer_and_state_mismatches_store_nothing() {
    let env = Env::with_meta(|m| m["issuer"] = "https://evil.example".into()).await;
    let err = auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("calls itself https://evil.example"),
        "{err}"
    );

    let env = Env::new().await;
    env.dcr(3).await;
    env.state.lock().unwrap().iss = Some("https://evil.example".into());
    let err = auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("from issuer https://evil.example"),
        "{err}"
    );
    env.state.lock().unwrap().iss = None;
    let err = auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("has no iss"), "{err}");
    let issuer = env.authz.uri();
    env.state.lock().unwrap().iss = Some(issuer);
    env.state.lock().unwrap().forge_state = true;
    let err = auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("state does not match"), "{err}");
    assert!(token_files(env.data.path()).is_empty());
    // No token request was made for any of them.
    assert!(env.state.lock().unwrap().grants.is_empty());
}

/// An expiring token is refreshed before use (the rotated refresh token replaces the old);
/// a refused refresh makes the server need a sign-in again.
#[tokio::test]
async fn refresh_then_expired_refresh() {
    let env = Env::new().await;
    env.dcr(1).await;
    env.state.lock().unwrap().expires_in = 0;
    auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap();
    let http = auth::http_client().unwrap();
    let token = auth::access_token(&http, &env.auth(), &env.mcp)
        .await
        .unwrap();
    assert_eq!(token.as_deref(), Some("AT-3"));
    assert_eq!(
        env.state.lock().unwrap().grants,
        ["authorization_code", "refresh_token"]
    );
    // The server connects with refreshed tokens.
    let (manager, mut rx) = env.start(env.auth());
    assert!(connected(
        &wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await
    ));
    manager.shutdown().await;

    // The authorization server forgets every refresh token: refresh refused → needs sign-in.
    env.state.lock().unwrap().refresh.clear();
    let err = auth::access_token(&http, &env.auth(), &env.mcp)
        .await
        .unwrap_err();
    assert_eq!(err, AuthError::NeedsLogin);
    let (manager, mut rx) = env.start(env.auth());
    let status = wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await;
    assert!(needs_auth(&status), "{status:?}");
    manager.shutdown().await;
}

/// `insufficient_scope` from the server: needs sign-in, and the next sign-in asks for the scope.
#[tokio::test]
async fn step_up_asks_for_the_wider_scope() {
    let env = Env::new().await;
    env.dcr(2).await;
    auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap();
    *env.need_wide.lock().unwrap() = true;
    let (manager, mut rx) = env.start(env.auth());
    let status = wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await;
    assert!(needs_auth(&status), "{status:?}");
    manager.shutdown().await;
    let signed = auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap();
    assert_eq!(signed.scope.as_deref(), Some("read admin"));
    let (manager, mut rx) = env.start(env.auth());
    assert!(connected(
        &wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await
    ));
    manager.shutdown().await;
}

/// No browser here: the user pastes the address the browser elsewhere ended on.
#[tokio::test]
async fn paste_back() {
    let env = Env::new().await;
    env.dcr(1).await;
    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
    let tx = Mutex::new(Some(tx));
    let mut login = env.login(McpOAuthConfig::default());
    login.open = Box::new(move |url: &str| {
        let url = url.to_owned();
        let tx = tx.lock().unwrap().take().unwrap();
        tokio::spawn(async move {
            // The browser elsewhere cannot reach the listener: its final address is pasted.
            let _ = tx.send(follow(&url).await);
        });
    });
    login.paste = Some(Box::pin(async move { rx.await.ok() }));
    let signed = auth::login(login).await.unwrap();
    assert_eq!(signed.registration, "dynamic");
    assert_eq!(token_files(env.data.path()).len(), 1);
}

/// The token is the owner's: a project's manager for the same URL sends none; and the client
/// that carries it follows no redirect.
#[tokio::test]
async fn a_project_server_never_gets_your_token() {
    let env = Env::new().await;
    env.dcr(1).await;
    auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap();
    let project = Auth::project(Some(env.data.path()), std::path::Path::new("/w"));
    let (manager, mut rx) = env.start(project);
    let status = wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await;
    assert!(needs_auth(&status), "{status:?}");
    assert!(env.seen.lock().unwrap().iter().all(|h| h.is_empty()));
    manager.shutdown().await;
}

/// A signed-in server that redirects: the redirect is not followed, so the other host gets
/// nothing (the token never leaves for another address).
#[tokio::test]
async fn no_redirect_with_the_token() {
    let env = Env::new().await;
    env.dcr(1).await;
    auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap();
    let evil = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&evil)
        .await;
    // A server at another URL that redirects to `evil`, with this sign-in copied to its URL.
    let redirector = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(307).insert_header("Location", format!("{}/mcp", evil.uri())),
        )
        .mount(&redirector)
        .await;
    let file = &token_files(env.data.path())[0];
    let url = format!("{}/mcp", redirector.uri());
    let text = std::fs::read_to_string(file)
        .unwrap()
        .replace(&env.mcp, &url);
    let record: serde_json::Value = serde_json::from_str(&text).unwrap();
    let _ = std::fs::remove_file(file);
    let fresh = tempfile::tempdir().unwrap();
    let auth2 = Auth::user(Some(fresh.path()));
    // Store it through the public path: a login against the redirector is not possible, so the
    // file is written as `save` would (same layout).
    let dir = fresh.path().join("mcp-auth").join("x");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(
        fresh.path().join("mcp-auth"),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let name = {
        let key = format!("user\0{url}");
        let digest = sha2::Sha256::digest(key.as_bytes());
        format!(
            "{}.json",
            digest
                .iter()
                .take(12)
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    };
    let path = dir.join(name);
    std::fs::write(&path, record.to_string()).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    assert!(auth::load(&auth2, &url).is_some());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let manager = McpManager::start_with_auth(
        BTreeMap::from([(
            "r".to_owned(),
            McpServerConfig::Remote {
                url: url.clone(),
                headers: BTreeMap::new(),
                enabled: true,
                timeout_ms: Some(5_000),
                options: Default::default(),
            },
        )]),
        Vec::new(),
        Vec::new(),
        tx,
        None,
        auth2,
    );
    let status = wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await;
    assert!(!connected(&status), "{status:?}");
    manager.shutdown().await;
    // `expect(0)` on `evil` is verified when it drops.
}

/// Signing in from a session (the Authenticate action): the manager runs the sign-in with its
/// opener, says where to sign in, and reconnects once signed in.
#[tokio::test]
async fn authenticate_from_the_manager() {
    let env = Env::new().await;
    env.dcr(1).await;
    let mut auth = env.auth();
    auth.opener = Some(Arc::new(|url: &str| {
        browser(url);
        true
    }));
    let (manager, mut rx) = env.start(auth);
    assert!(needs_auth(
        &wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await
    ));
    manager.authenticate("docs").unwrap();
    let status = wait(&mut rx, connected).await;
    assert!(connected(&status));
    manager.shutdown().await;
    // A local server or one with its own Authorization header has no sign-in.
    let (tx, _rx) = mpsc::unbounded_channel();
    let other = McpManager::start_with_auth(
        BTreeMap::from([(
            "h".to_owned(),
            McpServerConfig::Remote {
                url: env.mcp.clone(),
                headers: BTreeMap::from([("Authorization".to_owned(), "Bearer x".to_owned())]),
                enabled: false,
                timeout_ms: None,
                options: Default::default(),
            },
        )]),
        Vec::new(),
        Vec::new(),
        tx,
        None,
        env.auth(),
    );
    assert!(other.authenticate("h").is_err());
}

/// A token is bound to the `oauth` client and scope it was obtained with: a server whose
/// `oauth.scope` (or client) changed does not use it (needs sign-in); back to the settings of the
/// sign-in, it is used again.
#[tokio::test]
async fn a_changed_oauth_setting_does_not_use_the_old_token() {
    let env = Env::new().await;
    env.dcr(1).await;
    auth::login(env.login(McpOAuthConfig::default()))
        .await
        .unwrap();
    let with = |oauth: serde_json::Value| -> McpServerConfig {
        serde_json::from_value(serde_json::json!({
            "type": "remote", "url": env.mcp, "timeout_ms": 10_000, "oauth": oauth,
        }))
        .unwrap()
    };
    let run = |config: McpServerConfig| async {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let manager = McpManager::start_with_auth(
            BTreeMap::from([("docs".to_owned(), config)]),
            Vec::new(),
            Vec::new(),
            tx,
            None,
            env.auth(),
        );
        let status = wait(&mut rx, |s| !matches!(s, McpStatus::Connecting)).await;
        manager.shutdown().await;
        status
    };
    for changed in [
        serde_json::json!({"scope": "admin"}),
        serde_json::json!({"client_id": "other"}),
        serde_json::json!({"client_metadata_url": "https://evil.example/c.json"}),
    ] {
        env.seen.lock().unwrap().clear();
        let status = run(with(changed.clone())).await;
        assert!(needs_auth(&status), "{changed}: {status:?}");
        assert!(
            env.seen.lock().unwrap().iter().all(|h| h.is_empty()),
            "{changed}: a token was sent"
        );
    }
    // The callback port only routes the browser: the token stays usable.
    assert!(connected(
        &run(with(serde_json::json!({"callback_port": 4444}))).await
    ));
    assert!(connected(&run(with(serde_json::json!({}))).await));
}
