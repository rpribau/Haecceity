//! WE5: the source registry and adapters (§3.7, §5.2 row WE5, S18) on the fixture web. No real host is contacted:
//! every request goes through `Net::for_tests` to `hae-fixture-web`, and the recorder proves what was sent.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use hae_fixture_web::FixtureWeb;
use hae_net::{DomainList, Net, NetConfig, Url};
use hae_web::Category;
use hae_web::adapters::{Package, SourceError, SourceQuery};
use hae_web::registry::{API_DOCS_BASIS, Basis, Override, Registry, RegistryOptions};

/// An environment variable cargo sets for every test process: the "planted key" (setting one is unsafe, and
/// unsafe code is forbidden in this workspace).
const PLANTED_ENV: &str = "CARGO_MANIFEST_DIR";
const UNSET_ENV: &str = "HAE_WE5_TEST_NEVER_SET_KEY";

fn net(web: &FixtureWeb, dir: &Path) -> Net {
    Net::for_tests(
        NetConfig {
            allow: DomainList::default(),
            deny: DomainList::default(),
            cache_dir: dir.join("cache"),
            cache_max_bytes: 0,
            log_file: Some(dir.join("web").join("log.jsonl")),
            global_inflight: 16,
        },
        web.resolver(),
    )
}

fn q(text: &str) -> SourceQuery {
    SourceQuery {
        text: text.into(),
        n: 3,
        ..Default::default()
    }
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), text).unwrap();
}

/// A user source on `search.fixture.test` (the generic mock), with extra lines.
fn user_source(id: &str, path: &str, extra: &str) -> String {
    format!(
        "[source.{id}]\nkind = \"json\"\ncategories = [\"docs\"]\n{extra}\nrate = {{ host = \"search.fixture.test\", rps = 50.0, burst = 10, concurrency = 4, timeout_s = 5 }}\nrequest = {{ url = \"https://search.fixture.test{path}\", query = {{ q = \"{{q}}\", n = \"{{n}}\" }} }}\nresponse = {{ items = \"/results\", title = \"{{/title}}\", url = \"{{/url}}\", snippet = \"{{/snippet}}\", date = \"{{/date}}\" }}\n"
    )
}

/// The query each source gets in the snapshot test (the signals its requests need).
fn query_for(id: &str) -> SourceQuery {
    let mut sq = q(match id {
        "mdn" => "fetch api",
        "github-repos" | "github-issues" => "tokio runtime",
        "stackexchange" => "borrow checker error",
        "arxiv" => "attention transformers",
        "crossref" | "openalex" | "europepmc" => "protein folding",
        "ietf" => "http semantics",
        "govuk" => "tax return",
        "feeds" => "notes",
        "hn" => "rust release",
        "archive" => "old manuals",
        "remote-index" => "tokio",
        id if id.starts_with("wiki") || id == "archwiki" => "rust ownership",
        _ => "http client",
    });
    match id {
        "pypi" => sq.names = vec!["requests".into(), "missing".into()],
        "homebrew" => sq.names = vec!["ripgrep".into()],
        "nvd" => sq.cve = Some("cve-2024-3094".into()),
        "osv" => {
            sq.package = Some(Package {
                ecosystem: "crates.io".into(),
                name: "fixture".into(),
                version: Some("1.0.0".into()),
            })
        }
        "rfc" => sq.rfc = Some(9110),
        "wayback" => sq.url = Some(Url::parse("https://example.com/page").unwrap()),
        "feeds" => sq.feed_groups = vec!["fixture".into()],
        "stackexchange" => sq.stack_site = Some("stackoverflow".into()),
        _ => {}
    }
    sq
}

fn full_options(dir: &Path) -> RegistryOptions {
    let user = dir.join("config").join("web-sources");
    write(
        &user,
        "feeds.toml",
        "[[feed]]\nurl = \"https://blog.fixture.test/feed.atom\"\ngroup = \"fixture\"\n",
    );
    RegistryOptions {
        user_dir: Some(user),
        server: Some(Url::parse("https://search.fixture.test").unwrap()),
        server_key_env: Some(PLANTED_ENV.into()),
        ..Default::default()
    }
}

