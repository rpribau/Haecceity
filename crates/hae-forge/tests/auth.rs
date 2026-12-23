//! Sign-in against the fake forge (docs/design/KNOWLEDGE-CORE-2.md §3.5, §9.2, T12): the device
//! flow, refresh of expiring tokens, the token files (0600, links and loose files ignored,
//! refused tokens), logout, and which adapter a host gets. No real host.

use hae_fixture_forge::{CLIENT_ID, DEVICE_TOKEN, FakeForge, REFRESH_TOKEN};
use hae_forge::auth::{self, StoredToken};
use hae_forge::github::GitHub;
use hae_forge::{Forge, ForgeError};

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn token(access: &str, expires_at: Option<u64>) -> StoredToken {
    StoredToken {
        host: "github.com".into(),
        login: "alice".into(),
        access_token: access.into(),
        refresh_token: Some(REFRESH_TOKEN.into()),
        expires_at,
        refresh_expires_at: None,
        scope: None,
        refused: false,
    }
}

#[tokio::test]
async fn device_flow_to_a_token() {
    let forge = FakeForge::start().await;
    forge.with(|s| s.device_script = ["authorization_pending".to_owned()].into());
    let code = auth::request_code(&forge.url(), CLIENT_ID, auth::GITHUB_SCOPES)
        .await
        .unwrap();
    assert_eq!(code.user_code, "WDJB-MJHT");
    assert_eq!(code.expires_in, 900);
    let got = auth::poll(&forge.url(), CLIENT_ID, &code).await.unwrap();
    assert_eq!(got.access_token, DEVICE_TOKEN);
    let seen = forge.seen();
    assert_eq!(seen.len(), 3, "one code request and two polls");
    assert!(
        seen.iter()
            .all(|s| s.accept.as_deref() == Some("application/json"))
    );
    assert!(
        seen[0].body.contains("scope=repo+read%3Aorg"),
        "{}",
        seen[0].body
    );
    assert!(
        seen[1]
            .body
            .contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code")
    );
    assert!(!seen[1].body.contains("client_secret"));
}

#[tokio::test]
async fn device_flow_refusals() {
    let forge = FakeForge::start().await;
    let e = auth::request_code(&forge.url(), "Iv1.unknown", auth::GITHUB_SCOPES)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("client id"), "{e}");
    let code = auth::request_code(&forge.url(), CLIENT_ID, auth::GITHUB_SCOPES)
        .await
        .unwrap();
    forge.with(|s| s.device_script = ["access_denied".to_owned()].into());
    let e = auth::poll(&forge.url(), CLIENT_ID, &code)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("cancelled"), "{e}");
    forge.with(|s| s.device_script = ["expired_token".to_owned()].into());
    let e = auth::poll(&forge.url(), CLIENT_ID, &code)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("expired"), "{e}");
    // The OAuth host is checked like the API: no plain HTTP to another machine.
    assert!(matches!(
        auth::request_code("http://github.com", CLIENT_ID, "").await,
        Err(ForgeError::Failed(_))
    ));
}

#[tokio::test]
async fn an_expiring_token_is_refreshed_and_kept() {
    let forge = FakeForge::start().await;
    forge.with(|s| s.expiring = true);
    let data = tempfile::tempdir().unwrap();
    // A stored token about to expire whose access token the forge no longer knows.
    auth::save(data.path(), &token("ghu_old", Some(now() + 10))).unwrap();
    let gh = GitHub::new("github.com", Some(forge.url())).with_store(
        Some(data.path()),
        Some(forge.url()),
        Some(CLIENT_ID.into()),
    );
    assert_eq!(gh.whoami().await.unwrap().login, "alice");
    let kept = auth::load(data.path(), "github.com").unwrap();
    assert_eq!(kept.access_token, DEVICE_TOKEN);
    assert_eq!(
        kept.refresh_token.as_deref(),
        Some(&*format!("{REFRESH_TOKEN}-1"))
    );
    assert!(kept.expires_at.unwrap() >= now() + 28_000);
    let refresh = &forge.seen()[0];
    assert!(
        refresh.body.contains("grant_type=refresh_token"),
        "{}",
        refresh.body
    );
    assert!(!refresh.body.contains("client_secret"));

    // Without the app's client id there is no refresh: sign in again. (A fresh data directory:
    // a cached `/user` would answer for an hour without asking.)
    let data = tempfile::tempdir().unwrap();
    auth::save(data.path(), &token("ghu_old", Some(now()))).unwrap();
    let gh = GitHub::new("github.com", Some(forge.url())).with_store(
        Some(data.path()),
        Some(forge.url()),
        None,
    );
    assert!(matches!(gh.whoami().await, Err(ForgeError::NeedsLogin)));
}

