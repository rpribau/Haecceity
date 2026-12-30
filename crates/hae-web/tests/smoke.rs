//! WE14: the §5.5 smoke check (docs/design/WEB-ENGINE.md), run on the fixture web instead of the real network: the
//! same five calls and request budget per host (§5.5: at most 11 requests to 5 hosts, `robots.txt` included). The real run
//! is the owner's, after `BOT_URL` is published (\[A6\]); `docs/design/notes/WE14.md` records this one's log.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use hae_fixture_web::FixtureWeb;
use hae_net::{Net, NetConfig};
use hae_web::{CallCtx, FetchArgs, Format, SearchArgs, Web, WebConfig};

fn ctx(call: &str) -> CallCtx {
    CallCtx {
        session: "cli".into(),
        call: call.into(),
        cancel: Default::default(),
    }
}

/// `hae web search <q> --sources <s> --no-read`.
fn search(query: &str, source: &str) -> SearchArgs {
    SearchArgs {
        query: query.into(),
        category: None,
        sources: vec![source.into()],
        site: None,
        recency: None,
        max_results: 5,
        read: false,
    }
}

/// The five calls, each checked to reach its one host.
async fn run() -> (FixtureWeb, Arc<Net>) {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = Arc::new(Net::for_tests(
        NetConfig {
            allow: Default::default(),
            deny: Default::default(),
            cache_dir: dir.path().join("cache"),
            cache_max_bytes: 10 << 20,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    ));
    let web = Web::new(net.clone(), WebConfig::default(), None).unwrap();

    let calls = [
        ("1", "semaphore", "wikipedia", "en.wikipedia.org"),
        ("2", "tokio", "crates", "crates.io"),
        (
            "3",
            "cannot borrow as mutable",
            "stackexchange",
            "api.stackexchange.com",
        ),
        ("4", "transformer attention", "arxiv", "export.arxiv.org"),
    ];
    for (call, query, source, host) in calls {
        let plan = web.plan(&search(query, source)).unwrap();
        let out = web.search(plan, &ctx(call)).await.render();
        assert!(out.contains(hae_web::result::HEADER), "{source}: {out}");
        let hosts: BTreeSet<String> = net
            .log()
            .recent()
            .into_iter()
            .filter(|e| e.call.as_deref() == Some(call))
            .map(|e| e.host)
            .collect();
        assert_eq!(hosts, BTreeSet::from([host.to_owned()]), "{source}");
    }
    let fetched = web
        .fetch(
            FetchArgs {
                url: "https://docs.rs/tokio/latest/tokio/sync/struct.Semaphore.html".into(),
                query: Some("acquire_many".into()),
                format: Format::Markdown,
                offset: 0,
                max_chars: 16_000,
                timeout: Duration::from_secs(30),
                user_typed: true,
            },
            &ctx("5"),
        )
        .await;
    assert!(fetched.is_ok(), "{:?}", fetched.err());
    (fixture, net)
}

/// WE14 row 31: `--no-read` reaches the source, so Stack Exchange's search is its only call. Five `robots.txt` and one
/// request a call: 10 (§5.5's eleventh is a docs.rs redirect, which the fixture does not make).
#[tokio::test]
async fn no_read_makes_no_answers_call() {
    let (fixture, _net) = run().await;
    let sent: Vec<String> = fixture
        .requests()
        .iter()
        .map(|r| format!("{}{}", r.host, r.target))
        .collect();
    assert_eq!(sent.len(), 10, "{sent:#?}");
    assert!(!sent.iter().any(|s| s.contains("/answers")), "{sent:#?}");
}

#[tokio::test]
async fn the_smoke_check_on_the_fixture_web() {
    let (fixture, net) = run().await;
    let log = net.log().recent();
    let mut rows = String::new();
    for e in &log {
        rows.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            e.call.as_deref().unwrap_or("-"),
            e.host,
            e.path,
            e.status.map_or("-".into(), |s| s.to_string()),
            e.robots,
            e.outcome
        ));
    }
    eprintln!(
        "| call | host | path | status | robots | outcome |\n|---|---|---|---|---|---|\n{rows}"
    );
    let hosts: BTreeSet<&str> = log.iter().map(|e| e.host.as_str()).collect();
    assert_eq!(
        hosts,
        BTreeSet::from([
            "api.stackexchange.com",
            "crates.io",
            "docs.rs",
            "en.wikipedia.org",
            "export.arxiv.org"
        ]),
        "{rows}"
    );
    assert!(log.len() <= 11, "{} requests:\n{rows}", log.len());
    // per host: one `robots.txt` and the call's own (the fetch: the page and at most one same-host redirect)
    for (host, cap) in [
        ("en.wikipedia.org", 2),
        ("crates.io", 2),
        ("api.stackexchange.com", 2),
        ("export.arxiv.org", 2),
        ("docs.rs", 3),
    ] {
        let n = log.iter().filter(|e| e.host == host).count();
        assert!(n <= cap, "{host}: {n} requests\n{rows}");
    }
    // nothing left the fixture web, and every request carried the declared user agent
    for r in fixture.requests() {
        assert!(
            r.header("user-agent")
                .is_some_and(|ua| ua.starts_with("Haecceity-Fetch/")),
            "{r:?}"
        );
    }
}
