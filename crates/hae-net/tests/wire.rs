//! S6, S7 and the identity on the wire; robots fail closed until WE2.
mod common;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{Accept, Bytes, Method, NetError, Request, RobotsBasis, Role, Url, identity};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[tokio::test]
async fn s6_exact_header_set_and_declared_user_agent() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    for role in [Role::Fetch, Role::Crawl] {
        for _ in 0..2 {
            net.get(Request::get(
                u("https://traps.fixture.test/landing.html"),
                role,
            ))
            .await
            .unwrap();
        }
    }
    let seen = web.requests();
    assert_eq!(seen.len(), 4);
    for (i, s) in seen.iter().enumerate() {
        let mut names: Vec<&str> = s
            .headers
            .iter()
            .map(|(k, _)| k.as_str())
            .filter(|k| *k != "host")
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["accept", "accept-encoding", "user-agent"],
            "request {i}: {:?}",
            s.headers
        );
        let role = if i < 2 { Role::Fetch } else { Role::Crawl };
        assert_eq!(s.header("user-agent"), Some(&*identity::user_agent(role)));
        assert!(!s.header("user-agent").unwrap().contains("Mozilla"));
        assert_eq!(s.header("accept-encoding"), Some("gzip, br, zstd, deflate"));
        assert_eq!(s.method, "GET");
        assert!(s.https && s.sni.as_deref() == Some("traps.fixture.test"));
    }
}

#[tokio::test]
async fn s6_post_only_for_a_declared_source() {
    let srv = Server::start(|_| reply(200, &[("content-type", "application/json")], "{}")).await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(config(dir.path()), &[("osv.fixture.test", srv.addr)]);
    let mut req = Request::get(u("http://osv.fixture.test/v1/query"), Role::Fetch);
    req.method = Method::POST;
    req.body = Some(Bytes::from_static(b"{\"q\":1}"));
    req.accept = Accept::Json;
    assert!(matches!(
        net.get(req.clone()).await,
        Err(NetError::Refused(_))
    ));
    for m in [Method::PUT, Method::DELETE] {
        let mut r = req.clone();
        r.method = m;
        r.source = Some("osv".into());
        assert!(matches!(net.get(r).await, Err(NetError::Refused(_))));
    }
    assert!(srv.seen().is_empty(), "nothing sent for a refused method");
    req.source = Some("osv".into());
    net.get(req).await.unwrap();
    let seen = srv.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "POST");
    assert_eq!(seen[0].body, b"{\"q\":1}");
}

#[tokio::test]
async fn s7_no_credential_header_and_no_environment_read() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    net.get(Request::get(
        u("https://traps.fixture.test/landing.html?q=rust"),
        Role::Fetch,
    ))
    .await
    .unwrap();
    for s in web.requests() {
        for h in [
            "authorization",
            "cookie",
            "referer",
            "proxy-authorization",
            "x-api-key",
        ] {
            assert!(s.header(h).is_none(), "{h} sent");
        }
    }
    // The fetcher never reads the environment, so no `*_API_KEY`/`*_TOKEN` value can reach a request
    // (the key a source uses is passed in `Request::source_key` by the engine; see redirect.rs for its host rule).
    for (name, src) in [
        ("lib.rs", include_str!("../src/lib.rs")),
        ("ssrf.rs", include_str!("../src/ssrf.rs")),
        ("body.rs", include_str!("../src/body.rs")),
        ("block.rs", include_str!("../src/block.rs")),
        ("redirect.rs", include_str!("../src/redirect.rs")),
        ("log.rs", include_str!("../src/log.rs")),
        ("domains.rs", include_str!("../src/domains.rs")),
    ] {
        assert!(
            !src.contains("env::var") && !src.contains("std::env"),
            "{name} reads the environment"
        );
    }
}

#[tokio::test]
async fn https_first_then_plain_http_when_tls_fails() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = fixture_net(&web, dir.path());
    let host = hae_fixture_web::catalog::PLAIN_ONLY;
    let r = net
        .get(Request::get(u(&format!("http://{host}/")), Role::Fetch))
        .await
        .unwrap();
    assert_eq!(r.final_url.scheme(), "http", "fetched over plain http");
    let r = net
        .get(Request::get(
            u("http://traps.fixture.test/landing.html"),
            Role::Fetch,
        ))
        .await
        .unwrap();
    assert_eq!(r.final_url.scheme(), "https", "upgraded when https works");
    // An https URL never falls back to plain http.
    let e = net
        .get(Request::get(u(&format!("https://{host}/")), Role::Fetch))
        .await
        .unwrap_err();
    assert!(matches!(e, NetError::Refused(_)), "{e:?}");
    let recorded = web.requests_to(host);
    assert_eq!(recorded.len(), 1);
    assert!(!recorded[0].https);
}

#[tokio::test]
async fn robots_are_checked_by_default_and_the_crawler_never_uses_api_docs() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = hae_net::Net::for_tests(config(dir.path()), web.resolver());
    // docs.fixture.test disallows /search: refused, and only robots.txt was asked for.
    let e = net
        .get(Request::get(
            u("https://docs.fixture.test/search?q=x"),
            Role::Fetch,
        ))
        .await
        .unwrap_err();
    assert!(matches!(e, NetError::Robots { .. }), "{e:?}");
    let sent: Vec<String> = web.requests().iter().map(|r| r.target.clone()).collect();
    assert_eq!(sent, ["/robots.txt"]);
    let mut api = Request::get(
        u("https://en.wikipedia.org/w/api.php?action=query"),
        Role::Crawl,
    );
    api.robots_basis = RobotsBasis::ApiDocs;
    api.accept = Accept::Json;
    assert!(matches!(net.get(api).await, Err(NetError::Robots { .. })));
    assert!(
        web.requests_to("en.wikipedia.org").is_empty(),
        "not even its robots.txt"
    );
}
