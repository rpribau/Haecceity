//! GT3 (docs/design/V0.3.1.md §3.6): the Gitea sign-in against GT1's fake Gitea. A test task
//! plays the browser: it requests the authorize address and follows the 303 to the listener.
//! The code, the verifier and both tokens are planted strings that appear in no error. No real
//! host.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hae_fixture_forge::{
    FORGEJO_VERSION, FakeForge, GITEA_ACCESS_TOKEN, GITEA_CLIENT_ID, GITEA_REFRESH_TOKEN,
};
use hae_forge::ForgeError;
use hae_forge::auth::{self, PkceLogin, StoredToken};
use hae_forge::host::{self, HostRule};

fn plain_rule(f: &FakeForge) -> HostRule {
    let host = f.url().trim_start_matches("http://").to_owned();
    host::rule(&host, None).unwrap()
}

fn login_of(f: &FakeForge) -> PkceLogin {
    PkceLogin {
        base: f.url(),
        client_id: GITEA_CLIENT_ID.to_owned(),
        rule: plain_rule(f),
        timeout: Duration::from_secs(20),
    }
}

/// The browser: requests `address` (after `edit`), following the redirect to the listener.
fn browser(
    client: reqwest::Client,
    edit: fn(String) -> String,
) -> (impl FnOnce(&str), Arc<Mutex<Option<String>>>) {
    let seen = Arc::new(Mutex::new(None));
    let keep = seen.clone();
    let open = move |address: &str| {
        *keep.lock().unwrap() = Some(address.to_owned());
        let address = edit(address.to_owned());
        tokio::spawn(async move {
            let _ = client.get(address).send().await;
        });
    };
    (open, seen)
}

fn same(a: String) -> String {
    a
}

