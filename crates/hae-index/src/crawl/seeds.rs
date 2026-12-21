//! Where the crawler starts (§3.12, O3): only pages the person's own sessions fetched (read from the local index,
//! every source but the crawler's own) and their outlinks, plus the sitemaps of the hosts those pages are on.
//! Never a list shipped in the binary or downloaded.

use hae_net::{Accept, NetError, RedirectPolicy, Request, Role};
use url::Url;

use super::frontier::Link;
use super::scheduler::{self, DAY, MAX_LINKS_PER_PAGE};
use super::{Inner, SOURCE, Stop};

/// Sitemap files read per host and day (index children included).
const MAX_SITEMAP_FILES: usize = hae_web::discover::MAX_SITEMAP_FILES;
const WATERMARK: &str = "seeded_until";

/// Queues the session pages recorded since the last run, with their outlinks. Returns how many pages were read.
pub(crate) fn from_index(c: &Inner) -> u32 {
    let since = c.frontier.meta(WATERMARK).unwrap_or(0);
    let Some(since_t) = chrono::DateTime::from_timestamp(since, 0) else {
        return 0;
    };
    let today = c.today();
    let (mut newest, mut n) = (since, 0);
    c.index.for_each_fetched_since(since_t, |page| {
        newest = newest.max(page.fetched.timestamp());
        if page.source == SOURCE {
            return;
        }
        let links = outlinks(&page.links, 1, page.url.as_str());
        let links: Vec<Link<'_>> = links
            .iter()
            .map(|(u, d, f)| Link {
                url: u,
                depth: *d,
                from: Some(f),
            })
            .collect();
        let docs = super::docs_kind(page.kind);
        match c
            .frontier
            .seed(&page.url, page.fetched.timestamp(), docs, &links, &today)
        {
            Ok(()) => n += 1,
            Err(e) => tracing::warn!("crawl seed {}: {e:#}", page.url),
        }
    });
    if let Err(e) = c.frontier.set_meta(WATERMARK, newest) {
        tracing::warn!("crawl frontier: {e:#}");
    }
    n
}

/// The links of a page worth queuing at `depth` (trap rules applied, at most `MAX_LINKS_PER_PAGE`).
pub(crate) fn outlinks(links: &[Url], depth: u32, from: &str) -> Vec<(Url, u32, String)> {
    if depth > scheduler::MAX_DEPTH {
        return Vec::new();
    }
    links
        .iter()
        .filter(|u| scheduler::trap(u).is_none())
        .take(MAX_LINKS_PER_PAGE)
        .map(|u| {
            let mut u = u.clone();
            u.set_fragment(None);
            (u, depth, from.to_owned())
        })
        .collect()
}

/// Reads the sitemaps of a host a session touched (its `robots.txt` `Sitemap:` lines on the same host, else
/// `/sitemap.xml`) once a day, before its pages, and queues their entries at depth 1. Returns false when the host
/// asked us to stop (rate-limited or blocked).
pub(crate) async fn sitemaps(
    c: &Inner,
    host: &str,
    origin: &Url,
    listed: &[String],
    stop: &Stop,
    timeout: std::time::Duration,
) -> bool {
    let mut todo: Vec<Url> = listed
        .iter()
        .filter_map(|s| Url::parse(s).ok())
        .filter(|u| u.host_str().map(crate::dedup::fold_host).as_deref() == Some(host))
        .collect();
    if todo.is_empty()
        && let Ok(u) = origin.join("/sitemap.xml")
    {
        todo.push(u);
    }
    todo.reverse();
    let mut files = 0;
    let today = c.today();
    while let Some(sm) = todo.pop() {
        if files >= MAX_SITEMAP_FILES {
            break;
        }
        let now = c.now();
        if !c.frontier.take_sitemap(&sm, host, now, now + DAY) {
            continue;
        }
        if !stop.take(c, host) {
            break;
        }
        files += 1;
        let mut req = Request::get(sm.clone(), Role::Crawl);
        req.accept = Accept::Xml;
        req.redirects = RedirectPolicy::FollowChecked;
        req.timeout = timeout;
        let body = match c.net.get(req).await {
            Ok(r) => r.body,
            Err(e @ (NetError::RateLimited { .. } | NetError::Blocked { .. })) => {
                super::worker::host_said_stop(c, host, &e);
                return false;
            }
            Err(e) => {
                tracing::debug!("crawl sitemap {sm}: {e}");
                continue;
            }
        };
        let (urls, children) = hae_web::discover::sitemap_entries(&sm, &body);
        let same_host =
            |u: &Url| u.host_str().map(crate::dedup::fold_host).as_deref() == Some(host);
        todo.extend(children.into_iter().map(|(u, _)| u).filter(same_host));
        let urls: Vec<Url> = urls
            .into_iter()
            .map(|(u, _)| u)
            .filter(|u| same_host(u) && scheduler::trap(u).is_none())
            .take(c.cfg.pages_per_host_per_day as usize)
            .collect();
        let links: Vec<Link<'_>> = urls
            .iter()
            .map(|u| Link {
                url: u,
                depth: 1,
                from: Some(sm.as_str()),
            })
            .collect();
        if let Err(e) = c.frontier.enqueue(&links, &today) {
            tracing::warn!("crawl frontier: {e:#}");
        }
    }
    true
}
