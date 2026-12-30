//! The crawl frontier (§3.12): SQLite at `<data_dir>/web/crawl.sqlite`. Every change is one statement or one
//! transaction, so a kill at any point leaves a consistent frontier and the next run resumes from it.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::Context;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use url::Url;

use crate::dedup;

// States: `queued` (never fetched; due at `next_fetch`, 0 or a deferred time), `done` (due again at its recrawl
// time), and the final ones below.
/// Three failures in a row, a trap, or a refusal that will not change (SSRF, size, content type).
pub(crate) const FAILED: &str = "failed";
/// `404`/`410`.
pub(crate) const GONE: &str = "gone";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS urls(
    key TEXT PRIMARY KEY, url TEXT NOT NULL, host TEXT NOT NULL, depth INTEGER NOT NULL,
    discovered_from TEXT, state TEXT NOT NULL, next_fetch INTEGER NOT NULL,
    etag TEXT, last_modified TEXT, content_hash INTEGER, fails INTEGER NOT NULL DEFAULT 0,
    interval INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS urls_due ON urls(host, state, next_fetch);
CREATE TABLE IF NOT EXISTS hosts(
    host TEXT PRIMARY KEY, crawl_delay INTEGER, penalty_until INTEGER NOT NULL DEFAULT 0,
    last_request INTEGER NOT NULL DEFAULT 0, pages_today INTEGER NOT NULL DEFAULT 0,
    day TEXT NOT NULL DEFAULT '', query_urls_today INTEGER NOT NULL DEFAULT 0,
    touched INTEGER NOT NULL DEFAULT 0, fails INTEGER NOT NULL DEFAULT 0,
    sitemaps_next INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS sitemaps(url TEXT PRIMARY KEY, host TEXT NOT NULL, next_fetch INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value INTEGER NOT NULL);
";

/// A host that already has this many distinct query-string URLs today gets no more (\[A17\]).
pub(crate) const QUERY_URLS_PER_HOST_PER_DAY: i64 = 50;

/// How long a due URL belongs to the crawler that took it. Longer than any fetch (30 s and a `Crawl-delay` of at most
/// 60 s, then the reading); a crawler that died gives its URL back after it.
const CLAIM: i64 = 300;

pub(crate) struct Frontier {
    db: Mutex<Connection>,
    /// False when this crawler has no PDF reader (`hae-search`): a `.pdf` link is then never queued.
    pub pdfs: bool,
}

/// One URL ready to fetch, this crawler's alone until it is dropped (or [`CLAIM`] seconds passed).
pub(crate) struct Due<'a> {
    frontier: &'a Frontier,
    claimed_until: i64,
    pub key: String,
    pub url: Url,
    pub depth: u32,
    pub interval: i64,
    pub content_hash: Option<i64>,
}

impl Drop for Due<'_> {
    /// Gives the URL back, also when the run was cancelled before its answer; `next_fetch` then says when it is due.
    fn drop(&mut self) {
        let _ = self.frontier.db().execute(
            "UPDATE urls SET claimed_until = 0 WHERE key = ?1 AND claimed_until = ?2",
            params![self.key, self.claimed_until],
        );
    }
}

/// A link to queue.
pub(crate) struct Link<'a> {
    pub url: &'a Url,
    pub depth: u32,
    pub from: Option<&'a str>,
}

/// The URL names a PDF by its extension (a PDF served under another name is still fetched once).
fn pdf_path(url: &Url) -> bool {
    url.path().to_ascii_lowercase().ends_with(".pdf")
}

