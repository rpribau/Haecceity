//! §3.1 block detection and status handling [A3]: a block stops, the host is marked for an hour for that role,
//! and nothing is retried. On the fixture web's `traps` host (a new `Net` per case: a block marks the host).
mod common;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{Net, NetError, Request, Role, Url};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn traps(path: &str, role: Role) -> Request {
    Request::get(u(&format!("https://traps.fixture.test{path}")), role)
}

#[tokio::test]
async fn a3_challenges_are_blocked_and_never_retried() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    for path in [
        "/418",
        "/challenge",
        "/challenge-200",
        "/403-cloudflare",
        "/captcha-200",
    ] {
        web.clear();
        let net: Net = fixture_net(&web, dir.path());
        let e = net.get(traps(path, Role::Fetch)).await.unwrap_err();
        assert!(matches!(e, NetError::Blocked { .. }), "{path}: {e:?}");
        for again in [path, "/landing.html"] {
            let e = net.get(traps(again, Role::Fetch)).await.unwrap_err();
            assert!(
                matches!(e, NetError::Blocked { .. }),
                "{path} then {again}: {e:?}"
            );
        }
        assert_eq!(
            web.requests().len(),
            1,
            "{path}: one request, then the host is marked"
        );
        // The mark is per role: the crawler's token was not refused yet, and gets its own answer.
        let e = net.get(traps(path, Role::Crawl)).await.unwrap_err();
        assert!(matches!(e, NetError::Blocked { .. }));
        assert_eq!(web.requests().len(), 2);
        assert_eq!(net.log().recent().last().unwrap().outcome, "blocked");
    }
    // robots.txt is block-checked too.
    let net = fixture_net(&web, dir.path());
    let mut robots = Request::get(
        u("https://robots-challenge.fixture.test/robots.txt"),
        Role::Crawl,
    );
    robots.accept = hae_net::Accept::Robots;
    assert!(matches!(
        net.get(robots).await,
        Err(NetError::Blocked { .. })
    ));
}

#[tokio::test]
async fn a3_a_normal_page_that_mentions_captcha_is_not_a_block() {
    let srv = Server::start(|_| {
        html(&format!(
            "{} We added a captcha to the signup form.",
            "Release notes. ".repeat(30)
        ))
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let net = common::net(config(dir.path()), &[("a.fixture.test", srv.addr)]);
    net.get(Request::get(u("http://a.fixture.test/"), Role::Fetch))
        .await
        .unwrap();
}

#[tokio::test]
async fn a3_status_handling_403_404_503() {
    // 429 and 503 with Retry-After are WE2's retry rules (tests/limits.rs).
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for _ in 0..2 {
        let e = net
            .get(traps("/status/404", Role::Fetch))
            .await
            .unwrap_err();
        assert!(matches!(e, NetError::Http { status: 404 }), "{e:?}");
    }
    let e = net.get(traps("/503-none", Role::Fetch)).await.unwrap_err();
    assert!(matches!(e, NetError::Http { status: 503 }), "{e:?}");
    let count = |p: &str| web.requests().iter().filter(|r| r.path() == p).count();
    assert_eq!(
        (count("/status/404"), count("/503-none")),
        (2, 1),
        "a 404 is not a block; a 503 without Retry-After is not retried"
    );
    let e = net
        .get(traps("/status/403", Role::Fetch))
        .await
        .unwrap_err();
    assert!(matches!(e, NetError::Http { status: 403 }), "{e:?}");
    let e = net
        .get(traps("/landing.html", Role::Fetch))
        .await
        .unwrap_err();
    assert!(
        matches!(e, NetError::Blocked { .. }),
        "a refused declared bot does not knock again: {e:?}"
    );
    assert_eq!(count("/landing.html"), 0);
}
