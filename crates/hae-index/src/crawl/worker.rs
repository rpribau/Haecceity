//! One host's turn (§3.12): `robots.txt` first (a `Crawl-delay` over 60 s or `search=no` skips the host), then
//! its sitemaps if a session touched it, then its due URLs one at a time. Every request goes through the shared
//! `Net` with `Role::Crawl`, so robots, the per-host bucket shared with sessions (\[A15\]), the cache, the domain
//! lists and the `HaecceityBot` identity apply to each one; a disallowed path is never sent.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use hae_net::{NetError, RedirectPolicy, Request, Role};
use hae_web::Index;
use hae_web::extract::{self, Input};

use super::frontier::{Due, FAILED, GONE, Link};
use super::scheduler::{self, DAY, HOUR, MAX_CRAWL_DELAY_SECS};
use super::{Inner, SOURCE, Stop, seeds};

/// The penalty box (§3.4): 15 minutes, persisted.
const PENALTY: i64 = 15 * 60;

pub(crate) async fn crawl_host(c: Arc<Inner>, host: String, stop: Arc<Stop>) -> String {
    run_host(&c, &host, &stop).await;
    host
}

async fn run_host(c: &Inner, host: &str, stop: &Stop) {
    let now = c.now();
    if c.frontier.penalty_until(host) > now {
        return;
    }
    let Some(first) = c.frontier.any_url(host) else {
        return;
    };
    let robots = c.net.robots(&first.origin(), Role::Crawl).await;
    let delay = robots.crawl_delay();
    let _ = c
        .frontier
        .set_crawl_delay(host, delay.map(|d| d.as_secs() as i64));
    let why = if delay.is_some_and(|d| d.as_secs() > MAX_CRAWL_DELAY_SECS) {
        Some("Crawl-delay over 60 s")
    } else if robots.signals().no_search {
        Some("Content-Signal search=no")
    } else {
        None
    };
    if let Some(why) = why {
        tracing::info!("crawl: skipping {host} for a day ({why})");
        let _ = c.frontier.penalise(host, now + DAY);
        stop.note(|r| r.skipped += 1);
        return;
    }
    let timeout = super::FETCH_TIMEOUT + delay.unwrap_or_default();
    if c.frontier.take_sitemap_pass(host, now, now + DAY) {
        let Ok(origin) = first.join("/") else {
            return;
        };
        if !seeds::sitemaps(c, host, &origin, robots.sitemaps(), stop, timeout).await {
            return;
        }
    }
    loop {
        let Some(due) = c.frontier.next_due(host, c.now()) else {
            return;
        };
        if !stop.take(c, host) {
            return;
        }
        let mut req = Request::get(due.url.clone(), Role::Crawl);
        req.redirects = RedirectPolicy::FollowChecked;
        req.timeout = timeout;
        let r = c.net.get(req).await;
        let go_on = match r {
            Ok(resp) => {
                fetched(c, host, &due, resp, stop).await;
                let _ = c.frontier.host_ok(host);
                true
            }
            Err(e) => failed(c, host, &due, e, stop),
        };
        if !go_on {
            return;
        }
    }
}

