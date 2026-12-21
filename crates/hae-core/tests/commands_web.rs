//! WE12: `/web` (docs/design/WEB-ENGINE.md §1.2) through `Op::Command`, over the fixture web
//! (`hae-fixture-web`, never a real host) and the scripted provider (never a real model).

mod common;

use std::sync::Arc;

use common::*;
use hae_core::web::WebStack;
use hae_fixture_web::FixtureWeb;
use hae_net::{Net, NetConfig};
use hae_protocol::{AgentEvent, Op};
use hae_tools::ToolRegistry;
use hae_web::WebConfig;
use serde_json::{Value, json};

struct Web {
    fixture: FixtureWeb,
    stack: Arc<WebStack>,
    _dir: tempfile::TempDir,
}

async fn web(cfg: WebConfig) -> Web {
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
    Web {
        fixture,
        stack: Arc::new(WebStack::given(net, cfg).unwrap()),
        _dir: dir,
    }
}

async fn harness(stack: Arc<WebStack>, script: Vec<Reply>) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut d = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    d.web = Some(stack);
    Harness::from_deps(d, provider, dir).await
}

/// `/<name> <args>`: `(text, is_error, data)`; fails on any permission ask before the reply.
async fn command(h: &mut Harness, name: &str, args: &str) -> (String, bool, Value) {
    h.send(Op::Command {
        name: name.into(),
        args: args.into(),
    })
    .await;
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::CommandReply {
                name: shown,
                text,
                is_error,
                data,
                ..
            } => {
                assert_eq!(shown, "web");
                return (text, is_error, data);
            }
            AgentEvent::PermissionRequested { request } => {
                panic!("a user command asked: {request:?}")
            }
            _ => {}
        }
    }
}

fn tool_names(h: &Harness, i: usize) -> Vec<String> {
    h.provider.requests()[i]
        .tools
        .iter()
        .map(|t| t.name.clone())
        .collect()
}

/// `/web`: on, the source counts, an empty request log, the bot page.
#[tokio::test]
async fn status() {
    let w = web(WebConfig::default()).await;
    let mut h = harness(w.stack.clone(), Vec::new()).await;
    let (text, error, data) = command(&mut h, "web", "").await;
    assert!(!error, "{text}");
    assert!(
        text.starts_with("web: on for this session (config web.enabled: true)"),
        "{text}"
    );
    assert!(text.contains(" usable, "), "{text}");
    assert!(text.contains("index: off"), "{text}");
    assert!(
        text.contains("requests: 0 this session, 0 this process"),
        "{text}"
    );
    assert!(
        text.contains(&format!("bot page: {}", hae_net::identity::BOT_URL)),
        "{text}"
    );
    assert_eq!(data["enabled"], true);
    assert!(data["sources"]["usable"].as_u64().unwrap() > 20, "{data}");
    assert_eq!(data["bot_url"], hae_net::identity::BOT_URL);
    let (text, error, _) = command(&mut h, "web", "nonsense").await;
    assert!(error && text.starts_with("usage: /web"), "{text}");
}