#[tokio::test]
async fn a_refused_token_is_marked_and_not_sent_again() {
    let forge = FakeForge::start().await;
    let data = tempfile::tempdir().unwrap();
    auth::save(data.path(), &token("ghu_revoked", None)).unwrap();
    let gh = GitHub::new("github.com", Some(forge.url())).with_store(
        Some(data.path()),
        Some(forge.url()),
        None,
    );
    assert!(matches!(gh.whoami().await, Err(ForgeError::NeedsLogin)));
    assert!(auth::load(data.path(), "github.com").unwrap().refused);
    let n = forge.seen().len();
    assert!(matches!(gh.whoami().await, Err(ForgeError::NeedsLogin)));
    assert_eq!(forge.seen().len(), n);
}

/// T58-008: a request read `old`, another process signed in again (`new`), then the 401 for `old` arrived.
/// The newer sign-in must not be replaced by the refused copy of the old one.
#[tokio::test]
async fn a_401_does_not_overwrite_a_newer_sign_in() {
    let data = tempfile::tempdir().unwrap();
    auth::save(data.path(), &token("ghu_old", None)).unwrap();
    let read_by_request = auth::load(data.path(), "github.com").unwrap();
    auth::save(data.path(), &token("ghu_new", None)).unwrap();
    auth::mark_refused(data.path(), &read_by_request).await;
    let now = auth::load(data.path(), "github.com").unwrap();
    assert_eq!(now.access_token, "ghu_new");
    assert!(!now.refused);
    // The token that is on disk and was refused is still marked.
    auth::mark_refused(data.path(), &token("ghu_new", None)).await;
    assert!(auth::load(data.path(), "github.com").unwrap().refused);
}

