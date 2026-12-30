//! WE10's hook (docs/design/WEB-ENGINE.md §3.12 "When", S27): the background crawler of `WebStack`, on the fixture
//! web (`hae-fixture-web`, never a real host) and the paused tokio clock.

use std::sync::Arc;
use std::time::Duration;

use hae_config::web::WebCrawlConfig;
use hae_core::web::{WebStack, build};
use hae_fixture_web::{FixtureWeb, Recorded};
use hae_index::{IndexLimits, LocalIndex};
use hae_net::{DomainList, Net, NetConfig};
use hae_web::{CallCtx, CancellationToken, FetchArgs, Format, WebConfig};
use tempfile::TempDir;

/// The paused clock moved forward by at most 2 ms per 200 µs of real time, so it never jumps over a loopback
/// answer to a request's deadline (as in `hae-index/tests/crawl.rs`).
struct Warp(tokio::task::JoinHandle<()>);

impl Drop for Warp {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn warp() -> Warp {
    Warp(tokio::spawn(async {
        loop {
            std::thread::sleep(Duration::from_micros(200));
            tokio::time::advance(Duration::from_millis(2)).await;
            tokio::task::yield_now().await;
        }
    }))
}

const HOST: &str = "blog.fixture.test";

async fn stack(web: &FixtureWeb, dir: &TempDir) -> WebStack {
    let net = Net::for_tests(
        NetConfig {
            allow: DomainList::default(),
            deny: DomainList::default(),
            cache_dir: dir.path().join("cache"),
            cache_max_bytes: 50 << 20,
            log_file: None,
            global_inflight: 16,
        },
        web.resolver(),
    );
    let index =
        Arc::new(LocalIndex::open(&dir.path().join("index"), IndexLimits::default()).unwrap());
    WebStack::given_indexed(net, WebConfig::default(), Some(index)).unwrap()
}

/// A session's `webfetch` of `path` on the blog: through the stack's `Web`, so the page lands in the index.
async fn session_fetch(s: &WebStack, path: &str) {
    let args = FetchArgs {
        url: format!("https://{HOST}{path}"),
        query: None,
        format: Format::Markdown,
        offset: 0,
        max_chars: 4000,
        timeout: Duration::from_secs(30),
        user_typed: true,
    };
    let ctx = CallCtx {
        session: "s".into(),
        call: "c".into(),
        cancel: CancellationToken::new(),
    };
    s.web.fetch(args, &ctx).await.unwrap();
}

fn bot(r: &Recorded) -> bool {
    r.header("user-agent")
        .is_some_and(|a| a.starts_with("HaecceityBot/"))
}

fn crawled(web: &FixtureWeb) -> usize {
    web.requests_to(HOST).iter().filter(|r| bot(r)).count()
}

fn crawl_cfg() -> WebCrawlConfig {
    WebCrawlConfig {
        background: true,
        ..WebCrawlConfig::default()
    }
}

/// Waits (on the warped clock) until the crawler has sent `n` requests to the blog.
async fn until_crawled(web: &FixtureWeb, n: usize) {
    for _ in 0..600 {
        if crawled(web) >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the crawler sent {} requests, want {n}", crawled(web));
}

/// Q6: off by default, so `build` never opens a frontier; on without the index it does not start (no seeds) and
/// says why. (A project layer cannot turn it on: `web_e2e::project_cannot_loosen`.) No crawler runs here, so the
/// real fetcher of `build` sends nothing.
#[tokio::test]
async fn off_by_default_and_never_without_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let mut loaded = hae_config::LoadedConfig::default();
    assert!(!loaded.config.web.crawl.background);
    let s = build(&loaded, dir.path(), None, None).unwrap();
    assert!(!dir.path().join("web/crawl.sqlite").exists());
    drop(s);
    loaded.config.web.crawl.background = true;
    loaded.config.web.index.record = false;
    let s = build(&loaded, dir.path(), None, None).unwrap();
    assert!(!dir.path().join("web/crawl.sqlite").exists());
    assert!(
        s.warnings
            .iter()
            .any(|w| w.contains("background crawler did not start")
                && w.contains("Remember the pages it read")),
        "{:?}",
        s.warnings
    );
}

/// S27 through the hook: the background crawler and a session's fetches on one host share the stack's one
/// per-host bucket (every request ≥ 1 s apart, the crawler's ≥ 2 s apart); `stop_crawl` ends it, and after it
/// nothing more is sent; a new start on the same frontier resumes without reading the sitemap again.
#[tokio::test(start_paused = true)]
async fn the_background_crawler_shares_the_session_bucket_and_stops() {
    let _warp = warp();
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let s = stack(&web, &dir).await;
    let db = dir.path().join("web/crawl.sqlite");
    // The session reads a page first: it is the crawler's only seed.
    session_fetch(&s, "/posts/1.html").await;
    s.index.as_ref().unwrap().flush();
    s.start_crawl(&db, &crawl_cfg()).unwrap();
    for n in 30..34 {
        session_fetch(&s, &format!("/posts/{n}.html")).await;
    }
    until_crawled(&web, 4).await;
    tokio::time::timeout(Duration::from_secs(5), s.stop_crawl())
        .await
        .expect("stop_crawl returns at once");
    // `robots.txt` is the fetcher's own request, outside the bucket (WE2).
    let all: Vec<Recorded> = web
        .requests_to(HOST)
        .into_iter()
        .filter(|r| r.path() != "/robots.txt")
        .collect();
    assert!(all.iter().any(|r| !bot(r)) && all.iter().any(bot));
    for w in all.windows(2) {
        let d = w[1].at - w[0].at;
        assert!(
            d + Duration::from_millis(20) >= Duration::from_secs(1),
            "{} then {}: {d:?}",
            w[0].target,
            w[1].target
        );
    }
    let crawler: Vec<&Recorded> = all.iter().filter(|r| bot(r)).collect();
    for w in crawler.windows(2) {
        assert!(w[1].at - w[0].at + Duration::from_millis(20) >= Duration::from_secs(2));
    }
    assert_eq!(
        crawler
            .iter()
            .filter(|r| r.path() == "/sitemap.xml")
            .count(),
        1
    );
    let stopped = crawled(&web);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(crawled(&web), stopped, "a request after stop_crawl");
    // The same frontier again: it continues (no second sitemap read the same day).
    s.start_crawl(&db, &crawl_cfg()).unwrap();
    until_crawled(&web, stopped + 1).await;
    s.stop_crawl().await;
    let sitemaps = web
        .requests_to(HOST)
        .iter()
        .filter(|r| bot(r) && r.path() == "/sitemap.xml")
        .count();
    assert_eq!(sitemaps, 1);
}

/// The process (or the last holder of the stack) ends: dropping the stack cancels the crawler.
#[tokio::test(start_paused = true)]
async fn dropping_the_stack_stops_the_crawler() {
    let _warp = warp();
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let s = stack(&web, &dir).await;
    session_fetch(&s, "/posts/1.html").await;
    s.index.as_ref().unwrap().flush();
    s.start_crawl(&dir.path().join("web/crawl.sqlite"), &crawl_cfg())
        .unwrap();
    until_crawled(&web, 2).await;
    drop(s);
    // A request already in flight may still arrive.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let n = crawled(&web);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(crawled(&web), n, "a request after the stack dropped");
}
