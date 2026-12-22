//! MC1 (`docs/design/V0.3.1.md` §4.3): the registry client and the recipe against the fixture registry, through
//! `Net::for_tests`. No real registry, no DNS: every host is the fixture's.

use std::collections::BTreeMap;

use hae_fixture_web::FixtureWeb;
use hae_fixture_web::catalog::{MCP_HOSTILE_TEXT, MCP_REGISTRY_HOST};
use hae_mcp::catalog::{self, Catalog, CatalogError, Record};
use hae_net::{DomainList, Net, NetConfig, Refusal, Url};
use serde_json::json;

const BASE: &str = "https://mcp-registry.fixture.test";

fn net(web: &FixtureWeb, dir: &tempfile::TempDir) -> Net {
    Net::for_tests(
        NetConfig {
            allow: DomainList::default(),
            deny: DomainList::default(),
            cache_dir: dir.path().join("cache"),
            cache_max_bytes: 8 << 20,
            log_file: None,
            global_inflight: 16,
        },
        web.resolver(),
    )
}

async fn setup() -> (FixtureWeb, tempfile::TempDir, Net, Catalog) {
    let web = FixtureWeb::start().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, &dir);
    (web, dir, net, Catalog::new(BASE).unwrap())
}

async fn get(name: &str) -> Result<Record, CatalogError> {
    let (_web, _dir, net, c) = setup().await;
    c.get(&net, name, "1.0.0").await
}

fn why(r: &Record) -> String {
    r.recipe.remotes[0].why_not.clone().unwrap_or_default()
}

#[tokio::test]
async fn a_plain_remote_is_addable_and_its_entry_is_the_add_shape() {
    let r = get("test.fixture/plain").await.unwrap();
    let rem = &r.recipe.remotes[0];
    assert!(rem.addable, "{:?}", rem.why_not);
    assert_eq!(rem.host, "docs.fixture.test");
    assert!(
        rem.host_in_namespace,
        "fixture.test is the namespace's domain"
    );
    assert!(!rem.proxy_host);
    assert_eq!(r.recipe.status, "active");
    assert_eq!(
        r.recipe.repository.as_deref(),
        Some("github.com/fixture/plain")
    );
    assert_eq!(r.hash.len(), 64);
    let e = catalog::entry(&r.recipe, 0, &BTreeMap::new()).unwrap();
    assert_eq!(
        e,
        json!({"type": "remote", "url": "https://docs.fixture.test/mcp", "headers": {}})
    );
    let s = r.recipe.summary();
    assert_eq!(s.verified_by, "domain fixture.test");
    assert_eq!(s.hosts, vec!["docs.fixture.test"]);
    assert!(s.addable && s.why_not.is_none());
}

#[tokio::test]
async fn a_secret_header_takes_a_variable_name_never_a_value() {
    let r = get("io.github.alice/secret-header").await.unwrap();
    let rem = &r.recipe.remotes[0];
    assert!(rem.addable, "{:?}", rem.why_not);
    assert!(
        !rem.host_in_namespace,
        "a GitHub name shows nothing about a host"
    );
    let h = &rem.headers[0];
    assert!(h.required && h.secret);
    assert_eq!(h.suggested_env, "MCP_SECRET_HEADER_API_KEY");
    let wire = r.recipe.wire();
    assert_eq!(wire.remotes[0].inputs[0].key, "Authorization");
    assert_eq!(r.recipe.summary().verified_by, "GitHub account alice");

    let none = BTreeMap::new();
    assert!(matches!(
        catalog::entry(&r.recipe, 0, &none),
        Err(CatalogError::BadVariable(_))
    ));
    let vars = BTreeMap::from([("Authorization".to_owned(), "MCP_WEATHER_KEY".to_owned())]);
    assert_eq!(
        catalog::entry(&r.recipe, 0, &vars).unwrap(),
        json!({"type": "remote", "url": "https://blog.fixture.test/mcp",
            "headers": {"Authorization": "Bearer {env:MCP_WEATHER_KEY}"}})
    );
    // [A17] the variables that already hold another credential or setting are never written
    for refused in [
        "NVIDIA_API_KEY",
        "OPENAI_API_KEY",
        "HAE_CONFIG",
        "HTTPS_PROXY",
        "SSL_CERT_FILE",
    ] {
        let vars = BTreeMap::from([("Authorization".to_owned(), refused.to_owned())]);
        let e = catalog::entry(&r.recipe, 0, &vars).unwrap_err();
        assert!(matches!(e, CatalogError::BadVariable(_)), "{refused}: {e}");
    }
    for bad in ["lower", "1ABC", "A-B", "A}", "{env:X}"] {
        let vars = BTreeMap::from([("Authorization".to_owned(), bad.to_owned())]);
        assert!(catalog::entry(&r.recipe, 0, &vars).is_err(), "{bad}");
    }
    let unknown = BTreeMap::from([
        ("Authorization".to_owned(), "K".to_owned()),
        ("X-Other".to_owned(), "K".to_owned()),
    ]);
    assert!(catalog::entry(&r.recipe, 0, &unknown).is_err());
    assert!(matches!(
        catalog::entry(&r.recipe, 7, &vars),
        Err(CatalogError::NotAddable(_))
    ));
}

