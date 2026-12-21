//! The web engine in the core (docs/design/WEB-ENGINE.md §2.3 "Core wiring"; WE9): one [`WebStack`] per
//! process (one `Net`, so one per-host bucket for every session, subagent, `/web` command and the crawler,
//! \[A15\]), built from the user's config by the front end's host (`hae-host`), handed to each engine in
//! `EngineDeps::web`. The engine registers `web_search` and `webfetch` while `Web::enabled(session)`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use hae_config::LoadedConfig;
use hae_config::web::WebCrawlConfig;
use hae_index::{CrawlBudget, CrawlConfig, Crawler, IndexLimits, LocalIndex};
use hae_net::{DomainList, Net, NetConfig};
use hae_web::registry::Override;
use hae_web::{CancellationToken, Index, Web, WebConfig};

/// The process's web engine and what it is built on.
pub struct WebStack {
    /// The one fetcher of the process. WE10's crawler takes this same `Net` (`Crawler::new(net, …)`).
    pub net: Net,
    pub web: Arc<Web>,
    /// `<data_dir>/web/index` when `web.index.record` is on and it opened.
    pub index: Option<Arc<LocalIndex>>,
    /// Startup warnings: registry problems, an index that did not open, pages purged for the deny list.
    pub warnings: Vec<String>,
    /// `<data_dir>/web/notice-shown`: the first-use notice (§1.5) was shown once.
    notice_marker: Option<PathBuf>,
    started: std::sync::atomic::AtomicBool,
    /// The background crawler (`web.crawl.background`, WE10): cancelled when the stack drops.
    crawl: Mutex<Option<(CancellationToken, tokio::task::JoinHandle<()>)>>,
}

/// The background crawler's turn; between turns it waits, then reads the session pages recorded meanwhile.
const CRAWL_TURN: Duration = Duration::from_secs(3600);
const CRAWL_IDLE: Duration = Duration::from_secs(600);

/// §1.5: the first-use notice.
pub const FIRST_USE: &str = "Web tools are on. A search sends your query to the public sites chosen for it (each result lists them) and keeps the pages it reads in a local index (<data_dir>/web/index). Nothing goes to Haecceity's authors or to a search company. /web for settings · \"web\": {\"index\": {\"record\": false}} stops recording · \"web\": {\"enabled\": false} turns it off.";

impl WebStack {
    /// The engine over a given fetcher (tests: `Net::for_tests` on the fixture web) with no index.
    pub fn given(net: Net, cfg: WebConfig) -> anyhow::Result<WebStack> {
        WebStack::given_indexed(net, cfg, None)
    }

    /// [`WebStack::given`] with a local index (tests: the crawler hook).
    pub fn given_indexed(
        net: Net,
        cfg: WebConfig,
        index: Option<Arc<LocalIndex>>,
    ) -> anyhow::Result<WebStack> {
        let web = Arc::new(Web::new(
            Arc::new(net.clone()),
            cfg,
            index.clone().map(|i| i as Arc<dyn Index>),
        )?);
        Ok(WebStack {
            net,
            warnings: web.warnings().to_vec(),
            web,
            index,
            notice_marker: None,
            started: Default::default(),
            crawl: Mutex::default(),
        })
    }

