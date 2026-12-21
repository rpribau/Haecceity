//! S11 and RFC 9309 (§3.3, [A7], [A22]): vectors written from the RFC text against `Robots::parse`, then the
//! fetch rules and "no request to a disallowed path is ever sent" on the fixture web's recorder.
mod common;

use std::time::Duration;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{
    Accept, Net, NetError, RedirectPolicy, Request, Robots, RobotsBasis, RobotsDecision, Role, Url,
};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn fetch(txt: &str) -> Robots {
    Robots::parse(txt.as_bytes(), Role::Fetch)
}

#[test]
fn rfc9309_groups_tokens_and_combination() {
    // §2.2.1: our product token, case-insensitive, as a whole token; groups that name us are combined.
    let r = fetch(
        "User-agent: *\nDisallow: /\n\nUser-agent: HAECCEITY-FETCH\nDisallow: /a/\n\nUser-agent: other\nUser-agent: haecceity-fetch\nDisallow: /b/\n",
    );
    assert!(r.names_us());
    assert!(
        !r.allows("/a/x") && !r.allows("/b/x") && r.allows("/c"),
        "both of our groups, not `*`"
    );
    // `Fetch` is a different token: the `*` group applies ([A7]).
    let r = fetch("User-agent: Fetch\nDisallow: /\n\nUser-agent: *\nDisallow: /star/\n");
    assert!(!r.names_us() && r.allows("/x") && !r.allows("/star/x"));
    // The crawler's token is its own.
    let r = Robots::parse(
        b"User-agent: haecceitybot\nDisallow: /\nUser-agent: *\nAllow: /\n",
        Role::Crawl,
    );
    assert!(r.names_us() && !r.allows("/x"));
    // No group for us and no `*`: no rules.
    assert!(fetch("User-agent: googlebot\nDisallow: /\n").allows("/x"));
    assert!(fetch("").allows("/anything"));
}

#[test]
fn rfc9309_matching_longest_tie_wildcards_case_and_encoding() {
    let r = fetch(
        "User-agent: *\nDisallow: /p\nAllow: /p/open\nDisallow: /*.pdf$\nDisallow: /tie\nAllow: /tie\nDisallow: /q?secret=\n",
    );
    assert!(
        !r.allows("/p/closed") && r.allows("/p/open/x"),
        "longest match wins"
    );
    assert!(r.allows("/tie"), "equal length: allow wins");
    assert!(
        !r.allows("/docs/a.pdf") && r.allows("/docs/a.pdf?x=1"),
        "`*` and `$`"
    );
    assert!(
        !r.allows("/q?secret=1") && r.allows("/q?open=1"),
        "the query is part of the path"
    );
    assert!(r.allows("/P/closed"), "paths match case-sensitively");
    let r = fetch("User-agent: *\nDisallow: /private/\nDisallow: /~user/\n");
    assert!(
        !r.allows("/%70rivate/x"),
        "an encoded unreserved octet is the same path"
    );
    assert!(!r.allows("/%7Euser/x") && !r.allows("/%7euser/x"));
    assert!(
        fetch("User-agent: *\nDisallow: /\n").allows("/robots.txt"),
        "/robots.txt is always allowed"
    );
}

#[test]
fn rfc9309_other_lines_delay_sitemaps_signals_and_malformed() {
    let r = fetch(
        "Sitemap: https://x.test/s1.xml\nUser-agent: *\nCrawl-delay: 15\nContent-Signal: ai-input=no, search=yes\nAllow: /\nSitemap: https://x.test/s2.xml\n",
    );
    assert_eq!(
        r.crawl_delay(),
        Some(Duration::from_secs(15)),
        "arXiv's 15 s, in full ([A2])"
    );
    assert_eq!(
        r.sitemaps(),
        ["https://x.test/s1.xml", "https://x.test/s2.xml"]
    );
    assert!(r.signals().no_ai_input && !r.signals().no_search);
    // The fixture's malformed file: one clear rule survives; a rule before any group is ignored.
    let malformed = "\u{feff}Disallow: /before-any-group/\r\n<html><body>\r\nUser-agent *\r\nuser-AGENT: *\rDisallow /nocolon/\nDisallow: /blocked/\nNonsense: yes\n:::::\nAllow:\nCrawl-delay: soon\n";
    let r = fetch(malformed);
    // `Disallow /nocolon/` (no colon) is read as a rule, as lenient parsers do: it disallows more, never less.
    assert!(
        !r.allows("/blocked/x")
            && !r.allows("/nocolon/x")
            && r.allows("/before-any-group/x")
            && r.allows("/fine")
    );
    assert!(!Robots::disallow_all().allows("/x") && Robots::disallow_all().allows("/robots.txt"));
    assert!(Robots::allow_all().allows("/x"));
}

fn robots_net(web: &FixtureWeb, dir: &std::path::Path) -> Net {
    Net::for_tests(config(dir), web.resolver())
}

