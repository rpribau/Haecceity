//! The HTTP cache (§3.5, S21, §4.4; WE2). Files are named by `sha256(method, url, accept)` in hex, so nothing
//! from the network names a file. Each entry is `<key>.body` (the decoded body) and `<key>.json` (the
//! `http-cache-semantics` policy, status, kept headers, store time). Least-recently-used eviction through
//! `index.json`, rewritten with tmp+rename. Directory `0700`, files `0600`. A corrupt entry is deleted and
//! refetched; a write error (a full disk) disables the cache for the process with one warning.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

/// How a response was served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheState {
    /// Fetched from the network (and stored if storable).
    Miss,
    /// Served from a fresh cached copy.
    Fresh,
    /// A conditional request answered `304`; the cached copy was reused and refreshed.
    Revalidated,
    /// Not eligible for the cache (`no-store`, a source key, over the cap).
    Bypass,
}

/// Any response not marked `no-store` is reused for this long without asking (§3.5).
pub(crate) const FLOOR: Duration = Duration::from_secs(15 * 60);

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Sidecar {
    pub(crate) policy: http_cache_semantics::CachePolicy,
    pub(crate) status: u16,
    pub(crate) content_type: String,
    /// Kept response headers (the `KEPT` list of `lib.rs`), name and value.
    pub(crate) headers: Vec<(String, String)>,
    /// Seconds since the epoch on the cache clock.
    pub(crate) stored: u64,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Index {
    /// key → (bytes on disk, last use counter)
    entries: BTreeMap<String, (u64, u64)>,
    counter: u64,
}

pub(crate) struct Cache {
    dir: PathBuf,
    max: u64,
    disabled: AtomicBool,
    index: Mutex<Option<Index>>,
    /// Test clock offset (`Net::advance_cache_clock`, feature `test-support`).
    offset: Mutex<Duration>,
}

impl Cache {
    /// `max = 0` disables the cache.
    pub(crate) fn new(dir: PathBuf, max: u64) -> Cache {
        Cache {
            dir,
            max,
            disabled: AtomicBool::new(max == 0),
            index: Mutex::new(None),
            offset: Mutex::default(),
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        !self.disabled.load(Ordering::Relaxed)
    }

    pub(crate) fn now(&self) -> SystemTime {
        SystemTime::now() + *self.offset.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg_attr(not(feature = "test-support"), allow(dead_code))]
    pub(crate) fn advance(&self, d: Duration) {
        *self.offset.lock().unwrap_or_else(|e| e.into_inner()) += d;
    }

    pub(crate) fn secs(&self, t: SystemTime) -> u64 {
        t.duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    /// The age of an entry stored at `stored` (seconds since the epoch).
    pub(crate) fn age(&self, stored: u64) -> Duration {
        Duration::from_secs(self.secs(self.now()).saturating_sub(stored))
    }

    /// `sha256(method \0 url \0 accept)` in hex: the only name a file ever gets.
    pub(crate) fn key(method: &str, url: &str, accept: &str) -> String {
        let mut h = Sha256::new();
        for part in [method, url, accept] {
            h.update(part.as_bytes());
            h.update([0]);
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    fn paths(&self, key: &str) -> (PathBuf, PathBuf) {
        (
            self.dir.join(format!("{key}.body")),
            self.dir.join(format!("{key}.json")),
        )
    }

    /// The entry, or `None`; a corrupt or half-written entry is deleted.
    pub(crate) fn get(&self, key: &str) -> Option<(Sidecar, Vec<u8>)> {
        if !self.enabled() {
            return None;
        }
        let (body_path, side_path) = self.paths(key);
        let side = std::fs::read(&side_path).ok()?;
        let parsed = serde_json::from_slice::<Sidecar>(&side).ok();
        let body = std::fs::read(&body_path).ok();
        match (parsed, body) {
            (Some(s), Some(b)) => {
                self.touch(key, None);
                Some((s, b))
            }
            _ => {
                tracing::info!("web cache: corrupt entry {key} removed");
                self.remove(key);
                None
            }
        }
    }

    /// Store an entry (the caller has decided it is storable). Errors disable the cache.
    pub(crate) fn put(&self, key: &str, side: &Sidecar, body: &[u8]) {
        if !self.enabled() {
            return;
        }
        let size = body.len() as u64;
        if size > self.max {
            return;
        }
        if let Err(e) = self.write(key, side, body) {
            self.remove(key);
            if !self.disabled.swap(true, Ordering::Relaxed) {
                tracing::warn!("web cache disabled for this process: {e}");
            }
            return;
        }
        self.touch(key, Some(size));
        self.evict();
    }

    fn write(&self, key: &str, side: &Sidecar, body: &[u8]) -> std::io::Result<()> {
        crate::log::private_dir(&self.dir)?;
        let (body_path, side_path) = self.paths(key);
        write_private(&body_path, body)?;
        write_private(
            &side_path,
            &serde_json::to_vec(side).map_err(std::io::Error::other)?,
        )
    }

    fn remove(&self, key: &str) {
        let (b, s) = self.paths(key);
        let _ = std::fs::remove_file(b);
        let _ = std::fs::remove_file(s);
        let mut idx = self.index.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = idx.as_mut() {
            i.entries.remove(key);
        }
    }

    /// Mark `key` used; `size` set when it was (re)written.
    fn touch(&self, key: &str, size: Option<u64>) {
        let mut guard = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let idx = guard.get_or_insert_with(|| load_index(&self.dir));
        idx.counter += 1;
        let c = idx.counter;
        match (idx.entries.get_mut(key), size) {
            (Some(e), s) => {
                e.1 = c;
                if let Some(s) = s {
                    e.0 = s;
                }
            }
            (None, Some(s)) => {
                idx.entries.insert(key.to_owned(), (s, c));
            }
            (None, None) => {
                // A file that predates the index: count it from disk.
                let s = std::fs::metadata(self.paths(key).0).map_or(0, |m| m.len());
                idx.entries.insert(key.to_owned(), (s, c));
            }
        }
        if let Err(e) = save_index(&self.dir, idx) {
            tracing::info!("web cache index: {e}");
        }
    }

    /// Drop least-recently-used entries until the total is within the cap.
    fn evict(&self) {
        let mut guard = self.index.lock().unwrap_or_else(|e| e.into_inner());
        let Some(idx) = guard.as_mut() else { return };
        let mut total: u64 = idx.entries.values().map(|e| e.0).sum();
        if total <= self.max {
            return;
        }
        let mut by_age: Vec<(u64, String, u64)> = idx
            .entries
            .iter()
            .map(|(k, (s, u))| (*u, k.clone(), *s))
            .collect();
        by_age.sort();
        for (_, key, size) in by_age {
            if total <= self.max {
                break;
            }
            let (b, s) = self.paths(&key);
            let _ = std::fs::remove_file(b);
            let _ = std::fs::remove_file(s);
            idx.entries.remove(&key);
            total -= size;
        }
        let _ = save_index(&self.dir, idx);
    }
}

fn load_index(dir: &Path) -> Index {
    std::fs::read(dir.join("index.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_index(dir: &Path, idx: &Index) -> std::io::Result<()> {
    crate::log::private_dir(dir)?;
    write_private(
        &dir.join("index.json"),
        &serde_json::to_vec(idx).map_err(std::io::Error::other)?,
    )
}

/// Write `path` atomically (tmp + rename) with mode `0600`.
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

/// `Vary` honoured only for `Accept` and `Accept-Encoding` (we vary nothing else); any other value, `*`
/// included, means "do not store".
pub(crate) fn vary_ok(headers: &reqwest::header::HeaderMap) -> bool {
    headers.get_all(reqwest::header::VARY).iter().all(|v| {
        v.to_str().is_ok_and(|s| {
            s.split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .all(|t| t.is_empty() || t == "accept" || t == "accept-encoding")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_hex_hashes() {
        let k = Cache::key("GET", "https://x.test/../../etc/passwd?a=%00", "text/html");
        assert_eq!(k.len(), 64);
        assert!(k.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(k, Cache::key("GET", "https://x.test/", "text/html"));
        assert_ne!(
            Cache::key("GET", "https://x.test/", "a"),
            Cache::key("GET", "https://x.test/", "b")
        );
    }

    #[test]
    fn vary() {
        let mut h = reqwest::header::HeaderMap::new();
        assert!(vary_ok(&h));
        h.insert("vary", "Accept-Encoding, accept".parse().unwrap());
        assert!(vary_ok(&h));
        h.insert("vary", "Cookie".parse().unwrap());
        assert!(!vary_ok(&h));
        h.insert("vary", "*".parse().unwrap());
        assert!(!vary_ok(&h));
    }
}