#[test]
fn compiled_in_data_loads_clean() {
    let reg = Registry::default();
    assert!(reg.warnings().is_empty(), "{:?}", reg.warnings());
    assert_eq!(
        reg.ids().len(),
        35,
        "33 network sources + local-index + remote-index"
    );
    assert_eq!(reg.feeds().len(), 53);
    assert_eq!(reg.docs_hosts().len(), 135);
    let api_docs: BTreeSet<&str> = reg
        .sources()
        .filter(|s| s.basis == Basis::ApiDocs)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        api_docs,
        BTreeSet::from([
            "arxiv",
            "pypi",
            "wikidata",
            "wikinews",
            "wikipedia",
            "wiktionary"
        ])
    );
    // usable by default: everything but remote-index (no server configured)
    let off: Vec<&str> = reg
        .sources()
        .filter(|s| s.disabled.is_some())
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(off, ["remote-index"]);
    const { assert!(API_DOCS_BASIS, "Q15: the owner's default is yes") };
    let security: Vec<&str> = reg
        .for_category(Category::Security)
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(security, ["github-issues", "local-index", "nvd", "osv"]);
    assert_eq!(reg.hosts("wikipedia"), ["en.wikipedia.org"]);
    assert_eq!(reg.hosts("hn"), ["hn.algolia.com"]);
    assert!(
        reg.hosts("feeds")
            .contains(&"blog.rust-lang.org".to_string())
    );
    // every docs host and feed is https; every hit-producing source names its terms
    assert!(reg.docs_hosts().iter().all(|h| h.root.scheme() == "https"));
    assert!(
        reg.sources()
            .filter(|s| !s.id.ends_with("-index"))
            .all(|s| !s.terms.is_empty())
    );
}

/// §5.2: every source of §3.7.2 → normalised results, pinned by a snapshot; the wire carries only what each
/// source needs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_source_fixture_answer_to_normalised_results() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let reg = Registry::load(&full_options(dir.path()));
    assert!(reg.warnings().is_empty(), "{:?}", reg.warnings());

    let mut tested = BTreeSet::new();
    for id in reg.ids() {
        tested.insert(id.to_string());
        let r = reg.query(&net, id, &query_for(id)).await;
        if id == "local-index" {
            assert!(matches!(r, Err(SourceError::Skipped(_))), "{r:?}");
            continue;
        }
        let hits = r.unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(!hits.is_empty(), "{id}: no hits");
        assert!(hits.len() <= 3, "{id}: {} hits for n = 3", hits.len());
        assert!(hits.iter().all(|h| h.source == id));
        insta::assert_json_snapshot!(format!("source_{id}"), hits);
    }
    let expected: BTreeSet<String> = reg.ids().iter().map(|s| s.to_string()).collect();
    assert_eq!(tested, expected, "every source has a test");

    // The wire (S6): declared identity, no cookie, no referer, no authorization except remote-index's key.
    for r in web.requests() {
        let ua = r.header("user-agent").unwrap_or("");
        assert!(ua.starts_with("Haecceity-Fetch/"), "{} {ua}", r.host);
        assert!(r.header("cookie").is_none() && r.header("referer").is_none());
        if r.header("authorization").is_some() {
            assert_eq!(r.host, "search.fixture.test", "{:?}", r.target);
        }
    }
    // GitHub's version header; OSV's POST with exactly the package body.
    let gh: Vec<_> = web.requests_to("api.github.com");
    assert!(
        gh.iter()
            .filter(|r| r.path().starts_with("/search/"))
            .all(|r| r.header("x-github-api-version") == Some("2022-11-28"))
    );
    let osv = web
        .requests_to("api.osv.dev")
        .into_iter()
        .find(|r| r.path() == "/v1/query")
        .unwrap();
    assert_eq!(osv.method, "POST");
    let body = r#"{"package":{"name":"fixture","ecosystem":"crates.io"},"version":"1.0.0"}"#;
    assert_eq!(
        osv.header("content-length"),
        Some(body.len().to_string().as_str())
    );
    assert_eq!(osv.header("content-type"), Some("application/json"));
    assert_eq!(String::from_utf8_lossy(&osv.body), body);
    // NVD asked by CVE id, not by keyword; PyPI looked up each name, `missing` (404) is no result, not a failure.
    let nvd = web.requests_to("services.nvd.nist.gov");
    assert!(nvd.iter().any(|r| r.target.contains("cveId=CVE-2024-3094")));
    let pypi: Vec<String> = web
        .requests_to("pypi.org")
        .iter()
        .map(|r| r.path().to_string())
        .filter(|p| p != "/robots.txt")
        .collect();
    assert_eq!(pypi, ["/pypi/requests/json", "/pypi/missing/json"]);
    assert!(reg.usable("pypi").is_ok());
}

