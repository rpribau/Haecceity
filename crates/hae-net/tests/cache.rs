//! S21 and §3.5 / §4.4: the cache's names are hashes, the 15-minute floor, conditional revalidation, what is never
//! stored (no-store, a source key, `Vary` on anything but Accept/Accept-Encoding), size and LRU eviction, corrupt
//! entries, file modes. On the fixture web (every 200 there carries an ETag and answers If-None-Match with 304).
mod common;

use std::time::Duration;

use common::*;
use hae_fixture_web::FixtureWeb;
use hae_net::{CacheState, HeaderName, HeaderValue, Net, Request, Role, SourceKey, Url};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// The n-th documentation page of the fixture (1-based).
fn doc(n: usize) -> String {
    format!(
        "https://docs.fixture.test{}",
        hae_fixture_web::catalog::docs_paths()[n - 1]
    )
}

fn cached_net(web: &FixtureWeb, dir: &std::path::Path, max: u64) -> Net {
    let mut cfg = config(dir);
    cfg.cache_max_bytes = max;
    Net::for_tests_with(cfg, web.resolver(), false)
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir.join("cache"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[tokio::test]
async fn s21_names_are_hashes_and_the_floor_serves_without_asking() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = cached_net(&web, dir.path(), 10 << 20);
    let url = format!("{}?q=../../etc/passwd&x=%00", doc(1));
    let url = url.as_str();
    let a = net.get(Request::get(u(url), Role::Fetch)).await.unwrap();
    assert_eq!(a.cache, CacheState::Miss);
    let b = net.get(Request::get(u(url), Role::Fetch)).await.unwrap();
    assert_eq!(b.cache, CacheState::Fresh);
    assert_eq!(a.body, b.body);
    assert_eq!(
        web.requests().len(),
        1,
        "within 15 minutes nothing is asked"
    );
    for f in files(dir.path()) {
        let stem = f.trim_end_matches(".body").trim_end_matches(".json");
        assert!(
            f == "index.json" || (stem.len() == 64 && stem.chars().all(|c| c.is_ascii_hexdigit())),
            "{f}"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |p: std::path::PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.path().join("cache")), 0o700);
        for f in files(dir.path()) {
            assert_eq!(mode(dir.path().join("cache").join(&f)), 0o600, "{f}");
        }
    }
    assert!(net.log().recent().iter().any(|e| e.cache == "fresh"));
}

#[tokio::test]
async fn conditional_revalidation_after_the_floor() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = cached_net(&web, dir.path(), 10 << 20);
    let url = doc(2);
    let url = url.as_str();
    net.get(Request::get(u(url), Role::Fetch)).await.unwrap();
    net.advance_cache_clock(Duration::from_secs(16 * 60));
    let r = net.get(Request::get(u(url), Role::Fetch)).await.unwrap();
    assert_eq!(r.cache, CacheState::Revalidated);
    let reqs = web.requests();
    assert_eq!(reqs.len(), 2);
    assert!(
        reqs[1].header("if-none-match").is_some(),
        "{:?}",
        reqs[1].headers
    );
    // Refreshed: inside a new floor again.
    assert_eq!(
        net.get(Request::get(u(url), Role::Fetch))
            .await
            .unwrap()
            .cache,
        CacheState::Fresh
    );
    assert_eq!(web.requests().len(), 2);
}

#[tokio::test]
async fn never_stored_no_store_a_source_key_and_other_vary() {
    let srv = Server::start(|s| match s.target.as_str() {
        "/no-store" => reply(
            200,
            &[("content-type", "text/html"), ("cache-control", "no-store")],
            "<p>x</p>",
        ),
        "/vary" => reply(
            200,
            &[("content-type", "text/html"), ("vary", "Cookie")],
            "<p>x</p>",
        ),
        _ => html("ok"),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path());
    cfg.cache_max_bytes = 10 << 20;
    let net = common::net(cfg, &[("a.fixture.test", srv.addr)]);
    let get = |p: &str| {
        net.get(Request::get(
            u(&format!("http://a.fixture.test{p}")),
            Role::Fetch,
        ))
    };
    for p in ["/no-store", "/vary"] {
        get(p).await.unwrap();
        assert_eq!(get(p).await.unwrap().cache, CacheState::Bypass, "{p}");
    }
    let keyed = |key: SourceKey| {
        let mut r = Request::get(u("http://a.fixture.test/keyed"), Role::Fetch);
        r.source = Some("s".into());
        r.source_key = Some(key);
        r
    };
    for _ in 0..2 {
        net.get(keyed(SourceKey::Param {
            name: "key".into(),
            value: "K".into(),
        }))
        .await
        .unwrap();
        net.get(keyed(SourceKey::Header {
            name: HeaderName::from_static("x-key"),
            value: HeaderValue::from_static("K"),
        }))
        .await
        .unwrap();
    }
    let sent = |p: &str| {
        srv.seen()
            .iter()
            .filter(|s| s.target.starts_with(p))
            .count()
    };
    assert_eq!(
        (sent("/no-store"), sent("/vary"), sent("/keyed")),
        (2, 2, 4),
        "each asked every time"
    );
    assert!(
        files(dir.path()).iter().all(|f| f == "index.json"),
        "{:?}",
        files(dir.path())
    );
}

#[tokio::test]
async fn lru_eviction_keeps_the_cache_under_its_cap() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let first = doc(1);
    let first = first.as_str();
    let probe = cached_net(&web, dir.path(), 10 << 20);
    let size = probe
        .get(Request::get(u(first), Role::Fetch))
        .await
        .unwrap()
        .body
        .len() as u64;
    let dir = tempfile::tempdir().unwrap();
    let net = cached_net(&web, dir.path(), size * 3 + size / 2);
    web.clear();
    for n in 1..=5 {
        net.get(Request::get(u(&doc(n)), Role::Fetch))
            .await
            .unwrap();
    }
    let total: u64 = std::fs::read_dir(dir.path().join("cache"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".body"))
        .map(|e| e.metadata().unwrap().len())
        .sum();
    assert!(total <= size * 3 + size / 2, "{total}");
    // The least recently used page was evicted: asking again goes to the network; the newest is still cached.
    assert_eq!(
        net.get(Request::get(u(&doc(5)), Role::Fetch))
            .await
            .unwrap()
            .cache,
        CacheState::Fresh
    );
    assert_eq!(
        net.get(Request::get(u(first), Role::Fetch))
            .await
            .unwrap()
            .cache,
        CacheState::Miss
    );
}

#[tokio::test]
async fn a_corrupt_entry_is_deleted_and_refetched() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = cached_net(&web, dir.path(), 10 << 20);
    let url = doc(3);
    let url = url.as_str();
    let a = net.get(Request::get(u(url), Role::Fetch)).await.unwrap();
    for f in files(dir.path())
        .iter()
        .filter(|f| f.ends_with(".json") && *f != "index.json")
    {
        std::fs::write(dir.path().join("cache").join(f), b"{ not json").unwrap();
    }
    let b = net.get(Request::get(u(url), Role::Fetch)).await.unwrap();
    assert_eq!(b.cache, CacheState::Miss);
    assert_eq!(a.body, b.body);
    assert_eq!(web.requests().len(), 2);
}
