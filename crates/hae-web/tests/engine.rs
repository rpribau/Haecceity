//! WE9: `Web::search` on the fixture web: the Q15 substitutes (WE5's item: page reads stand in for the six
//! `api_docs` sources when `API_DOCS_BASIS` is false) and the per-call request caps (S20).

use std::sync::Arc;

use hae_fixture_web::FixtureWeb;
use hae_net::{DomainList, Net, NetConfig, Url};
use hae_web::engine::{CheckOutcome, MAX_REQUESTS};
use hae_web::{CallCtx, SearchArgs, Web, WebConfig};

fn web(fixture: &FixtureWeb, dir: &std::path::Path, cfg: WebConfig) -> Web {
    let net = Net::for_tests(
        NetConfig {
            allow: Default::default(),
            deny: Default::default(),
            cache_dir: dir.join("cache"),
            cache_max_bytes: 10 << 20,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    );
    Web::new(Arc::new(net), cfg, None).unwrap()
}

fn args(query: &str, sources: &[&str]) -> SearchArgs {
    SearchArgs {
        query: query.into(),
        category: None,
        sources: sources.iter().map(|s| (*s).to_owned()).collect(),
        site: None,
        recency: None,
        max_results: 5,
        read: true,
    }
}

fn ctx(call: &str) -> CallCtx {
    CallCtx {
        session: "ses".into(),
        call: call.into(),
        cancel: Default::default(),
    }
}

/// Q15 "no": Wikipedia's API is never called; the exact `/wiki/<Title>` page is read instead, and the
/// permission ask names its host.
#[tokio::test]
async fn q15_substitutes_read_pages_not_apis() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let web = web(
        &fixture,
        dir.path(),
        WebConfig {
            api_docs_basis: false,
            ..WebConfig::default()
        },
    );
    let plan = web.plan(&args("ada lovelace", &["wikipedia"])).unwrap();
    assert!(
        plan.coverage
            .iter()
            .any(|c| c.source == "wikipedia" && matches!(c.outcome, hae_web::Outcome::Skipped(_))),
        "{:?}",
        plan.coverage
    );
    assert!(
        plan.hosts.contains(&"en.wikipedia.org".to_owned()),
        "{:?}",
        plan.hosts
    );
    let r = web.search(plan, &ctx("c1")).await;
    let out = r.render();
    assert!(
        out.contains("https://en.wikipedia.org/wiki/Ada_lovelace"),
        "{out}"
    );
    for req in fixture.requests_to("en.wikipedia.org") {
        assert!(
            req.path() == "/robots.txt" || req.path().starts_with("/wiki/"),
            "{}",
            req.target
        );
    }
}

/// S20 per call: at most 6 network sources and 40 requests (the log, `robots.txt` included).
#[tokio::test]
async fn s20_request_caps_per_call() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let web = web(&fixture, dir.path(), WebConfig::default());
    let mut a = args("tokio async runtime crate semaphore example", &[]);
    a.max_results = 8;
    let plan = web.plan(&a).unwrap();
    assert!(plan.network_count() <= 6, "{:?}", plan.sources);
    let r = web.search(plan, &ctx("c2")).await;
    assert!(r.requests as usize <= MAX_REQUESTS, "{}", r.requests);
    assert!(r.results.len() <= 8);
}