impl Frontier {
    pub fn open(path: &Path) -> anyhow::Result<Frontier> {
        if let Some(dir) = path.parent()
            && !dir.exists()
        {
            create_private_dir(dir)?;
        }
        let db = Connection::open(path)
            .with_context(|| format!("opening the crawl frontier {}", path.display()))?;
        db.execute_batch(SCHEMA)
            .context("creating the crawl frontier tables")?;
        // `hosts.docs` (a docs or Q&A host, crawled first): added after the first WE10 files; fails once it exists.
        let _ = db.execute(
            "ALTER TABLE hosts ADD COLUMN docs INTEGER NOT NULL DEFAULT 0",
            [],
        );
        // `urls.claimed_until`: 0.3.2, the same way (WE14 row 16).
        let _ = db.execute(
            "ALTER TABLE urls ADD COLUMN claimed_until INTEGER NOT NULL DEFAULT 0",
            [],
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(Frontier {
            db: Mutex::new(db),
            pdfs: true,
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues links in one transaction; a canonical URL already known is never queued twice, and a host's
    /// query-string URLs stop at 50 a day. Returns how many were new.
    pub fn enqueue(&self, links: &[Link<'_>], today: &str) -> anyhow::Result<usize> {
        let mut db = self.db();
        // It reads before it writes: a deferred transaction fails at once when another process writes in between.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut added = 0;
        for l in links {
            let Some(host) = l.url.host_str() else {
                continue;
            };
            if !self.pdfs && pdf_path(l.url) {
                continue;
            }
            let host = dedup::fold_host(host);
            if l.url.query().is_some() {
                let n: i64 = tx
                    .query_row(
                        "SELECT query_urls_today FROM hosts WHERE host = ?1 AND day = ?2",
                        params![host, today],
                        |r| r.get(0),
                    )
                    .optional()?
                    .unwrap_or(0);
                if n >= QUERY_URLS_PER_HOST_PER_DAY {
                    continue;
                }
            }
            let new = tx.execute(
                "INSERT OR IGNORE INTO urls(key, url, host, depth, discovered_from, state, next_fetch, interval)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'queued', 0, ?6)",
                params![
                    dedup::key(l.url),
                    l.url.as_str(),
                    host,
                    l.depth,
                    l.from,
                    super::scheduler::FIRST_INTERVAL
                ],
            )?;
            if new == 1 {
                added += 1;
                if l.url.query().is_some() {
                    tx.execute(
                        "INSERT INTO hosts(host, day, query_urls_today) VALUES (?1, ?2, 1)
                         ON CONFLICT(host) DO UPDATE SET
                           pages_today = CASE WHEN day = ?2 THEN pages_today ELSE 0 END,
                           query_urls_today = CASE WHEN day = ?2 THEN query_urls_today + 1 ELSE 1 END,
                           day = ?2",
                        params![host, today],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// A page a session fetched: known (not fetched again until its recrawl time) and its host marked as touched
    /// by a session (its sitemaps are read), and as a docs host when `docs`. Its outlinks are queued after it.
    pub fn seed(
        &self,
        url: &Url,
        fetched: i64,
        docs: bool,
        links: &[Link<'_>],
        today: &str,
    ) -> anyhow::Result<()> {
        let Some(host) = url.host_str() else {
            return Ok(());
        };
        let host = dedup::fold_host(host);
        {
            let db = self.db();
            db.execute(
                "INSERT OR IGNORE INTO urls(key, url, host, depth, state, next_fetch, interval)
                 VALUES (?1, ?2, ?3, 0, 'done', ?4, ?5)",
                params![
                    dedup::key(url),
                    url.as_str(),
                    host,
                    fetched + super::scheduler::FIRST_INTERVAL,
                    super::scheduler::FIRST_INTERVAL
                ],
            )?;
            db.execute(
                "INSERT INTO hosts(host, touched, docs) VALUES (?1, 1, ?2)
                 ON CONFLICT(host) DO UPDATE SET touched = 1, docs = MAX(docs, ?2)",
                params![host, docs],
            )?;
        }
        self.enqueue(links, today)?;
        Ok(())
    }

    /// A crawled page of `host` is documentation or Q&A: the host goes before others of the same depth.
    pub fn mark_docs(&self, host: &str) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO hosts(host, docs) VALUES (?1, 1) ON CONFLICT(host) DO UPDATE SET docs = 1",
            params![host],
        )?;
        Ok(())
    }

    /// Hosts with a due URL no crawler has taken, or touched by a session with their sitemap pass due, that are not penalised and are
    /// under their daily cap; shallowest first, then docs and Q&A hosts, then the most overdue (§3.12 "Order").
    pub fn due_hosts(
        &self,
        now: i64,
        today: &str,
        per_host: u32,
        busy: &HashSet<String>,
        want: usize,
    ) -> Vec<String> {
        let db = self.db();
        let Ok(mut st) = db.prepare_cached(
            "SELECT c.host FROM (
                 SELECT host, depth, next_fetch FROM urls
                   WHERE state IN ('queued', 'done') AND next_fetch <= ?1 AND claimed_until <= ?1
                 UNION ALL
                 SELECT host, 1, 0 FROM hosts WHERE touched = 1 AND sitemaps_next <= ?1
             ) c LEFT JOIN hosts h ON h.host = c.host
             WHERE COALESCE(h.penalty_until, 0) <= ?1
               AND NOT (COALESCE(h.day, '') = ?2 AND COALESCE(h.pages_today, 0) >= ?3)
             GROUP BY c.host
             ORDER BY MIN(c.depth), MAX(COALESCE(h.docs, 0)) DESC, MIN(c.next_fetch), c.host LIMIT ?4",
        ) else {
            return Vec::new();
        };
        let limit = (want + busy.len()) as i64;
        st.query_map(params![now, today, per_host, limit], |r| {
            r.get::<_, String>(0)
        })
        .map(|rows| {
            rows.flatten()
                .filter(|h| !busy.contains(h))
                .take(want)
                .collect()
        })
        .unwrap_or_default()
    }

    /// Any URL of `host` (its origin for `robots.txt` and the sitemap pass).
    pub fn any_url(&self, host: &str) -> Option<Url> {
        self.db()
            .query_row(
                "SELECT url FROM urls WHERE host = ?1 ORDER BY depth LIMIT 1",
                params![host],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|u| Url::parse(&u).ok())
    }

    /// True when `host` was touched by a session and its sitemap pass is due; then the pass is marked done until
    /// `next` (before any request, so a kill mid-pass never repeats it the same day).
    pub fn take_sitemap_pass(&self, host: &str, now: i64, next: i64) -> bool {
        self.db()
            .execute(
                "UPDATE hosts SET sitemaps_next = ?3 WHERE host = ?1 AND touched = 1 AND sitemaps_next <= ?2",
                params![host, now, next],
            )
            .is_ok_and(|n| n == 1)
    }

    /// Takes the next due URL of `host` (shallower first, then the stalest) in one statement, so of two crawlers on
    /// one frontier, in one process or two, only one gets it.
    pub fn next_due(&self, host: &str, now: i64) -> Option<Due<'_>> {
        let claimed_until = now + CLAIM;
        let row = self
            .db()
            .query_row(
                "UPDATE urls SET claimed_until = ?3 WHERE key = (
                     SELECT key FROM urls
                     WHERE host = ?1 AND state IN ('queued', 'done') AND next_fetch <= ?2 AND claimed_until <= ?2
                     ORDER BY depth, next_fetch LIMIT 1)
                 RETURNING key, url, depth, interval, content_hash",
                params![host, now, claimed_until],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, u32>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Option<i64>>(4)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten();
        let (key, url, depth, interval, content_hash) = row?;
        Some(Due {
            url: Url::parse(&url).ok()?,
            frontier: self,
            claimed_until,
            key,
            depth,
            interval,
            content_hash,
        })
    }

    /// Counts one request to `host` against today's budgets (refused and failed requests count too, \[A17\]).
    pub fn count_request(&self, host: &str, today: &str, now: i64) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO hosts(host, day, pages_today, last_request) VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(host) DO UPDATE SET
               pages_today = CASE WHEN day = ?2 THEN pages_today + 1 ELSE 1 END,
               query_urls_today = CASE WHEN day = ?2 THEN query_urls_today ELSE 0 END,
               day = ?2, last_request = ?3",
            params![host, today, now],
        )?;
        tx.execute(
            "INSERT INTO meta(key, value) VALUES (?1, 1) ON CONFLICT(key) DO UPDATE SET value = value + 1",
            params![format!("requests:{today}")],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Requests made today by every run (the `pages_per_day` budget).
    pub fn requests_today(&self, today: &str) -> u32 {
        self.meta(&format!("requests:{today}")).unwrap_or(0) as u32
    }

    /// Requests made to `host` today.
    pub fn host_requests_today(&self, host: &str, today: &str) -> u32 {
        self.db()
            .query_row(
                "SELECT pages_today FROM hosts WHERE host = ?1 AND day = ?2",
                params![host, today],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    pub fn penalty_until(&self, host: &str) -> i64 {
        self.db()
            .query_row(
                "SELECT penalty_until FROM hosts WHERE host = ?1",
                params![host],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// Nothing is sent to `host` before `until` (persisted: a restart keeps the penalty).
    pub fn penalise(&self, host: &str, until: i64) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO hosts(host, penalty_until) VALUES (?1, ?2)
             ON CONFLICT(host) DO UPDATE SET penalty_until = MAX(penalty_until, ?2), fails = 0",
            params![host, until],
        )?;
        Ok(())
    }

    pub fn set_crawl_delay(&self, host: &str, secs: Option<i64>) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO hosts(host, crawl_delay) VALUES (?1, ?2)
             ON CONFLICT(host) DO UPDATE SET crawl_delay = ?2",
            params![host, secs],
        )?;
        Ok(())
    }

    /// A failure of the host (timeout, 5xx, connection): returns the failures in a row.
    pub fn host_failed(&self, host: &str) -> anyhow::Result<u32> {
        Ok(self.db().query_row(
            "INSERT INTO hosts(host, fails) VALUES (?1, 1)
             ON CONFLICT(host) DO UPDATE SET fails = fails + 1 RETURNING fails",
            params![host],
            |r| r.get(0),
        )?)
    }

    pub fn host_ok(&self, host: &str) -> anyhow::Result<()> {
        self.db()
            .execute("UPDATE hosts SET fails = 0 WHERE host = ?1", params![host])?;
        Ok(())
    }

    /// Fetched: due again after `interval` seconds.
    pub fn done(
        &self,
        key: &str,
        now: i64,
        interval: i64,
        etag: Option<&str>,
        last_modified: Option<&str>,
        content_hash: i64,
    ) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE urls SET state = 'done', next_fetch = ?2, interval = ?3, etag = ?4, last_modified = ?5,
               content_hash = ?6, fails = 0 WHERE key = ?1",
            params![
                key,
                now + interval,
                interval,
                etag,
                last_modified,
                content_hash
            ],
        )?;
        Ok(())
    }

    /// Not now: due again at `until`, state unchanged (robots said no for the moment, the host asked us to wait).
    pub fn defer(&self, key: &str, until: i64) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE urls SET next_fetch = ?2 WHERE key = ?1",
            params![key, until],
        )?;
        Ok(())
    }

    /// A failed fetch: retried an hour later, given up after three.
    pub fn failed(&self, key: &str, now: i64) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE urls SET fails = fails + 1,
               state = CASE WHEN fails + 1 >= 3 THEN 'failed' ELSE state END,
               next_fetch = ?2 WHERE key = ?1",
            params![key, now + 3600],
        )?;
        Ok(())
    }

    /// Final: never due again (`FAILED`, `GONE`).
    pub fn close(&self, key: &str, state: &str) -> anyhow::Result<()> {
        self.db().execute(
            "UPDATE urls SET state = ?2 WHERE key = ?1",
            params![key, state],
        )?;
        Ok(())
    }

    /// True when `url` is due to be read (never read, or its day has passed) and is now marked read until `next`: one
    /// statement, so one crawler gets it.
    pub fn take_sitemap(&self, url: &Url, host: &str, now: i64, next: i64) -> bool {
        self.db()
            .execute(
                "INSERT INTO sitemaps(url, host, next_fetch) VALUES (?1, ?2, ?4)
                 ON CONFLICT(url) DO UPDATE SET next_fetch = ?4 WHERE next_fetch <= ?3",
                params![url.as_str(), host, now, next],
            )
            .is_ok_and(|n| n == 1)
    }

    pub fn meta(&self, key: &str) -> Option<i64> {
        self.db()
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_meta(&self, key: &str, value: i64) -> anyhow::Result<()> {
        self.db().execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }
}

/// S23 \[A19\]: `<data_dir>/web/` is `0700`.
fn create_private_dir(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §3.12 "Order": at the same depth a docs or Q&A host goes first, whatever its name or how overdue it is.
    #[test]
    fn docs_hosts_go_first_at_the_same_depth() {
        let dir = tempfile::tempdir().unwrap();
        let f = Frontier::open(&dir.path().join("crawl.sqlite")).unwrap();
        let u = |s: &str| Url::parse(s).unwrap();
        let (a, z, deep) = (
            u("https://a.example/x"),
            u("https://z.example/x"),
            u("https://deep.example/x"),
        );
        let link = |url, depth| Link {
            url,
            depth,
            from: None,
        };
        f.enqueue(&[link(&a, 1), link(&z, 1), link(&deep, 2)], "d")
            .unwrap();
        let due = |n| f.due_hosts(0, "d", 200, &HashSet::new(), n);
        assert_eq!(due(1), ["a.example"]);
        f.mark_docs("z.example").unwrap();
        f.mark_docs("deep.example").unwrap();
        assert_eq!(due(3), ["z.example", "a.example", "deep.example"]);
        // A session's docs page marks its host the same way.
        let s = u("https://s.example/p");
        f.seed(&s, 0, true, &[link(&u("https://s.example/q"), 1)], "d")
            .unwrap();
        assert_eq!(due(2), ["s.example", "z.example"]);
    }

    /// WE14 row 16: a taken URL is nobody else's, on this handle or another process's, until it is given back or, after
    /// a crash, its claim ran out.
    #[test]
    fn a_due_url_is_taken_once_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crawl.sqlite");
        let (a, b) = (
            Frontier::open(&path).unwrap(),
            Frontier::open(&path).unwrap(),
        );
        let url = Url::parse("https://a.example/x").unwrap();
        let link = Link {
            url: &url,
            depth: 1,
            from: None,
        };
        a.enqueue(&[link], "d").unwrap();
        let hosts = |f: &Frontier, now| f.due_hosts(now, "d", 200, &HashSet::new(), 5);

        let due = a.next_due("a.example", 100).unwrap();
        assert!(a.next_due("a.example", 100).is_none());
        assert!(b.next_due("a.example", 100).is_none());
        assert!(hosts(&b, 100).is_empty(), "nothing to do on that host now");
        // Given back unread: due at once.
        drop(due);
        let due = b.next_due("a.example", 100).unwrap();
        // A crawler that died drops nothing; its claim ends.
        std::mem::forget(due);
        assert!(a.next_due("a.example", 100 + CLAIM - 1).is_none());
        let due = a.next_due("a.example", 100 + CLAIM).unwrap();
        // Read: due at its next day, not when it is given back.
        a.done(&due.key, 500, 1000, None, None, 7).unwrap();
        drop(due);
        assert!(b.next_due("a.example", 1499).is_none());
        assert!(b.next_due("a.example", 1500).is_some());
    }

    /// A frontier of 0.3.1 opens and its URLs are due.
    #[test]
    fn a_frontier_without_claims_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crawl.sqlite");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(SCHEMA).unwrap();
        old.execute_batch(
            "INSERT INTO urls(key, url, host, depth, state, next_fetch, interval)
             VALUES ('k', 'https://a.example/x', 'a.example', 1, 'queued', 0, 60)",
        )
        .unwrap();
        drop(old);
        let f = Frontier::open(&path).unwrap();
        assert_eq!(f.next_due("a.example", 1).unwrap().key, "k");
    }

