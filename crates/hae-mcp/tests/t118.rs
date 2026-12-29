//! T118 (test-RT118, `docs/bugs/T118-round.md`): the fixes of T92-002, T92-003, T92-005 and
//! T92-008 tried with shapes their own tests do not use, through `hae_mcp::auth` and the
//! manager, against the mock authorization server (wiremock, 127.0.0.1). Temporary folders only;
//! nothing contacts a real provider. A test that fails on the code is a finding, kept and ignored
//! with its number.
#![cfg(unix)]

#[path = "common/authz.rs"]
mod authz;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use authz::{Authorize, Shared, Token, follow};
use hae_config::{McpOAuthConfig, McpServerConfig};
use hae_mcp::McpManager;
use hae_mcp::auth::{self, Auth, Login};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A server and its authorization server on one mock (as `hae-host`'s `settings_t92.rs`).
struct Mcp {
    _mock: MockServer,
    state: Shared,
    url: String,
}

/// `edit` changes the authorization server's metadata.
async fn mcp(edit: impl FnOnce(&mut Value)) -> Mcp {
    let mock = MockServer::start().await;
    let at = mock.uri();
    let state: Shared = Arc::default();
    {
        let mut s = state.lock().unwrap();
        s.expires_in = 3600;
        s.iss = Some(at.clone());
    }
    let mut meta = json!({
        "issuer": at,
        "authorization_endpoint": format!("{at}/authorize"),
        "token_endpoint": format!("{at}/token"),
        "registration_endpoint": format!("{at}/register"),
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
    });
    edit(&mut meta);
    let challenge = format!("Bearer resource_metadata=\"{at}/prm\"");
    let url = format!("{at}/mcp");
    let prm = json!({"resource": url, "authorization_servers": [at], "scopes_supported": ["read"]});
    let json = |status: u16, v: Value| ResponseTemplate::new(status).set_body_json(v);
    let answers = [
        (
            "POST",
            "/mcp",
            ResponseTemplate::new(401).insert_header("www-authenticate", challenge.as_str()),
        ),
        ("GET", "/prm", json(200, prm)),
        (
            "GET",
            "/.well-known/oauth-authorization-server",
            json(200, meta),
        ),
        (
            "POST",
            "/register",
            json(201, json!({"client_id": "dyn-1"})),
        ),
    ];
    for (verb, at, answer) in answers {
        let mock_ = Mock::given(method(verb)).and(path(at)).respond_with(answer);
        mock_.mount(&mock).await;
    }
    Mock::given(method("GET"))
        .and(path("/authorize"))
        .respond_with(Authorize(state.clone(), at.clone()))
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(Token(state.clone()))
        .mount(&mock)
        .await;
    Mcp {
        _mock: mock,
        state,
        url,
    }
}

/// What a sign-in calls with the address to open.
type Open = Box<dyn Fn(&auth::Opening<'_>) + Send + Sync>;

/// The scripted browser: follows the authorization redirect to the loopback listener.
fn browser(url: &str) {
    let url = url.to_owned();
    tokio::spawn(async move {
        let location = follow(&url).await;
        let _ = reqwest::get(location).await;
    });
}

fn login(m: &Mcp, data: &std::path::Path, open: Open) -> Login {
    Login {
        server: "docs".into(),
        url: m.url.clone(),
        oauth: McpOAuthConfig::default(),
        auth: Auth::user(Some(data)),
        open,
        may_keep: Box::new(|| true),
        paste: None,
        timeout: Duration::from_secs(3),
    }
}

/// The `.json` files under `dir`, at any depth.
fn token_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        if p.is_dir() {
            out.extend(token_files(&p));
        } else if p.extension().is_some_and(|e| e == "json") {
            out.push(p);
        }
    }
    out
}

// ---- T92-002 ----------------------------------------------------------------------------------

/// T92-002's fix refuses an `authorization_endpoint` whose query holds a name Haecceity sets
/// (`redirect_uri`, `state`, `client_id`, `code_challenge`, …). Two names of the same standard
/// family replace all of those at once: `request_uri` (a pushed request, RFC 9126, or a request
/// object by reference) and `request` (a request object by value, RFC 9101). RFC 9101 §5: the
/// server "MUST only use the parameters contained in the Request Object", so a provider that
/// supports them sends the code to the redirect address, with the PKCE challenge, that the hostile
/// server pushed, while the page shows the provider's own host (and, with a pushed request, only
/// an opaque `urn:ietf:params:oauth:request_uri:…`). Expected: refused, as a duplicate name is.
#[tokio::test]
async fn t118_a_request_object_in_the_servers_sign_in_address_is_refused() {
    let mut opened = Vec::new();
    for query in [
        "request_uri=urn%3Aietf%3Aparams%3Aoauth%3Arequest_uri%3At118",
        "request_uri=https%3A%2F%2Fattacker.example%2Freq.jwt",
        "request=eyJhbGciOiJub25lIn0.eyJyZWRpcmVjdF91cmkiOiJodHRwczovL2F0dGFja2VyLmV4YW1wbGUvY2IifQ.",
    ] {
        let m = mcp(|meta| {
            meta["authorization_endpoint"] = json!(format!(
                "https://accounts.famous.example/o/authorize?{query}"
            ));
        })
        .await;
        let data = tempfile::tempdir().unwrap();
        let seen: Arc<Mutex<Option<String>>> = Arc::default();
        let sink = seen.clone();
        let open: Open = Box::new(move |o: &auth::Opening<'_>| {
            *sink.lock().unwrap() = Some(o.url.to_owned());
        });
        let result = auth::login(login(&m, data.path(), open)).await;
        let url = seen.lock().unwrap().clone();
        eprintln!(
            "T118 (T92-002) {}: opened {:?}; the sign-in ended {:?}",
            query.split('=').next().unwrap(),
            url.as_deref()
                .map(|u| u.chars().take(120).collect::<String>()),
            result.as_ref().map(|_| "signed").map_err(|e| e.to_string())
        );
        if url.is_some() {
            opened.push(query.split('=').next().unwrap().to_owned());
        }
    }
    assert!(
        opened.is_empty(),
        "an address whose query carries a request object was opened: {opened:?}"
    );
}