/// S15: `/web off` drops both tools from the next request and `/web search|fetch` refuse with "web is
/// off"; `/web on` brings them back. Nothing reaches the fixture while off.
#[tokio::test]
async fn on_off() {
    let w = web(WebConfig::default()).await;
    let mut h = harness(w.stack.clone(), vec![text("a"), text("b")]).await;
    let (text, error, data) = command(&mut h, "web", "off").await;
    assert!(
        !error && text.starts_with("web off for this session"),
        "{text}"
    );
    assert_eq!(data["enabled"], false);
    h.turn("hi").await;
    let tools = tool_names(&h, 0);
    assert!(
        !tools.iter().any(|t| t == "web_search" || t == "webfetch"),
        "{tools:?}"
    );
    // docs/research/soul-prompt.md D1: the web part follows the tools.
    assert!(!system(&h, 0).contains("## web\n"), "{}", system(&h, 0));
    for (name, args) in [
        ("web", "search async runtime"),
        ("search-web", "async runtime"),
        ("web", "fetch https://docs.fixture.test/guide/runtime/"),
    ] {
        let (text, error, _) = command(&mut h, name, args).await;
        assert!(error, "{name} {args}");
        assert_eq!(text, hae_web::engine::WEB_OFF);
    }
    assert!(w.fixture.requests().is_empty());
    assert!(command(&mut h, "web", "").await.0.starts_with("web: off"));
    command(&mut h, "web", "on").await;
    h.turn("again").await;
    let tools = tool_names(&h, 1);
    assert!(tools.contains(&"web_search".to_owned()), "{tools:?}");
    assert!(tools.contains(&"webfetch".to_owned()), "{tools:?}");
    let on = system(&h, 1);
    assert!(
        on.contains("# Haecceity's own tools\n\n## web\n- Use `web_search` for what the project's files cannot tell you"),
        "{on}"
    );
    // No map in this session: no knowledge part, and no pointer on the search tools.
    assert!(!on.contains("## knowledge"), "{on}");
    let grep = h.provider.requests()[1]
        .tools
        .iter()
        .find(|t| t.name == "grep")
        .unwrap()
        .description
        .clone();
    assert!(!grep.contains("`knowledge`"), "{grep}");
}

fn system(h: &Harness, i: usize) -> String {
    match &h.provider.requests()[i].messages[0] {
        hae_protocol::Message::System { content } => content.clone(),
        other => panic!("{other:?}"),
    }
}

/// S15: `web.enabled: false` in the config: `/web search` refuses before any request.
#[tokio::test]
async fn config_off_refuses() {
    let w = web(WebConfig {
        enabled: false,
        ..WebConfig::default()
    })
    .await;
    let mut h = harness(w.stack.clone(), Vec::new()).await;
    let (text, error, _) = command(&mut h, "web", "search tokio").await;
    assert!(error);
    assert_eq!(text, hae_web::engine::WEB_OFF);
    assert!(
        command(&mut h, "web", "")
            .await
            .0
            .starts_with("web: off for this session (config web.enabled: false)")
    );
    assert!(w.fixture.requests().is_empty());
}

/// `/web search` runs the engine with no model and no ask (§1.2), prints the framed block, and its
/// requests are in `/web log` and the session's count; `/search-web` is the same command.
#[tokio::test]
async fn search_log_and_alias() {
    let w = web(WebConfig::default()).await;
    let mut h = harness(w.stack.clone(), Vec::new()).await;
    let (text, error, data) = command(&mut h, "web", "search async runtime crate").await;
    assert!(!error, "{text}");
    assert!(text.contains(hae_web::result::HEADER), "{text}");
    assert!(data["requests"].as_u64().unwrap() > 0, "{data}");
    assert!(data["result"]["results"].is_array(), "{data}");
    assert!(h.provider.requests().is_empty(), "no model call");
    assert!(!w.fixture.requests().is_empty());

    let (log, error, data) = command(&mut h, "web", "log").await;
    assert!(!error, "{log}");
    assert!(log.starts_with("last "), "{log}");
    let entries = data["entries"].as_array().unwrap();
    assert!(!entries.is_empty());
    // a `robots.txt` request belongs to the host, not to a session (the fetcher's robots cache)
    let mine = Value::String(h.session_id.clone());
    assert!(
        entries
            .iter()
            .all(|e| e["session"] == mine || (e["session"].is_null() && e["path"] == "/robots.txt")),
        "{data}"
    );
    let n = entries.iter().filter(|e| e["session"] == mine).count();
    assert!(n > 0);
    let (status, _, data) = command(&mut h, "web", "").await;
    assert_eq!(data["requests"]["session"], n, "{status}");
    let (log, _, data) = command(&mut h, "web", "log 1").await;
    assert_eq!(data["entries"].as_array().unwrap().len(), 1, "{log}");
    assert!(command(&mut h, "web", "log zero").await.1);

    let (text, error, _) = command(&mut h, "search-web", "async runtime crate").await;
    assert!(!error && text.contains(hae_web::result::HEADER), "{text}");
    // S19: a planted key is refused before any request
    let before = w.fixture.requests().len();
    let (text, error, _) = command(
        &mut h,
        "web",
        "search nvapi-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcd",
    )
    .await;
    assert!(error, "{text}");
    assert_eq!(w.fixture.requests().len(), before);
    assert!(command(&mut h, "web", "search").await.1);
}