    const KILL_BATCH: usize = 20;

    /// The child of `a_sigkill_during_a_write_leaves_a_sound_frontier`: writes until it is killed.
    #[test]
    fn kill_child_entry() {
        let Some(path) = std::env::var_os("HAE_FRONTIER_KILL_CHILD") else {
            return;
        };
        let f = Frontier::open(Path::new(&path)).unwrap();
        println!("ready");
        for i in 0..u64::MAX {
            let host = format!("h{}-{i}.example", std::process::id());
            let urls: Vec<Url> = (0..KILL_BATCH)
                .map(|n| Url::parse(&format!("https://{host}/p{n}")).unwrap())
                .collect();
            let links: Vec<Link<'_>> = urls
                .iter()
                .map(|url| Link {
                    url,
                    depth: 1,
                    from: Some("https://from.example/"),
                })
                .collect();
            f.enqueue(&links, "d").unwrap();
            f.count_request(&host, "d", 1).unwrap();
            let due = f.next_due(&host, 1).unwrap();
            f.done(&due.key, 1, 60, None, None, 1).unwrap();
        }
    }

    /// WE14 row 17: a real SIGKILL at a random moment of a loop of writes, 20 times on one file.
    #[test]
    fn a_sigkill_during_a_write_leaves_a_sound_frontier() {
        use std::hash::{BuildHasher, Hasher};
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crawl.sqlite");
        for round in 0..20 {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "crawl::frontier::tests::kill_child_entry",
                    "--exact",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("HAE_FRONTIER_KILL_CHILD", &path)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let ready = std::io::BufReader::new(child.stdout.take().unwrap())
                .lines()
                .map_while(Result::ok)
                .any(|l| l.contains("ready"));
            assert!(ready, "the child never got ready");
            let us = std::hash::RandomState::new().build_hasher().finish() % 60_000;
            std::thread::sleep(std::time::Duration::from_micros(us));
            assert!(child.try_wait().unwrap().is_none(), "it ended by itself");
            child.kill().unwrap();
            child.wait().unwrap();

            let f = Frontier::open(&path).unwrap();
            let at = format!("round {round}, killed after {us} µs");
            let one = |q: &str| f.db().query_row(q, [], |r| r.get::<_, i64>(0)).unwrap();
            let check: String = f
                .db()
                .query_row("PRAGMA quick_check", [], |r| r.get(0))
                .unwrap();
            assert_eq!(check, "ok", "{at}");
            // A batch of links is there whole or not at all.
            let torn = one(&format!(
                "SELECT COUNT(*) FROM (SELECT 1 FROM urls GROUP BY host HAVING COUNT(*) <> {KILL_BATCH})"
            ));
            assert_eq!(torn, 0, "{at}");
            if round == 19 {
                assert!(one("SELECT COUNT(*) FROM urls") > 0, "nothing was written");
            }
        }
    }
}
