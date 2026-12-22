//! T45R: independent retest of WE14a's fetcher fixes (T45-012, T45-015, T45-016) and of the rules WE13 only read
//! (S21, S27), on loopback servers reached through the fixture resolver. A defect is an `#[ignore = "T45-<nnn>"]`
//! test that fails with `--ignored`; a property that held is a normal test.

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use hae_net::{Net, NetError, Request, Robots, Role, Url};

fn get(url: &str, role: Role) -> Request {
    Request::get(Url::parse(url).unwrap(), role)
}

/// A `Net` with the robots gate on, every name served by `server`.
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

/// Runs every future at once on the runtime and returns their results in order.
async fn all<T: Send + 'static>(
    jobs: impl Iterator<Item = impl std::future::Future<Output = T> + Send + 'static>,
) -> Vec<T> {
    let handles: Vec<_> = jobs.map(tokio::spawn).collect();
    let mut out = Vec::new();
    for h in handles {
        out.push(h.await.unwrap());
    }
    out
}

/// T45-020: WE14a took the `robots.txt` fetch out of the global slots, but it still waits in the host's interval
/// bucket (S27) inside its own 10 s deadline, and a `RateLimited` from that local bucket is cached as "disallow all"
/// for 30 minutes like a site that cannot answer. Here the crawler role reads `Crawl-delay: 30` (allowed by
/// robots.txt, honoured in full) and fetches one page; the next `Fetch`-role request to the host is the first of
/// its role, so its `robots.txt` fetch meets a bucket booked 30 s ahead: the page is refused as "blocked by
/// robots.txt" although robots.txt allows everything, and so is every `Fetch` request to the host for 30 min.
#[tokio::test]
async fn t45_020_our_own_host_interval_reads_as_a_robots_disallow() {
    {
        let server = Server::start(|s| match s.target.as_str() {
            "/robots.txt" => reply(
                200,
                &[("content-type", "text/plain")],
                "User-agent: *\nCrawl-delay: 30\nAllow: /\n",
            ),
            _ => html("A page robots.txt allows for every agent."),
        })
        .await;
        let dir = tempfile::tempdir().unwrap();
        let net = gated(&server, &["docs.fixture.test"], dir.path());
        // The background crawler reads one page of the host.
        net.get(get("http://docs.fixture.test/a", Role::Crawl))
            .await
            .unwrap();
        // The person's session asks the same host.
        let page = net
            .get(get("http://docs.fixture.test/guide", Role::Fetch))
            .await;
        let robots_sent = server
            .seen()
            .iter()
            .filter(|s| s.target == "/robots.txt")
            .count();
        assert!(
            !matches!(page, Err(NetError::Robots { .. })),
            "refused as robots-disallowed by our own interval bucket ({robots_sent} robots.txt requests reached \
             the host): {page:?}"
        );
    }
}

/// Held (T45-012): 16 origins whose `robots.txt` drips for about 1.4 s fill the robots pool; a 17th origin's page
/// still gets its `robots.txt` (the wait in our own pool is outside its deadline) and is fetched, never refused
/// as robots-disallowed; the slow 16 are fetched too. The drip was 3 s: on a busy host a drip then passed the
/// site's own 10 s robots timeout, which is RFC 9309's "unreachable" (disallow all), a true answer to a slow
/// site and not this test's question; the server gets its own threads for the same reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn held_a_full_robots_pool_delays_but_never_disallows() {
    let server = Server::start(
        |s| match (s.header("host").unwrap_or(""), s.target.as_str()) {
            (h, "/robots.txt") if h.starts_with("slow") => Reply {
                status: 200,
                headers: vec![("content-type".into(), "text/plain".into())],
                body: Body::Drip(
                    b"User-agent: *\nAllow: /\n".to_vec(),
                    Duration::from_millis(60),
                ),
            },
            (_, "/robots.txt") => reply(
                200,
                &[("content-type", "text/plain")],
                "User-agent: *\nAllow: /\n",
            ),
            _ => html("A page robots.txt allows."),
        },
    )
    .await;
    let mut names: Vec<String> = (0..16).map(|i| format!("slow{i}.fixture.test")).collect();
    names.push("fast.fixture.test".into());
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let dir = tempfile::tempdir().unwrap();
    let net = gated(&server, &refs, dir.path());
    // About 7 s on an idle host (the drips, ~1.4 s, then each host's pages after its own interval). The limit only catches a hang:
    // a fixed 20 s bound failed on a busy host, where the drips and fetches all run slower.
    let started = Instant::now();
    let answers = tokio::time::timeout(
        Duration::from_secs(120),
        all(names.iter().map(|n| {
            let net = net.clone();
            let url = format!("http://{n}/page");
            async move { net.get(get(&url, Role::Fetch)).await }
        })),
    )
    .await
    .expect("the fetches hung");
    eprintln!("17 origins fetched in {:?}", started.elapsed());
    let failed: Vec<String> = names
        .iter()
        .zip(&answers)
        .filter_map(|(n, a)| a.as_ref().err().map(|e| format!("{n}: {e}")))
        .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Held (T45-015): variants beyond the repro's four. Hex case of a reserved escape, a lower-case unreserved escape
