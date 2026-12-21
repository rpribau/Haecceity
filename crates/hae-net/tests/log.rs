//! S23 [A19]: the request log never holds a key or a header value, escapes control characters, and lives in a
//! 0700 directory as a 0600 file. One record per hop; the ring keeps the last 1,000. On the fixture web.
mod common;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{HeaderName, HeaderValue, Net, Request, Role, SourceKey, Url};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[tokio::test]
async fn s23_log_redacts_secrets_and_is_private() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let file = cfg.log_file.clone().unwrap();
    let net = Net::for_tests_with(cfg, web.resolver(), false);
    let mut req = Request::get(
        u(
            "https://traps.fixture.test/redirect/same?q=tokio&k=SECRET-PARAM&password=hunter2&access_token=abc",
        ),
        Role::Fetch,
    );
    req.source = Some("crates".into());
    req.source_key = Some(SourceKey::Param {
        name: "k".into(),
        value: "SECRET-KEY".into(),
    });
    req.source_headers = vec![(
        HeaderName::from_static("x-key"),
        HeaderValue::from_static("SECRET-HEADER"),
    )];
    net.get(req).await.unwrap();
    let mut bad = Request::get(u("https://traps.fixture.test/x%0A%1B[31m"), Role::Fetch);
    bad.source = Some("evil\n{\"outcome\":\"ok\"}".into());
    net.get(bad).await.unwrap_err();
    let entries = net.log().recent();
    assert_eq!(entries.len(), 3, "one record per hop: {entries:#?}");
    assert_eq!(
        (entries[0].outcome, entries[1].outcome, entries[2].outcome),
        ("redirected", "ok", "http_error")
    );
    assert_eq!(
        entries[0].path,
        "/redirect/same?q=tokio&k=<key>&password=<key>&access_token=<key>"
    );
    assert_eq!(entries[1].path, "/landing.html");
    assert_eq!(entries[2].path, "/x%0A%1B[31m");
    assert!(!entries[2].source.as_deref().unwrap().contains('\n'));
    let text = std::fs::read_to_string(&file).unwrap();
    for s in [&serde_json::to_string(&entries).unwrap(), &text] {
        for secret in ["SECRET", "hunter2", "=abc", "Haecceity-Fetch/", "x-key"] {
            assert!(!s.contains(secret), "{secret} logged");
        }
    }
    assert_eq!(text.lines().count(), entries.len());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(file.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
}

#[tokio::test]
async fn ring_keeps_the_last_thousand() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path());
    cfg.log_file = None;
    let net = Net::for_tests_with(cfg, web.resolver(), false);
    for i in 0..1005 {
        let _ = net
            .get(Request::get(
                u(&format!("http://localhost/{i}")),
                Role::Fetch,
            ))
            .await;
    }
    let r = net.log().recent();
    assert_eq!(r.len(), 1000);
    assert_eq!(r[0].path, "/5");
    assert!(web.requests().is_empty());
}