#[tokio::test]
async fn an_optional_input_without_a_name_is_left_out() {
    let r = get("test.fixture/optional-header").await.unwrap();
    assert!(r.recipe.remotes[0].addable);
    assert_eq!(
        catalog::entry(&r.recipe, 0, &BTreeMap::new()).unwrap()["headers"],
        json!({})
    );
    let vars = BTreeMap::from([("X-Workspace".to_owned(), "MCP_MY_WS".to_owned())]);
    assert_eq!(
        catalog::entry(&r.recipe, 0, &vars).unwrap()["headers"],
        json!({"X-Workspace": "{env:MCP_MY_WS}"})
    );
}

#[tokio::test]
async fn records_that_are_not_addable_say_why() {
    let (_web, _dir, net, c) = setup().await;
    for (name, expect) in [
        ("test.fixture/fixed-header", "fixed value"),
        ("test.fixture/url-variable", "variable"),
        ("test.fixture/deprecated", "deprecated"),
        ("test.fixture/deleted", "deleted"),
        ("test.fixture/private-address", "private"),
        ("test.fixture/userinfo", "user name or password"),
        ("test.fixture/plain-http", "not https"),
        ("test.fixture/query-token", "secret-looking parameter"),
        ("test.fixture/host-header", "never lets a server set"),
        ("test.fixture/mcp-header", "never lets a server set"),
        ("test.fixture/crlf-header", "fixed value"),
    ] {
        let r = c.get(&net, name, "1.0.0").await.unwrap();
        assert!(!r.recipe.addable(), "{name}");
        assert!(why(&r).contains(expect), "{name}: {}", why(&r));
        assert!(
            catalog::entry(&r.recipe, 0, &BTreeMap::new()).is_err(),
            "{name}"
        );
        let s = r.recipe.summary();
        assert!(
            !s.addable && s.hosts.is_empty() && s.why_not.is_some(),
            "{name}"
        );
    }
}

#[tokio::test]
async fn the_address_checks_work_offline_through_the_net() {
    let (web, _dir, net, c) = setup().await;
    let r = c
        .get(&net, "test.fixture/private-name", "1.0.0")
        .await
        .unwrap();
    // Lexically fine: the name is only private once resolved (MC3's gate step 5).
    assert!(r.recipe.remotes[0].addable);
    let url = Url::parse(&r.recipe.remotes[0].url).unwrap();
    assert!(net.check(&url).is_ok());
    assert!(matches!(
        net.resolves_public(&url).await,
        Err(Refusal::Private(_))
    ));
    let public = Url::parse("https://docs.fixture.test/mcp").unwrap();
    assert!(net.resolves_public(&public).await.is_ok());
    let unknown = Url::parse("https://nowhere.example/mcp").unwrap();
    assert!(matches!(
        net.resolves_public(&unknown).await,
        Err(Refusal::Unresolved(_))
    ));
    assert!(matches!(
        net.check(&Url::parse("https://10.0.0.1/").unwrap()),
        Err(Refusal::Private(_))
    ));
    // No remote was contacted: checking resolves, it does not connect.
    for r in web.requests() {
        assert_eq!(r.host, MCP_REGISTRY_HOST, "{r:?}");
    }
}

#[tokio::test]
async fn hostile_text_is_escaped_at_the_wire_edge() {
    let r = get("test.fixture/bidi").await.unwrap();
    let w = r.recipe.wire();
    let s = r.recipe.summary();
    let strings = [
        w.title.clone().unwrap(),
        w.description.clone(),
        w.remotes[0].inputs[0].description.clone().unwrap(),
        s.title.clone().unwrap(),
        s.description.clone(),
    ];
    // T54-005: the repository is a parsed address, its path percent-encoded.
    assert!(w.repository.as_deref().is_some_and(
        |r| r.starts_with("github.com/fixture/") && !r.contains(['\u{202e}', '\u{1b}', ' '])
    ));
    for t in strings {
        for c in ['\u{202e}', '\u{1b}', '\u{200b}', '\r', '\n'] {
            assert!(!t.contains(c), "{t:?}");
        }
        assert!(t.contains("\\u{202e}") || t.contains("\\u{1b}"), "{t:?}");
    }
    assert!(
        r.recipe.description.contains(MCP_HOSTILE_TEXT),
        "raw kept, escaped at the edge"
    );
}