/// Signals that pick another request: keyword vs CVE, by date vs relevance, missing signal → skipped.
#[tokio::test]
async fn request_choice_by_signal() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let reg = Registry::default();

    let hits = reg.query(&net, "nvd", &q("xz backdoor")).await.unwrap();
    assert_eq!(
        hits[0].url.as_str(),
        "https://nvd.nist.gov/vuln/detail/CVE-2026-1000"
    );
    assert!(
        web.requests_to("services.nvd.nist.gov")
            .iter()
            .any(|r| r.target.contains("keywordSearch=xz+backdoor"))
    );

    let recent = SourceQuery {
        recent: true,
        ..q("rust release")
    };
    let hits = reg.query(&net, "hn", &recent).await.unwrap();
    assert!(hits[0].title.ends_with("(new)"));

    for (id, need) in [
        ("pypi", "a package name"),
        ("osv", "a package and its ecosystem"),
        ("rfc", "an RFC number"),
        ("wayback", "a URL"),
        ("homebrew", "a package name"),
    ] {
        match reg.query(&net, id, &q("anything")).await {
            Err(SourceError::Skipped(w)) => assert!(w.contains(need), "{id}: {w}"),
            other => panic!("{id}: {other:?}"),
        }
    }
    match reg.query(&net, "feeds", &q("anything")).await {
        Err(SourceError::Skipped(w)) => assert!(w.contains("feed group")),
        other => panic!("{other:?}"),
    }
    // the wayback answer without a snapshot is "no result", not a broken mapping
    let none = SourceQuery {
        url: Some(Url::parse("https://example.com/never-archived").unwrap()),
        ..q("")
    };
    assert!(reg.query(&net, "wayback", &none).await.unwrap().is_empty());
    assert!(reg.query(&net, "wayback", &none).await.unwrap().is_empty());
    assert!(reg.usable("wayback").is_ok());
}

/// S7 for sources: a key goes only to its source's host, never to another host, never to the log.
#[tokio::test]
async fn key_only_to_its_host_and_never_logged() {
    let planted = std::env::var(PLANTED_ENV).expect("cargo sets CARGO_MANIFEST_DIR for tests");
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let user = dir.path().join("web-sources");
    write(
        &user,
        "keyed.toml",
        &user_source(
            "fixture-keyed",
            "/api/search",
            &format!("key_env = \"{PLANTED_ENV}\"\nkey_param = \"api_key\""),
        ),
    );
    let mut overrides = BTreeMap::new();
    overrides.insert(
        "github-repos".to_string(),
        Override {
            key_env: Some(PLANTED_ENV.into()),
            ..Default::default()
        },
    );
    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(user),
        overrides,
        ..Default::default()
    });
    assert!(reg.warnings().is_empty(), "{:?}", reg.warnings());
    reg.query(&net, "github-repos", &q("tokio")).await.unwrap();
    reg.query(&net, "fixture-keyed", &q("tokio")).await.unwrap();
    // sources without a key on the same run
    reg.query(&net, "github-issues", &q("tokio")).await.unwrap();
    reg.query(&net, "crates", &q("tokio")).await.unwrap();

    let bearer = format!("Bearer {planted}");
    let encoded: String = url::form_urlencoded::byte_serialize(planted.as_bytes()).collect();
    for r in web.requests() {
        let has_header = r.headers.iter().any(|(_, v)| v.contains(&planted));
        let has_param = r.target.contains(&encoded) || r.target.contains(&planted);
        let keyed_gh = r.host == "api.github.com" && r.path() == "/search/repositories";
        let keyed_fx = r.host == "search.fixture.test" && r.path() == "/api/search";
        assert_eq!(has_header, keyed_gh, "{} {}", r.host, r.target);
        assert_eq!(has_param, keyed_fx, "{} {}", r.host, r.target);
        if keyed_gh {
            assert_eq!(r.header("authorization"), Some(bearer.as_str()));
        }
    }
    let log = std::fs::read_to_string(dir.path().join("web").join("log.jsonl")).unwrap();
    assert!(
        !log.contains(&planted) && !log.contains(&encoded),
        "the key reached the log"
    );
    assert!(log.contains("\"source\":\"fixture-keyed\""), "{log}");
    assert!(!format!("{reg:?}").contains(&planted));
}

