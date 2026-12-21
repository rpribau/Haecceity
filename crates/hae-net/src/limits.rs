//! Per-host politeness (§3.4, S27; WE2): one interval bucket per host shared by every role, session, subagent
//! and the crawler in the process (\[A15\]); `Crawl-delay` honoured in full (\[A2\]); per-host concurrency; a
//! lower-priority lane for the crawler; the 15-minute penalty box. Driven by `tokio::time`, so tests run on a
//! paused clock.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use crate::{NetError, Role};

/// `Fetch` pages: 1 request/s sustained, burst 2.
pub(crate) const FETCH_INTERVAL: Duration = Duration::from_secs(1);
pub(crate) const FETCH_BURST: u32 = 2;
/// `Crawl`: 1 request per 2 s, no burst.
pub(crate) const CRAWL_INTERVAL: Duration = Duration::from_secs(2);
/// Per-host requests in flight: `Fetch` takes one slot, `Crawl` and `api_docs` take both (in series).
const HOST_SLOTS: u32 = 2;
pub(crate) const PENALTY: Duration = Duration::from_secs(15 * 60);
pub(crate) const PENALTY_AFTER: u32 = 3;

#[derive(Default)]
struct Host {
    /// GCRA theoretical arrival time: the bucket shared by every caller.
    tat: Option<Instant>,
    fails: u32,
    penalty_until: Option<Instant>,
    slots: Option<Arc<Semaphore>>,
}

/// What a request holds while it runs: its host slot(s).
pub(crate) struct Permit {
    _slots: OwnedSemaphorePermit,
}

#[derive(Default)]
pub(crate) struct Limits {
    hosts: Mutex<HashMap<String, Host>>,
}

impl Limits {
    /// Wait for `host`'s bucket and a host slot, or refuse when the wait would end after `deadline`.
    /// `delay` is the host's `Crawl-delay` for this role (honoured in full: interval = max(profile, delay),
    /// no burst). `serial` takes every slot of the host (crawler, `api_docs` sources).
    pub(crate) async fn acquire(
        &self,
        host: &str,
        role: Role,
        delay: Option<Duration>,
        serial: bool,
        deadline: Instant,
    ) -> Result<Permit, NetError> {
        let (interval, burst) = match role {
            Role::Fetch => (FETCH_INTERVAL, FETCH_BURST),
            Role::Crawl => (CRAWL_INTERVAL, 1),
        };
        let (interval, burst) = match delay {
            Some(d) if d > interval => (d, 1),
            Some(d) if !d.is_zero() => (interval, 1),
            _ => (interval, burst),
        };
        let (start, slots) = {
            let mut map = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
            let h = map.entry(host.to_owned()).or_default();
            let now = Instant::now();
            if let Some(until) = h.penalty_until {
                if until > now {
                    return Err(NetError::RateLimited {
                        host: host.to_owned(),
                        retry_after: until - now,
                    });
                }
                h.penalty_until = None;
            }
            let tat = h.tat.map_or(now, |t| t.max(now));
            let tolerance = interval * (burst - 1);
            let start = if tat > now + tolerance {
                tat - tolerance
            } else {
                now
            };
            if start > deadline {
                // The host's interval does not fit this call: refuse now, reserve nothing.
                return Err(NetError::RateLimited {
                    host: host.to_owned(),
                    retry_after: start - now,
                });
            }
            h.tat = Some(tat + interval);
            let slots = h
                .slots
                .get_or_insert_with(|| Arc::new(Semaphore::new(HOST_SLOTS as usize)))
                .clone();
            (start, slots)
        };
        tokio::time::sleep_until(start).await;
        let n = if serial || role == Role::Crawl {
            HOST_SLOTS
        } else {
            1
        };
        let slots = tokio::time::timeout_at(deadline, slots.acquire_many_owned(n))
            .await
            .map_err(|_| NetError::RateLimited {
                host: host.to_owned(),
                retry_after: Duration::from_secs(1),
            })?
            .map_err(|_| NetError::Io("fetcher closed".into()))?;
        Ok(Permit { _slots: slots })
    }

    /// Nothing more to anyone for `d` (a 429 without `Retry-After`: a 60 s pause).
    pub(crate) fn pause(&self, host: &str, d: Duration) {
        let mut map = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        let h = map.entry(host.to_owned()).or_default();
        let until = Instant::now() + d;
        h.tat = Some(h.tat.map_or(until, |t| t.max(until)));
    }

    /// A request to `host` succeeded (any answer that is not a failure below).
    pub(crate) fn success(&self, host: &str) {
        if let Some(h) = self
            .hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(host)
        {
            h.fails = 0;
        }
    }