#[cfg(unix)]
#[test]
fn token_files_are_private_and_loose_ones_ignored() {
    use std::os::unix::fs::PermissionsExt;
    let data = tempfile::tempdir().unwrap();
    let path = auth::save(data.path(), &token("ghu_x", None)).unwrap();
    assert_eq!(path, auth::token_path(data.path(), "github.com", "alice"));
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert!(auth::load(data.path(), "GitHub.com").is_some());
    // A file others can read is not used; nor is a link.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(auth::load(data.path(), "github.com").is_none());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let elsewhere = data.path().join("elsewhere.json");
    std::fs::rename(&path, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
    assert!(auth::load(data.path(), "github.com").is_none());
    // A login or host that is not one file name is never written.
    let mut bad = token("ghu_x", None);
    bad.login = "../../evil".into();
    assert!(auth::save(data.path(), &bad).is_err());
    // `Display` never shows the token.
    assert_eq!(token("ghu_secret", None).to_string(), "github.com/alice");
}

#[test]
fn logout_removes_tokens_and_cache() {
    let data = tempfile::tempdir().unwrap();
    auth::save(data.path(), &token("ghu_x", None)).unwrap();
    std::fs::create_dir_all(data.path().join("forge-cache/github.com")).unwrap();
    assert_eq!(auth::logout(data.path(), "github.com").unwrap(), 1);
    assert!(!data.path().join("forge-auth/github.com").exists());
    assert!(!data.path().join("forge-cache/github.com").exists());
    assert_eq!(auth::logout(data.path(), "github.com").unwrap(), 0);
    assert_eq!(auth::logout(data.path(), "../x").unwrap(), 0);
}

#[test]
fn which_adapter_a_host_gets() {
    use hae_config::ForgeConfig;
    let kind = |k: &str| ForgeConfig {
        kind: Some(k.into()),
        ..ForgeConfig::default()
    };
    let gh = hae_forge::adapter("github.com", None, None).unwrap();
    assert_eq!(gh.kind(), hae_forge::ForgeKind::GitHub);
    assert_eq!(gh.host(), "github.com");
    let ghes = hae_forge::adapter("ghe.corp.com", Some(&kind("github")), None).unwrap();
    assert_eq!(ghes.host(), "ghe.corp.com");
    for (host, config) in [
        ("gitlab.com", None),
        ("ghe.corp.com", None),
        ("gitlab.com", Some(kind("gitlab"))),
    ] {
        assert!(
            matches!(
                hae_forge::adapter(host, config.as_ref(), None),
                Err(ForgeError::Unsupported)
            ),
            "{host}"
        );
    }
    // 0.3.1 GT2: `kind: "gitea"` (any case) is the Gitea adapter; never inferred from the host.
    for k in ["gitea", "Gitea"] {
        let gitea = hae_forge::adapter("codeberg.org", Some(&kind(k)), None).unwrap();
        assert_eq!(gitea.kind(), hae_forge::ForgeKind::Gitea);
    }
    assert!(matches!(
        hae_forge::adapter("gitea.com", None, None),
        Err(ForgeError::Unsupported)
    ));
    assert!(matches!(
        hae_forge::adapter("../etc", None, None),
        Err(ForgeError::Failed(_))
    ));
    assert_eq!(
        hae_forge::github::api_base("github.com"),
        "https://api.github.com"
    );
    assert_eq!(
        hae_forge::github::api_base("ghe.corp.com"),
        "https://ghe.corp.com/api/v3"
    );
    assert_eq!(auth::oauth_base("github.com"), "https://github.com");
}

/// dev-OAUTH: Haecceity's own app is the default for `github.com` exactly; the user config's
/// `forge.<host>.client_id` wins; no other host gets it.
#[test]
fn the_default_app_is_for_github_com_only() {
    use hae_config::ForgeConfig;
    use hae_forge::github::{GITHUB_COM_CLIENT_ID, client_id};
    let own = ForgeConfig {
        client_id: Some(CLIENT_ID.into()),
        ..ForgeConfig::default()
    };
    let ghes = ForgeConfig {
        kind: Some("github".into()),
        ..ForgeConfig::default()
    };
    for host in ["github.com", "GitHub.COM"] {
        assert_eq!(client_id(host, None).as_deref(), Some(GITHUB_COM_CLIENT_ID));
        assert_eq!(
            client_id(host, Some(&ghes)).as_deref(),
            Some(GITHUB_COM_CLIENT_ID)
        );
        assert_eq!(client_id(host, Some(&own)).as_deref(), Some(CLIENT_ID));
    }
    for host in [
        "ghe.corp.com",
        "github.com.evil.example",
        "api.github.com",
        "gist.github.com",
    ] {
        assert_eq!(client_id(host, None), None, "{host}");
        assert_eq!(client_id(host, Some(&ghes)), None, "{host}");
    }
    assert_eq!(
        client_id("ghe.corp.com", Some(&own)).as_deref(),
        Some(CLIENT_ID)
    );
}

/// A stored github.com sign-in whose access token has expired.
fn expired(data: &std::path::Path, refresh: &str) {
    let mut t = token("ghu_old", Some(now() - 100));
    t.refresh_token = Some(refresh.into());
    auth::save(data, &t).unwrap();
}

fn adapter_for(
    forge: &FakeForge,
    data: &std::path::Path,
    host: &str,
    id: Option<String>,
) -> GitHub {
    GitHub::new(host, Some(forge.url())).with_store(Some(data), Some(forge.url()), id)
}

#[tokio::test]
async fn the_default_app_refreshes_github_com_and_rotates_the_refresh_token() {
    use hae_forge::github::{GITHUB_COM_CLIENT_ID, client_id};
    let forge = FakeForge::start().await;
    forge.with(|s| {
        s.expiring = true;
        s.client_id = GITHUB_COM_CLIENT_ID.into();
    });
    let data = tempfile::tempdir().unwrap();
    expired(data.path(), REFRESH_TOKEN);
    let gh = adapter_for(
        &forge,
        data.path(),
        "github.com",
        client_id("github.com", None),
    );
    assert_eq!(gh.whoami().await.unwrap().login, "alice");
    let refresh = &forge.seen()[0];
    assert_eq!(refresh.uri, "/login/oauth/access_token");
    assert_eq!(
        refresh.body,
        format!(
            "client_id={GITHUB_COM_CLIENT_ID}&grant_type=refresh_token&refresh_token={REFRESH_TOKEN}"
        )
    );
    let kept = auth::load(data.path(), "github.com").unwrap();
    assert_eq!(
        (kept.access_token.as_str(), kept.refresh_token.as_deref()),
        (DEVICE_TOKEN, Some(&*format!("{REFRESH_TOKEN}-1")))
    );
    assert!(kept.expires_at.unwrap() > now() + 28_000 && !kept.refused);

    // Expired again: the rotated refresh token is the one sent, and its successor replaces it
    // in the same 0600 file (the first one no longer works at the forge).
    let mut again = kept.clone();
    again.expires_at = Some(now() - 1);
    // A fresh data directory: a cached `/user` would answer without a token.
    let data = tempfile::tempdir().unwrap();
    auth::save(data.path(), &again).unwrap();
    let gh = adapter_for(
        &forge,
        data.path(),
        "github.com",
        client_id("github.com", None),
    );
    let n = forge.seen().len();
    assert_eq!(gh.whoami().await.unwrap().login, "alice");
    let refresh = &forge.seen()[n];
    assert!(
        refresh
            .body
            .ends_with(&format!("refresh_token={REFRESH_TOKEN}-1")),
        "{}",
        refresh.body
    );
    let kept = auth::load(data.path(), "github.com").unwrap();
    assert_eq!(
        (kept.access_token.as_str(), kept.refresh_token.as_deref()),
        (
            &*format!("{DEVICE_TOKEN}-2"),
            Some(&*format!("{REFRESH_TOKEN}-2"))
        )
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = auth::token_path(data.path(), "github.com", "alice");
        assert_eq!(
            std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // One token file, no temporary file left behind; beside it only the refresh lock (GT3).
    let dir = data.path().join(auth::AUTH_DIR).join("github.com");
    assert!(dir.join("alice.lock").is_file());
    let others = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name() != "alice.lock")
        .count();
    assert_eq!(others, 1);
}

#[tokio::test]
async fn the_user_config_app_overrides_the_default() {
    use hae_config::ForgeConfig;
    let forge = FakeForge::start().await; // knows CLIENT_ID only
    forge.with(|s| s.expiring = true);
    let data = tempfile::tempdir().unwrap();
    expired(data.path(), REFRESH_TOKEN);
    let own = ForgeConfig {
        client_id: Some(CLIENT_ID.into()),
        ..ForgeConfig::default()
    };
    let id = hae_forge::github::client_id("github.com", Some(&own));
    let gh = adapter_for(&forge, data.path(), "github.com", id);
    assert_eq!(gh.whoami().await.unwrap().login, "alice");
    assert!(
        forge.seen()[0]
            .body
            .starts_with(&format!("client_id={}&", "Iv1.fake-client"))
    );
}

#[tokio::test]
async fn another_host_gets_no_default_app() {
    let forge = FakeForge::start().await;
    forge.with(|s| {
        s.expiring = true;
        s.client_id = hae_forge::github::GITHUB_COM_CLIENT_ID.into();
    });
    let data = tempfile::tempdir().unwrap();
    let mut t = token("ghu_old", Some(now() - 100));
    t.host = "ghe.corp.com".into();
    auth::save(data.path(), &t).unwrap();
    let id = hae_forge::github::client_id("ghe.corp.com", None);
    let gh = adapter_for(&forge, data.path(), "ghe.corp.com", id);
    assert!(matches!(gh.whoami().await, Err(ForgeError::NeedsLogin)));
    assert!(forge.seen().is_empty(), "no refresh with github.com's app");
}

#[tokio::test]
async fn a_dead_refresh_token_needs_a_new_sign_in_once() {
    use hae_forge::github::{GITHUB_COM_CLIENT_ID, client_id};
    let forge = FakeForge::start().await;
    forge.with(|s| {
        s.expiring = true;
        s.client_id = GITHUB_COM_CLIENT_ID.into();
    });
    let data = tempfile::tempdir().unwrap();
    expired(data.path(), "ghr_revoked");
    let gh = adapter_for(
        &forge,
        data.path(),
        "github.com",
        client_id("github.com", None),
    );
    let e = gh.whoami().await.unwrap_err();
    assert!(matches!(e, ForgeError::NeedsLogin), "{e:?}");
    assert!(e.to_string().contains("hae forge login"), "{e}");
    assert!(!e.to_string().contains("ghr_revoked"), "{e}");
    assert_eq!(forge.seen().len(), 1, "one refresh attempt");
    assert!(auth::load(data.path(), "github.com").unwrap().refused);
    // Marked: no second attempt, no loop.
    for _ in 0..3 {
        assert!(matches!(gh.whoami().await, Err(ForgeError::NeedsLogin)));
    }
    assert_eq!(forge.seen().len(), 1);

    // An expired refresh token is not even tried.
    let data = tempfile::tempdir().unwrap();
    let mut t = token("ghu_old", Some(now() - 100));
    t.refresh_expires_at = Some(now() - 1);
    auth::save(data.path(), &t).unwrap();
    let gh = adapter_for(
        &forge,
        data.path(),
        "github.com",
        client_id("github.com", None),
    );
    assert!(matches!(gh.whoami().await, Err(ForgeError::NeedsLogin)));
    assert_eq!(forge.seen().len(), 1);
    assert!(auth::load(data.path(), "github.com").unwrap().refused);
}

/// A loopback server whose every answer is `status` and `body`, sent `delay` after the request
/// (a forge that takes its time over a refresh; T58-011). `received` is notified when a request
/// has arrived, so a test can wait for the refresh to be in flight instead of for a clock.
async fn slow_forge(
    status: u16,
    body: &'static str,
    delay: std::time::Duration,
    received: std::sync::Arc<tokio::sync::Notify>,
) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let received = received.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let _ = socket.read(&mut buf).await;
                received.notify_one();
                tokio::time::sleep(delay).await;
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            });
        }
    });
    url
}

