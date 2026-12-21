//! S27 and §3.4 [A2][A3][A15] on the fixture web (wall clock: real sockets and a paused clock do not mix, so the
//! waits here are a few seconds; the bucket arithmetic is also unit-tested on a paused clock in src/limits.rs).
mod common;

use std::time::{Duration, Instant};

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{Net, NetError, Refusal, Request, Role, Url};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn traps(path: &str) -> Request {
    Request::get(u(&format!("https://traps.fixture.test{path}")), Role::Fetch)
}

fn gaps(times: &[tokio::time::Instant]) -> Vec<Duration> {
    times.windows(2).map(|w| w[1] - w[0]).collect()
}

#[tokio::test]
async fn s27_fetch_bucket_one_per_second_after_a_burst_of_two() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for i in 0..5 {
        net.get(Request::get(
            u(&format!("https://blog.fixture.test/?{i}")),
            Role::Fetch,
        ))
        .await
        .unwrap();
    }
    // Arrival times on the server: the first request also carries the TLS handshake, so the burst of two is
    // measured from the third request on: one per second sustained.
    let at: Vec<_> = web.requests().iter().map(|r| r.at).collect();
    let g = gaps(&at[2..]);
    assert!(g.iter().all(|d| *d >= Duration::from_millis(950)), "{g:?}");
    assert!(at[4] - at[2] >= Duration::from_millis(1950));
}

#[tokio::test]
async fn s27_crawl_delay_in_full_and_one_bucket_shared_by_both_roles() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = Net::for_tests(config(dir.path()), web.resolver());
    // `Crawl-delay: 5` for `*` (our Fetch token has no group there).
    for p in ["/a", "/b"] {
        net.get(Request::get(
            u(&format!("https://robots-delay.fixture.test{p}")),
            Role::Fetch,
        ))
        .await
        .unwrap();
    }
    let pages: Vec<_> = web
        .requests_to("robots-delay.fixture.test")
        .into_iter()
        .filter(|r| r.path() != "/robots.txt")
        .collect();
    assert!(
        pages[1].at - pages[0].at >= Duration::from_millis(4950),
        "{:?}",
        pages[1].at - pages[0].at
    );
    // The crawler right after: the host's bucket is shared, and its own group asks 90 s. A 3 s call cannot fit:
    // refused, and no crawler page request is sent.
    let mut crawl = Request::get(u("https://robots-delay.fixture.test/c"), Role::Crawl);
    crawl.timeout = Duration::from_secs(3);
    let e = net.get(crawl).await.unwrap_err();
    assert!(
        matches!(e, NetError::RateLimited { .. } | NetError::Timeout),
        "{e:?}"
    );
    assert!(
        web.requests_to("robots-delay.fixture.test")
            .iter()
            .all(|r| r.path() != "/c")
    );
}

#[tokio::test]
async fn a3_429_with_retry_after_is_retried_once_after_the_wait() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    match net.get(traps("/429")).await.unwrap_err() {
        NetError::RateLimited { retry_after, .. } => {
            assert_eq!(retry_after, Duration::from_secs(5))
        }
        other => panic!("{other:?}"),
    }
    let at: Vec<_> = web.requests().iter().map(|r| r.at).collect();
    assert_eq!(at.len(), 2, "one retry, not more");
    assert!(
        at[1] - at[0] >= Duration::from_millis(4950),
        "after Retry-After: {:?}",
        at[1] - at[0]
    );
    // 503 with Retry-After 2: the same single retry (a fresh Net: two 429s and a 503 would be three failures
    // in a row, which the penalty box answers instead).
    web.clear();
    let net = fixture_net(&web, dir.path());
    let e = net.get(traps("/503")).await.unwrap_err();
    assert!(matches!(e, NetError::Http { status: 503 }), "{e:?}");
    let at: Vec<_> = web.requests().iter().map(|r| r.at).collect();
    assert_eq!(at.len(), 2);
    assert!(at[1] - at[0] >= Duration::from_millis(1950));
}

#[tokio::test]
async fn a3_429_without_retry_after_or_too_long_is_not_retried() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    match net.get(traps("/429-long")).await.unwrap_err() {
        NetError::RateLimited { retry_after, .. } => {
            assert_eq!(retry_after, Duration::from_secs(300), "capped")
        }
        other => panic!("{other:?}"),
    }
    match net.get(traps("/429-none")).await.unwrap_err() {
        NetError::RateLimited { retry_after, .. } => {
            assert_eq!(retry_after, Duration::from_secs(60))
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(web.requests().len(), 2, "no retry of either");
    // The host now pauses 60 s for everyone: a short call is refused without a request.
    let mut next = traps("/landing.html");
    next.timeout = Duration::from_secs(5);
    assert!(matches!(
        net.get(next).await,
        Err(NetError::RateLimited { .. })
    ));
    assert_eq!(web.requests().len(), 2);
}

#[tokio::test]
async fn a3_penalty_box_after_three_failures() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for _ in 0..3 {
        assert!(matches!(
            net.get(traps("/status/500")).await,
            Err(NetError::Http { status: 500 })
        ));
    }
    match net.get(traps("/landing.html")).await.unwrap_err() {
        NetError::RateLimited { retry_after, .. } => assert!(
            retry_after > Duration::from_secs(14 * 60),
            "{retry_after:?}"
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        web.requests().len(),
        3,
        "skipped without a request for 15 minutes"
    );
    // Another host is not affected.
    net.get(Request::get(u("https://blog.fixture.test/"), Role::Fetch))
        .await
        .unwrap();
}

#[tokio::test]
async fn a3_connect_failure_is_retried_once_after_about_a_second() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    let started = Instant::now();
    let e = net
        .get(Request::get(u("https://plain.fixture.test/"), Role::Fetch))
        .await
        .unwrap_err();
    assert!(
        matches!(e, NetError::Refused(Refusal::Unresolved(_))),
        "{e:?}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(740),
        "{:?}",
        started.elapsed()
    );
    let attempts = net
        .log()
        .recent()
        .iter()
        .filter(|e| e.host == "plain.fixture.test")
        .count();
    assert_eq!(attempts, 2, "the TLS attempt and one retry");
}
