//! The opt-in crawler (§3.12; WE10): SQLite frontier, per-host scheduler, recrawl. Role `Crawl` only, through the
//! process's one `Net`: robots for `HaecceityBot`, the per-host bucket shared with every session (\[A15\]), the
//! cache, the domain lists. It never calls an `api_docs` source (\[A1\]): every request has the robots basis.
//! Seeds come only from pages the person's sessions fetched (O3, `seeds`).

mod frontier;
mod scheduler;
mod seeds;
mod worker;

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hae_net::Net;
use hae_web::extract::PdfRunner;
use hae_web::{CancellationToken, Kind};
use tokio::task::JoinSet;

use crate::LocalIndex;

pub use scheduler::{MAX_CRAWL_DELAY_SECS, MAX_DEPTH, trap};

/// `Page::source` of the pages the crawler records; such pages are never seeds.
pub const SOURCE: &str = "crawl";
/// Hosts crawled at once (each in series, one request at a time); the fetcher's crawler lane caps the total.
const HOSTS_AT_ONCE: usize = 4;
/// A request's deadline on top of the host's `Crawl-delay` (the bucket wait counts toward the deadline).
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Crawler {
    inner: Arc<Inner>,
}

/// `web.crawl.*` (§1.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawlConfig {
    pub pages_per_day: u32,
    pub pages_per_host_per_day: u32,
}

impl Default for CrawlConfig {
    fn default() -> Self {
        CrawlConfig {
            pages_per_day: 2000,
            pages_per_host_per_day: 200,
        }
    }
}

/// How much one `run` may do (`hae web crawl --for <d>`, `/web crawl <min>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawlBudget {
    pub duration: Duration,
    /// Requests this run (sitemaps and refused or failed fetches count).
    pub max_pages: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrawlReport {
    /// Pages fetched (new, changed or unchanged).
    pub pages: u32,
    /// Hosts the run worked on.
    pub hosts: u32,
    /// URLs or hosts left for now: robots, signals, `Crawl-delay` over 60 s, refusals, dead links.
    pub skipped: u32,
    /// Hosts that said stop or failed three times in a row.
    pub errors: Vec<String>,
}

pub(crate) struct Inner {
    net: Net,
    index: Arc<LocalIndex>,
    frontier: frontier::Frontier,
    cfg: CrawlConfig,
    /// PDFs are read in this child process (`hae __pdf-extract` by default).
    pdf: PdfRunner,
}

/// Docs and Q&A pages put their host before others of the same depth (§3.12 "Order").
fn docs_kind(kind: Kind) -> bool {
    matches!(kind, Kind::Docs | Kind::Qa)
}

impl Inner {
    fn now(&self) -> i64 {
        chrono::Utc::now().timestamp()
    }

    fn today(&self) -> String {
        chrono::Utc::now().format("%Y-%m-%d").to_string()
    }
}

/// One run's budget and report, shared by its host tasks.
pub(crate) struct Stop {
    max: u32,
    used: AtomicU32,
    lock: Mutex<()>,
    report: Mutex<CrawlReport>,
}

impl Stop {
    /// Reserves one request to `host` if it fits this run, today's total and `host`'s day, and counts it in the
    /// frontier. Check and count happen under one lock, so host tasks running at once never overshoot.
    fn take(&self, c: &Inner, host: &str) -> bool {
        let _one = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let today = c.today();
        if self.exhausted(c)
            || c.frontier.host_requests_today(host, &today) >= c.cfg.pages_per_host_per_day
        {
            return false;
        }
        if let Err(e) = c.frontier.count_request(host, &today, c.now()) {
            tracing::warn!("crawl frontier: {e:#}");
            return false;
        }
        self.used.fetch_add(1, Ordering::AcqRel);
        true
    }

    fn exhausted(&self, c: &Inner) -> bool {
        self.used.load(Ordering::Acquire) >= self.max
            || c.frontier.requests_today(&c.today()) >= c.cfg.pages_per_day
    }