    /// A timeout, 429 or 5xx. Three in a row put the host in the penalty box for 15 minutes.
    pub(crate) fn failure(&self, host: &str) {
        let mut map = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        let h = map.entry(host.to_owned()).or_default();
        h.fails += 1;
        if h.fails >= PENALTY_AFTER {
            h.fails = 0;
            h.penalty_until = Some(Instant::now() + PENALTY);
            tracing::info!("{host}: {PENALTY_AFTER} failures in a row; skipped for 15 minutes");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(3600)
    }

    #[tokio::test(start_paused = true)]
    async fn fetch_bucket_bursts_two_then_one_per_second() {
        let l = Limits::default();
        let t0 = Instant::now();
        let mut at = Vec::new();
        for _ in 0..4 {
            let _p = l
                .acquire("h", Role::Fetch, None, false, far())
                .await
                .unwrap();
            at.push(t0.elapsed().as_millis());
        }
        assert_eq!(at, [0, 0, 1000, 2000]);
    }

    #[tokio::test(start_paused = true)]
    async fn s27_one_bucket_per_host_for_every_role_and_crawl_delay_in_full() {
        let l = Limits::default();
        let t0 = Instant::now();
        let mut at = Vec::new();
        for role in [Role::Fetch, Role::Crawl, Role::Fetch, Role::Crawl] {
            let _p = l
                .acquire(
                    "arxiv.org",
                    role,
                    Some(Duration::from_secs(15)),
                    false,
                    far(),
                )
                .await
                .unwrap();
            at.push(t0.elapsed().as_secs());
        }
        assert_eq!(at, [0, 15, 30, 45], "15 s apart whatever the role");
        // Another host has its own bucket.
        let t1 = Instant::now();
        let _p = l
            .acquire("docs.rs", Role::Fetch, None, false, far())
            .await
            .unwrap();
        assert_eq!(t1.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn a2_a_delay_that_does_not_fit_the_deadline_is_refused_without_waiting() {
        let l = Limits::default();
        let d = Some(Duration::from_secs(15));
        l.acquire("arxiv.org", Role::Fetch, d, false, far())
            .await
            .unwrap();
        let t0 = Instant::now();
        let e = l
            .acquire(
                "arxiv.org",
                Role::Fetch,
                d,
                false,
                t0 + Duration::from_secs(5),
            )
            .await
            .err()
            .unwrap();
        assert!(
            matches!(e, NetError::RateLimited { retry_after, .. } if retry_after == Duration::from_secs(15))
        );
        assert_eq!(t0.elapsed(), Duration::ZERO);
        // Nothing was reserved by the refusal: the next caller with time waits the same 15 s, not 30.
        l.acquire("arxiv.org", Role::Fetch, d, false, far())
            .await
            .unwrap();
        assert_eq!(t0.elapsed(), Duration::from_secs(15));
    }

    #[tokio::test(start_paused = true)]
    async fn penalty_box_after_three_failures_for_fifteen_minutes() {
        let l = Limits::default();
        for _ in 0..2 {
            l.failure("h");
        }
        l.success("h");
        l.failure("h");
        l.failure("h");
        assert!(
            l.acquire("h", Role::Fetch, None, false, far())
                .await
                .is_ok(),
            "a success resets the count"
        );
        l.failure("h");
        let e = l
            .acquire("h", Role::Fetch, None, false, far())
            .await
            .err()
            .unwrap();
        assert!(matches!(e, NetError::RateLimited { retry_after, .. } if retry_after == PENALTY));
        tokio::time::advance(PENALTY).await;
        assert!(
            l.acquire("h", Role::Fetch, None, false, far())
                .await
                .is_ok()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn pause_holds_every_role() {
        let l = Limits::default();
        let t0 = Instant::now();
        l.pause("h", Duration::from_secs(60));
        l.acquire("h", Role::Crawl, None, false, far())
            .await
            .unwrap();
        assert_eq!(t0.elapsed(), Duration::from_secs(60));
    }

    #[tokio::test(start_paused = true)]
    async fn crawler_and_api_docs_take_the_host_in_series() {
        let l = Arc::new(Limits::default());
        let p = l
            .acquire("h", Role::Fetch, None, false, far())
            .await
            .unwrap();
        // A serial request waits for the running fetch to finish, then has the host to itself.
        let l2 = l.clone();
        let serial = tokio::spawn(async move {
            l2.acquire("h", Role::Fetch, None, true, far())
                .await
                .map(|_| Instant::now())
        });
        tokio::time::sleep(Duration::from_secs(5)).await;
        let released = Instant::now();
        drop(p);
        let got = serial.await.unwrap().unwrap();
        assert!(got >= released);
    }
}