/// T45F (T45-010, T45-024), T45G (T45-026): S13 has two rules. Sending the query: a registry host, or a host the
/// person typed or approved; a host the model names is not, through `site`, a `site:` token, a bare host or a URL in
/// the query, and neither is a host a page showed: a result, a link, a redirect target. Reading a URL: a data shape
/// asks unless the exact URL was shown, or its host is a registry host or typed or approved; a result lends nothing
/// to its host (T45-032).
#[tokio::test]
async fn s13_one_rule_for_every_host_a_search_contacts() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let web = web(&fixture, dir.path(), WebConfig::default());
    assert!(!web.sends_unseen("ses", "crates.io"));
    assert!(!web.sends_unseen("ses", "docs.rs"));
    assert!(web.sends_unseen("ses", "blog.fixture.test"));
    let plans = |web: &Web| {
        [
            ("tokio semaphore", Some("blog.fixture.test")),
            ("site:blog.fixture.test tokio semaphore", None),
            ("blog.example.org tokio semaphore", None), // a bare host needs a public suffix
            ("https://blog.fixture.test/post tokio", None),
        ]
        .map(|(query, site)| {
            let mut a = args(query, &[]);
            a.site = site.map(str::to_owned);
            (format!("{query} {site:?}"), web.plan(&a).unwrap())
        })
    };
    for (name, plan) in plans(&web) {
        assert!(web.search_needs_unseen_ask("ses", &plan), "{name}");
        assert!(web.search_needs_unseen_ask("other", &plan), "{name}");
    }
    let u = |s: &str| hae_web::Url::parse(s).unwrap();
    // Page content and results never let a query go to a host.
    web.mark_seen("ses", &u("https://blog.fixture.test/a-link"));
    web.mark_seen("ses", &u("https://blog.fixture.test/a-result?id=1"));
    web.mark_seen("ses", &u("https://blog.example.org/a-redirect-target"));
    for (name, plan) in plans(&web) {
        assert!(web.search_needs_unseen_ask("ses", &plan), "{name}");
    }
    // Reading: the exact URL shown is seen; a result or a link lends nothing to its host (T45-032).
    assert!(!web.reads_unseen("ses", &u("https://blog.fixture.test/a-link")));
    assert!(!web.reads_unseen("ses", &u("https://blog.fixture.test/a-result?id=1")));
    assert!(!web.reads_unseen("ses", &u("https://blog.fixture.test/a-result?id=1#top")));
    assert!(web.reads_unseen("ses", &u("https://blog.fixture.test/a-result?id=2")));
    assert!(web.reads_unseen("ses", &u("https://blog.fixture.test/?page=2")));
    assert!(web.reads_unseen("ses", &u("https://blog.example.org/?d=1")));
    assert!(web.reads_unseen("other", &u("https://blog.fixture.test/?page=2")));
    assert!(!web.reads_unseen("ses", &u("https://docs.rs/?search=x")));
    // The person's own hosts: typed in a message, or approved in a marked ask.
    web.note_typed(
        "ses",
        "please search site:blog.fixture.test and blog.example.org for me",
    );
    for (name, plan) in plans(&web) {
        assert!(!web.search_needs_unseen_ask("ses", &plan), "{name}");
        assert!(web.search_needs_unseen_ask("other", &plan), "{name}");
    }
    assert!(!web.reads_unseen("ses", &u("https://blog.example.org/?d=1")));
    web.mark_trusted("ap", "BLOG.fixture.test.");
    assert!(!web.sends_unseen("ap", "blog.fixture.test"));
    // A file name is not a host the person typed.
    web.note_typed(
        "files",
        "fix main.rs and setup.py, see https://Docs.Example.org/x",
    );
    assert!(web.sends_unseen("files", "main.rs"));
    assert!(web.sends_unseen("files", "setup.py"));
    assert!(!web.sends_unseen("files", "docs.example.org"));
    // [A8]: an odd host asks even when typed.
    let odd = "a.b.c.d.blog.fixture.test";
    web.mark_trusted("ses", odd);
    assert!(web.sends_unseen("ses", odd));
}

/// T45-014's limit: a configured key written as a host label is refused although parsing lower-cases the host.
#[tokio::test]
async fn s19_reads_a_url_as_typed() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let key = "AbCdEfGhIjKlMnOpQrStUvWx";
    let web = web(
        &fixture,
        dir.path(),
        WebConfig {
            key_values: vec![key.into()],
            ..WebConfig::default()
        },
    );
    assert!(
        web.refuse_secret_url(&format!("https://{key}.fixture.test/"))
            .is_some()
    );
    assert!(
        web.refuse_secret_url("https://docs.fixture.test/guide")
            .is_none()
    );
}