/// in the rule, raw non-ASCII in the rule against the URL's own encoding (path and query), and a wildcard rule
/// with an encoded tail are all compared alike; reserved characters stay distinct and nothing is decoded twice.
#[test]
fn held_t45_015_variants() {
    let disallowed = [
        ("Disallow: /a%2fb", "https://h.example/a%2Fb"),
        ("Disallow: /a%2Fb", "https://h.example/a%2fb"),
        ("Disallow: /%7ejoe/", "https://h.example/~joe/x"),
        (
            "Disallow: /search?q=café",
            "https://h.example/search?q=café",
        ),
        ("Disallow: /*/%62az$", "https://h.example/x/baz"),
        ("Disallow: /Ünï/", "https://h.example/%C3%9Cn%C3%AF/"),
    ];
    let allowed = [
        // `%2F` is not `/`, and `%25` is a literal percent sign, decoded once at most.
        ("Disallow: /a/b", "https://h.example/a%2Fb"),
        ("Disallow: /~joe/", "https://h.example/%257Ejoe/"),
        // Case of the path itself matters (RFC 9309 §2.2.2).
        ("Disallow: /private/", "https://h.example/Private/"),
    ];
    let path = |u: &str| {
        let u = Url::parse(u).unwrap();
        let mut p = u.path().to_owned();
        if let Some(q) = u.query() {
            p.push('?');
            p.push_str(q);
        }
        p
    };
    let mut wrong = Vec::new();
    for (rule, url) in disallowed {
        let r = Robots::parse(format!("User-agent: *\n{rule}\n").as_bytes(), Role::Fetch);
        if r.allows(&path(url)) {
            wrong.push(format!("allowed: {url} under {rule}"));
        }
    }
    for (rule, url) in allowed {
        let r = Robots::parse(format!("User-agent: *\n{rule}\n").as_bytes(), Role::Fetch);
        if !r.allows(&path(url)) {
            wrong.push(format!("disallowed: {url} under {rule}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Held (S21, WE13 read it): `Vary` other than `Accept`/`Accept-Encoding` is never stored, however it is
/// spelled: a second `Vary` header, `*`, upper case, a list mixing a good and a bad name. A `Vary: Accept`
/// answer is stored (the second request does not reach the server).
#[tokio::test]
async fn held_s21_vary_spellings_are_not_stored() {
    let server = Server::start(|s| {
        let mut h: Vec<(&str, &str)> = vec![
            ("content-type", "text/html"),
            ("cache-control", "max-age=3600"),
        ];
        match s.target.as_str() {
            "/two" => h.extend([("vary", "Accept"), ("vary", "Cookie")]),
            "/star" => h.push(("vary", "*")),
            "/upper" => h.push(("VARY", "USER-AGENT")),
            "/mixed" => h.push(("vary", "accept-encoding , Authorization")),
            _ => h.push(("vary", "Accept")),
        }
        let body = format!(
            "<html><body><p>page {} of the cache test.</p></body></html>",
            s.target
        );
        reply(200, &h, body)
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path());
    cfg.cache_max_bytes = 10 << 20;
    let net = net(cfg, &[("docs.fixture.test", server.addr)]);
    for p in ["/two", "/star", "/upper", "/mixed", "/ok"] {
        for _ in 0..2 {
            net.get(get(&format!("http://docs.fixture.test{p}"), Role::Fetch))
                .await
                .unwrap();
        }
    }
    let count = |p: &str| server.seen().iter().filter(|s| s.target == p).count();
    let got: Vec<(&str, usize)> = ["/two", "/star", "/upper", "/mixed", "/ok"]
        .iter()
        .map(|p| (*p, count(p)))
        .collect();
    assert_eq!(
        got,
        [
            ("/two", 2),
            ("/star", 2),
            ("/upper", 2),
            ("/mixed", 2),
            ("/ok", 1)
        ]
    );
}

/// Held (S27, WE13 read it): a session (`Fetch`) and the crawler (`Crawl`) on one `Net` against one host whose
/// robots.txt sets `Crawl-delay: 2`: the recorder never sees two page requests closer than the interval,
/// whatever the role.
#[tokio::test]
async fn held_s27_one_interval_for_both_roles_on_the_wire() {
    let at: Arc<Mutex<Vec<(String, Instant)>>> = Arc::default();
    let log = at.clone();
    let server = Server::start(move |s| {
        log.lock().unwrap().push((s.target.clone(), Instant::now()));
        match s.target.as_str() {
            "/robots.txt" => reply(
                200,
                &[("content-type", "text/plain")],
                "User-agent: *\nCrawl-delay: 2\nAllow: /\n",
            ),
            _ => html("A page."),
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let net = gated(&server, &["docs.fixture.test"], dir.path());
    // Both roles' robots.txt first, so the page requests below meet only the shared bucket.
    net.get(get("http://docs.fixture.test/warm-f", Role::Fetch))
        .await
        .unwrap();
    net.get(get("http://docs.fixture.test/warm-c", Role::Crawl))
        .await
        .unwrap();
    let jobs = [
        ("/f1", Role::Fetch),
        ("/c1", Role::Crawl),
        ("/f2", Role::Fetch),
        ("/c2", Role::Crawl),
    ];
    let answers = all(jobs.iter().map(|(p, role)| {
        let net = net.clone();
        let url = format!("http://docs.fixture.test{p}");
        let role = *role;
        async move { net.get(get(&url, role)).await }
    }))
    .await;
    let mut pages: Vec<Instant> = at
        .lock()
        .unwrap()
        .iter()
        .filter(|(t, _)| t != "/robots.txt")
        .map(|(_, i)| *i)
        .collect();
    pages.sort();
    let gaps: Vec<u128> = pages
        .windows(2)
        .map(|w| (w[1] - w[0]).as_millis())
        .collect();
    let refused: Vec<String> = answers
        .iter()
        .filter_map(|a| a.as_ref().err().map(ToString::to_string))
        .collect();
    // A request whose wait does not fit its deadline is refused (rate-limited), never sent early.
    assert!(
        gaps.iter().all(|g| *g >= 1_900),
        "gaps between page requests (ms): {gaps:?}; refused: {refused:?}"
    );
}