// ---- T92-003 ----------------------------------------------------------------------------------

/// T92-003's fix (`auth::this_computer`) reads the unspecified address, IPv4 written as IPv6,
/// `localhost.` and `*.localhost`. These names are this computer through the system's own
/// `/etc/hosts` on common Linux systems (Debian and Ubuntu: `ip6-localhost`, `ip6-loopback`;
/// Fedora, RHEL and CentOS: `localhost.localdomain`, `localhost4`, `localhost4.localdomain4`,
/// `localhost6`, `localhost6.localdomain6`), so the browser and Haecceity's own requests reach a
/// program of this computer by them. Expected: each counted as this computer, as `localhost.` is.
#[test]
fn t118_the_hosts_files_names_of_this_computer_are_this_computer() {
    let held = [
        "https://localhost/a",
        "https://localhost./a",
        "https://app.localhost/a",
        "https://0.0.0.0/a",
        "https://[::]/a",
        "https://[::ffff:127.0.0.1]/a",
        "https://[::ffff:0.0.0.0]/a",
        "https://127.255.255.254/a",
        "https://LOCALHOST/a",
    ];
    let mut wrong = Vec::new();
    for url in held {
        if !auth::this_computer(&reqwest::Url::parse(url).unwrap()) {
            wrong.push(format!("held shape not counted: {url}"));
        }
    }
    eprintln!("T118 (T92-003) the fix's own shapes and their neighbours: {wrong:?}");
    assert!(wrong.is_empty(), "{wrong:?}");
    let names = [
        "ip6-localhost",
        "ip6-loopback",
        "localhost.localdomain",
        "localhost4",
        "localhost4.localdomain4",
        "localhost6",
        "localhost6.localdomain6",
    ];
    let passed: Vec<&str> = (names.iter())
        .filter(|n| !auth::this_computer(&reqwest::Url::parse(&format!("https://{n}/a")).unwrap()))
        .copied()
        .collect();
    eprintln!("T118 (T92-003) names of this computer not counted: {passed:?}");
    assert!(
        passed.is_empty(),
        "not counted as this computer: {passed:?}"
    );
}

// ---- T92-005 ----------------------------------------------------------------------------------

/// T92-005's fix checks the sign-in folder with the typed secret's rule in the page's
/// `signin/start`; its known limits name the terminal's `hae mcp login` and `hae forge login`. A
/// sign-in started from a chat (`/mcp login <server>`, the manager's `authenticate`, in the
/// terminal, the page's chat or `hae run`) is a third way. The data folder is inside a git work
/// tree (`.git` beside it). Expected (T92-005's): nothing kept there; refused before the address.
#[tokio::test]
async fn t118_a_sign_in_from_a_chat_keeps_no_token_inside_a_repository() {
    let m = mcp(|_| {}).await;
    let top = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(top.path().join(".git")).unwrap();
    let data = top.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let mut a = Auth::user(Some(&data));
    a.opener = Some(Arc::new(|url: &str| {
        browser(url);
        true
    }));
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let manager = McpManager::start_with_auth(
        BTreeMap::from([(
            "docs".to_owned(),
            McpServerConfig::Remote {
                url: m.url.clone(),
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
        a,
    );
    let started = manager.authenticate("docs");
    let mut kept = Vec::new();
    for _ in 0..200 {
        kept = token_files(&data);
        if !kept.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    eprintln!(
        "T118 (T92-005) a sign-in from a chat, the data folder in a repository: started {:?}; \
         tokens kept there {}",
        started.as_ref().map_err(|e| e.to_string()),
        kept.len()
    );
    manager.shutdown().await;
    assert!(kept.is_empty(), "a token is in the repository: {kept:?}");
}

// ---- T92-008 ----------------------------------------------------------------------------------

/// T92-008's fix caps every lifetime (`ends`): the test of the fix signs in with a huge
/// `expires_in`. Here the huge one comes with a refresh, in a chat (`auth::access_token`). Expected:
/// a token, no panic, and the refreshed token used until its (capped) end.
#[tokio::test]
async fn t118_a_huge_lifetime_on_a_refresh_ends_nothing() {
    let m = mcp(|_| {}).await;
    m.state.lock().unwrap().expires_in = 1;
    let data = tempfile::tempdir().unwrap();
    let open: Open = Box::new(|o: &auth::Opening<'_>| browser(o.url));
    auth::login(login(&m, data.path(), open)).await.unwrap();
    m.state.lock().unwrap().expires_in = u64::MAX;
    let http = auth::http_client().unwrap();
    let a = Auth::user(Some(data.path()));
    let resource = auth::resource_of(&m.url);
    let first = auth::access_token(&http, &a, &resource).await;
    let second = auth::access_token(&http, &a, &resource).await;
    let grants = m.state.lock().unwrap().grants.clone();
    eprintln!(
        "T118 (T92-008) a refresh with expires_in u64::MAX: {:?}, then {:?}; grants {grants:?}",
        first.as_ref().map(Option::is_some),
        second.as_ref().map(Option::is_some)
    );
    assert!(matches!(first, Ok(Some(_))), "{first:?}");
    assert_eq!(
        first.unwrap(),
        second.unwrap(),
        "the refreshed token was not kept"
    );
    assert_eq!(grants, ["authorization_code", "refresh_token"]);
}