    /// The startup lines of the first engine of the process: the warnings, then the first-use notice
    /// when the web is on (§1.5); empty afterwards.
    pub fn take_startup(&self) -> Vec<String> {
        if self.started.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return Vec::new();
        }
        let mut out = self.warnings.clone();
        if self.web.config().enabled {
            out.extend(self.take_notice());
        }
        out
    }

    /// §1.5: the notice once per data directory (the marker is written when it is taken); `None` after.
    pub fn take_notice(&self) -> Option<String> {
        let marker = self.notice_marker.as_ref()?;
        if marker.exists() {
            return None;
        }
        if let Some(dir) = marker.parent() {
            let _ = create_private_dir(dir);
        }
        std::fs::write(marker, b"").ok()?;
        Some(FIRST_USE.to_owned())
    }

    /// §3.12 "When": the background crawler as a task of this process, over this stack's `Net` (one per-host
    /// bucket with every search and fetch, \[A15\]; `Role::Crawl` takes the fetcher's low-priority lane) and its
    /// index, the frontier at `db` (`<data_dir>/web/crawl.sqlite`). It runs in turns until [`WebStack::stop_crawl`]
    /// or the stack drops; a kill at any point leaves the frontier consistent and the next start resumes.
    pub fn start_crawl(&self, db: &Path, cfg: &WebCrawlConfig) -> anyhow::Result<()> {
        let index = self
            .index
            .clone()
            .context("it needs the local index (web.index.record)")?;
        let rt = tokio::runtime::Handle::try_current().context("no async runtime")?;
        let crawler = Crawler::new(
            self.net.clone(),
            index,
            db,
            CrawlConfig {
                pages_per_day: cfg.pages_per_day,
                pages_per_host_per_day: cfg.pages_per_host_per_day,
            },
        )?;
        let cancel = CancellationToken::new();
        let task = rt.spawn(crawl_in_turns(crawler, cfg.pages_per_day, cancel.clone()));
        let old = lock(&self.crawl).replace((cancel, task));
        if let Some((old, _)) = old {
            old.cancel();
        }
        Ok(())
    }

    /// Stops the background crawler and waits for its turn to end (the index flushed). Nothing when none runs.
    pub async fn stop_crawl(&self) {
        let Some((cancel, task)) = lock(&self.crawl).take() else {
            return;
        };
        cancel.cancel();
        let _ = task.await;
    }
}

