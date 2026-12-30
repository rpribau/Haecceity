//! WE10: the crawler on the fixture web (§3.12, §5.2, §5.4; S11 crawler part, S27). Every assertion about what
//! was or was not sent is read from the fixture's request recorder, on the paused tokio clock. No real network.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hae_fixture_web::{FixtureWeb, Recorded};
use hae_index::{CrawlBudget, CrawlConfig, CrawlReport, Crawler, IndexLimits, LocalIndex};
use hae_net::{DomainList, Net, NetConfig, Request, Role};
use hae_web::{CancellationToken, Index, Kind, Page, PageSignals, Url};
use tempfile::TempDir;

/// The paused clock, moved forward by at most 2 ms of tokio time per 200 µs of real time (≤ 10× real speed). Left
/// alone, a paused runtime jumps straight to the next timer whenever every task waits on socket I/O, which can fire a
/// request's deadline before the fixture's loopback answer is read (WE2's and WE4's notes). This task keeps the
/// runtime busy so it never jumps, and the politeness intervals still pass in seconds of real time, not minutes.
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

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

struct Env {
    _warp: Option<Warp>,
    web: FixtureWeb,
    net: Net,
    index: Arc<LocalIndex>,
    dir: TempDir,
}

impl Env {
    async fn new() -> Env {
        Env::start(Some(warp())).await
    }

    /// The real clock: a PDF child's 10 s limit must be real seconds, not warped ones.
    async fn real() -> Env {
        Env::start(None).await
    }

    async fn start(warp: Option<Warp>) -> Env {
        let web = FixtureWeb::start().await;
        let dir = TempDir::new().unwrap();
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
        Env {
            _warp: warp,
            web,
            net,
            index,
            dir,
        }
    }

    fn db(&self) -> std::path::PathBuf {
        self.dir.path().join("web").join("crawl.sqlite")
    }

    fn crawler(&self, cfg: CrawlConfig) -> Crawler {
        Crawler::new(self.net.clone(), self.index.clone(), &self.db(), cfg).unwrap()
    }

    /// A page the person's session read (`webfetch`), with the links it had.
    fn session_page(&self, url: &str, links: &[&str]) {
        self.page(url, links, "webfetch");
    }

    fn page(&self, url: &str, links: &[&str], source: &str) {
        // Words drawn from the URL, so two seed pages are never near-duplicates (the index would merge them).
        let mut x = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
        });
        let body: String = (0..80)
            .map(|_| {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                format!("w{:x} ", (x >> 40) % 50_000)
            })
            .collect();
        self.index.record(&Page {
            url: u(url),
            canonical: u(url),
            title: format!("Seed {url}"),
            lang: None,
            kind: Kind::Other,
            published: None,
            fetched: chrono::Utc::now(),
            headings: Vec::new(),
            simhash: hae_web::extract::simhash(&body),
            markdown: body,
            links: links.iter().map(|l| u(l)).collect(),
            signals: PageSignals::default(),
            source: source.into(),
        });
        self.index.flush();
    }

    /// Requests to `host` other than `robots.txt`, in order.
    fn sent(&self, host: &str) -> Vec<Recorded> {
        self.web
            .requests_to(host)
            .into_iter()
            .filter(|r| r.path() != "/robots.txt")
            .collect()
    }

    fn targets(&self, host: &str) -> Vec<String> {
        self.sent(host).into_iter().map(|r| r.target).collect()
    }

    /// One SQL value from the frontier (the test reads the crawler's own file).
    fn sql<T: rusqlite::types::FromSql>(&self, q: &str, p: &[&dyn rusqlite::ToSql]) -> T {
        let db = rusqlite::Connection::open(self.db()).unwrap();
        db.query_row(q, p, |r| r.get(0)).unwrap()
    }

    fn exec(&self, q: &str) {
        rusqlite::Connection::open(self.db())
            .unwrap()
            .execute_batch(q)
            .unwrap();
    }
}

async fn run(c: &Crawler, max_pages: u32) -> CrawlReport {
    c.run(
        CrawlBudget {
            duration: Duration::from_secs(3600),
            max_pages,
        },
        CancellationToken::new(),
    )
    .await
}