/// `/web fetch <url> [query]`: one page under `webfetch`'s rules, no ask; the URL is then seen (S13),
/// so the model's `webfetch` of it does not get the unseen-URL marker.
#[tokio::test]
async fn fetch_marks_seen() {
    let w = web(WebConfig::default()).await;
    let mut h = harness(w.stack.clone(), Vec::new()).await;
    let url = "https://docs.fixture.test/guide/runtime/?v=2";
    let parsed = hae_web::Url::parse(url).unwrap();
    assert!(w.stack.web.needs_unseen_ask(&h.session_id, &parsed));
    let (text, error, data) = command(&mut h, "web", &format!("fetch {url} runtime")).await;
    assert!(!error, "{text}");
    assert!(text.contains("<web_page"), "{text}");
    assert!(data["chars"].as_u64().unwrap() > 0, "{data}");
    assert!(!w.stack.web.needs_unseen_ask(&h.session_id, &parsed));
    // the fetcher's own refusals come back as the §1.1 line
    let (text, error, _) = command(&mut h, "web", "fetch ftp://docs.fixture.test/").await;
    assert!(error);
    assert_eq!(text, "URL must start with http:// or https://");
}

/// `/web sources`: every registry source with its basis and state.
#[tokio::test]
async fn sources() {
    let w = web(WebConfig::default()).await;
    let mut h = harness(w.stack.clone(), Vec::new()).await;
    let (text, error, data) = command(&mut h, "web", "sources").await;
    assert!(!error, "{text}");
    assert!(text.starts_with("source  categories  enabled  basis  state"));
    let rows = data["sources"].as_array().unwrap();
    let crates = rows.iter().find(|r| r["id"] == "crates").expect("crates");
    assert_eq!(crates["basis"], "robots");
    assert_eq!(crates["state"], "ok");
    let wiki = rows.iter().find(|r| r["id"] == "wikipedia").expect("wiki");
    assert_eq!(wiki["basis"], "api_docs");
    assert_eq!(rows.len(), w.stack.web.registry().sources().count());
}

/// `/web index` and `/web index clear` over a real local index (`web::build`: no request is made), and
/// `/web crawl` with nothing to crawl; without an index both refuse.
#[tokio::test]
async fn index_and_crawl() {
    let w = web(WebConfig::default()).await;
    let mut h = harness(w.stack.clone(), Vec::new()).await;
    let (text, _, _) = command(&mut h, "web", "index").await;
    assert!(text.starts_with("local index: off"), "{text}");
    assert!(command(&mut h, "web", "index clear").await.1);
    assert!(command(&mut h, "web", "crawl 1").await.1);

    let data = tempfile::tempdir().unwrap();
    let loaded = hae_config::LoadedConfig::default();
    let stack = Arc::new(hae_core::web::build(&loaded, data.path(), None, None).unwrap());
    let mut h = harness(stack, Vec::new()).await;
    let (text, error, data) = command(&mut h, "web", "index").await;
    assert!(!error, "{text}");
    assert!(text.starts_with("local index: 0 pages, 0 hosts"), "{text}");
    assert_eq!(data["index"]["pages"], 0);
    let (text, error, data) = command(&mut h, "web", "index clear").await;
    assert!(!error, "{text}");
    assert!(text.starts_with("removed 0 pages"), "{text}");
    assert_eq!(data["removed"], 0);
    for bad in ["crawl", "crawl 0", "crawl 121", "crawl soon"] {
        let (text, error, _) = command(&mut h, "web", bad).await;
        assert!(
            error && text.starts_with("usage: /web crawl"),
            "{bad}: {text}"
        );
    }
    let (text, error, data) = command(&mut h, "web", "crawl 1").await;
    assert!(!error, "{text}");
    assert!(text.starts_with("crawled 0 pages on 0 hosts"), "{text}");
    assert_eq!(data["pages"], 0);
}