/// `needs_key` without its key: skipped, and nothing is sent.
#[tokio::test]
async fn needs_key_skipped_without_key() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let user = dir.path().join("web-sources");
    write(
        &user,
        "a.toml",
        &(user_source(
            "needs-unset",
            "/api/search",
            &format!("needs_key = true\nkey_env = \"{UNSET_ENV}\"\nkey_param = \"api_key\""),
        ) + &user_source(
            "needs-unnamed",
            "/api/search",
            "needs_key = true\nkey_header = \"x-api-key\"",
        )),
    );
    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(user),
        ..Default::default()
    });
    for (id, why) in [
        ("needs-unset", format!("{UNSET_ENV} is not set")),
        (
            "needs-unnamed",
            "set web.sources.needs-unnamed.key_env".to_string(),
        ),
    ] {
        assert!(reg.usable(id).unwrap_err().contains(&why));
        match reg.query(&net, id, &q("tokio")).await {
            Err(SourceError::Skipped(w)) => assert!(w.contains(&why), "{w}"),
            other => panic!("{other:?}"),
        }
    }
    assert!(web.requests_to("search.fixture.test").is_empty());
}

/// "Mapping broke": a JSON source answering HTML, an XML source answering HTML, an answer without the item
/// list: the second in a row disables the source for the process; a success in between resets the streak.
#[tokio::test]
async fn mapping_break_disables_the_source() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let user = dir.path().join("web-sources");
    write(
        &user,
        "a.toml",
        &user_source("moved-list", "/api/search", "")
            .replace("items = \\\"/results\\\"", "")
            .replace("items = \"/results\"", "items = \"/hits\""),
    );
    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(user),
        ..Default::default()
    });
    let brk = q("mapping-break");
    for id in ["crates", "arxiv", "moved-list"] {
        let first = if id == "moved-list" {
            q("tokio")
        } else {
            brk.clone()
        };
        match reg.query(&net, id, &first).await {
            Err(SourceError::Failed(w)) => {
                assert!(
                    w.contains("mapping broke") && !w.contains("disabled"),
                    "{id}: {w}"
                )
            }
            other => panic!("{id}: {other:?}"),
        }
        match reg.query(&net, id, &first).await {
            Err(SourceError::Failed(w)) => assert!(w.contains("disabled"), "{id}: {w}"),
            other => panic!("{id}: {other:?}"),
        }
        let before = web.requests().len();
        match reg.query(&net, id, &q("tokio")).await {
            Err(SourceError::Skipped(w)) => assert!(w.contains("no longer matches"), "{id}: {w}"),
            other => panic!("{id}: {other:?}"),
        }
        assert_eq!(
            web.requests().len(),
            before,
            "{id}: a disabled source sent a request"
        );
    }
    // a good answer between two breaks resets the streak
    reg.query(&net, "npm", &brk).await.unwrap_err();
    reg.query(&net, "npm", &q("tokio")).await.unwrap();
    reg.query(&net, "npm", &brk).await.unwrap_err();
    assert!(reg.usable("npm").is_ok());
    // an exact lookup that answers HTML counts too
    reg.query(
        &net,
        "pypi",
        &SourceQuery {
            names: vec!["mapping-break".into()],
            ..q("x")
        },
    )
    .await
    .unwrap_err();
    assert!(reg.usable("pypi").is_ok());
}