fn param(address: &str, name: &str) -> String {
    url::Url::parse(address)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

fn no_secret(text: &str) {
    for secret in [GITEA_ACCESS_TOKEN, GITEA_REFRESH_TOKEN, "fake-gitea-code-"] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[tokio::test]
async fn the_happy_path_sends_the_challenge_and_returns_the_pair() {
    let f = FakeForge::start_gitea().await;
    let (open, seen) = browser(reqwest::Client::new(), same);
    let token = auth::gitea_login(&login_of(&f), open, None).await.unwrap();
    assert_eq!(token.access_token, GITEA_ACCESS_TOKEN);
    assert_eq!(token.refresh_token.as_deref(), Some(GITEA_REFRESH_TOKEN));
    assert_eq!(token.expires_in, Some(3600));

    let address = seen.lock().unwrap().clone().unwrap();
    assert!(address.starts_with(&format!("{}/login/oauth/authorize?", f.url())));
    assert_eq!(param(&address, "code_challenge_method"), "S256");
    assert_eq!(param(&address, "scope"), auth::GITEA_SCOPES);
    assert_eq!(param(&address, "client_id"), GITEA_CLIENT_ID);
    assert_eq!(param(&address, "response_type"), "code");
    assert!(param(&address, "redirect_uri").starts_with("http://127.0.0.1:"));
    assert!(param(&address, "redirect_uri").ends_with("/callback"));
    let challenge = param(&address, "code_challenge");
    assert_eq!(challenge.len(), 43, "{address}");

    let seen = f.seen();
    let exchange = seen
        .iter()
        .find(|s| s.uri == "/login/oauth/access_token")
        .unwrap();
    // The verifier goes only in the exchange, and it is the challenge's.
    let verifier = url::form_urlencoded::parse(exchange.body.as_bytes())
        .find(|(k, _)| k == "code_verifier")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    assert_eq!(hae_fixture_forge::s256(&verifier), challenge);
    assert!(!address.contains(&verifier));
    assert!(!exchange.body.contains("client_secret"));
    // The version was asked before the browser opened, without a token.
    assert_eq!(seen[0].uri, "/api/v1/version");
    assert_eq!(seen[0].authorization, None);
}

#[tokio::test]
async fn the_fake_refuses_a_public_client_without_a_challenge() {
    let f = FakeForge::start_gitea().await;
    let url = format!(
        "{}/login/oauth/authorize?client_id={GITEA_CLIENT_ID}&redirect_uri=http://127.0.0.1:9/callback&response_type=code&state=s",
        f.url()
    );
    let answer = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .get(url)
        .send()
        .await
        .unwrap();
    let to = answer.headers()["location"].to_str().unwrap().to_owned();
    assert!(to.contains("PKCE"), "{to}");
}

#[tokio::test]
async fn a_wrong_state_sends_nothing() {
    let f = FakeForge::start_gitea().await;
    let (open, _) = browser(reqwest::Client::new(), |a| {
        a.replace("&state=", "&state=guessed")
    });
    let err = auth::gitea_login(&login_of(&f), open, None)
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("state does not match"), "{text}");
    no_secret(&text);
    assert!(
        f.seen()
            .iter()
            .all(|s| s.uri != "/login/oauth/access_token"),
        "the code was exchanged"
    );
}

#[tokio::test]
async fn a_pasted_address_signs_in() {
    let f = FakeForge::start_gitea().await;
    // The browser ran elsewhere: the person pastes where it ended, the listener sees nothing.
    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
    let no_follow = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let open = move |address: &str| {
        let address = address.to_owned();
        tokio::spawn(async move {
            let answer = no_follow.get(address).send().await.unwrap();
            let to = answer.headers()["location"].to_str().unwrap().to_owned();
            let _ = tx.send(to);
        });
    };
    let paste: auth::Paste = Box::pin(async move { rx.await.ok() });
    let token = auth::gitea_login(&login_of(&f), open, Some(paste))
        .await
        .unwrap();
    assert_eq!(token.access_token, GITEA_ACCESS_TOKEN);
}

#[tokio::test]
async fn two_sign_ins_listen_on_two_ports() {
    let f = FakeForge::start_gitea().await;
    let mut ports = Vec::new();
    for _ in 0..2 {
        let (open, seen) = browser(reqwest::Client::new(), same);
        auth::gitea_login(&login_of(&f), open, None).await.unwrap();
        let address = seen.lock().unwrap().clone().unwrap();
        ports.push(param(&address, "redirect_uri"));
    }
    assert_ne!(ports[0], ports[1]);
}

#[tokio::test]
async fn the_discovery_documents_host_receives_nothing() {
    let elsewhere = FakeForge::start_gitea().await;
    let f = FakeForge::start_gitea().await;
    f.with(|s| s.gitea.root_url = format!("{}/", elsewhere.url()));
    let (open, _) = browser(reqwest::Client::new(), same);
    auth::gitea_login(&login_of(&f), open, None).await.unwrap();
    assert!(elsewhere.seen().is_empty(), "{:?}", elsewhere.seen());
}

#[tokio::test]
async fn forgejo_and_old_gitea_are_refused_before_the_browser() {
    for version in [FORGEJO_VERSION, "1.22.6"] {
        let f = FakeForge::start_gitea().await;
        f.with(|s| s.gitea.version = version.to_owned());
        let opened = Arc::new(Mutex::new(false));
        let flag = opened.clone();
        let err = auth::gitea_login(
            &login_of(&f),
            move |_: &str| *flag.lock().unwrap() = true,
            None,
        )
        .await
        .unwrap_err();
        let text = err.to_string();
        assert!(
            text.contains("Forgejo") || text.contains("older than 1.23"),
            "{text}"
        );
        assert!(text.contains("--pat-env"), "{text}");
        assert!(!*opened.lock().unwrap(), "the browser opened for {version}");
        assert!(f.seen().iter().all(|s| !s.uri.starts_with("/login/")));
    }
}

#[tokio::test]
async fn behind_sign_in_the_version_is_checked_with_the_token_and_the_grant_named() {
    let f = FakeForge::start_gitea().await;
    f.with(|s| {
        s.gitea.require_signin_view = true;
        s.gitea.version = FORGEJO_VERSION.to_owned();
    });
    let (open, _) = browser(reqwest::Client::new(), same);
    let err = auth::gitea_login(&login_of(&f), open, None)
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("Forgejo"), "{text}");
    assert!(text.contains("Settings › Applications"), "{text}");
    no_secret(&text);
    let asked = f
        .seen()
        .into_iter()
        .filter(|s| s.uri == "/api/v1/version")
        .map(|s| s.authorization.is_some())
        .collect::<Vec<_>>();
    assert_eq!(asked, [false, true]);
}

