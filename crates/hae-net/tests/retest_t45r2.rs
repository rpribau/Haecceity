//! T45R2: T45F's `Net::robots_answer` (only the host's answer is a robots answer), attacked through the hops it
//! does not name: a `robots.txt` that redirects to another host whose bucket our crawler booked.

mod common;

use common::*;
use hae_net::{Net, NetError, Request, Role, Url};

fn get(url: &str, role: Role) -> Request {
    Request::get(Url::parse(url).unwrap(), role)
}

fn gated(server: &Server, names: &[&str], dir: &std::path::Path) -> Net {
    Net::for_tests_with(
        config(dir),
        hae_net::FixtureResolver::new(
            names.iter().map(|s| s.to_string()),
            server.addr,
            server.addr,
            b"",
        ),
        true,
    )
}

/// Held (T45-020 through a redirect): `a`'s `robots.txt` redirects to `b`'s, and the crawler has booked `b`'s
/// bucket 30 s ahead (`Crawl-delay: 30`). The redirected hop is refused by our own bucket before anything is
/// sent; the page of `a` fails with that refusal (`rate-limited by b…`), never as robots-disallowed, and nothing is cached: the next
/// page of `a` asks for `a`'s `robots.txt` again.
#[tokio::test]
async fn held_a_redirected_robots_hop_refused_by_our_bucket_is_not_cached() {
    let server = Server::start(
        |s| match (s.header("host").unwrap_or(""), s.target.as_str()) {
            (h, "/robots.txt") if h.starts_with("a.") => Reply {
                status: 302,
                headers: vec![("location".into(), "http://b.fixture.test/robots.txt".into())],
                body: Body::Full(Vec::new()),
            },
            (_, "/robots.txt") => reply(
                200,
                &[("content-type", "text/plain")],
                "User-agent: *\nCrawl-delay: 30\nAllow: /\n",
            ),
            _ => html("A page robots.txt allows for every agent."),
        },
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let net = gated(&server, &["a.fixture.test", "b.fixture.test"], dir.path());
    net.get(get("http://b.fixture.test/x", Role::Crawl))
        .await
        .unwrap();
    let mut answers = Vec::new();
    for p in ["/one", "/two"] {
        answers.push(
            net.get(get(&format!("http://a.fixture.test{p}"), Role::Fetch))
                .await,
        );
    }
    let a_robots = server
        .seen()
        .iter()
        .filter(|s| s.target == "/robots.txt" && s.header("host").unwrap_or("").starts_with("a."))
        .count();
    assert!(
        answers.iter().all(
            |a| matches!(a, Err(NetError::RateLimited { host, .. }) if host.starts_with("b."))
        ),
        "{answers:?}"
    );
    assert_eq!(
        a_robots, 2,
        "a refusal of ours was cached as a robots answer: {answers:?}"
    );
}