/// A page arrived: recorded in the index and its links queued when it is new or changed; the recrawl interval
/// doubles when it did not change (`304` from the cache gives the same bytes) and halves when it did. A PDF is read
/// in the child process (one at a time, 10 s, process-wide).
async fn fetched(c: &Inner, host: &str, due: &Due<'_>, resp: hae_net::Response, stop: &Stop) {
    let hash = content_hash(&resp.body);
    let changed = due.content_hash != Some(hash);
    let interval = match due.content_hash {
        None => due.interval,
        Some(_) => scheduler::next_interval(due.interval, changed),
    };
    let header = |n: &str| resp.headers.0.get(n).and_then(|v| v.to_str().ok());
    let unread_pdf = !c.frontier.pdfs
        && resp
            .content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("application/pdf");
    if changed && !unread_pdf {
        let input = Input {
            url: &resp.final_url,
            content_type: &resp.content_type,
            body: &resp.body,
            signals: resp.signals,
            last_modified: header("last-modified"),
            role: Role::Crawl,
            source: SOURCE,
            fetched: chrono::Utc::now(),
        };
        match extract::extract(&input, &c.pdf).await {
            Ok(x) => {
                if super::docs_kind(x.page.kind) {
                    let _ = c.frontier.mark_docs(host);
                }
                let no_store = header("cache-control")
                    .is_some_and(|v| v.to_ascii_lowercase().contains("no-store"));
                if crate::policy::response_recordable(resp.status, no_store, false) {
                    c.index.record(&x.page);
                }
                let links = seeds::outlinks(&x.page.links, due.depth + 1, due.url.as_str());
                let links: Vec<Link<'_>> = links
                    .iter()
                    .map(|(u, d, f)| Link {
                        url: u,
                        depth: *d,
                        from: Some(f),
                    })
                    .collect();
                if let Err(e) = c.frontier.enqueue(&links, &c.today()) {
                    tracing::warn!("crawl frontier: {e:#}");
                }
            }
            Err(e) => tracing::debug!("crawl {}: {e}", due.url),
        }
    }
    if let Err(e) = c.frontier.done(
        &due.key,
        c.now(),
        interval,
        header("etag"),
        header("last-modified"),
        hash,
    ) {
        tracing::warn!("crawl frontier: {e:#}");
    }
    stop.note(|r| r.pages += 1);
}

/// Returns whether the host may be asked for its next URL.
fn failed(c: &Inner, host: &str, due: &Due<'_>, e: NetError, stop: &Stop) -> bool {
    let now = c.now();
    let r = match &e {
        NetError::RateLimited { .. }
        | NetError::Blocked { .. }
        | NetError::Http {
            status: 401 | 403 | 407,
        } => {
            host_said_stop(c, host, &e);
            stop.note(|r| r.errors.push(format!("{host}: {e}")));
            return false;
        }
        // Not now: robots.txt may change, or failed to load (disallow all for 30 min).
        NetError::Robots { .. } => c.frontier.defer(&due.key, now + DAY),
        // `search=no` covers the whole host.
        NetError::Signals(_) => {
            let _ = c.frontier.penalise(host, now + DAY);
            let _ = c.frontier.defer(&due.key, now + DAY);
            stop.note(|r| r.skipped += 1);
            return false;
        }
        NetError::Http { status: 404 | 410 } => c.frontier.close(&due.key, GONE),
        NetError::Timeout | NetError::Io(_) | NetError::Http { status: 500.. } => {
            let _ = c.frontier.failed(&due.key, now);
            match c.frontier.host_failed(host) {
                Ok(n) if n >= 3 => {
                    let _ = c.frontier.penalise(host, now + PENALTY);
                    stop.note(|r| {
                        r.errors
                            .push(format!("{host}: three failures in a row ({e}); paused"))
                    });
                    return false;
                }
                _ => return true,
            }
        }
        NetError::Http { .. } => c.frontier.failed(&due.key, now),
        NetError::Refused(_) | NetError::TooLarge | NetError::Redirected { .. } => {
            c.frontier.close(&due.key, FAILED)
        }
    };
    if let Err(e) = r {
        tracing::warn!("crawl frontier: {e:#}");
    }
    stop.note(|r| r.skipped += 1);
    true
}

/// The host said no (429, a block, 401/403): nothing more to it for at least the penalty, persisted.
pub(crate) fn host_said_stop(c: &Inner, host: &str, e: &NetError) {
    let wait = match e {
        NetError::RateLimited { retry_after, .. } => retry_after.as_secs() as i64,
        _ => HOUR,
    }
    .max(PENALTY);
    tracing::info!("crawl: {host} said stop ({e}); paused {wait} s");
    let _ = c.frontier.penalise(host, c.now() + wait);
}

fn content_hash(body: &[u8]) -> i64 {
    // shortcut: SipHash with fixed keys; a Rust release that changes it makes every page look changed once.
    let mut h = std::hash::DefaultHasher::new();
    body.hash(&mut h);
    h.finish() as i64
}
