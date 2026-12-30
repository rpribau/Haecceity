//! The tantivy store (§3.11): open or recover, record with dedup, debounced commits, eviction, search.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use anyhow::Context;
use hae_web::{DateTime, IndexHit, IndexQuery, IndexStats, Page};
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, BoostQuery, Occur, PhraseQuery, Query, RangeQuery, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, Schema};
use tantivy::{
    DocAddress, Index, IndexReader, IndexWriter, ReloadPolicy, Searcher, TantivyDocument, Term,
};
use url::Url;

use crate::policy::{self, Decision};
use crate::schema::{self, Fields};
use crate::{IndexLimits, dedup, tokenizer};

/// How long after the first pending record it is committed (§3.11: ≤ 1 s debounce).
const COMMIT_EVERY: Duration = Duration::from_millis(500);
/// A folder that does not open is tried again this often, a second in all, before it counts as broken: another process
/// may be creating the index in it.
const OPEN_TRIES: u32 = 5;
const OPEN_AGAIN: Duration = Duration::from_millis(250);
/// A search hit refreshes `last_hit` only when the stored one is older than this (saves rewrites).
const TOUCH_AFTER_SECS: i64 = 24 * 3600;
const WRITER_BUDGET: usize = 50_000_000;
/// T45-011's one-time sweep has run on this index.
const CANONICAL_SWEPT: &str = "sentinel-canonical-swept";
const MAX_LIMIT: usize = 100;
const MAX_QUERY_TOKENS: usize = 32;

pub struct Store {
    dir: PathBuf,
    limits: IndexLimits,
    index: Index,
    f: Fields,
    reader: IndexReader,
    /// Empty while another process holds the writer lock: then the index is read-only and `record` drops pages.
    /// The next read or record fills it once that process let go.
    writer: OnceLock<Mutex<Writer>>,
    /// What `purge_or_later` could not delete without the writer. Locked before `writer` is filled or found empty.
    owed: Mutex<Option<DropHost>>,
    dirty: AtomicBool,
    /// Wakes the committer, which sleeps until something is pending.
    wake: SyncSender<()>,
    #[cfg(test)]
    wakes: std::sync::atomic::AtomicUsize,
}

type DropHost = Box<dyn Fn(&str) -> bool + Send>;

struct Writer {
    w: IndexWriter,
    /// Records since the last commit, for near-duplicate checks the searcher cannot see yet: (key, simhash, fetched).
    pending: Vec<(String, u64, DateTime)>,
    /// Primary key → the time of a search or `get` that used it; applied to `last_hit` at the next commit.
    touched: HashMap<String, DateTime>,
}

impl Store {
    pub fn open(dir: &Path, limits: IndexLimits) -> anyhow::Result<Arc<Store>> {
        private_dir(dir)?;
        let (schema, f) = schema::build();
        let load = || match open_existing(dir, &schema)? {
            Some(x) => Ok(x),
            None => create(dir, &schema),
        };
        let mut opened: anyhow::Result<_> = load();
        for _ in 1..OPEN_TRIES {
            if opened.is_ok() {
                break;
            }
            std::thread::sleep(OPEN_AGAIN);
            opened = load();
        }
        let (index, reader) = match opened {
            Ok(x) => x,
            Err(e) => {
                let broken = broken_name(dir);
                tracing::warn!(
                    "the local web index at {} could not be opened ({e:#}); it was moved to {} and a new one created",
                    dir.display(),
                    broken.display()
                );
                std::fs::rename(dir, &broken).context("moving the broken web index aside")?;
                private_dir(dir)?;
                create(dir, &schema)?
            }
        };
        let (wake, woken) = sync_channel(1);
        let store = Arc::new(Store {
            dir: dir.to_path_buf(),
            limits,
            index,
            f,
            reader,
            writer: OnceLock::new(),
            owed: Mutex::default(),
            dirty: AtomicBool::new(false),
            wake,
            #[cfg(test)]
            wakes: Default::default(),
        });
        if !store
            .take_writer()
            .context("opening the web index writer")?
        {
            tracing::warn!(
                "the local web index at {} is in use by another Haecceity process; this one reads it only until that one ends",
                dir.display()
            );
        }
        let weak = Arc::downgrade(&store);
        std::thread::Builder::new()
            .name("hae-index-commit".into())
            .spawn(move || committer(weak, woken))
            .context("starting the web index committer")?;
        Ok(store)
    }