/// T58-011: a sign-in saved while another process refreshes the same file waits for that
/// refresh, and the file keeps the sign-in, not the refused old token.
#[tokio::test]
async fn a_sign_in_saved_during_a_refresh_is_kept() {
    let received = std::sync::Arc::new(tokio::sync::Notify::new());
    let base = slow_forge(
        400,
        r#"{"error":"invalid_grant"}"#,
        std::time::Duration::from_millis(1500),
        received.clone(),
    )
    .await;
    let data = tempfile::tempdir().unwrap();
    expired(data.path(), REFRESH_TOKEN);
    let gh = GitHub::new("github.com", Some(base.clone())).with_store(
        Some(data.path()),
        Some(base),
        Some("cid".to_owned()),
    );
    let login = async {
        // The refresh holds the sign-in lock from its request on; the sign-in lands during it.
        tokio::time::timeout(std::time::Duration::from_secs(30), received.notified())
            .await
            .expect("the refresh never reached the forge");
        auth::save_signed_in(data.path(), &token("gta_NEW", Some(now() + 3600)))
            .await
            .unwrap();
    };
    let (refreshed, ()) = tokio::join!(gh.whoami(), login);
    assert!(matches!(refreshed, Err(ForgeError::NeedsLogin)));
    let kept = auth::load(data.path(), "github.com").unwrap();
    assert_eq!(
        (kept.access_token.as_str(), kept.refused),
        ("gta_NEW", false)
    );
}