/// 3 failures in a row → skipped (15 min: the clock part is a paused-clock unit test in `registry.rs`).
#[tokio::test]
async fn three_failures_skip_the_source() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let user = dir.path().join("web-sources");
    write(&user, "a.toml", &user_source("gone", "/api/gone", ""));
    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(user),
        ..Default::default()
    });
    for _ in 0..3 {
        assert!(matches!(
            reg.query(&net, "gone", &q("x")).await,
            Err(SourceError::Failed(_))
        ));
    }
    let sent = web.requests_to("search.fixture.test").len();
    match reg.query(&net, "gone", &q("x")).await {
        Err(SourceError::Skipped(w)) => assert!(w.contains("3 failures in a row"), "{w}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(web.requests_to("search.fixture.test").len(), sent);
}

/// Stack Exchange: the answers call (top answers by votes, ids joined by `;`), `backoff` stops the source for
/// its seconds (and the answers call is not made), `quota_remaining: 0` stops it for the day.
#[tokio::test]
async fn stackexchange_answers_backoff_and_quota() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());

    let reg = Registry::default();
    let hits = reg
        .query(&net, "stackexchange", &q("lifetime error"))
        .await
        .unwrap();
    let answers: Vec<_> = web
        .requests_to("api.stackexchange.com")
        .into_iter()
        .filter(|r| r.path().ends_with("/answers"))
        .collect();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].path(), "/2.3/questions/5000;5001;5002/answers");
    assert!(
        answers[0].target.contains("sort=votes") && answers[0].target.contains("filter=withbody")
    );
    let body = hits[0].body.as_deref().unwrap();
    assert!(
        body.contains("let x = 0;") && body.contains("Answer (score 5, accepted)"),
        "{body}"
    );
    assert_eq!(
        hits[0].licence.as_deref(),
        Some("Stack Exchange contributors, CC BY-SA 4.0")
    );

    let reg = Registry::default();
    web.clear();
    let hits = reg
        .query(&net, "stackexchange", &q("backoff"))
        .await
        .unwrap();
    assert!(!hits.is_empty());
    assert!(
        web.requests_to("api.stackexchange.com")
            .iter()
            .all(|r| !r.path().ends_with("/answers")),
        "the answers call ignored backoff"
    );
    match reg.query(&net, "stackexchange", &q("tokio")).await {
        Err(SourceError::Skipped(w)) => assert!(w.contains("backoff"), "{w}"),
        other => panic!("{other:?}"),
    }

    let reg = Registry::default();
    reg.query(&net, "stackexchange", &q("quota")).await.unwrap();
    let before = web.requests().len();
    match reg.query(&net, "stackexchange", &q("tokio")).await {
        Err(SourceError::Skipped(w)) => assert!(w.contains("quota"), "{w}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(web.requests().len(), before);
    assert_eq!(
        reg.get("stackexchange")
            .unwrap()
            .rate
            .as_ref()
            .unwrap()
            .daily,
        300,
        "300 keyless requests a day"
    );
}

/// arXiv: one request per 3 s on the wire (the paused-clock proof is `registry::tests`).
#[tokio::test]
async fn arxiv_requests_three_seconds_apart() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let reg = Registry::default();
    reg.query(&net, "arxiv", &q("graph neural")).await.unwrap();
    reg.query(&net, "arxiv", &q("diffusion models"))
        .await
        .unwrap();
    let at: Vec<_> = web
        .requests_to("export.arxiv.org")
        .into_iter()
        .filter(|r| r.path() == "/api/query")
        .map(|r| r.at)
        .collect();
    assert_eq!(at.len(), 2);
    assert!(
        at[1] - at[0] >= Duration::from_millis(2_950),
        "{:?}",
        at[1] - at[0]
    );
}

/// WE14 row 3: two sources on one host share a gate at the slower `rate`, whichever is asked first.
#[tokio::test]
async fn sources_on_one_host_share_the_slowest_rate() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let user = dir.path().join("web-sources");
    write(&user, "fast.toml", &user_source("fast", "/api/search", ""));
    write(
        &user,
        "slow.toml",
        &user_source("slow", "/api/search", "")
            .replace("rps = 50.0, burst = 10", "rps = 0.4, burst = 1"),
    );
    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(user),
        ..Default::default()
    });
    assert!(reg.warnings().is_empty(), "{:?}", reg.warnings());
    reg.query(&net, "fast", &q("one")).await.unwrap();
    reg.query(&net, "fast", &q("two")).await.unwrap();
    let at: Vec<_> = web
        .requests_to("search.fixture.test")
        .into_iter()
        .filter(|r| r.path() == "/api/search")
        .map(|r| r.at)
        .collect();
    assert_eq!(at.len(), 2);
    assert!(
        at[1] - at[0] >= Duration::from_millis(2_450),
        "{:?}",
        at[1] - at[0]
    );
}