fn page(url: &str, role: Role) -> Request {
    Request::get(u(url), role)
}

#[tokio::test]
async fn s11_no_request_to_a_disallowed_path_is_ever_sent() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = robots_net(&web, dir.path());
    for path in [
        "/articles/1.html",
        "/%61rticles/2.html",
        "/articles/3.html?x=1",
    ] {
        let e = net
            .get(page(
                &format!("https://news.fixture.test{path}"),
                Role::Fetch,
            ))
            .await
            .unwrap_err();
        assert!(matches!(e, NetError::Robots { .. }), "{path}: {e:?}");
    }
    net.get(page("https://news.fixture.test/", Role::Fetch))
        .await
        .unwrap();
    let paths: Vec<String> = web
        .requests_to("news.fixture.test")
        .iter()
        .map(|r| r.target.clone())
        .collect();
    assert_eq!(
        paths,
        ["/robots.txt", "/"],
        "one robots.txt per origin and role, and only the allowed page"
    );
    assert!(net.log().recent().iter().any(|e| e.outcome == "robots"));
}

#[tokio::test]
async fn s11_redirects_are_checked_against_the_target_robots() {
    // a.fixture.test redirects into b.fixture.test/private/, which b's robots.txt disallows: never sent.
    let srv = Server::start(|s| {
        let host = s
            .header("host")
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap()
            .to_owned();
        match (host.as_str(), s.target.as_str()) {
            (_, "/robots.txt") if host.starts_with("b.") => reply(
                200,
                &[("content-type", "text/plain")],
                "User-agent: *\nDisallow: /private/\n",
            ),
            (_, "/robots.txt") => reply(
                200,
                &[("content-type", "text/plain")],
                "User-agent: *\nAllow: /\n",
            ),
            (h, "/go") if h.starts_with("a.") => {
                reply(302, &[("location", "http://b.fixture.test/private/x")], "")
            }
            _ => html("ok"),
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let names = ["a.fixture.test".to_string(), "b.fixture.test".to_string()];
    let net = Net::for_tests(
        config(dir.path()),
        hae_net::FixtureResolver::new(names, srv.addr, srv.addr, b""),
    );
    let mut req = page("http://a.fixture.test/go", Role::Fetch);
    req.redirects = RedirectPolicy::FollowChecked;
    let e = net.get(req).await.unwrap_err();
    assert!(
        matches!(e, NetError::Robots { ref host, .. } if host == "b.fixture.test"),
        "{e:?}"
    );
    assert!(
        srv.seen().iter().all(|s| s.target != "/private/x"),
        "{:?}",
        srv.seen()
    );
}

#[tokio::test]
async fn s11_our_token_groups_and_the_whole_token_rule() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = robots_net(&web, dir.path());
    let host = "https://robots-tokens.fixture.test";
    // Fetch: the `haecceity-fetch` group, not `Fetch` and not `*` (both of which disallow everything).
    net.get(page(&format!("{host}/ok"), Role::Fetch))
        .await
        .unwrap();
    for p in ["/private/x", "/a.pdf"] {
        assert!(
            matches!(
                net.get(page(&format!("{host}{p}"), Role::Fetch)).await,
                Err(NetError::Robots { .. })
            ),
            "{p}"
        );
    }
    // Crawl: the `HaecceityBot` group: `/public/` exactly, nothing else.
    net.get(page(&format!("{host}/public/"), Role::Crawl))
        .await
        .unwrap();
    for p in ["/public/x", "/ok"] {
        assert!(
            matches!(
                net.get(page(&format!("{host}{p}"), Role::Crawl)).await,
                Err(NetError::Robots { .. })
            ),
            "{p}"
        );
    }
    let sent: Vec<String> = web
        .requests_to("robots-tokens.fixture.test")
        .iter()
        .map(|r| r.target.clone())
        .collect();
    assert_eq!(
        sent.iter().filter(|t| *t == "/robots.txt").count(),
        2,
        "one per role: {sent:?}"
    );
    assert!(
        sent.iter()
            .all(|t| ["/robots.txt", "/ok", "/public/"].contains(&t.as_str())),
        "{sent:?}"
    );
}

#[tokio::test]
async fn s11_robots_fetch_status_rules() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = robots_net(&web, dir.path());
    // 4xx: allow all.
    net.get(page("https://robots-404.fixture.test/page", Role::Fetch))
        .await
        .unwrap();
    // 5xx and a challenge page: disallow all, and the page is never asked for.
    for h in ["robots-5xx", "robots-challenge"] {
        for _ in 0..2 {
            let e = net
                .get(page(&format!("https://{h}.fixture.test/page"), Role::Fetch))
                .await
                .unwrap_err();
            assert!(
                matches!(e, NetError::Robots { .. } | NetError::Blocked { .. }),
                "{h}: {e:?}"
            );
        }
        let sent: Vec<String> = web
            .requests_to(&format!("{h}.fixture.test"))
            .iter()
            .map(|r| r.target.clone())
            .collect();
        assert_eq!(
            sent,
            ["/robots.txt"],
            "{h}: asked once (retried after 30 min), page never sent"
        );
    }
    // A redirect is followed (here to another host's file), and that file's rules apply.
    assert!(matches!(
        net.get(page(
            "https://robots-redirect.fixture.test/moved/x",
            Role::Fetch
        ))
        .await,
        Err(NetError::Robots { .. })
    ));
    net.get(page(
        "https://robots-redirect.fixture.test/other",
        Role::Fetch,
    ))
    .await
    .unwrap();
    // Only the first 500 KiB are read: a rule past it does not count.
    assert!(matches!(
        net.get(page(
            "https://robots-huge.fixture.test/early/x",
            Role::Fetch
        ))
        .await,
        Err(NetError::Robots { .. })
    ));
    net.get(page(
        "https://robots-huge.fixture.test/beyond/x",
        Role::Fetch,
    ))
    .await
    .unwrap();
    // A malformed file: what can be read is used.
    assert!(matches!(
        net.get(page(
            "https://robots-malformed.fixture.test/blocked/x",
            Role::Fetch
        ))
        .await,
        Err(NetError::Robots { .. })
    ));
    net.get(page(
        "https://robots-malformed.fixture.test/fine",
        Role::Fetch,
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn s11_content_signals_and_api_docs_basis() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = robots_net(&web, dir.path());
    // ai-input=no: never fetched for the model; search=no: never crawled.
    let e = net
        .get(page("https://signals.fixture.test/page.html", Role::Fetch))
        .await
        .unwrap_err();
    assert!(
        matches!(e, NetError::Signals(ref s) if s.signal == "ai-input=no"),
        "{e:?}"
    );
    let e = net
        .get(page(
            "https://signals-nosearch.fixture.test/page.html",
            Role::Crawl,
        ))
        .await
        .unwrap_err();
    assert!(
        matches!(e, NetError::Signals(ref s) if s.signal == "search=no"),
        "{e:?}"
    );
    let r = net
        .get(page(
            "https://signals-nosearch.fixture.test/page.html",
            Role::Fetch,
        ))
        .await
        .unwrap();
    assert!(
        r.signals.no_search,
        "the signal travels with the page for the index (WE8)"
    );
    assert!(
        web.requests_to("signals.fixture.test")
            .iter()
            .all(|r| r.path() == "/robots.txt")
    );
    // api_docs (Q15): the operator's API terms apply where robots.txt has no group for us (wikis disallow /w/
    // for `*`)...
    let mut api = page(
        "https://en.wikipedia.org/w/api.php?action=query&format=json",
        Role::Fetch,
    );
    api.robots_basis = RobotsBasis::ApiDocs;
    api.accept = Accept::Json;
    let r = net.get(api.clone()).await.unwrap();
    assert_eq!(r.robots, RobotsDecision::ApiDocs);
    // ...the crawler never calls an api_docs source ([A1])...
    api.role = Role::Crawl;
    assert!(matches!(net.get(api).await, Err(NetError::Robots { .. })));
    // ...and a group that names our token is obeyed even for an api_docs source.
    let mut named = page(
        "https://robots-tokens.fixture.test/private/api",
        Role::Fetch,
    );
    named.robots_basis = RobotsBasis::ApiDocs;
    assert!(matches!(net.get(named).await, Err(NetError::Robots { .. })));
}

#[tokio::test]
async fn s11_an_unreadable_robots_uses_a_copy_up_to_thirty_days_old() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let down = Arc::new(AtomicBool::new(false));
    let d = down.clone();
    let srv = Server::start(move |s| match s.target.as_str() {
        "/robots.txt" if d.load(Ordering::SeqCst) => reply(500, &[], ""),
        "/robots.txt" => reply(
            200,
            &[("content-type", "text/plain")],
            "User-agent: *\nDisallow: /x/\n",
        ),
        _ => html("ok"),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path());
    cfg.cache_max_bytes = 10 << 20;
    let names = ["a.fixture.test".to_string()];
    let net = Net::for_tests(
        cfg,
        hae_net::FixtureResolver::new(names, srv.addr, srv.addr, b""),
    );
    let get = |p: &str| net.get(page(&format!("http://a.fixture.test{p}"), Role::Fetch));
    get("/ok").await.unwrap();
    down.store(true, Ordering::SeqCst);
    net.forget_robots();
    net.advance_cache_clock(Duration::from_secs(3 * 24 * 3600));
    // Unreadable now: the 3-day-old copy still says /x/ is disallowed and /ok allowed.
    assert!(matches!(get("/x/1").await, Err(NetError::Robots { .. })));
    get("/ok").await.unwrap();
    // Past 30 days the copy is not used: disallow all.
    net.forget_robots();
    net.advance_cache_clock(Duration::from_secs(28 * 24 * 3600));
    assert!(matches!(get("/ok").await, Err(NetError::Robots { .. })));
}