    fn note(&self, f: impl FnOnce(&mut CrawlReport)) {
        f(&mut self.report.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

impl Crawler {
    /// `net` is the process's one fetcher (the same `Net` the engine uses), so the crawler shares its per-host
    /// buckets, robots cache and domain lists. `db` is `<data_dir>/web/crawl.sqlite`.
    pub fn new(
        net: Net,
        index: Arc<LocalIndex>,
        db: &Path,
        cfg: CrawlConfig,
    ) -> anyhow::Result<Crawler> {
        Ok(Crawler {
            inner: Arc::new(Inner {
                net,
                index,
                frontier: frontier::Frontier::open(db)?,
                cfg,
                pdf: PdfRunner::default(),
            }),
        })
    }

    /// Queues URLs the operator of a `hae-search` server named (`POST /v1/seed`, `search.toml` `seeds`) at
    /// depth 0 (WE11). The trap rules apply here; the caller has checked `ssrf::check_url` and the domain lists, and
    /// each fetch still goes through robots, SSRF at resolution and every budget. Returns how many were new.
    pub fn seed(&self, urls: &[url::Url]) -> anyhow::Result<usize> {
        let links: Vec<frontier::Link<'_>> = urls
            .iter()
            .filter(|u| trap(u).is_none())
            .map(|url| frontier::Link {
                url,
                depth: 0,
                from: None,
            })
            .collect();
        self.inner.frontier.enqueue(&links, &self.inner.today())
    }

    /// The PDF child to use instead of this executable's `__pdf-extract` (tests; a binary without that subcommand).
    pub fn with_pdf(mut self, pdf: PdfRunner) -> Crawler {
        Arc::get_mut(&mut self.inner)
            .expect("with_pdf before run")
            .pdf = pdf;
        self
    }

    /// No PDF reader (`hae-search`, which has no `__pdf-extract`): `.pdf` links are never queued, and a PDF
    /// served under another name is fetched but not read.
    pub fn without_pdfs(mut self) -> Crawler {
        Arc::get_mut(&mut self.inner)
            .expect("without_pdfs before run")
            .frontier
            .pdfs = false;
        self
    }

    /// Crawls until the budget, the day's limits, `cancel`, or an empty frontier. Kill-safe: stopping at any point
    /// (cancel, drop, a killed process) leaves the frontier consistent and the next run resumes from it.
    pub async fn run(&self, budget: CrawlBudget, cancel: CancellationToken) -> CrawlReport {
        let c = self.inner.clone();
        seeds::from_index(&c);
        let stop = Arc::new(Stop {
            max: budget.max_pages,
            used: AtomicU32::new(0),
            lock: Mutex::default(),
            report: Mutex::default(),
        });
        let hosts = Mutex::new(HashSet::new());
        let deadline = tokio::time::Instant::now() + budget.duration;
        tokio::select! {
            _ = cancel.cancelled() => {}
            _ = tokio::time::sleep_until(deadline) => {}
            _ = drive(&c, &stop, &hosts) => {}
        }
        // Dropping `drive` aborted the host tasks at an await point: no frontier write is ever half done.
        c.index.flush();
        let mut report = stop
            .report
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        report.hosts = hosts.lock().unwrap_or_else(|e| e.into_inner()).len() as u32;
        report
    }
}

/// Keeps up to `HOSTS_AT_ONCE` host tasks running while hosts have due URLs.
async fn drive(c: &Arc<Inner>, stop: &Arc<Stop>, hosts: &Mutex<HashSet<String>>) {
    let mut set = JoinSet::new();
    let mut busy = HashSet::new();
    loop {
        let want = HOSTS_AT_ONCE - set.len();
        if want > 0 && !stop.exhausted(c) {
            let due = c.frontier.due_hosts(
                c.now(),
                &c.today(),
                c.cfg.pages_per_host_per_day,
                &busy,
                want,
            );
            for h in due {
                busy.insert(h.clone());
                hosts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(h.clone());
                set.spawn(worker::crawl_host(c.clone(), h, stop.clone()));
            }
        }
        match set.join_next().await {
            None => return,
            Some(Ok(h)) => {
                busy.remove(&h);
            }
            // A panicked host stays busy, so it is not started again in this run.
            Some(Err(e)) => tracing::warn!("crawl host task: {e}"),
        }
    }
}