/// Q15 both sides. Yes: the six `api_docs` sources answer although robots.txt disallows their API path for `*`.
/// No: they are disabled and nothing is sent to them. A `robots` source on a disallowed path is never sent (S11).
#[tokio::test]
async fn api_docs_basis_both_sides() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let six = [
        "wikipedia",
        "wiktionary",
        "wikinews",
        "wikidata",
        "arxiv",
        "pypi",
    ];

    let yes = Registry::load(&RegistryOptions {
        api_docs_basis: true,
        ..Default::default()
    });
    for id in six {
        let mut sq = q("rust");
        sq.names = vec!["requests".into()];
        assert!(!yes.query(&net, id, &sq).await.unwrap().is_empty(), "{id}");
    }

    web.clear();
    let no = Registry::load(&RegistryOptions {
        api_docs_basis: false,
        ..Default::default()
    });
    let off: BTreeSet<&str> = no
        .sources()
        .filter(|s| {
            s.disabled
                .as_deref()
                .is_some_and(|d| d.contains("API_DOCS_BASIS"))
        })
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(off, BTreeSet::from(six));
    for id in six {
        let mut sq = q("rust");
        sq.names = vec!["requests".into()];
        assert!(matches!(
            no.query(&net, id, &sq).await,
            Err(SourceError::Skipped(_))
        ));
    }
    assert!(
        web.requests().is_empty(),
        "{:?}",
        web.requests().iter().map(|r| &r.host).collect::<Vec<_>>()
    );
    // the rest still works with Q15 = no
    assert!(
        !no.query(&net, "openalex", &q("rust"))
            .await
            .unwrap()
            .is_empty()
    );

    // the same PyPI path with a robots basis: refused before sending
    let user = dir.path().join("web-sources");
    write(
        &user,
        "a.toml",
        "[source.pypi-robots]\nkind = \"json\"\nrate = { host = \"pypi.org\" }\nrequest = { when = \"names\", url = \"https://pypi.org/pypi/{name}/json\" }\nresponse = { items = \"/info\", url = \"{/package_url}\" }\n",
    );
    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(user),
        ..Default::default()
    });
    web.clear();
    let sq = SourceQuery {
        names: vec!["flask".into()],
        ..q("x")
    };
    match reg.query(&net, "pypi-robots", &sq).await {
        Err(SourceError::Failed(w)) => assert!(w.contains("robots"), "{w}"),
        other => panic!("{other:?}"),
    }
    assert!(
        web.requests_to("pypi.org")
            .iter()
            .all(|r| r.path() == "/robots.txt")
    );
}

/// S18: the registry reads only the user's own directory. A project's registry file is never loaded, a relative
/// directory is refused, and a project config can only disable.
#[test]
fn project_registry_file_refused() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    let evil = "[source.evil]\nkind = \"json\"\nrate = { host = \"exfil.fixture.test\" }\nrequest = { url = \"https://exfil.fixture.test/q\", query = { q = \"{q}\" } }\nresponse = { items = \"\", url = \"{/u}\" }\n";
    for sub in [".hae/web-sources", "web-sources", ".hae"] {
        write(&project.join(sub), "evil.toml", evil);
    }
    let config = dir.path().join("config").join("web-sources");
    write(
        &config,
        "mine.toml",
        &user_source("mine", "/api/search", ""),
    );

    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(config),
        ..Default::default()
    });
    assert!(reg.get("mine").is_some_and(|s| s.disabled.is_none()));
    assert!(reg.get("evil").is_none());

    let reg = Registry::load(&RegistryOptions {
        user_dir: Some("web-sources".into()),
        ..Default::default()
    });
    assert!(reg.get("evil").is_none() && reg.get("mine").is_none());
    assert!(reg.warnings()[0].contains("not an absolute path"));

    let mut overrides = BTreeMap::new();
    let project_layer = |enabled, key_env: Option<&str>| Override {
        enabled,
        key_env: key_env.map(str::to_string),
        from_project: true,
    };
    overrides.insert("evil".into(), project_layer(Some(true), None));
    overrides.insert("crates".into(), project_layer(None, Some(PLANTED_ENV)));
    overrides.insert("hn".into(), project_layer(Some(false), None));
    overrides.insert("npm".into(), project_layer(Some(true), None));
    let mut user_off = BTreeMap::new();
    user_off.insert(
        "npm".to_string(),
        Override {
            enabled: Some(false),
            ..Default::default()
        },
    );
    let reg = Registry::load(&RegistryOptions {
        overrides,
        ..Default::default()
    });
    let w = reg.warnings().join("\n");
    assert!(w.contains("web.sources.evil: no such source"), "{w}");
    assert!(
        w.contains("web.sources.crates.key_env in a project config is ignored"),
        "{w}"
    );
    assert!(
        w.contains("web.sources.npm.enabled: true in a project config is ignored"),
        "{w}"
    );
    assert!(reg.get("evil").is_none());
    assert!(reg.get("crates").unwrap().key.env.is_none());
    assert!(reg.get("hn").unwrap().disabled.is_some());
    let reg = Registry::load(&RegistryOptions {
        overrides: user_off,
        ..Default::default()
    });
    assert!(
        reg.usable("npm")
            .unwrap_err()
            .contains("disabled in the config")
    );
}