impl Drop for WebStack {
    fn drop(&mut self) {
        if let Some((cancel, _)) = lock(&self.crawl).take() {
            cancel.cancel();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

async fn crawl_in_turns(crawler: Crawler, pages_per_day: u32, cancel: CancellationToken) {
    while !cancel.is_cancelled() {
        let budget = CrawlBudget {
            duration: CRAWL_TURN,
            max_pages: pages_per_day,
        };
        let r = crawler.run(budget, cancel.clone()).await;
        tracing::info!(pages = r.pages, hosts = r.hosts, skipped = r.skipped, errors = ?r.errors, "background crawl turn");
        tokio::select! {
            _ = cancel.cancelled() => {}
            _ = tokio::time::sleep(CRAWL_IDLE) => {}
        }
    }
}

/// S23 \[A19\]: `<state_dir>/web/` and `<data_dir>/web/` are `0700`.
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// `WebConfig` (the engine's) from the loaded config: limits, lists, overrides, server, the key values
/// the secret filter refuses (S19: every variable the config marks as a key, and the sources' own).
pub fn engine_config(loaded: &LoadedConfig, config_dir: Option<&Path>) -> WebConfig {
    let w = &loaded.config.web;
    let mut key_names: Vec<String> = loaded.key_names.iter().cloned().collect();
    key_names.extend(w.sources.values().filter_map(|s| s.key_env.clone()));
    key_names.extend(w.server.key_env.clone());
    let key_values = key_names
        .iter()
        .filter_map(|n| std::env::var(n).ok())
        .filter(|v| v.chars().count() >= 8)
        .collect();
    WebConfig {
        searches_per_turn: w.limits.searches_per_turn,
        searches_per_session: w.limits.searches_per_session,
        fetches_per_turn: w.limits.fetches_per_turn,
        fetch_timeout: Duration::from_secs(w.fetch.timeout_s.clamp(1, 120)),
        lang: w.lang.clone().or_else(system_lang),
        user_sources_dir: config_dir.map(|d| d.join("web-sources")),
        enabled: w.enabled,
        allow: DomainList(w.allow_domains.clone()),
        deny: DomainList(w.deny_domains.clone()),
        overrides: w
            .sources
            .iter()
            .map(|(id, s)| {
                (
                    id.clone(),
                    Override {
                        enabled: s.enabled,
                        key_env: s.key_env.clone(),
                        // `hae-config::web::restrict_project` already left a project only `enabled: false`.
                        from_project: false,
                    },
                )
            })
            .collect(),
        server: w
            .server
            .url
            .as_deref()
            .and_then(|u| hae_web::Url::parse(u).ok())
            .filter(|u| {
                u.scheme() == "https"
                    || u.host_str()
                        .is_some_and(|h| h == "localhost" || h == "127.0.0.1" || h == "[::1]")
            }),
        server_key_env: w.server.key_env.clone(),
        key_values,
        api_docs_basis: hae_web::registry::API_DOCS_BASIS,
    }
}

/// The language of `LANG`/`LC_ALL` (`de_DE.UTF-8` → `de`), for `{lang}` when `web.lang` is unset.
fn system_lang() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.is_empty())
        .and_then(|v| {
            let l: String = v.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            (l.len() == 2 || l.len() == 3).then(|| l.to_ascii_lowercase())
        })
        .filter(|l| l != "c")
}

/// Builds the process's engine: `<state_dir>/web/` (cache, `log.jsonl`) and `<data_dir>/web/` (index, the
/// notice marker), both `0700`. The index opens when `web.index.record` is on; pages of a host now on the
/// deny list are purged from it (WE8 deviation 5) and never come back from a query (`Web::search`).
pub fn build(
    loaded: &LoadedConfig,
    data_dir: &Path,
    state_dir: Option<&Path>,
    config_dir: Option<&Path>,
) -> anyhow::Result<WebStack> {
    let w = &loaded.config.web;
    let state = state_dir.unwrap_or(data_dir).join("web");
    let data = data_dir.join("web");
    let _ = create_private_dir(&state);
    let _ = create_private_dir(&data);
    let cfg = engine_config(loaded, config_dir);
    let net = Net::new(NetConfig {
        allow: cfg.allow.clone(),
        deny: cfg.deny.clone(),
        cache_dir: state.join("cache"),
        cache_max_bytes: w.cache.max_mb.saturating_mul(1 << 20),
        log_file: w.log.then(|| state.join("log.jsonl")),
        global_inflight: 16,
    })?;
    let mut warnings = Vec::new();
    let index = if w.index.record {
        let limits = IndexLimits {
            max_bytes: (w.index.max_gb.max(0.0) * (1u64 << 30) as f64) as u64,
            ..IndexLimits::default()
        };
        match LocalIndex::open(&data.join("index"), limits) {
            Ok(i) => {
                let deny = cfg.deny.clone();
                let n = i.purge(&|host| deny.matches(host, None));
                if n > 0 {
                    warnings.push(format!(
                        "web: removed {n} pages of hosts on your deny list from the local index"
                    ));
                }
                Some(Arc::new(i))
            }
            Err(e) => {
                warnings.push(format!(
                    "web: the local index did not open ({e}); searching without it"
                ));
                None
            }
        }
    } else {
        None
    };
    let web = Arc::new(Web::new(
        Arc::new(net.clone()),
        cfg,
        index.clone().map(|i| i as Arc<dyn Index>),
    )?);
    warnings.extend(web.warnings().iter().map(|w| format!("web: {w}")));
    let mut stack = WebStack {
        net,
        web,
        index,
        warnings,
        notice_marker: Some(data.join("notice-shown")),
        started: Default::default(),
        crawl: Mutex::default(),
    };
    // Off unless the user's own config turns it on: a project layer never reaches `web.crawl` (S17).
    if w.enabled
        && w.crawl.background
        && let Err(e) = stack.start_crawl(&data.join("crawl.sqlite"), &w.crawl)
    {
        stack
            .warnings
            .push(format!("web: the background crawler did not start: {e:#}"));
    }
    Ok(stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §1.5: the notice once per data directory; the folders are private.
    #[test]
    fn first_use_notice_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut loaded = LoadedConfig::default();
        loaded.config.web.index.record = false;
        let stack = build(&loaded, dir.path(), None, None).unwrap();
        assert_eq!(stack.take_notice().as_deref(), Some(FIRST_USE));
        assert_eq!(stack.take_notice(), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("web"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }
}
