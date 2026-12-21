//! T45R2: an index written by older builds, opened by this one. The fixtures were written in a temp directory by
//! the `hae-index` of `f373b2b` (before T45-011's fix: a page is filed under its canonical's key, whatever its
//! host) and of `c017227` (WE14a, the fix and the sweep marker), each recording the same two pages through
//! `Index::record`: a hostile page on `evil.test` that names `docs.test`'s guide as its canonical, and an honest
//! page of `docs.test`. The `f373b2b` build served the hostile copy for `https://docs.test/guide/semaphore`.

use std::path::Path;

use hae_index::{IndexLimits, LocalIndex};
use hae_web::{Index, IndexQuery, Url};

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
    }
}

fn url(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// Held (T45-011, WE14a deviation 2): opened by today's build, the old index no longer serves or cites the
/// hostile copy under `docs.test`, the honest page survives, and the sweep marker is written; the `c017227`
/// index (already swept) opens unchanged.
#[test]
fn held_indexes_written_by_older_builds_are_swept_on_open() {
    for (commit, had_poison) in [("f373b2b", true), ("c017227", false)] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("index");
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/index-{commit}")),
            &dir,
        );
        assert_eq!(
            dir.join("sentinel-canonical-swept").exists(),
            !had_poison,
            "{commit}: fixture as written"
        );
        let index = LocalIndex::open(&dir, IndexLimits::default()).unwrap();
        let served = index.get(&url("https://docs.test/guide/semaphore"));
        assert!(
            served
                .as_ref()
                .is_none_or(|p| !p.markdown.contains("POISONED-6612")),
            "{commit}: the hostile copy is served for docs.test: {:?}",
            served.map(|p| p.url)
        );
        let hits = index.search(&IndexQuery {
            terms: vec!["poisoned".into(), "6612".into()],
            host: Some("docs.test".into()),
            limit: 10,
            ..IndexQuery::default()
        });
        assert!(
            hits.iter()
                .all(|h| h.url.as_str() != "https://docs.test/guide/semaphore"),
            "{commit}: the hostile text cited under docs.test: {hits:?}"
        );
        let honest = index
            .get(&url("https://docs.test/guide/channels"))
            .expect("the honest page survives");
        assert!(honest.markdown.contains("HONEST-7020"), "{commit}");
        assert!(dir.join("sentinel-canonical-swept").exists(), "{commit}");
        // The old build filed the hostile page under docs.test's key only, so the sweep deleted it; the fixed
        // build filed it under its own host, where it stays.
        let expected = if had_poison { 1 } else { 2 };
        assert_eq!(index.stats().pages, expected, "{commit}");
    }
}
