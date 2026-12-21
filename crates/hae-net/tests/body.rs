//! S4 (size caps), S22 (bombs, endless and slow bodies, one decoded encoding layer, the 100:1 ratio) and the
//! accepted content types, on the fixture web's `traps` host (raw deflate and a 10 MiB feed on the local server,
//! which the fixture does not serve).
mod common;

use std::io::Write;
use std::time::Duration;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{Accept, NetError, Refusal, Request, Role, Url};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn traps(path: &str) -> Request {
    Request::get(u(&format!("https://traps.fixture.test{path}")), Role::Fetch)
}

#[tokio::test]
async fn s22_each_encoding_is_decoded_once() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    let mut bodies = Vec::new();
    for enc in ["gzip", "br", "zstd", "deflate"] {
        let r = net.get(traps(&format!("/compressed/{enc}"))).await.unwrap();
        let text = String::from_utf8(r.body.to_vec()).unwrap();
        assert!(text.contains("<h1>Compressed page</h1>"), "{enc}: {text}");
        bodies.push(text);
    }
    assert!(bodies.windows(2).all(|w| w[0] == w[1]));
    for path in ["/double-gzip", "/unknown-encoding"] {
        let e = net.get(traps(path)).await.unwrap_err();
        assert!(
            matches!(e, NetError::Io(ref m) if m.contains("encoding")),
            "{path}: {e:?}"
        );
    }
    // Raw (non-zlib) deflate, which some servers send as `deflate`: not in the fixture.
    let text = "Semaphore acquire_many waits until n permits are free. ".repeat(40);
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(text.as_bytes()).unwrap();
    let raw = e.finish().unwrap();
    let srv = Server::start(move |_| {
        reply(
            200,
            &[
                ("content-type", "text/html"),
                ("content-encoding", "deflate"),
            ],
            raw.clone(),
        )
    })
    .await;
    let n = common::net(config(dir.path()), &[("a.fixture.test", srv.addr)]);
    assert_eq!(
        n.get(Request::get(u("http://a.fixture.test/"), Role::Fetch))
            .await
            .unwrap()
            .body,
        text.as_bytes()
    );
}

#[tokio::test]
async fn s22_decompression_bomb_stops_at_the_ratio() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    let started = std::time::Instant::now();
    let e = net.get(traps("/bomb.gz")).await.unwrap_err();
    assert!(matches!(e, NetError::TooLarge), "{e:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn s22_endless_chunked_body_slow_headers_and_slow_drip_end_at_caps_and_deadlines() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    let e = net.get(traps("/endless")).await.unwrap_err();
    assert!(matches!(e, NetError::TooLarge), "{e:?}");
    for path in ["/drip", "/slow-headers"] {
        let mut req = traps(path);
        req.timeout = Duration::from_millis(1500);
        let started = std::time::Instant::now();
        let e = net.get(req).await.unwrap_err();
        assert!(matches!(e, NetError::Timeout), "{path}: {e:?}");
        assert!(started.elapsed() < Duration::from_secs(5), "{path}");
        assert_eq!(net.log().recent().last().unwrap().outcome, "timeout");
    }
}

#[tokio::test]
async fn s4_size_caps_per_type_and_per_request() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for path in ["/huge", "/huge-chunked"] {
        let e = net.get(traps(path)).await.unwrap_err();
        assert!(
            matches!(e, NetError::TooLarge),
            "5 MiB page cap, {path}: {e:?}"
        );
    }
    let mut small = traps("/compressed/gzip");
    small.max_bytes = 100;
    assert!(matches!(net.get(small).await, Err(NetError::TooLarge)));
    let mut robots = Request::get(
        u("https://robots-huge.fixture.test/robots.txt"),
        Role::Crawl,
    );
    robots.accept = Accept::Robots;
    assert_eq!(
        net.get(robots).await.unwrap().body.len(),
        500 * 1024,
        "robots.txt cut at 500 KiB, not refused"
    );
    // A feed may be 10 MiB (the fixture has no feed that large).
    let srv = Server::start(|_| {
        reply(
            200,
            &[("content-type", "application/rss+xml")],
            vec![b'a'; 6 << 20],
        )
    })
    .await;
    let n = common::net(config(dir.path()), &[("a.fixture.test", srv.addr)]);
    let mut feed = Request::get(u("http://a.fixture.test/feed"), Role::Fetch);
    feed.accept = Accept::Feed;
    assert_eq!(
        n.get(feed.clone()).await.unwrap().body.len(),
        6 << 20,
        "10 MiB feed cap"
    );
    feed.accept = Accept::Page;
    assert_eq!(
        n.get(feed).await.unwrap().body.len(),
        6 << 20,
        "the cap follows the content type"
    );
}

#[tokio::test]
async fn content_types_outside_the_list_are_refused() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for path in ["/image.png", "/no-content-type"] {
        let e = net.get(traps(path)).await.unwrap_err();
        assert!(
            matches!(e, NetError::Refused(Refusal::ContentType(_))),
            "{path}: {e:?}"
        );
    }
}
