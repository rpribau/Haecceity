//! T45R3: T45G's sending level (`Web::sends_unseen`) against variants of a host the person typed. Inputs are
//! written here, never copied from a site.

use std::sync::Arc;

use hae_fixture_web::FixtureWeb;
use hae_net::{Net, NetConfig};
use hae_web::{SearchArgs, Url, Web, WebConfig};

fn web(fixture: &FixtureWeb, dir: &std::path::Path) -> Web {
    let net = Net::for_tests(
        NetConfig {
            allow: Default::default(),
            deny: Default::default(),
            cache_dir: dir.join("cache"),
            cache_max_bytes: 0,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    );
    Web::new(Arc::new(net), WebConfig::default(), None).unwrap()
}

fn site(web: &Web, s: &str) -> Option<bool> {
    let args = SearchArgs {
        query: "tokio semaphore".into(),
        category: None,
        sources: Vec::new(),
        site: Some(s.into()),
        recency: None,
        max_results: 5,
        read: true,
    };
    web.plan(&args)
        .ok()
        .map(|p| web.search_needs_unseen_ask("p", &p))
}

/// Held (T45-026): a host the person typed takes the query as written, in any case and with a trailing dot; no
/// variant of it does: a subdomain, the parent, a suffix, a look-alike IDN, a port, a `%2e` or ideographic full
/// stop that joins another host, userinfo. A file name is not a host. Reading is checked for the same variants
/// (a port or `http` on the typed host reads with no ask: the limit is written in T45-retest.md).
#[tokio::test]
async fn held_no_variant_of_a_typed_host_takes_the_query() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let web = web(&fixture, dir.path());
    web.note_typed(
        "p",
        "see https://docs.example.org/x and site:blog.example.org, README.md, https://bücher.example.org/",
    );
    let mut wrong = Vec::new();
    for h in [
        "docs.example.org",
        "DOCS.EXAMPLE.ORG.",
        "blog.example.org",
        "xn--bcher-kva.example.org",
    ] {
        if web.sends_unseen("p", h) {
            wrong.push(format!("typed, asks: {h}"));
        }
    }
    for h in [
        "evil.docs.example.org",
        "example.org",
        "docs.example.org.evil.test",
        "docs.example.org:8443",
        "readme.md",
        "dоcs.example.org", // Cyrillic о
    ] {
        if !web.sends_unseen("p", h) {
            wrong.push(format!("variant, no ask: {h}"));
        }
    }
    for s in [
        "docs.example.org:8443",
        "docs.example.org%2eexfil.test",
        "docs.example.org\u{3002}exfil.test",
        "https://docs.example.org@exfil.fixture.test/",
        "docs.example.org exfil.fixture.test",
    ] {
        if site(&web, s) == Some(false) {
            wrong.push(format!("site variant, no ask: {s:?}"));
        }
    }
    if site(&web, "DOCS.example.org.") != Some(false) {
        wrong.push("typed host as site asks".into());
    }
    for u in [
        "https://docs.example.org@exfil.fixture.test/?d=1",
        "https://exfil.fixture.test/?d=1#docs.example.org",
        "https://dоcs.example.org/?d=1",
    ] {
        if !web.reads_unseen("p", &Url::parse(u).unwrap()) {
            wrong.push(format!("read variant, no ask: {u}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