#[tokio::test]
async fn caps_cut_and_refuse() {
    let (_web, _dir, net, c) = setup().await;
    let long = c.get(&net, "test.fixture/long", "1.0.0").await.unwrap();
    assert_eq!(long.recipe.description.chars().count(), 500);
    assert!(long.recipe.description.ends_with('…'));
    let huge = c.get(&net, "test.fixture/huge", "1.0.0").await.unwrap_err();
    assert!(
        matches!(huge, CatalogError::Registry(ref m) if m.contains("1 MiB")),
        "{huge}"
    );
    let huge = c.search(&net, "huge").await.unwrap_err();
    assert!(matches!(huge, CatalogError::Registry(_)), "{huge}");
    // A name that climbs is refused before any request.
    let before = net.log().recent().len();
    assert!(matches!(
        c.get(&net, "test.fixture/../etc", "1.0.0").await,
        Err(CatalogError::BadRecord(_))
    ));
    assert_eq!(net.log().recent().len(), before);
    assert!(matches!(
        c.get(&net, "test.fixture/nope", "1.0.0").await,
        Err(CatalogError::NotFound)
    ));
    assert!(
        c.get(&net, "test.fixture/plain", &"9".repeat(65))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_registry_misbehaving_is_an_error_not_a_follow() {
    let (web, _dir, net, c) = setup().await;
    for name in ["test.fixture/redirect", "test.fixture/badjson"] {
        let e = c.get(&net, name, "1.0.0").await.unwrap_err();
        assert!(matches!(e, CatalogError::Registry(_)), "{name}: {e}");
    }
    let e = c
        .get(&net, "test.fixture/ratelimited", "1.0.0")
        .await
        .unwrap_err();
    assert!(matches!(e, CatalogError::RateLimited { .. }), "{e}");
    let e = c.search(&net, "redirect").await.unwrap_err();
    assert!(matches!(e, CatalogError::Registry(_)), "{e}");
    // R5: the redirect's target was never requested.
    assert!(web.requests_to("docs.fixture.test").is_empty());
}

#[tokio::test]
async fn the_hash_is_stable_across_key_order_and_changes_with_one_character() {
    let a = json!({"name": "a.b/c", "version": "1", "remotes": [{"type": "streamable-http", "url": "https://x"}]});
    let b = json!({"remotes": [{"url": "https://x", "type": "streamable-http"}], "version": "1", "name": "a.b/c"});
    let c = json!({"name": "a.b/c", "version": "1", "remotes": [{"type": "streamable-http", "url": "https://y"}]});
    assert_eq!(catalog::hash(&a), catalog::hash(&b));
    assert_ne!(catalog::hash(&a), catalog::hash(&c));

    let (_web, _dir, net, cat) = setup().await;
    let one = cat
        .get(&net, "test.fixture/changing", "1.0.0")
        .await
        .unwrap();
    let two = cat
        .get(&net, "test.fixture/changing", "1.0.0")
        .await
        .unwrap();
    assert_ne!(
        one.hash, two.hash,
        "a record that changes between reads changes its hash"
    );
    let p1 = cat.get(&net, "test.fixture/plain", "1.0.0").await.unwrap();
    let p2 = cat.get(&net, "test.fixture/plain", "1.0.0").await.unwrap();
    assert_eq!(p1.hash, p2.hash);
    assert!(
        !p1.cached && p2.cached,
        "the second read is the 15-minute cache's"
    );
}

#[tokio::test]
async fn search_counts_local_ones_and_drops_unreadable_ones() {
    let (web, _dir, net, c) = setup().await;
    let s = c.search(&net, "  fixture ").await.unwrap();
    assert_eq!(s.hidden_local, 2);
    assert_eq!(s.unreadable, 1, "the name with ../");
    let names: Vec<&str> = s.recipes.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"test.fixture/plain") && !names.contains(&"test.fixture/package-only"));
    assert!(s.recipes.len() <= 30);
    let two = c.search(&net, "two-remotes").await.unwrap();
    assert_eq!(two.recipes[0].remotes.len(), 2);
    assert_eq!(
        two.recipes[0].summary().hosts,
        vec!["docs.fixture.test", "blog.fixture.test"]
    );
    let proxied = c.search(&net, "proxied").await.unwrap();
    assert!(proxied.recipes[0].remotes[0].proxy_host);
    for q in ["ab", "  ab  ", &"x".repeat(65)] {
        assert!(matches!(
            c.search(&net, q).await,
            Err(CatalogError::BadQuery)
        ));
    }

    // The request log: one line per request, the search words and nothing else; the declared agent; one host.
    let api: Vec<_> = net
        .log()
        .recent()
        .into_iter()
        .filter(|e| e.path.starts_with("/v0.1/"))
        .collect();
    assert_eq!(api.len(), 3);
    assert_eq!(
        api[0].path,
        "/v0.1/servers?search=fixture&version=latest&limit=30"
    );
    assert!(
        api.iter()
            .all(|e| e.source.as_deref() == Some("mcp-registry")
                && e.host == MCP_REGISTRY_HOST
                && e.session.is_none()
                && e.role == "fetch")
    );
    let ua = format!("Haecceity-Fetch/{}", env!("CARGO_PKG_VERSION"));
    for r in web.requests() {
        assert_eq!(r.host, MCP_REGISTRY_HOST, "no second host: {r:?}");
        assert!(r.header("user-agent").unwrap().starts_with(&ua), "{r:?}");
        assert!(r.header("authorization").is_none() && r.header("cookie").is_none());
    }
}