#[tokio::test]
async fn a_refused_grant_is_named_and_nothing_returned() {
    let f = FakeForge::start_gitea().await;
    let (open, _) = browser(reqwest::Client::new(), |a| {
        a.replace("code_challenge_method=S256", "code_challenge_method=bogus")
    });
    let err = auth::gitea_login(&login_of(&f), open, None)
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("refused the sign-in"), "{text}");
    assert!(text.contains("unsupported code challenge method"), "{text}");
    assert!(
        f.seen()
            .iter()
            .all(|s| s.uri != "/login/oauth/access_token")
    );
}

/// A sign-in saved as expired, for the refresh tests.
async fn signed_in_and_expired(f: &FakeForge, dir: &std::path::Path) -> StoredToken {
    let (open, _) = browser(reqwest::Client::new(), same);
    let token = auth::gitea_login(&login_of(f), open, None).await.unwrap();
    let mut stored = auth::stored("gitea.test", "alice", token, 0);
    stored.expires_at = Some(1);
    auth::save(dir, &stored).unwrap();
    stored
}

#[tokio::test]
async fn refresh_keeps_the_new_refresh_token() {
    let f = FakeForge::start_gitea().await;
    let dir = tempfile::tempdir().unwrap();
    signed_in_and_expired(&f, dir.path()).await;
    let fresh = auth::fresh(
        dir.path(),
        "gitea.test",
        &f.url(),
        Some(GITEA_CLIENT_ID),
        &plain_rule(&f),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fresh.access_token, format!("{GITEA_ACCESS_TOKEN}-2"));
    let kept = auth::load(dir.path(), "gitea.test").unwrap();
    assert_eq!(kept.refresh_token, Some(format!("{GITEA_REFRESH_TOKEN}-2")));
    assert!(kept.expires_at.unwrap() > 1_000_000);
    // The lock file sits beside the token file and is private.
    let lock = dir.path().join("forge-auth/gitea.test/alice.lock");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&lock).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(lock.is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_refreshes_at_once_with_invalidation_both_stay_signed_in() {
    let f = FakeForge::start_gitea().await;
    f.with(|s| s.gitea.invalidate_refresh_tokens = true);
    let dir = tempfile::tempdir().unwrap();
    signed_in_and_expired(&f, dir.path()).await;
    let run = || {
        let (dir, url, rule) = (dir.path().to_owned(), f.url(), plain_rule(&f));
        tokio::spawn(async move {
            auth::fresh(&dir, "gitea.test", &url, Some(GITEA_CLIENT_ID), &rule).await
        })
    };
    let (a, b) = (run(), run());
    let (a, b) = (a.await.unwrap().unwrap(), b.await.unwrap().unwrap());
    assert_eq!(a.unwrap().access_token, b.unwrap().access_token);
    let refreshes = f
        .seen()
        .iter()
        .filter(|s| s.body.contains("grant_type=refresh_token"))
        .count();
    assert_eq!(refreshes, 1);
    assert!(!auth::load(dir.path(), "gitea.test").unwrap().refused);
}

#[tokio::test]
async fn a_dead_refresh_token_marks_the_sign_in() {
    let f = FakeForge::start_gitea().await;
    let dir = tempfile::tempdir().unwrap();
    let mut stored = signed_in_and_expired(&f, dir.path()).await;
    stored.refresh_token = Some("not-a-refresh-token".into());
    auth::save(dir.path(), &stored).unwrap();
    let err = auth::fresh(
        dir.path(),
        "gitea.test",
        &f.url(),
        Some(GITEA_CLIENT_ID),
        &plain_rule(&f),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ForgeError::NeedsLogin), "{err}");
    assert!(auth::load(dir.path(), "gitea.test").unwrap().refused);
}