/// Percent-decodes unreserved octets, as the robots matcher does, so `/%61rticles/` counts as `/articles/`.
fn decoded(path: &str) -> String {
    let b = path.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&path[i + 1..i + 3], 16)
            && (v.is_ascii_alphanumeric() || b"-._~".contains(&v))
        {
            out.push(v as char);
            i += 3;
            continue;
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// Asserts that consecutive requests in `reqs` are at least `gap` apart on the tokio clock, as the server saw them.
/// The arrival times carry each request's own trip through the warped clock (a few ms), so 20 ms of slack.
fn spaced(reqs: &[Recorded], gap: Duration) {
    for w in reqs.windows(2) {
        let d = w[1].at - w[0].at;
        assert!(
            d + Duration::from_millis(20) >= gap,
            "{} then {} only {d:?} apart (want {gap:?})",
            w[0].target,
            w[1].target
        );
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_index_sends_nothing() {
    let env = Env::new().await;
    let r = run(&env.crawler(CrawlConfig::default()), 100).await;
    assert_eq!(r, CrawlReport::default());
    assert!(env.web.requests().is_empty(), "{:?}", env.web.requests());
}

#[tokio::test(start_paused = true)]
async fn seeds_come_only_from_session_pages() {
    let env = Env::new().await;
    // A page the crawler itself recorded is not a seed: its links are never followed from the index.
    env.page(
        "https://robots-allow.fixture.test/crawled.html",
        &["https://robots-allow.fixture.test/from-crawled.html"],
        "crawl",
    );
    env.session_page(
        "https://robots-allow.fixture.test/read.html",
        &["https://robots-allow.fixture.test/from-session.html"],
    );
    let r = run(&env.crawler(CrawlConfig::default()), 100).await;
    let sent = env.targets("robots-allow.fixture.test");
    assert!(sent.contains(&"/from-session.html".to_string()), "{sent:?}");
    assert!(!sent.iter().any(|t| t.contains("crawled")), "{sent:?}");
    // The session page itself is known (already read): not fetched again before its recrawl day.
    assert!(!sent.contains(&"/read.html".to_string()), "{sent:?}");
    assert_eq!(r.hosts, 1);
    // Every request names the crawler, never the session token or a browser.
    for req in env.web.requests() {
        let ua = req.header("user-agent").unwrap();
        assert!(ua.starts_with("HaecceityBot/"), "{ua}");
    }
}

#[tokio::test(start_paused = true)]
async fn no_request_to_a_disallowed_path() {
    let env = Env::new().await;
    env.session_page(
        "https://news.fixture.test/",
        &[
            "https://news.fixture.test/articles/1.html",
            "https://news.fixture.test/%61rticles/2.html",
            "https://news.fixture.test/articles/3.html?x=1",
            "https://news.fixture.test/briefs/1.html",
            "https://news.fixture.test/briefs/2.html",
        ],
    );
    let c = env.crawler(CrawlConfig::default());
    let r = run(&c, 100).await;
    let sent = env.targets("news.fixture.test");
    assert!(sent.contains(&"/briefs/1.html".to_string()), "{sent:?}");
    assert!(sent.contains(&"/briefs/2.html".to_string()), "{sent:?}");
    for t in &sent {
        assert!(
            !decoded(t).starts_with("/articles/"),
            "disallowed path sent: {t}"
        );
    }
    assert!(r.skipped >= 3, "{r:?}");
    // Robots came first, with the crawler's token.
    let all = env.web.requests_to("news.fixture.test");
    assert_eq!(all[0].path(), "/robots.txt");
    // A second run does not try them again today (deferred a day, not retried).
    run(&c, 100).await;
    for t in env.targets("news.fixture.test") {
        assert!(!decoded(&t).starts_with("/articles/"), "{t}");
    }
}

#[tokio::test(start_paused = true)]
async fn sitemap_first_then_pages_one_at_a_time_every_two_seconds() {
    let env = Env::new().await;
    env.session_page("https://blog.fixture.test/posts/1.html", &[]);
    let r = run(&env.crawler(CrawlConfig::default()), 6).await;
    let all = env.web.requests_to("blog.fixture.test");
    let paths: Vec<&str> = all.iter().map(|r| r.path()).collect();
    assert_eq!(paths[0], "/robots.txt", "{paths:?}");
    assert_eq!(paths[1], "/sitemap.xml", "{paths:?}");
    assert!(
        paths[2..].iter().all(|p| p.starts_with("/posts/")),
        "{paths:?}"
    );
    // 6 requests in this run: the sitemap and five pages (robots.txt is the fetcher's, not counted).
    assert_eq!(all.len(), 7, "{paths:?}");
    assert_eq!(r.pages, 5);
    // One at a time, 1 per 2 s (the `Crawl` profile), robots.txt included.
    spaced(&all, Duration::from_secs(2));
    // Posts from the sitemap are now in the index, recorded as the crawler's.
    let got = env
        .index
        .get(&u(&format!("https://blog.fixture.test{}", paths[2])))
        .unwrap();
    assert_eq!(got.source, "crawl");
}

#[tokio::test(start_paused = true)]
async fn crawl_delay_is_honoured_in_full_and_over_60_s_skips_the_host() {
    let env = Env::new().await;
    // arxiv.org: `Crawl-delay: 15`, `Allow: /abs/`, `Disallow: /` for `*`.
    env.session_page(
        "https://arxiv.org/abs/2401.00001",
        &[
            "https://arxiv.org/abs/2401.00002",
            "https://arxiv.org/abs/2401.00003",
            "https://arxiv.org/list/cs.AI/recent",
        ],
    );
    // robots-delay: 90 s for `HaecceityBot`, more than the 60 s the crawler accepts.
    env.session_page(
        "https://robots-delay.fixture.test/a.html",
        &["https://robots-delay.fixture.test/b.html"],
    );
    let c = env.crawler(CrawlConfig::default());
    let r = run(&c, 100).await;
    let arxiv = env.web.requests_to("arxiv.org");
    let abs: Vec<&str> = arxiv.iter().map(|r| r.target.as_str()).collect();
    assert!(abs.contains(&"/abs/2401.00002"), "{abs:?}");
    assert!(abs.contains(&"/abs/2401.00003"), "{abs:?}");
    assert!(!abs.iter().any(|p| p.starts_with("/list")), "{abs:?}");
    // `robots.txt` is read before the delay is known (2 s, the profile); every request after it waits 15 s.
    spaced(&arxiv, Duration::from_secs(2));
    spaced(&arxiv[1..], Duration::from_secs(15));
    // The 90 s host: its robots.txt only; skipped for the day, persisted.
    let delay: Vec<String> = env
        .web
        .requests_to("robots-delay.fixture.test")
        .into_iter()
        .map(|r| r.target)
        .collect();
    assert_eq!(delay, ["/robots.txt"]);
    assert!(r.skipped >= 1, "{r:?}");
    let until: i64 = env.sql(
        "SELECT penalty_until FROM hosts WHERE host = 'robots-delay.fixture.test'",
        &[],
    );
    assert!(until > chrono::Utc::now().timestamp() + 23 * 3600);
}

#[tokio::test(start_paused = true)]
async fn a_429_pauses_the_host_and_the_pause_survives_a_restart() {
    let env = Env::new().await;
    env.session_page(
        "https://traps.fixture.test/landing.html",
        &["https://traps.fixture.test/429-none"],
    );
    let r = run(&env.crawler(CrawlConfig::default()), 100).await;
    let sent = env.targets("traps.fixture.test");
    // The 429 is the last thing sent to the host: no retry, nothing after it.
    assert_eq!(
        sent.last().map(String::as_str),
        Some("/429-none"),
        "{sent:?}"
    );
    assert_eq!(sent.iter().filter(|t| *t == "/429-none").count(), 1);
    assert!(
        r.errors.iter().any(|e| e.contains("traps.fixture.test")),
        "{r:?}"
    );
    let until: i64 = env.sql(
        "SELECT penalty_until FROM hosts WHERE host = 'traps.fixture.test'",
        &[],
    );
    assert!(until >= chrono::Utc::now().timestamp() + 14 * 60);
    // A new process (new fetcher, so no in-memory pause) still leaves the host alone.
    let before = env.web.requests_to("traps.fixture.test").len();
    let net2 = Net::for_tests(
        NetConfig {
            allow: DomainList::default(),
            deny: DomainList::default(),
            cache_dir: env.dir.path().join("cache2"),
            cache_max_bytes: 0,
            log_file: None,
            global_inflight: 16,
        },
        env.web.resolver(),
    );
    let c2 = Crawler::new(net2, env.index.clone(), &env.db(), CrawlConfig::default()).unwrap();
    run(&c2, 100).await;
    assert_eq!(env.web.requests_to("traps.fixture.test").len(), before);
}

#[tokio::test(start_paused = true)]
async fn depth_stops_at_two_and_traps_are_never_queued() {
    let env = Env::new().await;
    // `/trap/<x>` links one level deeper and to itself with `?sid=`; `/calendar/` links to months for ever.
    env.session_page(
        "https://traps.fixture.test/landing.html",
        &[
            "https://traps.fixture.test/trap/a",
            "https://traps.fixture.test/calendar/2026/12",
        ],
    );
    run(&env.crawler(CrawlConfig::default()), 100).await;
    let sent = env.targets("traps.fixture.test");
    let trap: Vec<&String> = sent.iter().filter(|t| t.starts_with("/trap/")).collect();
    // depth 1 `/trap/a`, depth 2 `/trap/a/<word>`; the depth-3 link is not queued.
    assert_eq!(trap.len(), 2, "{sent:?}");
    assert_eq!(trap[0], "/trap/a");
    assert_eq!(trap[1].matches('/').count(), 3, "{sent:?}");
    assert!(!sent.iter().any(|t| t.contains("sid=")), "{sent:?}");
    // The calendar seed's neighbours look like an endless archive: only the linked month is read.
    let cal: Vec<&String> = sent
        .iter()
        .filter(|t| t.starts_with("/calendar/"))
        .collect();
    assert!(cal.len() <= 1, "{sent:?}");
}

#[tokio::test(start_paused = true)]
async fn budgets_per_run_per_host_and_per_day() {
    let env = Env::new().await;
    env.session_page("https://docs.fixture.test/guide/1.html", &[]);
    env.session_page("https://blog.fixture.test/posts/2.html", &[]);
    // Per host per day: 3 requests (the sitemap counts).
    let c = env.crawler(CrawlConfig {
        pages_per_day: 2000,
        pages_per_host_per_day: 3,
    });
    run(&c, 100).await;
    assert_eq!(env.sent("blog.fixture.test").len(), 3);
    assert_eq!(env.sent("docs.fixture.test").len(), 3);
    // Same day, new run: nothing more to those hosts.
    run(&c, 100).await;
    assert_eq!(env.sent("blog.fixture.test").len(), 3);
    assert_eq!(env.sent("docs.fixture.test").len(), 3);

    // Per day in all: 5 across both hosts, over two runs.
    let env = Env::new().await;
    env.session_page("https://docs.fixture.test/guide/1.html", &[]);
    env.session_page("https://blog.fixture.test/posts/2.html", &[]);
    let c = env.crawler(CrawlConfig {
        pages_per_day: 5,
        pages_per_host_per_day: 200,
    });
    run(&c, 2).await;
    let n = |env: &Env| env.sent("blog.fixture.test").len() + env.sent("docs.fixture.test").len();
    // Per run: 2, though two hosts run at once.
    assert_eq!(n(&env), 2);
    run(&c, 100).await;
    assert_eq!(n(&env), 5);
}

#[tokio::test(start_paused = true)]
async fn recrawl_is_conditional_and_304_doubles_the_interval() {
    let env = Env::new().await;
    env.session_page(
        "https://robots-allow.fixture.test/read.html",
        &["https://robots-allow.fixture.test/stable.html"],
    );
    let c = env.crawler(CrawlConfig::default());
    run(&c, 100).await;
    let key =
        "SELECT interval FROM urls WHERE url = 'https://robots-allow.fixture.test/stable.html'";
    assert_eq!(env.sql::<i64>(key, &[]), 86_400);
    // A day later (the frontier's time and the cache's 15-minute floor both passed).
    env.exec("UPDATE urls SET next_fetch = 0 WHERE url = 'https://robots-allow.fixture.test/stable.html'");
    env.net.advance_cache_clock(Duration::from_secs(16 * 60));
    env.web.clear();
    run(&c, 100).await;
    let sent = env.sent("robots-allow.fixture.test");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].target, "/stable.html");
    assert!(sent[0].header("if-none-match").is_some(), "{sent:?}");
    // Unchanged: the interval doubled.
    assert_eq!(env.sql::<i64>(key, &[]), 2 * 86_400);
    let state: String = env.sql(
        "SELECT state FROM urls WHERE url = 'https://robots-allow.fixture.test/stable.html'",
        &[],
    );
    assert_eq!(state, "done");
}

#[tokio::test(start_paused = true)]
async fn a_killed_run_resumes_without_fetching_again() {
    let env = Env::new().await;
    env.session_page("https://blog.fixture.test/posts/1.html", &[]);
    let c = Arc::new(env.crawler(CrawlConfig::default()));
    let task = {
        let c = c.clone();
        tokio::spawn(async move { run(&c, 100).await })
    };
    // Kill it mid-crawl: the task is dropped at whatever await it was in.
    while env.sent("blog.fixture.test").len() < 4 {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    task.abort();
    let _ = task.await;
    drop(c);
    let first = env.targets("blog.fixture.test");
    // A new crawler on the same frontier file resumes.
    let c = env.crawler(CrawlConfig::default());
    run(&c, 4).await;
    let all = env.targets("blog.fixture.test");
    let second = &all[first.len()..];
    assert!(!second.is_empty());
    assert!(
        !second.contains(&"/sitemap.xml".to_string()),
        "sitemap read twice: {all:?}"
    );
    // Nothing done before the kill is fetched again (the one in flight at the kill may be).
    let again = second.iter().filter(|t| first.contains(t)).count();
    assert!(again <= 1, "{all:?}");
}

/// WE14 row 16: two crawlers on one frontier, each with a fetcher and a cache of its own as in two processes.
#[tokio::test(start_paused = true)]
async fn two_crawlers_ask_for_each_url_once() {
    let env = Env::new().await;
    // Links, so that the second one has work while the first one reads the sitemap.
    let links: Vec<String> = (2..10)
        .map(|n| format!("https://blog.fixture.test/posts/{n}.html"))
        .collect();
    let links: Vec<&str> = links.iter().map(String::as_str).collect();
    env.session_page("https://blog.fixture.test/posts/1.html", &links);
    let net = Net::for_tests(
        NetConfig {
            allow: DomainList::default(),
            deny: DomainList::default(),
            cache_dir: env.dir.path().join("cache2"),
            cache_max_bytes: 50 << 20,
            log_file: None,
            global_inflight: 16,
        },
        env.web.resolver(),
    );
    let a = env.crawler(CrawlConfig::default());
    let b = Crawler::new(net, env.index.clone(), &env.db(), CrawlConfig::default()).unwrap();
    let (ra, rb) = tokio::join!(run(&a, 8), run(&b, 8));
    assert!(ra.pages > 0 && rb.pages > 0, "both worked: {ra:?} {rb:?}");
    let mut sent = env.targets("blog.fixture.test");
    let all = sent.len();
    sent.sort();
    sent.dedup();
    assert_eq!(sent.len(), all, "asked twice: {sent:?}");
    let held: i64 = env.sql("SELECT COUNT(*) FROM urls WHERE claimed_until <> 0", &[]);
    assert_eq!(held, 0, "every claim was given back");
}

#[tokio::test(start_paused = true)]
async fn noindex_and_search_no_pages_are_not_stored() {
    let env = Env::new().await;
    env.session_page(
        "https://meta.fixture.test/plain.html",
        &[
            "https://meta.fixture.test/noindex.html",
            "https://meta.fixture.test/token-bot.html",
            "https://meta.fixture.test/nosnippet.html",
            "https://signals-nosearch.fixture.test/page.html",
        ],
    );
    run(&env.crawler(CrawlConfig::default()), 100).await;
    let meta = env.targets("meta.fixture.test");
    assert!(meta.contains(&"/noindex.html".to_string()), "{meta:?}");
    assert!(
        env.index
            .get(&u("https://meta.fixture.test/noindex.html"))
            .is_none()
    );
    // `<meta name="haecceitybot" content="noindex">` names the crawler.
    assert!(
        env.index
            .get(&u("https://meta.fixture.test/token-bot.html"))
            .is_none()
    );
    // nosnippet is kept as title only, like a session's.
    let ns = env
        .index
        .get(&u("https://meta.fixture.test/nosnippet.html"))
        .unwrap();
    assert!(ns.markdown.is_empty());
    // search=no: never crawled, so only robots.txt was asked.
    let ns: Vec<String> = env
        .web
        .requests_to("signals-nosearch.fixture.test")
        .into_iter()
        .map(|r| r.target)
        .collect();
    assert_eq!(ns, ["/robots.txt"]);
    assert!(
        env.index
            .get(&u("https://signals-nosearch.fixture.test/page.html"))
            .is_none()
    );
}

/// S27: one bucket per host for every role; with a session and the crawler on the same host, no two requests come
/// closer than the host's interval (1 s, the `Fetch` profile), and the crawler's own stay 2 s apart.
#[tokio::test(start_paused = true)]
async fn a_session_and_the_crawler_share_one_bucket_per_host() {
    let env = Env::new().await;
    env.session_page("https://blog.fixture.test/posts/1.html", &[]);
    let c = env.crawler(CrawlConfig::default());
    let session = async {
        for n in 30..36 {
            let req = Request::get(
                u(&format!("https://blog.fixture.test/posts/{n}.html")),
                Role::Fetch,
            );
            env.net.get(req).await.unwrap();
        }
    };
    let (r, ()) = tokio::join!(run(&c, 8), session);
    // 8 requests: the sitemap and 7 pages.
    assert_eq!(r.pages, 7);
    let all = env.web.requests_to("blog.fixture.test");
    let bot = |r: &Recorded| r.header("user-agent").unwrap().starts_with("HaecceityBot/");
    assert!(all.iter().any(|r| !bot(r)) && all.iter().any(bot));
    spaced(&all, Duration::from_secs(1));
    let crawler: Vec<Recorded> = all.iter().filter(|r| bot(r)).cloned().collect();
    spaced(&crawler, Duration::from_secs(2));
}

#[tokio::test(start_paused = true)]
async fn the_frontier_file_is_private() {
    let env = Env::new().await;
    let _c = env.crawler(CrawlConfig::default());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&env.db()), 0o600);
        assert_eq!(mode(env.db().parent().unwrap()), 0o700);
    }
}