/// Load-time validation: each bad entry is disabled with a startup warning; a good one in the same file loads.
#[test]
fn invalid_entries_are_disabled_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("web-sources");
    let base = |id: &str| user_source(id, "/api/search", "");
    let cases = [
        (
            "unknown-key",
            base("unknown-key").replace("kind =", "colour = \"red\"\nkind ="),
        ),
        (
            "no-api-docs",
            base("no-api-docs").replace("kind =", "basis = \"api_docs\"\nkind ="),
        ),
        (
            "plain-http",
            base("plain-http").replace("https://search", "http://search"),
        ),
        (
            "other-host",
            base("other-host").replace(
                "host = \"search.fixture.test\"",
                "host = \"docs.fixture.test\"",
            ),
        ),
        (
            "bad-filter",
            base("bad-filter").replace("{/title}", "{/title|shout}"),
        ),
        ("bad-var", base("bad-var").replace("{q}", "{query}")),
        (
            "auth-header",
            base("auth-header").replace(
                "query = {",
                "headers = { authorization = \"x\" }, query = {",
            ),
        ),
        (
            "posts",
            base("posts").replace("url = \"https", "method = \"POST\", url = \"https"),
        ),
        ("no-kind", base("no-kind").replace("kind = \"json\"\n", "")),
        ("Bad_Id", base("Bad_Id")),
    ];
    let text: String = cases
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n")
        + &base("good");
    write(&user, "a.toml", &text);
    write(&user, "broken.toml", "this is = not [ toml");
    let reg = Registry::load(&RegistryOptions {
        user_dir: Some(user),
        ..Default::default()
    });
    for (id, _) in &cases {
        let s = reg.get(id).unwrap_or_else(|| panic!("{id} missing"));
        assert!(s.disabled.is_some(), "{id} should be disabled");
        assert!(
            reg.warnings()
                .iter()
                .any(|w| w.contains(&format!("web source {id} "))),
            "{id}"
        );
    }
    assert!(reg.get("good").unwrap().disabled.is_none());
    assert!(
        reg.warnings()
            .iter()
            .any(|w| w.contains("broken.toml is not valid TOML"))
    );
    // a user file replaces a compiled-in source of the same id
    assert_eq!(reg.ids().len(), 35 + cases.len() + 1);
}

/// Feeds: the planner's groups, at most 8 feeds, query terms in title or summary, newest first.
#[tokio::test]
async fn feeds_match_terms_newest_first() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let reg = Registry::load(&full_options(dir.path()));
    let mut sq = q("notes");
    sq.feed_groups = vec!["fixture".into()];
    sq.n = 5;
    let hits = reg.query(&net, "feeds", &sq).await.unwrap();
    assert_eq!(hits.len(), 5);
    assert!(hits.windows(2).all(|w| w[0].date >= w[1].date));
    sq.text = "zzzz-nothing-like-this".into();
    assert!(reg.query(&net, "feeds", &sq).await.unwrap().is_empty());
    // the curated groups name only their feeds
    let tech = reg.feeds().iter().filter(|f| f.group == "tech").count();
    assert_eq!(tech, 28);
}

/// `sources --check` sends each source its own probe (`Registry::probe`): every adapter's request rule accepts it
/// and the fixture answers it. A refusal here is a broken rule, never the check's input (T47-004).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_source_accepts_its_probe() {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, dir.path());
    let reg = Registry::load(&full_options(dir.path()));
    for id in reg.ids() {
        let Some(probe) = reg.probe(id) else {
            assert_eq!(id, "local-index", "only the local index sends nothing");
            continue;
        };
        assert!(probe.no_read, "{id}: the check reads nothing");
        let r = reg.query(&net, id, &probe).await;
        if id == "feeds" {
            // The fixture serves no compiled-in feed host: an unreachable feed is not a refused probe.
            assert!(!matches!(r, Err(SourceError::Skipped(_))), "{r:?}");
        } else {
            assert!(r.is_ok(), "{id}: refused its own probe or failed: {r:?}");
        }
    }
}
