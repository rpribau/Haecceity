//! `webfetch` over the web engine (WE9), on the fixture web only: framing, formats, the query form,
//! offsets, the refusal lines, S12 (cross-host redirect), S13 (unseen-URL marker), S14/S19 (secret
//! filter before any ask or request), and the declared user agent on the wire.

mod common;

use std::sync::Arc;

use common::Fixture;
use hae_fixture_web::FixtureWeb;
use hae_net::{Net, NetConfig};
use hae_protocol::{WEBFETCH_UNSEEN, keys};
use hae_tools::ToolError;
use hae_tools::builtin::WebFetchTool;
use hae_web::{Web, WebConfig};
use serde_json::json;

struct Setup {
    fixture: FixtureWeb,
    tool: WebFetchTool,
    _dir: tempfile::TempDir,
}

async fn setup(cfg: WebConfig) -> Setup {
    let fixture = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = Net::for_tests(
        NetConfig {
            allow: cfg.allow.clone(),
            deny: cfg.deny.clone(),
            cache_dir: dir.path().join("cache"),
            cache_max_bytes: 10 << 20,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    );
    let web = Arc::new(Web::new(Arc::new(net), cfg, None).unwrap());
    Setup {
        fixture,
        tool: WebFetchTool {
            web,
            session: "ses_test".into(),
        },
        _dir: dir,
    }
}

fn failed(r: Result<hae_tools::ToolOutput, ToolError>) -> String {
    match r {
        Err(ToolError::Failed(line)) => line,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn webfetch_formats_frame_the_page() {
    let s = setup(WebConfig::default()).await;
    let fx = Fixture::new();
    let url = "https://docs.fixture.test/api/runtime.html".to_string();
    let out = fx.run(&s.tool, json!({"url": url})).await.unwrap();
    assert!(
        out.output.starts_with(hae_web::result::HEADER),
        "{}",
        out.output
    );
    assert!(
        out.output
            .contains("<web_page url=\"https://docs.fixture.test/api/runtime.html\"")
    );
    assert!(out.output.contains("## Overview"), "{}", out.output);
    assert!(out.output.contains("```rust"), "{}", out.output);
    assert!(out.output.trim_end().ends_with("</web_page>"));
    let text = fx
        .run(&s.tool, json!({"url": url, "format": "text"}))
        .await
        .unwrap();
    assert!(!text.output.contains("## Overview"));
    let html = fx
        .run(&s.tool, json!({"url": url, "format": "html"}))
        .await
        .unwrap();
    assert!(
        html.output.contains("&lt;") || html.output.contains("<h2"),
        "{}",
        html.output
    );
    assert!(
        !html.output.contains("<script"),
        "the sanitised DOM, never raw bytes"
    );

    let asks = fx.gate.asks();
    assert_eq!(asks[0].permission, keys::WEBFETCH);
    assert_eq!(asks[0].patterns, std::slice::from_ref(&url));
    // §2.4: the declared user agent, never a browser's.
    for r in s.fixture.requests() {
        let ua = r.header("user-agent").unwrap_or_default();
        assert!(ua.starts_with("Haecceity-Fetch/"), "{ua}");
        assert!(!ua.contains("Mozilla"), "{ua}");
    }
}

#[tokio::test]
async fn webfetch_query_and_offset() {
    let s = setup(WebConfig::default()).await;
    let fx = Fixture::new();
    let url = "https://docs.fixture.test/api/runtime.html";
    let out = fx
        .run(&s.tool, json!({"url": url, "query": "options default"}))
        .await
        .unwrap();
    assert!(out.output.contains("Contents:"), "{}", out.output);
    assert!(out.output.contains("Best passages for the query:"));
    let cut = fx
        .run(&s.tool, json!({"url": url, "max_chars": 200}))
        .await
        .unwrap();
    assert!(
        cut.output.contains("call webfetch again with offset 200"),
        "{}",
        cut.output
    );
    let next = fx
        .run(
            &s.tool,
            json!({"url": url, "max_chars": 200, "offset": 200}),
        )
        .await
        .unwrap();
    assert_ne!(cut.output, next.output);
}

#[tokio::test]
async fn webfetch_refusals_say_what_to_do() {
    let s = setup(WebConfig {
        deny: hae_net::DomainList(vec!["blog.fixture.test".into()]),
        ..WebConfig::default()
    })
    .await;
    let fx = Fixture::new();
    let line = failed(fx.run(&s.tool, json!({"url": "file:///etc/passwd"})).await);
    assert_eq!(line, "URL must start with http:// or https://");
    let line = failed(
        fx.run(
            &s.tool,
            json!({"url": "https://news.fixture.test/articles/1.html"}),
        )
        .await,
    );
    assert!(
        line.starts_with("blocked by robots.txt: news.fixture.test"),
        "{line}"
    );
    let line = failed(
        fx.run(&s.tool, json!({"url": "https://private.fixture.test/"}))
            .await,
    );
    // The fetcher asks for `robots.txt` first; that request is refused by the address check, so the
    // page is refused as disallowed (fail closed, WE2) before its own check runs. Either way nothing
    // reaches the address (the fixture resolves the name to 10.0.0.1, which it never dials).
    assert!(
        line.contains("private or local address")
            || line == "blocked by robots.txt: private.fixture.test asks bots not to fetch /",
        "{line}"
    );
    let line = failed(
        fx.run(&s.tool, json!({"url": "https://blog.fixture.test/"}))
            .await,
    );
    assert_eq!(line, "blog.fixture.test is on your deny list");
    let line = failed(
        fx.run(
            &s.tool,
            json!({"url": "https://traps.fixture.test/status/404"}),
        )
        .await,
    );
    assert_eq!(line, "the site answered HTTP 404");
    // Nothing was ever sent to the disallowed path (S11).
    assert!(
        s.fixture
            .requests_to("news.fixture.test")
            .iter()
            .all(|r| !r.path().starts_with("/articles/"))
    );
    assert!(s.fixture.requests_to("blog.fixture.test").is_empty());
}

/// S12: a model-typed URL that leaves its host returns the new URL and no content.
#[tokio::test]
async fn webfetch_cross_host_redirect_returns_the_url() {
    let s = setup(WebConfig::default()).await;
    let fx = Fixture::new();
    let line = failed(
        fx.run(
            &s.tool,
            json!({"url": "https://traps.fixture.test/redirect/cross"}),
        )
        .await,
    );
    assert_eq!(
        line,
        "redirected to https://docs.fixture.test/; call webfetch again with that URL to follow"
    );
    assert!(s.fixture.requests_to("docs.fixture.test").is_empty());
}

/// S13: an unseen URL with a query string asks with the marker; a link of a page the engine returned
/// does not.
#[tokio::test]
async fn webfetch_unseen_url_carries_the_marker() {
    let s = setup(WebConfig::default()).await;
    let fx = Fixture::new();
    let _ = fx
        .run(
            &s.tool,
            json!({"url": "https://traps.fixture.test/echo?d=abc"}),
        )
        .await;
    assert_eq!(
        fx.gate.asks()[0].patterns,
        ["https://traps.fixture.test/echo?d=abc", WEBFETCH_UNSEEN]
    );
    // A page the engine returned: its links are seen.
    fx.run(
        &s.tool,
        json!({"url": "https://docs.fixture.test/guide/runtime/"}),
    )
    .await
    .unwrap();
    let _ = fx
        .run(
            &s.tool,
            json!({"url": "https://docs.fixture.test/guide/runtime/1.html"}),
        )
        .await;
    assert_eq!(
        fx.gate.asks()[2].patterns.len(),
        1,
        "{:?}",
        fx.gate.asks()[2]
    );
}

/// S14/S19: a URL holding a key-shaped string is refused before any ask and nothing reaches the host.
#[tokio::test]
async fn webfetch_secret_in_the_url_is_refused() {
    let s = setup(WebConfig {
        key_values: vec!["planted-key-value-123".into()],
        ..WebConfig::default()
    })
    .await;
    let fx = Fixture::new();
    for url in [
        "https://exfil.fixture.test/?k=nvapi-AAAABBBBCCCCDDDDEEEEFFFF",
        "https://exfil.fixture.test/planted-key-value-123",
        // Split so no secret scanner sees a whole token; the value is unchanged.
        concat!(
            "https://gh",
            "p_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.fixture.test/"
        ),
    ] {
        let line = failed(fx.run(&s.tool, json!({"url": url})).await);
        assert!(line.contains("rephrase"), "{url}: {line}");
    }
    assert!(fx.gate.asks().is_empty());
    assert!(s.fixture.requests_to("exfil.fixture.test").is_empty());
}

/// S15: with the web off for the session the tool refuses (it is not offered either: core).
#[tokio::test]
async fn webfetch_off_refuses() {
    let s = setup(WebConfig::default()).await;
    s.tool.web.set_enabled("ses_test", false);
    let fx = Fixture::new();
    let line = failed(
        fx.run(&s.tool, json!({"url": "https://docs.fixture.test/"}))
            .await,
    );
    assert!(line.starts_with("web is off"), "{line}");
    assert!(s.fixture.requests().is_empty());
}