/// This test binary is its own PDF child (as in `hae-web`'s extract tests).
fn pdf_runner() -> hae_web::extract::PdfRunner {
    hae_web::extract::PdfRunner {
        program: std::env::current_exe().unwrap(),
        args: [
            "pdf_child_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ]
        .map(String::from)
        .to_vec(),
        env: vec![("HAE_PDF_CHILD".into(), "1".into())],
    }
}

#[test]
fn pdf_child_entry() {
    if std::env::var_os("HAE_PDF_CHILD").is_some() {
        std::process::exit(hae_web::extract::pdf::child_main());
    }
}

/// PDFs are queued and read through the PDF child process; arXiv e-prints are never queued (its terms, \[A1\]).
#[tokio::test(flavor = "multi_thread")]
async fn pdfs_are_read_in_the_child_and_arxiv_eprints_never_queued() {
    let env = Env::real().await;
    env.session_page(
        "http://pdf.fixture.test/",
        &[
            "http://pdf.fixture.test/text.pdf",
            "http://arxiv.org/pdf/2601.00001v1",
        ],
    );
    let r = run(
        &env.crawler(CrawlConfig::default()).with_pdf(pdf_runner()),
        10,
    )
    .await;
    assert_eq!(r.pages, 1, "{r:?}");
    assert_eq!(
        env.targets("pdf.fixture.test"),
        ["/sitemap.xml", "/text.pdf"]
    );
    assert!(env.web.requests_to("arxiv.org").is_empty());
    // The fixture answers on https (the final URL is the one recorded).
    let page = env
        .index
        .get(&u("https://pdf.fixture.test/text.pdf"))
        .unwrap();
    assert_eq!(page.source, "crawl");
    assert!(page.markdown.contains("[p. 2]"), "{}", page.markdown);
}

/// WE14: a crawler without a PDF reader (`hae-search`) never queues a `.pdf` link, so nothing is fetched to be
/// thrown away; the host's sitemap is still read.
#[tokio::test(start_paused = true)]
async fn without_pdfs_no_pdf_is_queued() {
    let env = Env::new().await;
    env.session_page(
        "http://pdf.fixture.test/",
        &[
            "http://pdf.fixture.test/text.pdf",
            "http://pdf.fixture.test/UPPER.PDF",
        ],
    );
    let c = env.crawler(CrawlConfig::default()).without_pdfs();
    c.seed(&[u("https://pdf.fixture.test/seeded.pdf")]).unwrap();
    run(&c, 10).await;
    assert!(
        env.targets("pdf.fixture.test")
            .contains(&"/sitemap.xml".to_string())
    );
    assert!(
        env.targets("pdf.fixture.test")
            .iter()
            .all(|t| !t.to_ascii_lowercase().ends_with(".pdf")),
        "{:?}",
        env.targets("pdf.fixture.test")
    );
    let queued: i64 = env.sql(
        "SELECT COUNT(*) FROM urls WHERE url LIKE '%.pdf' OR url LIKE '%.PDF'",
        &[],
    );
    assert_eq!(queued, 0);
}