#[cfg(unix)]
#[tokio::test]
async fn a_lock_file_that_is_a_link_is_refused() {
    let f = FakeForge::start_gitea().await;
    let dir = tempfile::tempdir().unwrap();
    signed_in_and_expired(&f, dir.path()).await;
    let target = dir.path().join("elsewhere");
    std::fs::write(&target, "keep").unwrap();
    std::os::unix::fs::symlink(&target, dir.path().join("forge-auth/gitea.test/alice.lock"))
        .unwrap();
    let err = auth::fresh(
        dir.path(),
        "gitea.test",
        &f.url(),
        Some(GITEA_CLIENT_ID),
        &plain_rule(&f),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("sign-in lock"), "{err}");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
    assert!(f.seen().iter().all(|s| !s.body.contains("refresh_token")));
}

#[tokio::test]
async fn the_sign_in_over_tls_through_the_host_rule() {
    let f = FakeForge::start_tls().await;
    let host = f.url().trim_start_matches("https://").to_owned();
    let config = hae_config::ForgeConfig {
        kind: Some("gitea".into()),
        allow_private: true,
        ca_file: Some(FakeForge::root_pem_path().display().to_string()),
        ..Default::default()
    };
    let rule = host::rule(&host, Some(&config)).unwrap();
    let root = std::fs::read(FakeForge::root_pem_path()).unwrap();
    let browser_client = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(&root).unwrap())
        .build()
        .unwrap();
    let (open, _) = browser(browser_client, same);
    let login = PkceLogin {
        base: f.url(),
        client_id: GITEA_CLIENT_ID.to_owned(),
        rule,
        timeout: Duration::from_secs(20),
    };
    let token = auth::gitea_login(&login, open, None).await.unwrap();
    assert_eq!(token.access_token, GITEA_ACCESS_TOKEN);
    // Without the opt-in the rule refuses before anything is sent.
    let refused = host::rule(
        &host,
        Some(&hae_config::ForgeConfig {
            allow_private: false,
            ..config
        }),
    )
    .unwrap();
    let before = f.seen().len();
    let err = auth::gitea_login(
        &PkceLogin {
            rule: refused,
            ..login
        },
        |_: &str| panic!("the browser opened"),
        None,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("It is on my own network"), "{err}");
    assert_eq!(f.seen().len(), before);
}

/// The login step (`GET /api/v1/user`) with a token that lacks `read:user` names the scope.
#[tokio::test]
async fn a_missing_scope_answer_names_the_scope() {
    use hae_forge::Forge;
    let f = FakeForge::start_gitea().await;
    let narrow = "eyJhbGciOiJSUzI1NiJ9.eyJuYXJyb3cifQ.fake-gitea-narrow";
    f.with(|s| {
        s.tokens.insert(narrow.into(), "alice".into());
        s.gitea
            .scopes
            .insert(narrow.into(), "read:repository".into());
    });
    let gitea = hae_forge::gitea::Gitea::new("gitea.test", Some(format!("{}/api/v1", f.url())))
        .with_rule(plain_rule(&f))
        .with_token(Some(narrow.into()));
    let text = gitea.whoami().await.unwrap_err().to_string();
    assert!(text.contains("read:user"), "{text}");
    assert!(!text.contains(narrow), "{text}");
}
