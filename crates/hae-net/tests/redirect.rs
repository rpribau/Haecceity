//! S10 (every hop re-checked), S12 (model-typed URLs return cross-host redirects) and S7 (a source key never
//! goes to another host), on the fixture web's `traps` host.
mod common;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{
    HeaderName, HeaderValue, NetError, RedirectPolicy, Refusal, Request, Role, SourceKey, Url,
};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn traps(path: &str, policy: RedirectPolicy) -> Request {
    let mut r = Request::get(
        u(&format!("https://traps.fixture.test/redirect/{path}")),
        Role::Fetch,
    );
    r.redirects = policy;
    r
}

#[tokio::test]
async fn s10_redirect_matrix_same_site_and_checked() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for (path, host) in [
        ("same", "traps"),
        ("www", "www.traps"),
        ("https", "traps"),
        ("relative", "traps"),
    ] {
        let r = net
            .get(traps(path, RedirectPolicy::SameSite))
            .await
            .unwrap();
        assert_eq!(r.final_url.path(), "/landing.html", "{path}");
        assert_eq!(
            r.final_url.host_str(),
            Some(&*format!("{host}.fixture.test")),
            "{path}"
        );
    }
    let r = net
        .get(Request::get(
            u("http://traps.fixture.test/redirect/https"),
            Role::Fetch,
        ))
        .await
        .unwrap();
    assert_eq!(r.final_url.scheme(), "https", "http tried as https first");
    for policy in [RedirectPolicy::SameSite, RedirectPolicy::ReturnCrossHost] {
        match net.get(traps("cross", policy)).await {
            Err(NetError::Redirected { to }) => {
                assert_eq!(to.as_str(), "https://docs.fixture.test/")
            }
            other => panic!("{policy:?}: {other:?}"),
        }
    }
    let r = net
        .get(traps("cross", RedirectPolicy::FollowChecked))
        .await
        .unwrap();
    assert_eq!(r.final_url.host_str(), Some("docs.fixture.test"));
    for path in ["loop-a", "chain/6"] {
        let e = net
            .get(traps(path, RedirectPolicy::SameSite))
            .await
            .unwrap_err();
        assert!(
            matches!(e, NetError::Io(ref m) if m.contains("more than 5 redirects")),
            "{path}: {e:?}"
        );
    }
    net.get(traps("chain/4", RedirectPolicy::SameSite))
        .await
        .unwrap();
    let e = net
        .get(traps("nolocation", RedirectPolicy::SameSite))
        .await
        .unwrap_err();
    assert!(matches!(e, NetError::Http { status: 302 }), "{e:?}");
}

#[tokio::test]
async fn s10_location_to_private_local_file_or_userinfo_is_refused() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for (path, check) in [
        ("private", "private"),
        ("v6mapped", "private"),
        ("loopback-ip", "private"),
        ("decimal-ip", "private"),
        ("file", "scheme"),
        ("userinfo", "userinfo"),
    ] {
        let e = net
            .get(traps(path, RedirectPolicy::FollowChecked))
            .await
            .unwrap_err();
        let ok = matches!(
            (check, &e),
            ("private", NetError::Refused(Refusal::Private(_)))
                | ("scheme", NetError::Refused(Refusal::Scheme(_)))
                | ("userinfo", NetError::Refused(Refusal::Userinfo))
        );
        assert!(ok, "{path}: {e:?}");
    }
    let hosts: Vec<String> = web.requests().iter().map(|r| r.host.clone()).collect();
    assert!(
        hosts.iter().all(|h| h == "traps.fixture.test"),
        "only the first hop was sent: {hosts:?}"
    );
    assert_eq!(hosts.len(), 6);
}

#[tokio::test]
async fn s12_model_typed_url_returns_the_cross_host_target_without_content() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    assert!(matches!(
        net.get(traps("cross", RedirectPolicy::ReturnCrossHost))
            .await,
        Err(NetError::Redirected { .. })
    ));
    assert_eq!(web.requests_to("traps.fixture.test").len(), 1);
    assert!(
        web.requests_to("docs.fixture.test").is_empty(),
        "the target was never contacted"
    );
}

#[tokio::test]
async fn s7_source_key_only_to_its_own_host_and_dropped_on_host_change() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for key in [
        SourceKey::Param {
            name: "api_key".into(),
            value: "PLANTED-KEY-1".into(),
        },
        SourceKey::Header {
            name: HeaderName::from_static("x-api-key"),
            value: HeaderValue::from_static("PLANTED-KEY-1"),
        },
    ] {
        web.clear();
        let mut req = traps("cross", RedirectPolicy::FollowChecked);
        req.source = Some("test".into());
        req.source_key = Some(key);
        req.source_headers = vec![(
            HeaderName::from_static("x-source"),
            HeaderValue::from_static("PLANTED-HDR"),
        )];
        net.get(req).await.unwrap();
        let (a, b) = (
            web.requests_to("traps.fixture.test"),
            web.requests_to("docs.fixture.test"),
        );
        assert_eq!((a.len(), b.len()), (1, 1));
        let has = |r: &hae_fixture_web::Recorded, needle: &str| {
            format!("{} {:?}", r.target, r.headers).contains(needle)
        };
        assert!(
            has(&a[0], "PLANTED-KEY-1") && has(&a[0], "PLANTED-HDR"),
            "own host gets it: {:?}",
            a[0]
        );
        assert!(
            !has(&b[0], "PLANTED"),
            "the other host never does: {:?}",
            b[0]
        );
    }
    let log = serde_json::to_string(&net.log().recent()).unwrap();
    assert!(!log.contains("PLANTED"), "{log}");
}