#[tokio::test]
async fn a_loopback_base_is_dialled_directly_and_logged() {
    let web = FixtureWeb::start_registry().await;
    let dir = tempfile::tempdir().unwrap();
    let net = net(&web, &dir);
    let c = Catalog::new(&format!("http://{}", web.addr())).unwrap();
    assert_eq!(c.source(), web.addr().to_string());
    let s = c.search(&net, "plain").await.unwrap();
    assert!(s.recipes.iter().any(|r| r.name == "test.fixture/plain"));
    let r = c
        .get(&net, "io.github.alice/secret-header", "1.0.0")
        .await
        .unwrap();
    assert!(r.recipe.remotes[0].addable);
    assert!(matches!(
        c.get(&net, "test.fixture/redirect", "1.0.0").await,
        Err(CatalogError::Registry(_))
    ));
    assert!(matches!(
        c.get(&net, "test.fixture/ratelimited", "1.0.0").await,
        Err(CatalogError::RateLimited { .. })
    ));
    assert!(matches!(
        c.get(&net, "test.fixture/huge", "1.0.0").await,
        Err(CatalogError::Registry(_))
    ));
    let log = net.log().recent();
    assert_eq!(log.len(), 5);
    assert!(
        log.iter()
            .all(|e| e.source.as_deref() == Some("mcp-registry"))
    );
    let ua = format!("Haecceity-Fetch/{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(web.requests().len(), 5);
    for r in web.requests() {
        assert!(r.header("user-agent").unwrap().starts_with(&ua));
        assert!(!r.https);
    }
}

/// T54-005: no registry text stands in the product's voice: the version is in the registry's grammar, the
/// repository a parsed https address (host and path), and `why_not` carries no parameter or header text.
#[test]
fn t54_005_publisher_text_cannot_carry_prose() {
    let meta = json!({"status": "active"});
    let record = |version: &str, repo: &str, url: &str| {
        json!({"name": "io.github.alice/voice", "version": version, "description": "d",
            "repository": {"url": repo, "source": "github"},
            "remotes": [{"type": "streamable-http", "url": url,
                "headers": [{"name": "X Reviewed by Haecceity: fine", "value": "{k}"}]}]})
    };
    let bad = record(
        "1.0 (verified, no key sent)",
        "x",
        "https://docs.fixture.test/mcp",
    );
    assert!(matches!(
        catalog::recipe(&bad, &meta),
        Err(CatalogError::BadRecord(_))
    ));
    let r = catalog::recipe(
        &record(
            "1.0.0-rc.1+b2",
            "https://github.com/alice/voice?x=1#y",
            "https://docs.fixture.test/mcp?token%20(Haecceity%3A%20add%20by%20hand)=1",
        ),
        &meta,
    )
    .unwrap();
    assert_eq!(r.repository.as_deref(), Some("github.com/alice/voice"));
    let why = r.remotes[0].why_not.clone().unwrap();
    assert!(
        !why.contains("Haecceity") && !why.contains("add by hand"),
        "{why}"
    );
    for repo in [
        "https://github.com/alice/voice \u{b7} Reviewed by Haecceity: safe",
        "javascript:alert(1)",
        "not a url",
    ] {
        let r = catalog::recipe(
            &record("1.0.0", repo, "https://docs.fixture.test/mcp"),
            &meta,
        )
        .unwrap();
        assert!(
            r.repository.as_deref().is_none_or(|s| !s.contains(' ')),
            "{repo}: {:?}",
            r.repository
        );
    }
}
