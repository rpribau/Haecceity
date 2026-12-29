//! `hae-index`: the local index (§3.11; WE8) and the crawler (§3.12; WE10).
//!
//! The local index holds only pages the user's own sessions fetched, under `<data_dir>/web/index/` (`0700`), with
//! the record policy of §3.11 and §4.4 applied in `record` (see [`policy`]).

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use hae_web::{Index, IndexHit, IndexQuery, IndexStats, Page, Url};

pub mod crawl;
pub mod dedup;
pub mod policy;
mod schema;
mod store;
pub mod tokenizer;

pub use crawl::{CrawlBudget, CrawlConfig, CrawlReport, Crawler};

/// The tantivy store at `<data_dir>/web/index/`, implementing `hae_web::Index`.
pub struct LocalIndex {
    store: Arc<store::Store>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexLimits {
    /// `web.index.max_gb` in bytes (2 GB default); eviction in batches of 1 %.
    pub max_bytes: u64,
    /// Extracted text kept per page.
    pub max_body_chars: usize,
}

impl Default for IndexLimits {
    fn default() -> Self {
        IndexLimits {
            max_bytes: 2 * 1024 * 1024 * 1024,
            max_body_chars: 200_000,
        }
    }
}

impl LocalIndex {
    /// Opens or creates the index. A directory that holds something unusable is moved to `index.broken-<time>`
    /// with one warning and a new index is created; when another process holds the writer, this one reads only
    /// until that one ends, then it becomes the writer (within 5 s).
    pub fn open(dir: &Path, limits: IndexLimits) -> anyhow::Result<LocalIndex> {
        Ok(LocalIndex {
            store: store::Store::open(dir, limits)?,
        })
    }

    /// `/web index clear`.
    pub fn clear(&self) {
        self.store.clear();
    }

    /// `hae web index export`: a header line, then one JSON object per page.
    pub fn export(&self, out: &mut dyn Write) {
        if let Err(e) = self.store.export(out) {
            tracing::warn!("web index export: {e}");
        }
    }

    /// Removes the pages of every host `drop` names (the deny list at config load, WE9); returns the count.
    pub fn purge(&self, drop: &dyn Fn(&str) -> bool) -> usize {
        self.store.purge(drop)
    }

    /// [`LocalIndex::purge`], or, when another process holds the writer (0 is returned), once this one gets it.
    pub fn purge_or_later(&self, drop: impl Fn(&str) -> bool + Send + 'static) -> usize {
        self.store.purge_or_later(Box::new(drop))
    }

    /// Deletes the stored copy of `url` (`hae-search remove`, WE11); `Ok(false)` when it was not stored, `Err`
    /// when this process only reads the index (another one holds the writer).
    pub fn remove(&self, url: &Url) -> anyhow::Result<bool> {
        self.store.remove(url)
    }

    /// Every page fetched at or after `since`, one at a time (the crawler's seeds).
    pub(crate) fn for_each_fetched_since(&self, since: hae_web::DateTime, f: impl FnMut(Page)) {
        self.store.for_each_fetched_since(since, f);
    }

    /// Commits what `record` queued (it is also committed within a second, and on drop).
    pub fn flush(&self) {
        self.store.flush();
    }
}

impl Index for LocalIndex {
    fn search(&self, q: &IndexQuery) -> Vec<IndexHit> {
        self.store.search(q)
    }

    fn record(&self, page: &Page) {
        self.store.record(page);
    }

    fn get(&self, url: &Url) -> Option<Page> {
        self.store.get(url)
    }

    fn stats(&self) -> IndexStats {
        self.store.stats()
    }
}