    /// Becomes the index's one writer, with the work only a writer can do; false while another process is it.
    fn take_writer(&self) -> tantivy::Result<bool> {
        let mut owed = lock(&self.owed);
        if self.writer.get().is_some() {
            return Ok(true);
        }
        let w = match self
            .index
            .writer_with_num_threads::<TantivyDocument>(1, WRITER_BUDGET)
        {
            Ok(w) => w,
            Err(tantivy::TantivyError::LockFailure(..)) => return Ok(false),
            Err(e) => return Err(e),
        };
        let _ = self.writer.set(Mutex::new(Writer {
            w,
            pending: Vec::new(),
            touched: HashMap::new(),
        }));
        // What the last writer committed, before anything is judged by it.
        let _ = self.reader.reload();
        self.drop_cross_host_canonicals();
        if let Some(drop) = owed.take() {
            let n = self.purge_where(&|p| p.url.host_str().is_some_and(&*drop));
            if n > 0 {
                tracing::info!("web index: {n} pages of denied hosts were removed");
            }
        }
        self.private_files();
        Ok(true)
    }

    /// Whether this process is the writer, becoming it when the other one ended. Asked when there is something to
    /// do, never by a clock.
    fn take_over(&self) -> bool {
        self.writer.get().is_some()
            || self.take_writer().unwrap_or_else(|e| {
                tracing::debug!("web index writer: {e}");
                false
            })
    }

    /// Before a read: the writer's reader is reloaded at each commit; another process's commits are loaded here.
    fn fresh(&self) {
        // shortcut: a read-only process reloads on every read; compare `load_metas` first if that shows up.
        if !self.take_over()
            && let Err(e) = self.reader.reload()
        {
            tracing::debug!("web index reload: {e}");
        }
    }