/// T47-006: `--no-read` reads nothing. Stack Exchange's answers call is a read, so the search alone is sent; with
/// reading on, the same search also fetches the answers (the control that shows the test can see the call).
#[tokio::test]
async fn no_read_sends_no_stack_exchange_answers_call() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let web = web(&fixture, dir.path(), WebConfig::default());
    let mut quiet = args("cannot borrow as mutable", &["stackexchange"]);
    quiet.read = false;
    let plan = web.plan(&quiet).unwrap();
    web.search(plan, &ctx("quiet")).await;
    let paths: Vec<String> = fixture
        .requests_to("api.stackexchange.com")
        .iter()
        .map(|r| r.path().to_string())
        .collect();
    assert!(
        paths.iter().any(|p| p.starts_with("/2.3/search/advanced")),
        "{paths:?}"
    );
    assert!(!paths.iter().any(|p| p.contains("/answers")), "{paths:?}");

    let plan = web
        .plan(&args("cannot borrow as mutable", &["stackexchange"]))
        .unwrap();
    web.search(plan, &ctx("read")).await;
    let paths: Vec<String> = fixture
        .requests_to("api.stackexchange.com")
        .iter()
        .map(|r| r.path().to_string())
        .collect();
    assert!(paths.iter().any(|p| p.contains("/answers")), "{paths:?}");
}

/// T47-004: `sources --check` is `Web::check_source` for each source, and the CLI prints what it returns. Every probe
/// reaches its adapter: a source is never refused for its input. Only the local index is skipped (nothing is sent),
/// and only `feeds` may fail, because the fixture serves none of the compiled-in feed hosts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn check_every_source_reaches_its_adapter() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("config").join("web-sources");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::write(
        user.join("feeds.toml"),
        "[[feed]]\nurl = \"https://blog.fixture.test/feed.atom\"\ngroup = \"fixture\"\n",
    )
    .unwrap();
    let cfg = WebConfig {
        user_sources_dir: Some(user),
        server: Some(Url::parse("https://search.fixture.test").unwrap()),
        server_key_env: Some("CARGO_MANIFEST_DIR".into()),
        ..WebConfig::default()
    };
    let web = web(&fixture, dir.path(), cfg);
    let ids: Vec<String> = web.registry().ids().iter().map(|s| s.to_string()).collect();
    assert_eq!(ids.len(), 35);
    for id in ids {
        let out = web.check_source(&id).await;
        match (id.as_str(), &out) {
            (_, CheckOutcome::Ok) => {}
            ("local-index", CheckOutcome::Skipped(w)) => assert!(!w.contains("needs"), "{w}"),
            ("feeds", CheckOutcome::Fail(w)) => {
                assert!(!w.contains("needs") && !w.contains("no feed group"), "{w}")
            }
            _ => panic!("{id}: {out:?}"),
        }
    }
}

/// T47-004: a source its lists refuse is skipped for the list, not for its input.
#[tokio::test]
async fn check_skips_a_listed_source_for_the_list() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cfg = WebConfig {
        deny: DomainList(vec!["pypi.org".into()]),
        ..WebConfig::default()
    };
    let web = web(&fixture, dir.path(), cfg);
    match web.check_source("pypi").await {
        CheckOutcome::Skipped(w) => assert!(w.contains("deny list") && !w.contains("needs"), "{w}"),
        other => panic!("{other:?}"),
    }
}

/// WE14 row 29: arxiv.org asks 15 s between requests, more than a read may wait, so one abstract page is read and the
/// coverage says why the others were not, once.
#[tokio::test]
async fn a_crawl_delay_that_leaves_one_page_is_said() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let web = web(&fixture, dir.path(), WebConfig::default());
    let plan = web
        .plan(&args("transformer attention", &["arxiv"]))
        .unwrap();
    let r = web.search(plan, &ctx("delay")).await;
    let read = fixture
        .requests_to("arxiv.org")
        .iter()
        .filter(|r| r.path().starts_with("/abs/"))
        .count();
    assert_eq!(read, 1);
    let out = r.render();
    let line =
        "arxiv.org asks for 15 s between requests (Crawl-delay); only one page of it was read";
    assert_eq!(out.matches(line).count(), 1, "{out}");
    assert!(out.contains(&format!("Skipped: page ({line}).")), "{out}");
}
