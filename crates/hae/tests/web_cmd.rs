//! WE12 (docs/design/WEB-ENGINE.md §1.3): `hae web …` from the real binary. Nothing here reaches a
//! host: the commands tested either make no request (`sources`, `log`, `index`, a crawl of an empty index)
//! or are refused before one (web off, a planted key, a non-http URL), or ask only a search server of this test on
//! 127.0.0.1.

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

/// WE14 row 32: `hae web search --json` and the server's own answer are both `/v1/search` answers, by the one schema.
/// The only source asked is a `hae-search` in this test, and `--no-read` keeps the result's page from being fetched.
#[tokio::test(flavor = "multi_thread")]
async fn search_json_and_the_server_answer_fit_the_schema() {
    use hae_index::{IndexLimits, LocalIndex};
    use hae_search::api::{self, App};
    use hae_web::{Index, Kind, Page, Url};

    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../hae-search/schema/search-v1.schema.json"
    ))
    .unwrap();
    let schema = jsonschema::validator_for(&schema).unwrap();
    let fits = |v: &serde_json::Value| {
        let wrong: Vec<String> = schema.iter_errors(v).map(|e| e.to_string()).collect();
        assert!(wrong.is_empty(), "{wrong:?}\n{v:#}");
    };

    let p = Project::new();
    let index = LocalIndex::open(&p.home.path().join("server"), IndexLimits::default()).unwrap();
    let url = Url::parse("https://docs.example.org/guide").unwrap();
    // the index keeps no page under 200 characters
    let markdown = format!(
        "# Permits\n\n{}",
        "A semaphore hands out permits, and a task waits until one is free. ".repeat(4)
    );
    index.record(&Page {
        canonical: url.clone(),
        url,
        title: "The semaphore guide".into(),
        lang: Some("en".into()),
        kind: Kind::Docs,
        published: Some("2026-12-01T00:00:00Z".parse().unwrap()),
        fetched: "2026-12-28T10:00:00.5Z".parse().unwrap(),
        headings: vec!["Permits".into()],
        markdown: markdown.clone(),
        links: Vec::new(),
        signals: Default::default(),
        source: "crawl".into(),
        simhash: hae_web::extract::simhash(&markdown),
    });
    index.flush();
    let app = std::sync::Arc::new(App {
        index: std::sync::Arc::new(index),
        crawler: None,
        keys: hae_search::keys::Keys::new(Vec::new()),
        lists: Default::default(),
        withheld: Default::default(),
        operator_contact: None,
    });
    let served = api::answer(&app, "semaphore permits", 5, None, None);
    fits(&served);
    assert!(
        served["results"][0]["passages"][0]["text"].is_string(),
        "{served:#}"
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config =
        json!({"web": {"server": {"url": format!("http://{}", listener.local_addr().unwrap())}}});
    let router = api::router(app).into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await });
    let run = hae(
        &p,
        &config,
        &[
            "web",
            "search",
            "semaphore permits",
            "--sources",
            "remote-index",
            "--no-read",
            "--json",
        ],
    )
    .await;
    assert!(run.success, "{run:?}");
    let printed: serde_json::Value = serde_json::from_str(&run.stdout).unwrap();
    fits(&printed);
    assert_eq!(
        printed["results"][0]["url"], "https://docs.example.org/guide",
        "{printed:#}"
    );
    assert!(
        printed["results"][0]["passages"][0]["text"].is_string(),
        "{printed:#}"
    );

    // the schema is closed: a field that is lost, renamed or new does not pass
    let mut bad = served;
    let title = bad["results"][0].as_object_mut().unwrap().remove("title");
    assert!(!schema.is_valid(&bad));
    bad["results"][0]["title"] = title.unwrap();
    bad["results"][0]["body"] = json!("a whole page");
    assert!(!schema.is_valid(&bad));
}
