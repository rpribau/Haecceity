//! T45R: the WE11 server points and S28 that WE13 only read, attacked with tests: seed spellings beyond WE11's
//! table, a public name that resolves privately once the crawler takes it, the no-key `Host` check with more
//! spellings, and cross-origin headers. Nothing leaves the machine (the fixture web's recorder is checked).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use hae_fixture_web::FixtureWeb;
use hae_index::{CrawlBudget, CrawlConfig, Crawler, IndexLimits, LocalIndex};
use hae_net::{DomainList, Lists, Net, NetConfig};
use hae_search::api::{self, App, Withheld, check_seed};
use hae_search::keys::Keys;
use hae_web::{CancellationToken, Index, Url};

fn net(fixture: &FixtureWeb, dir: &std::path::Path) -> Net {
    Net::for_tests(
        NetConfig {
            allow: Default::default(),
            deny: Default::default(),
            cache_dir: dir.join("cache"),
            cache_max_bytes: 0,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    )
}

/// Held (S28): seed spellings beyond WE11's table are refused before storage: trailing dots, upper case, an IDN
/// that maps onto a denied or reserved name, mapped and compatible IPv6, short and decimal IPv4, a port, a
/// backslash host, credentials hidden behind `@`.
#[test]
fn held_s28_more_seed_spellings_are_refused() {
    let lists = Lists {
        allow: DomainList::default(),
        deny: DomainList(vec!["denied.example.org".into()]),
    };
    let mut passed = Vec::new();
    for raw in [
        "denied.example.org.",
        "DENIED.EXAMPLE.ORG",
        "https://ⓓenied.example.org/",
        "https://denied.example.org.:443/",
        "localhost.",
        "https://LocalHost./",
        "https://ⓛocalhost/",
        "https://10.0.0.1./",
        "https://[::ffff:10.0.0.1]/",
        "https://[::a00:1]/",
        "https://10.1/",
        "https://167772161/",
        "https://docs.example.org:8443/",
        "https://docs.example.org@127.0.0.1/",
        "https://127.0.0.1\\@docs.example.org/",
        "https://metadata.google.internal./",
        "intranet",
        "https://printer.local./",
    ] {
        if let Ok(u) = check_seed(raw, &lists) {
            passed.push(format!("{raw} → {u}"));
        }
    }
    assert!(passed.is_empty(), "stored as seeds: {passed:#?}");
}

/// Held (S28, the part WE13 read): a public name that resolves to a private address is accepted as a seed (it
/// cannot be resolved at that point without DNS) and the crawler, taking it, sends nothing: the fetcher refuses it
/// at resolution, no page is stored, and the fixture web records no request.
#[tokio::test]
async fn held_s28_a_seed_resolving_privately_is_never_fetched() {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    // `check_seed` refuses `.test` names as reserved (production rules); this one stands for a public name whose
    // DNS answer is private (the fixture resolver answers 10.0.0.1), queued as an accepted seed would be.
    let seed = Url::parse("https://private.fixture.test/").unwrap();
    let index =
        Arc::new(LocalIndex::open(&dir.path().join("index"), IndexLimits::default()).unwrap());
    let crawler = Crawler::new(
        net(&fixture, dir.path()),
        index.clone(),
        &dir.path().join("crawl.sqlite"),
        CrawlConfig::default(),
    )
    .unwrap();
    assert_eq!(crawler.seed(&[seed]).unwrap(), 1);
    let report = crawler
        .run(
            CrawlBudget {
                duration: Duration::from_secs(10),
                max_pages: 5,
            },
            CancellationToken::new(),
        )
        .await;
    index.flush();
    assert_eq!(report.pages, 0, "{report:?}");
    // The crawler took the seed and left it (refused at resolution), not merely ran out of time.
    assert!(
        report.skipped > 0 || !report.errors.is_empty(),
        "{report:?}"
    );
    assert!(
        fixture.requests().is_empty(),
        "{:?}",
        fixture
            .requests()
            .iter()
            .map(|r| format!("{} {}", r.host, r.target))
            .collect::<Vec<_>>()
    );
    assert_eq!(index.stats().pages, 0);
}

async fn serve(keys: Keys) -> String {
    let dir = tempfile::tempdir().unwrap();
    let index =
        Arc::new(LocalIndex::open(&dir.path().join("index"), IndexLimits::default()).unwrap());
    // The index directory must outlive the server task.
    std::mem::forget(dir);
    let app = Arc::new(App {
        index,
        crawler: None,
        keys,
        lists: Lists::default(),
        withheld: Withheld::parse(""),
        operator_contact: None,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            api::router(app).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    format!("http://{addr}")
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// Held (WE11, DNS rebinding): without keys only a `Host` naming loopback is answered. Spellings a rebinding page
/// or a confused proxy could send: a trailing dot, a subdomain of localhost, a mapped IPv6 loopback, the
/// unspecified address, a name with `localhost` inside, userinfo, an empty or bad port.
#[tokio::test]
async fn held_we11_host_check_spellings() {
    let base = serve(Keys::new(Vec::new())).await;
    let mut wrong = Vec::new();
    for (host, want) in [
        ("localhost.", 403),
        ("app.localhost", 403),
        ("localhost.evil.example", 403),
        ("[::ffff:127.0.0.1]", 403),
        ("0.0.0.0", 403),
        ("[::]", 403),
        ("localhost@evil.example", 403),
        ("evil.example#@localhost", 403),
        ("localhost:99999", 403),
        ("LOCALHOST", 200),
        ("127.0.0.1", 200),
        ("[::1]", 200),
    ] {
        let r = client()
            .get(format!("{base}/v1/stats"))
            .header("host", host)
            .send()
            .await
            .unwrap();
        if r.status().as_u16() != want {
            wrong.push(format!("{host}: {} (want {want})", r.status()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Held (WE11): no cross-origin header on any answer, and a preflight is not granted, so a web page the person
/// visits cannot read the loopback server's answers.
#[tokio::test]
async fn held_we11_no_cross_origin_grant() {
    let base = serve(Keys::new(Vec::new())).await;
    let get = client()
        .get(format!("{base}/v1/search?q=tokio"))
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    let pre = client()
        .request(
            reqwest::Method::OPTIONS,
            format!("{base}/v1/search?q=tokio"),
        )
        .header("origin", "https://evil.example")
        .header("access-control-request-method", "GET")
        .send()
        .await
        .unwrap();
    for r in [&get, &pre] {
        assert!(
            !r.headers()
                .keys()
                .any(|k| k.as_str().starts_with("access-control-")),
            "{:?}",
            r.headers()
        );
    }
    assert!(!pre.status().is_success(), "{}", pre.status());
}