    fn pending(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            // Full: the committer has its wake already.
            let _ = self.wake.try_send(());
        }
    }

    pub fn record(&self, page: &Page) {
        let title_only = match policy::decide(page) {
            Decision::Skip(why) => {
                tracing::debug!("not recorded in the web index ({why}): {}", page.url);
                return;
            }
            Decision::Full => false,
            Decision::TitleOnly => true,
        };
        if !self.take_over() {
            return;
        }
        let Some(w) = self.writer.get() else { return };
        let mut page = page.clone();
        if let Some((cut, _)) = page.markdown.char_indices().nth(self.limits.max_body_chars) {
            page.markdown.truncate(cut);
        }
        let keys = schema::keys(&page);
        let mut w = lock(w);
        if page.simhash != 0 {
            let mut near: Vec<(String, DateTime)> = self.near_committed(page.simhash);
            near.extend(
                w.pending
                    .iter()
                    .filter(|(_, h, _)| dedup::near(*h, page.simhash))
                    .map(|(k, _, t)| (k.clone(), *t)),
            );
            near.retain(|(k, _)| !keys.contains(k));
            if near.iter().any(|(_, t)| *t > page.fetched) {
                tracing::debug!("a newer near-duplicate of {} is already indexed", page.url);
                return;
            }
            for (k, _) in near {
                w.w.delete_term(Term::from_field_text(self.f.key, &k));
                w.touched.remove(&k);
            }
        }
        for k in &keys {
            w.w.delete_term(Term::from_field_text(self.f.key, k));
            // A pending `last_hit` update would re-add the old copy at commit.
            w.touched.remove(k);
        }
        if let Err(e) =
            w.w.add_document(schema::to_doc(&self.f, &page, title_only, page.fetched))
        {
            tracing::warn!("web index: {e}");
            return;
        }
        w.pending
            .push((keys[0].clone(), page.simhash, page.fetched));
        self.pending();
    }

    fn near_committed(&self, h: u64) -> Vec<(String, DateTime)> {
        let q = BooleanQuery::new(
            dedup::bands(h)
                .into_iter()
                .map(|b| {
                    let t: Box<dyn Query> = Box::new(TermQuery::new(
                        Term::from_field_u64(self.f.band, b),
                        IndexRecordOption::Basic,
                    ));
                    (Occur::Should, t)
                })
                .collect(),
        );
        let searcher = self.reader.searcher();
        let Ok(top) = searcher.search(&q, &TopDocs::with_limit(64).order_by_score()) else {
            return Vec::new();
        };
        top.into_iter()
            .filter_map(|(_, a)| self.stored(&searcher, a))
            .filter(|s| dedup::near(s.page.simhash, h))
            .map(|s| (s.key, s.page.fetched))
            .collect()
    }

    /// `a` is an address of `searcher`: a reload in between may number the segments anew.
    fn stored(&self, searcher: &Searcher, a: DocAddress) -> Option<schema::Stored> {
        let d: TantivyDocument = searcher.doc(a).ok()?;
        schema::from_doc(&self.f, &d)
    }

    fn by_key(&self, key: &str) -> Option<schema::Stored> {
        let q = TermQuery::new(
            Term::from_field_text(self.f.key, key),
            IndexRecordOption::Basic,
        );
        let searcher = self.reader.searcher();
        let top = searcher
            .search(&q, &TopDocs::with_limit(1).order_by_score())
            .ok()?;
        let d: TantivyDocument = searcher.doc(top.first()?.1).ok()?;
        schema::from_doc(&self.f, &d)
    }

    pub fn get(&self, url: &Url) -> Option<Page> {
        self.fresh();
        let s = self
            .by_key(&dedup::key(url))
            .filter(|s| hae_web::same_host(&s.page.url, url))?;
        self.touch([(&s.key, s.last_hit)]);
        Some(s.page)
    }

    /// Remembers that pages were used; never blocks a search behind a commit.
    fn touch<'a>(&self, used: impl IntoIterator<Item = (&'a String, DateTime)>) {
        let now = chrono::Utc::now();
        let Some(Ok(mut w)) = self.writer.get().map(Mutex::try_lock) else {
            return;
        };
        let mut any = false;
        for (k, last) in used {
            if (now - last).num_seconds() > TOUCH_AFTER_SECS {
                w.touched.insert(k.clone(), now);
                any = true;
            }
        }
        if any {
            self.pending();
        }
    }

    pub fn search(&self, q: &IndexQuery) -> Vec<IndexHit> {
        let Some(query) = self.build_query(q) else {
            return Vec::new();
        };
        self.fresh();
        let limit = if q.limit == 0 {
            10
        } else {
            q.limit.min(MAX_LIMIT)
        };
        let searcher = self.reader.searcher();
        let top = match searcher.search(&query, &TopDocs::with_limit(limit).order_by_score()) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("web index search: {e}");
                return Vec::new();
            }
        };
        let mut used = Vec::new();
        let hits = top
            .into_iter()
            .filter_map(|(score, a)| {
                let d: TantivyDocument = searcher.doc(a).ok()?;
                let s = schema::from_doc(&self.f, &d)?;
                used.push((s.key, s.last_hit));
                Some(IndexHit {
                    url: s.page.url,
                    title: s.page.title,
                    score,
                    fetched: s.page.fetched,
                    published: s.page.published,
                    source: s.page.source,
                })
            })
            .collect();
        self.touch(used.iter().map(|(k, t)| (k, *t)));
        hits
    }

    /// Our own builder (§3.11): every term and phrase goes through the analyzer and becomes term or phrase
    /// queries; nothing is parsed, so `title:x`, `*`, `AND`, `-x` or brackets are words or nothing.
    fn build_query(&self, q: &IndexQuery) -> Option<Box<dyn Query>> {
        let fields = [
            (self.f.title, 3.0),
            (self.f.headings, 2.0),
            (self.f.body, 1.0),
        ];
        let mut should: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let mut seen = HashSet::new();
        for t in q.terms.iter().flat_map(|t| tokenizer::tokens(t)) {
            if seen.len() >= MAX_QUERY_TOKENS || !seen.insert(t.text.clone()) {
                continue;
            }
            for (field, boost) in fields {
                let tq = TermQuery::new(
                    Term::from_field_text(field, &t.text),
                    IndexRecordOption::WithFreqs,
                );
                should.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(Box::new(tq), boost)),
                ));
            }
        }
        for p in q.phrases.iter().take(8) {
            let toks: Vec<_> = tokenizer::tokens(p)
                .into_iter()
                .filter(|t| t.position_length == 1)
                .take(MAX_QUERY_TOKENS)
                .collect();
            for (field, boost) in fields {
                let pq: Box<dyn Query> = match toks.as_slice() {
                    [] => continue,
                    [one] => Box::new(TermQuery::new(
                        Term::from_field_text(field, &one.text),
                        IndexRecordOption::WithFreqs,
                    )),
                    many => Box::new(PhraseQuery::new_with_offset(
                        many.iter()
                            .map(|t| {
                                (
                                    t.position - many[0].position,
                                    Term::from_field_text(field, &t.text),
                                )
                            })
                            .collect(),
                    )),
                };
                // A phrase counts double its words.
                should.push((Occur::Should, Box::new(BoostQuery::new(pq, 2.0 * boost))));
            }
        }
        if should.is_empty() {
            return None;
        }
        let mut must: Vec<(Occur, Box<dyn Query>)> =
            vec![(Occur::Must, Box::new(BooleanQuery::new(should)))];
        if let Some(h) = &q.host {
            must.push((Occur::Must, term(self.f.host, &dedup::fold_host(h))));
        }
        if let Some(k) = q.kind {
            must.push((Occur::Must, term(self.f.kind, schema::kind_name(k))));
        }
        if let Some(since) = q.since {
            let from = |field: Field| -> (Occur, Box<dyn Query>) {
                let t = Term::from_field_date(field, schema::to_tantivy(since));
                (
                    Occur::Should,
                    Box::new(RangeQuery::new(Bound::Included(t), Bound::Unbounded)),
                )
            };
            let either = BooleanQuery::new(vec![from(self.f.published), from(self.f.fetched)]);
            must.push((Occur::Must, Box::new(either)));
        }
        Some(Box::new(BooleanQuery::new(must)))
    }

    pub fn stats(&self) -> IndexStats {
        self.fresh();
        let searcher = self.reader.searcher();
        let mut hosts = HashSet::new();
        let (mut oldest, mut newest) = (None::<i64>, None::<i64>);
        let mut buf = String::new();
        for seg in searcher.segment_readers() {
            let ff = seg.fast_fields();
            let (Ok(Some(host)), Ok(fetched)) = (ff.str("host"), ff.date("fetched")) else {
                continue;
            };
            for doc in seg.doc_ids_alive() {
                for ord in host.term_ords(doc) {
                    if host.ord_to_str(ord, &mut buf).unwrap_or(false) && !hosts.contains(&buf) {
                        hosts.insert(buf.clone());
                    }
                }
                if let Some(t) = fetched.first(doc) {
                    let t = t.into_timestamp_secs();
                    oldest = Some(oldest.map_or(t, |o| o.min(t)));
                    newest = Some(newest.map_or(t, |n| n.max(t)));
                }
            }
        }
        let at = |s: i64| schema::from_tantivy(tantivy::DateTime::from_timestamp_secs(s));
        IndexStats {
            pages: searcher.num_docs(),
            hosts: hosts.len() as u64,
            bytes: dir_bytes(&self.dir),
            oldest: oldest.map(at),
            newest: newest.map(at),
        }
    }

    /// Commits pending records and `last_hit` updates, then evicts when over the cap.
    pub fn flush(&self) {
        let Some(w) = self.writer.get() else { return };
        let mut w = lock(w);
        if self.dirty.swap(false, Ordering::AcqRel) {
            self.commit(&mut w);
            self.evict(&mut w);
            self.private_files();
        }
    }

    fn commit(&self, w: &mut Writer) {
        for (key, at) in std::mem::take(&mut w.touched) {
            if let Some(s) = self.by_key(&key) {
                w.w.delete_term(Term::from_field_text(self.f.key, &key));
                let _ =
                    w.w.add_document(schema::to_doc(&self.f, &s.page, s.title_only, at));
            }
        }
        if let Err(e) = w.w.commit() {
            tracing::warn!("web index commit: {e}");
        }
        w.pending.clear();
        let _ = self.reader.reload();
    }

    /// §3.11: oldest `last_hit`, then oldest `fetched`, in batches of 1 % of the pages, until the files fit.
    fn evict(&self, w: &mut Writer) {
        for _ in 0..8 {
            let size = dir_bytes(&self.dir);
            if size <= self.limits.max_bytes {
                return;
            }
            let searcher = self.reader.searcher();
            let alive = searcher.num_docs();
            if alive == 0 {
                return;
            }
            let over = (size - self.limits.max_bytes) as f64 / size as f64;
            let batches = ((over * 100.0).ceil() as u64).clamp(1, 100);
            let n = (alive * batches).div_ceil(100) as usize;
            let mut all: Vec<(i64, i64, DocAddress)> = Vec::new();
            for (ord, seg) in searcher.segment_readers().iter().enumerate() {
                let ff = seg.fast_fields();
                let (Ok(hit), Ok(fetched)) = (ff.date("last_hit"), ff.date("fetched")) else {
                    continue;
                };
                for doc in seg.doc_ids_alive() {
                    let secs = |c: &tantivy::columnar::Column<tantivy::DateTime>| {
                        c.first(doc).map_or(0, |t| t.into_timestamp_secs())
                    };
                    all.push((secs(&hit), secs(&fetched), DocAddress::new(ord as u32, doc)));
                }
            }
            all.sort_unstable();
            for (_, _, a) in all.into_iter().take(n) {
                if let Some(s) = self.stored(&searcher, a) {
                    w.w.delete_term(Term::from_field_text(self.f.key, &s.key));
                }
            }
            tracing::info!("web index over its cap ({size} bytes): evicting {n} of {alive} pages");
            if let Err(e) = w.w.commit() {
                tracing::warn!("web index commit: {e}");
                return;
            }
            // Deleted documents leave the files only when their segments are rewritten.
            if let Ok(ids) = self.index.searchable_segment_ids()
                && !ids.is_empty()
                && let Err(e) = w.w.merge(&ids).wait()
            {
                tracing::debug!("web index merge after eviction: {e}");
            }
            let _ = w.w.garbage_collect_files().wait();
            let _ = self.reader.reload();
        }
    }

    pub fn clear(&self) {
        self.take_over();
        let Some(w) = self.writer.get() else { return };
        let mut w = lock(w);
        w.touched.clear();
        if w.w.delete_all_documents().is_ok() && w.w.commit().is_ok() {
            let _ = w.w.garbage_collect_files().wait();
        }
        w.pending.clear();
        self.dirty.store(false, Ordering::Release);
        let _ = self.reader.reload();
    }

    /// WE9 (WE8 deviation 5): deletes every page whose host `drop` names (a host added to the deny list
    /// after it was recorded); returns how many went.
    pub fn purge(&self, drop: &dyn Fn(&str) -> bool) -> usize {
        self.take_over();
        self.purge_where(&|p| p.url.host_str().is_some_and(drop))
    }

    /// `purge` now, or once when this process gets the writer (then it returns 0).
    pub fn purge_or_later(&self, drop: DropHost) -> usize {
        self.take_over();
        let mut owed = lock(&self.owed);
        if self.writer.get().is_none() {
            *owed = Some(drop);
            return 0;
        }
        self.purge_where(&|p| p.url.host_str().is_some_and(&*drop))
    }

    fn purge_where(&self, drop: &dyn Fn(&Page) -> bool) -> usize {
        let Some(w) = self.writer.get() else { return 0 };
        let mut w = lock(w);
        let searcher = self.reader.searcher();
        let mut n = 0;
        for (ord, seg) in searcher.segment_readers().iter().enumerate() {
            for doc in seg.doc_ids_alive() {
                if let Some(s) = self.stored(&searcher, DocAddress::new(ord as u32, doc))
                    && drop(&s.page)
                {
                    w.w.delete_term(Term::from_field_text(self.f.key, &s.key));
                    w.touched.remove(&s.key);
                    n += 1;
                }
            }
        }
        if n > 0 {
            self.commit(&mut w);
        }
        n
    }

    /// T45-011, once per index: an index written before the fix may hold a page filed under another host's
    /// canonical key; such pages are deleted (they are fetched again when needed). The marker file records that the
    /// sweep ran (tantivy leaves files it did not write alone).
    fn drop_cross_host_canonicals(&self) {
        let marker = self.dir.join(CANONICAL_SWEPT);
        if marker.exists() {
            return;
        }
        let n = self.purge_where(&|p| !hae_web::same_host(&p.canonical, &p.url));
        if n > 0 {
            tracing::info!("web index: {n} pages filed under another host's URL were removed");
        }
        if let Err(e) = std::fs::write(&marker, b"") {
            tracing::warn!("web index: {e}");
        }
    }

    /// Deletes the page stored under `url`'s key and commits (`hae-search remove`, WE11). `Err` when another
    /// process holds the writer, so a removal never reports success without deleting.
    pub fn remove(&self, url: &Url) -> anyhow::Result<bool> {
        self.take_over();
        let Some(w) = self.writer.get() else {
            anyhow::bail!("another process holds the index writer");
        };
        let key = dedup::key(url);
        let mut w = lock(w);
        let pending = w.pending.iter().any(|(k, ..)| *k == key);
        let found = pending || self.by_key(&key).is_some();
        if found {
            w.w.delete_term(Term::from_field_text(self.f.key, &key));
            w.pending.retain(|(k, ..)| *k != key);
            w.touched.remove(&key);
            self.commit(&mut w);
            anyhow::ensure!(
                self.by_key(&key).is_none(),
                "the index commit failed; the page is still stored"
            );
        }
        Ok(found)
    }

    /// Calls `f` with every page fetched at or after `since` (the crawler's seeds, WE10). Only the addresses are
    /// collected up front; each page is loaded and dropped in turn.
    pub fn for_each_fetched_since(&self, since: DateTime, mut f: impl FnMut(Page)) {
        let t = Term::from_field_date(self.f.fetched, schema::to_tantivy(since));
        let q = RangeQuery::new(Bound::Included(t), Bound::Unbounded);
        self.fresh();
        let searcher = self.reader.searcher();
        let Ok(docs) = searcher.search(&q, &tantivy::collector::DocSetCollector) else {
            return;
        };
        for a in docs {
            if let Some(s) = self.stored(&searcher, a) {
                f(s.page);
            }
        }
    }

    pub fn export(&self, out: &mut dyn Write) -> std::io::Result<()> {
        writeln!(
            out,
            "# Haecceity local web index export: your own copy of pages you fetched; the pages keep their authors' rights"
        )?;
        self.fresh();
        let searcher = self.reader.searcher();
        for (ord, seg) in searcher.segment_readers().iter().enumerate() {
            for doc in seg.doc_ids_alive() {
                let Some(s) = self.stored(&searcher, DocAddress::new(ord as u32, doc)) else {
                    continue;
                };
                let p = s.page;
                let line = serde_json::json!({
                    "url": p.url.as_str(),
                    "canonical": p.canonical.as_str(),
                    "title": p.title,
                    "lang": p.lang,
                    "kind": schema::kind_name(p.kind),
                    "published": p.published.map(|t| t.to_rfc3339()),
                    "fetched": p.fetched.to_rfc3339(),
                    "source": p.source,
                    "headings": p.headings,
                    "links": p.links.iter().map(Url::as_str).collect::<Vec<_>>(),
                    "markdown": p.markdown,
                });
                writeln!(out, "{line}")?;
            }
        }
        out.flush()
    }

    /// S23 [A19]: the folder is `0700` and its files `0600`.
    fn private_files(&self) {
        #[cfg(unix)]
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            use std::os::unix::fs::PermissionsExt;
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_file()) {
                    let _ =
                        std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(0o600));
                }
            }
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Sleeps until [`Store::pending`] wakes it; ends when the store (and with it the sender) is dropped.
fn committer(store: Weak<Store>, woken: Receiver<()>) {
    while woken.recv().is_ok() {
        std::thread::sleep(COMMIT_EVERY);
        let Some(s) = store.upgrade() else { return };
        #[cfg(test)]
        s.wakes.fetch_add(1, Ordering::Relaxed);
        s.flush();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn term(field: Field, text: &str) -> Box<dyn Query> {
    Box::new(TermQuery::new(
        Term::from_field_text(field, text),
        IndexRecordOption::Basic,
    ))
}

/// `Ok(None)`: nothing there yet. `Err`: something there that is not a usable index of this schema.
fn open_existing(dir: &Path, schema: &Schema) -> anyhow::Result<Option<(Index, IndexReader)>> {
    let empty = std::fs::read_dir(dir)?.next().is_none();
    if empty {
        return Ok(None);
    }
    let index = Index::open_in_dir(dir)?;
    anyhow::ensure!(
        index.schema() == *schema,
        "it was written with another schema"
    );
    let reader = reader(&index)?;
    Ok(Some((index, reader)))
}

fn create(dir: &Path, schema: &Schema) -> anyhow::Result<(Index, IndexReader)> {
    let index = Index::create_in_dir(dir, schema.clone()).context("creating the web index")?;
    let reader = reader(&index)?;
    Ok((index, reader))
}

fn reader(index: &Index) -> anyhow::Result<IndexReader> {
    index
        .tokenizers()
        .register(tokenizer::NAME, tokenizer::CodeTokenizer);
    let reader = index
        .reader_builder()
        .reload_policy(ReloadPolicy::Manual)
        .try_into()?;
    // Opening every segment now surfaces missing or damaged files here, not in the first search.
    let searcher = reader.searcher();
    for seg in searcher.segment_readers() {
        seg.get_store_reader(1)?;
    }
    Ok(reader)
}

fn broken_name(dir: &Path) -> PathBuf {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3f");
    let name = dir
        .file_name()
        .map_or("index".into(), |n| n.to_string_lossy().into_owned());
    dir.with_file_name(format!("{name}.broken-{stamp}"))
}

fn private_dir(dir: &Path) -> anyhow::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        b.mode(0o700);
        b.create(dir)
            .with_context(|| format!("creating {}", dir.display()))?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    b.create(dir)
        .with_context(|| format!("creating {}", dir.display()))?;
    Ok(())
}

fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T45-011: an index written before the fix holds a page filed under another host's canonical key. `get` does
    /// not serve it for that host, and the next open deletes it once.
    #[test]
    fn a_page_filed_under_another_hosts_key_is_swept_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("index");
        let docs = Url::parse("https://docs.test/guide/").unwrap();
        let evil = Url::parse("https://evil.test/poison").unwrap();
        let page = Page {
            url: evil.clone(),
            canonical: docs.clone(),
            title: "Guide".into(),
            lang: None,
            kind: hae_web::Kind::Docs,
            published: None,
            fetched: chrono::Utc::now(),
            headings: Vec::new(),
            markdown: "POISONED text. ".repeat(20),
            links: Vec::new(),
            signals: Default::default(),
            source: "webfetch".into(),
            simhash: 1,
        };
        {
            let store = Store::open(&dir, IndexLimits::default()).unwrap();
            // The old keying: the canonical's key first, whatever its host.
            let new = schema::to_doc(&store.f, &page, false, page.fetched);
            let mut old = TantivyDocument::default();
            old.add_text(store.f.key, dedup::key(&docs));
            for (f, v) in new.field_values() {
                old.add_field_value(f, v);
            }
            let mut w = lock(store.writer.get().unwrap());
            w.w.add_document(old).unwrap();
            store.commit(&mut w);
            drop(w);
            assert!(store.by_key(&dedup::key(&docs)).is_some());
            assert!(store.get(&docs).is_none(), "served under another host");
            // This index predates the sweep.
            std::fs::remove_file(dir.join(CANONICAL_SWEPT)).unwrap();
        }
        let store = Store::open(&dir, IndexLimits::default()).unwrap();
        assert!(store.by_key(&dedup::key(&docs)).is_none());
        assert!(store.by_key(&dedup::key(&evil)).is_none());
        assert!(dir.join(CANONICAL_SWEPT).exists());
        // A fresh record keys the page under its own URL only.
        store.record(&page);
        store.flush();
        assert!(store.by_key(&dedup::key(&docs)).is_none());
        assert!(store.get(&evil).unwrap().markdown.starts_with("POISONED"));
    }

    /// An idle index costs nothing: the committer is not woken, and no watcher reloads the reader.
    #[test]
    fn an_idle_store_never_wakes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("index");
        let writer = Store::open(&dir, IndexLimits::default()).unwrap();
        let reader = Store::open(&dir, IndexLimits::default()).unwrap();
        assert!(writer.writer.get().is_some() && reader.writer.get().is_none());
        // A commit nobody reloads for: a watcher or a timer would show it.
        {
            let mut w = lock(writer.writer.get().unwrap());
            w.w.add_document(TantivyDocument::default()).unwrap();
            w.w.commit().unwrap();
        }
        std::thread::sleep(Duration::from_secs(2));
        for s in [&writer, &reader] {
            assert_eq!(s.wakes.load(Ordering::Relaxed), 0);
            assert_eq!(s.reader.searcher().num_docs(), 0, "reloaded unasked");
        }
        reader.fresh();
        assert_eq!(reader.reader.searcher().num_docs(), 1);
    }
}
