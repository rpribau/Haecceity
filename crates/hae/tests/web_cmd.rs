//! WE12 (docs/design/WEB-ENGINE.md §1.3): `hae web …` from the real binary. Nothing here reaches a
//! host: the commands tested either make no request (`sources`, `log`, `index`, a crawl of an empty index)
//! or are refused before one (web off, a planted key, a non-http URL).

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn help_lists_every_subcommand() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["web", "--help"]).await;
    assert!(run.success, "{run:?}");
    for sub in ["search", "fetch", "sources", "log", "index", "crawl"] {
        assert!(
            run.stdout.contains(&format!("\n  {sub} ")),
            "{sub}: {run:?}"
        );
    }
    let run = hae(&p, &json!({}), &["web", "index", "--help"]).await;
    for sub in ["stats", "clear", "export"] {
        assert!(
            run.stdout.contains(&format!("\n  {sub} ")),
            "{sub}: {run:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sources_and_refusals() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["web", "sources"]).await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout
            .starts_with("source  categories  enabled  basis  state"),
        "{run:?}"
    );
    assert!(run.stdout.contains("\ncrates  "), "{run:?}");
    assert!(run.stdout.contains("api_docs"), "{run:?}");

    // S19: refused by the plan, before any request
    let run = hae(
        &p,
        &json!({}),
        &[
            "web",
            "search",
            "nvapi-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcd",
        ],
    )
    .await;
    assert!(!run.success, "{run:?}");
    assert!(run.stderr.contains("rephrase"), "{run:?}");
    // S15
    let off = json!({"web": {"enabled": false}});
    let run = hae(&p, &off, &["web", "search", "tokio"]).await;
    assert!(!run.success, "{run:?}");
    assert!(run.stderr.contains("web is off"), "{run:?}");
    let run = hae(&p, &json!({}), &["web", "fetch", "ftp://example.org/"]).await;
    assert!(!run.success, "{run:?}");
    assert!(
        run.stderr
            .contains("URL must start with http:// or https://"),
        "{run:?}"
    );
    let run = hae(
        &p,
        &json!({}),
        &["web", "search", "x", "--category", "gossip"],
    )
    .await;
    assert!(
        !run.success && run.stderr.contains("unknown category"),
        "{run:?}"
    );
}

/// The log file's records, escaped (S23), the last N; `--clear` removes it.
#[tokio::test(flavor = "multi_thread")]
async fn log_file() {
    let p = Project::new();
    let dir = p.home.path().join("state/hae/web");
    std::fs::create_dir_all(&dir).unwrap();
    let row = |host: &str| {
        json!({"t": "2026-12-12T17:02:11Z", "session": "cli", "call": null, "role": "fetch",
               "source": "crates", "method": "GET", "host": host, "path": "/api/v1/crates?q=x",
               "status": 200, "bytes": 2900, "ms": 412, "cache": "miss", "robots": "allow",
               "outcome": "ok"})
        .to_string()
    };
    std::fs::write(
        dir.join("log.jsonl"),
        format!("{}\n{}\n", row("crates.io"), row("evil\u{1b}[2J.test")),
    )
    .unwrap();
    let run = hae(&p, &json!({}), &["web", "log"]).await;
    assert!(run.success, "{run:?}");
    assert!(run.stdout.starts_with("last 2 of 2 requests"), "{run:?}");
    assert!(!run.stdout.contains('\u{1b}'), "{run:?}");
    assert!(run.stdout.contains("evil\\u{1b}[2J.test"), "{run:?}");
    let run = hae(&p, &json!({}), &["web", "log", "--last", "1"]).await;
    assert!(!run.stdout.contains("crates.io/"), "{run:?}");
    let run = hae(&p, &json!({}), &["web", "log", "--clear"]).await;
    assert!(run.success, "{run:?}");
    assert!(!dir.join("log.jsonl").exists());
    let run = hae(&p, &json!({}), &["web", "log"]).await;
    assert_eq!(run.stdout.trim(), "no web requests logged", "{run:?}");
}

/// `index stats|export|clear` on the person's own (empty) index, and a crawl with nothing to crawl.
#[tokio::test(flavor = "multi_thread")]
async fn index_and_crawl() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["web", "index", "stats"]).await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.starts_with("local index: 0 pages, 0 hosts"),
        "{run:?}"
    );
    let out = p.home.path().join("export.jsonl");
    let run = hae(
        &p,
        &json!({}),
        &["web", "index", "export", out.to_str().unwrap()],
    )
    .await;
    assert!(run.success, "{run:?}");
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(
        text.contains("your own copy of pages you fetched"),
        "{text}"
    );
    let run = hae(&p, &json!({}), &["web", "index", "clear"]).await;
    assert!(run.stdout.starts_with("removed 0 pages"), "{run:?}");
    let run = hae(&p, &json!({}), &["web", "crawl", "--for", "1s"]).await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.starts_with("crawled 0 pages on 0 hosts"),
        "{run:?}"
    );
    let run = hae(&p, &json!({}), &["web", "crawl", "--for", "5h"]).await;
    assert!(!run.success, "{run:?}");
    let off = json!({"web": {"index": {"record": false}}});
    let run = hae(&p, &off, &["web", "index", "stats"]).await;
    assert!(run.stdout.starts_with("local index: off"), "{run:?}");
}
