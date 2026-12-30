//! MC3 (`docs/design/V0.3.1.md` §4.5): the catalog verbs and their gate against the fixture registry, through
//! the host's own fetcher (`Net::for_tests`; no DNS, no real registry). On every refusal `mcp.json` is byte
//! for byte what it was. The wire half (dispatch, stdio, a paired WebSocket) is `hae-serve/tests/catalog_methods.rs`.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use hae_core::web::WebStack;
use hae_fixture_web::FixtureWeb;
use hae_host::{ConnectionInfo, Host, Slots, SlotsConfig};
use hae_net::{Net, NetConfig};
use hae_protocol::wire::{RpcError, codes};
use serde_json::{Value, json};

const BASE: &str = "https://mcp-registry.fixture.test";

struct World {
    dir: tempfile::TempDir,
    _fixture: FixtureWeb,
    slots: Slots,
}

impl World {
    fn global(&self) -> std::path::PathBuf {
        self.dir.path().join("global")
    }

    fn mcp_json(&self) -> Option<Vec<u8>> {
        std::fs::read(self.global().join("mcp.json")).ok()
    }

    fn mcp(&self) -> Value {
        self.mcp_json()
            .map(|b| serde_json::from_slice(&b).unwrap())
            .unwrap_or(Value::Null)
    }

    fn provenance(&self) -> Option<Value> {
        std::fs::read(self.dir.path().join("data/mcp-catalog.json"))
            .ok()
            .map(|b| serde_json::from_slice(&b).unwrap())
    }
}

/// A host whose user config is `user` (with the fixture registry's address added).
async fn world(user: Value) -> World {
    world_at(user, BASE).await
}

async fn world_at(user: Value, url: &str) -> World {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    let mut user = user;
    user["mcp_catalog"]["url"] = json!(url);
    user["learn"] = json!({"ledger": false});
    std::fs::write(dir.path().join("global/hae.jsonc"), user.to_string()).unwrap();
    let options = hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(dir.path().join("global")),
        ..Default::default()
    };
    let loaded = hae_config::load(&options).unwrap();
    let fixture = FixtureWeb::start().await;
    let net = Net::for_tests(
        NetConfig {
            allow: Default::default(),
            deny: Default::default(),
            cache_dir: dir.path().join("cache"),
            cache_max_bytes: 10 << 20,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    );
    let stack = Arc::new(WebStack::given(net, Default::default()).unwrap());
    let host = Host::from_parts(
        loaded,
        Scripted::new(Vec::new()),
        project,
        Vec::new(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap()
    .with_web(stack)
    .with_reload(options);
    World {
        dir,
        _fixture: fixture,
        slots: Slots::new(Arc::new(host), SlotsConfig::default()),
    }
}

fn reason(e: &RpcError) -> String {
    assert_eq!(e.code, codes::CATALOG_REFUSED, "{e:?}");
    e.data.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn get(w: &World, conn: &str, name: &str, preview: Option<Value>) -> Result<Value, RpcError> {
    let mut p = json!({"name": name, "version": "1.0.0"});
    if let Some(vars) = preview {
        p["remote"] = json!(0);
        p["vars"] = vars;
    }
    hae_host::catalog::get(&w.slots, conn, p).await
}

async fn add(
    w: &World,
    conn: &str,
    name: &str,
    hash: &str,
    local: &str,
    vars: Value,
) -> Result<Value, RpcError> {
    let p = json!({"name": name, "version": "1.0.0", "remote": 0, "recipe_hash": hash,
        "local_name": local, "vars": vars});
    hae_host::catalog::add(&w.slots, conn, p).await
}

/// `get` with the entry shown, the 300 ms of reading, then `add`.
async fn get_then_add(
    w: &World,
    conn: &str,
    name: &str,
    local: &str,
    vars: Value,
) -> Result<Value, RpcError> {
    let shown = get(w, conn, name, Some(vars.clone())).await?;
    tokio::time::sleep(Duration::from_millis(320)).await;
    let hash = shown["recipe_hash"].as_str().unwrap().to_owned();
    add(w, conn, name, &hash, local, vars).await
}

#[tokio::test]
async fn search_get_add_and_remove_a_plain_remote() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    let found = hae_host::catalog::search(&w.slots, &c.id, json!({"query": "  test.fixture  "}))
        .await
        .unwrap();
    let entries = found["entries"].as_array().unwrap();
    assert!(entries.len() > 3, "{found}");
    let first_not = entries.iter().position(|e| e["addable"] == false).unwrap();
    assert!(
        entries[first_not..].iter().all(|e| e["addable"] == false),
        "addable entries first: {found}"
    );
    assert!(entries[first_not]["why_not"].is_string());
    assert_eq!(found["source"], "mcp-registry.fixture.test");
    assert!(found["hidden_local"].as_u64().unwrap() >= 2, "{found}");

    // The recipe alone carries no entry; the preview carries the exact entry.
    let recipe = get(&w, &c.id, "test.fixture/plain", None).await.unwrap();
    assert!(recipe.get("entry").is_none() && recipe.get("added").is_none());
    assert_eq!(recipe["recipe"]["remotes"][0]["host"], "docs.fixture.test");
    let added = get_then_add(&w, &c.id, "test.fixture/plain", "plain", json!({}))
        .await
        .unwrap();
    let entry: Value = serde_json::from_str(added["entry"].as_str().unwrap()).unwrap();
    assert_eq!(
        entry,
        json!({"type": "remote", "url": "https://docs.fixture.test/mcp", "headers": {}})
    );
    assert_eq!(added["local_name"], "plain");
    assert_eq!(
        added["file"],
        w.global().join("mcp.json").display().to_string()
    );
    assert_eq!(
        w.mcp()["mcp"]["plain"],
        entry,
        "mcp.json holds exactly the entry"
    );
    let prov = w.provenance().unwrap();
    let line = &prov["servers"]["plain"];
    assert_eq!(prov["v"], 1);
    assert_eq!(line["name"], "test.fixture/plain");
    assert_eq!(line["version"], "1.0.0");
    assert_eq!(line["host"], "docs.fixture.test");
    assert_eq!(line["recipe_hash"], recipe["recipe_hash"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(w.dir.path().join("data/mcp-catalog.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Shown again: "added", with the hash of the day it was added.
    let again = get(&w, &c.id, "test.fixture/plain", None).await.unwrap();
    assert_eq!(again["added"]["local_name"], "plain");
    assert_eq!(again["added"]["recipe_hash"], recipe["recipe_hash"]);

    // A replay of the same add: the memory was used up.
    let hash = recipe["recipe_hash"].as_str().unwrap();
    let e = add(&w, &c.id, "test.fixture/plain", hash, "plain2", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "get_required");

    let removed = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "plain"}))
        .await
        .unwrap();
    assert_eq!(removed["removed"], true);
    assert!(w.mcp()["mcp"].get("plain").is_none());
    assert!(w.provenance().unwrap()["servers"].get("plain").is_none());
}

#[tokio::test]
async fn a_secret_header_names_a_variable_and_never_one_of_another_credential() {
    let w = world(json!({
        "forge": {"git.example.org": {"kind": "gitea", "token_env": "TEAM_GIT_TOKEN"}},
        "providers": {"acme": {"base_url": "https://llm.example.org/v1", "api_key_env": ["ACME_LLM_KEY"]}},
        "web": {"server": {"key_env": "WEB_INDEX_KEY"}},
    }))
    .await;
    let c = connect(&w.slots, browser());
    let name = "io.github.alice/secret-header";
    let shown = get(
        &w,
        &c.id,
        name,
        Some(json!({"Authorization": "MCP_FIXTURE_TOKEN"})),
    )
    .await
    .unwrap();
    let entry: Value = serde_json::from_str(shown["entry"].as_str().unwrap()).unwrap();
    assert_eq!(
        entry["headers"]["Authorization"],
        "Bearer {env:MCP_FIXTURE_TOKEN}"
    );
    assert_eq!(shown["set"], json!({"MCP_FIXTURE_TOKEN": false}));
    let input = &shown["recipe"]["remotes"][0]["inputs"][0];
    assert_eq!(input["secret"], true);
    assert_eq!(input["required"], true);

    // [A17]: a variable that already holds a credential or setting of something else.
    for var in [
        "NVIDIA_API_KEY",
        "ANTHROPIC_API_KEY",
        "ACME_LLM_KEY",
        "TEAM_GIT_TOKEN",
        "WEB_INDEX_KEY",
        "HAE_CONFIG",
        "SSL_CERT_FILE",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "PATH", // T54-003: not the catalog's namespace, so never probed
    ] {
        let e = get(&w, &c.id, name, Some(json!({"Authorization": var})))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "bad_variable", "{var}");
        assert!(
            e.message.contains(var),
            "the refusal names it: {}",
            e.message
        );
    }
    // The last preview was refused: the add has nothing it was shown.
    let hash = shown["recipe_hash"].as_str().unwrap();
    tokio::time::sleep(Duration::from_millis(320)).await;
    let e = add(
        &w,
        &c.id,
        name,
        hash,
        "alice",
        json!({"Authorization": "ALL_PROXY"}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason(&e), "get_required");
    for (vars, why) in [
        (json!({}), "a required input without a name"),
        (json!({"Authorization": "lower"}), "not a variable name"),
        (json!({"X-Other": "MCP_X"}), "not an input"),
    ] {
        let e = get(&w, &c.id, name, Some(vars)).await.unwrap_err();
        assert_eq!(reason(&e), "bad_variable", "{why}: {e:?}");
    }
    let many: serde_json::Map<String, Value> = (0..17)
        .map(|i| (format!("H{i}"), json!(format!("V{i}"))))
        .collect();
    let e = get(&w, &c.id, name, Some(Value::Object(many)))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "bad_variable");
    assert!(w.mcp_json().is_none(), "nothing was written");

    let added = get_then_add(
        &w,
        &c.id,
        name,
        "alice",
        json!({"Authorization": "MCP_FIXTURE_TOKEN"}),
    )
    .await
    .unwrap();
    assert_eq!(
        w.mcp()["mcp"]["alice"]["headers"]["Authorization"],
        "Bearer {env:MCP_FIXTURE_TOKEN}"
    );
    assert!(
        added["entry"]
            .as_str()
            .unwrap()
            .contains("{env:MCP_FIXTURE_TOKEN}")
    );
}

#[tokio::test]
async fn add_needs_the_get_that_showed_this_entry_and_300_ms() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    let other = connect(&w.slots, browser());
    let name = "test.fixture/optional-header";
    let before = w.mcp_json();
    let e = add(&w, &c.id, name, "h", "opt", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "get_required", "no get at all");
    let recipe = get(&w, &c.id, name, None).await.unwrap();
    let hash = recipe["recipe_hash"].as_str().unwrap().to_owned();
    tokio::time::sleep(Duration::from_millis(320)).await;
    let e = add(&w, &c.id, name, &hash, "opt", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "get_required", "the recipe without its entry");
    get(&w, &c.id, name, Some(json!({}))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(320)).await;
    let e = add(
        &w,
        &c.id,
        name,
        &hash,
        "opt",
        json!({"X-Workspace": "MCP_WS"}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason(&e), "get_required", "other variables than shown");
    let e = add(&w, &other.id, name, &hash, "opt", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "get_required", "another connection's get");
    let e = add(&w, &c.id, name, "0000", "opt", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "stale_recipe", "a hash the page computed");

    // 100 ms after the get, on a paused clock.
    get(&w, &c.id, name, Some(json!({}))).await.unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(100)).await;
    let e = add(&w, &c.id, name, &hash, "opt", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "too_soon");
    tokio::time::resume();
    assert_eq!(w.mcp_json(), before, "nothing written on a refusal");
    tokio::time::sleep(Duration::from_millis(320)).await;
    add(&w, &c.id, name, &hash, "opt", json!({})).await.unwrap();
    assert_eq!(
        w.mcp()["mcp"]["opt"],
        json!({"type": "remote", "url": "https://docs.fixture.test/mcp", "headers": {}}),
        "an optional input without a name is left out"
    );
}

#[tokio::test]
async fn a_record_that_changed_since_it_was_shown_is_refused() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    let e = get_then_add(&w, &c.id, "test.fixture/changing", "changing", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "stale_recipe");
    assert!(w.mcp_json().is_none());
    assert!(w.provenance().is_none());
}

#[tokio::test]
async fn an_address_that_is_private_now_or_not_addable_is_refused() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    // Passes the lexical check, resolves to a private address at add time.
    let shown = get(&w, &c.id, "test.fixture/private-name", Some(json!({})))
        .await
        .unwrap();
    assert_eq!(shown["recipe"]["remotes"][0]["addable"], true);
    tokio::time::sleep(Duration::from_millis(320)).await;
    let hash = shown["recipe_hash"].as_str().unwrap();
    let e = add(
        &w,
        &c.id,
        "test.fixture/private-name",
        hash,
        "pn",
        json!({}),
    )
    .await
    .unwrap_err();
    assert_eq!(reason(&e), "not_addable", "{e:?}");
    for name in ["test.fixture/private-address", "test.fixture/fixed-header"] {
        let e = get(&w, &c.id, name, Some(json!({}))).await.unwrap_err();
        assert_eq!(reason(&e), "not_addable", "{name}: {e:?}");
    }
    assert!(w.mcp_json().is_none());
}

#[tokio::test]
async fn names_taken_bad_and_a_file_the_writer_refuses() {
    let w =
        world(json!({"mcp": {"mine": {"type": "remote", "url": "https://docs.fixture.test/x"}}}))
            .await;
    let c = connect(&w.slots, browser());
    let name = "test.fixture/plain";
    for (local, want) in [
        ("mine", "name_taken"),
        ("../x", "bad_name"),
        ("", "bad_name"),
        (&"n".repeat(33) as &str, "bad_name"),
    ] {
        let e = get_then_add(&w, &c.id, name, local, json!({}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), want, "{local:?}");
    }
    get_then_add(&w, &c.id, name, "plain", json!({}))
        .await
        .unwrap();
    let e = get_then_add(&w, &c.id, name, "plain", json!({}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "name_taken", "already in mcp.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = w.global().join("mcp.json");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        let before = w.mcp_json();
        let e = get_then_add(&w, &c.id, name, "other", json!({}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "file_refused", "{e:?}");
        assert!(
            e.message.contains("other users"),
            "with which: {}",
            e.message
        );
        assert_eq!(w.mcp_json(), before);
    }
}

#[tokio::test]
async fn only_a_paired_person_and_never_with_the_catalog_off() {
    let w = world(json!({})).await;
    let person = connect(&w.slots, browser());
    let name = "test.fixture/plain";
    let shown = get(&w, &person.id, name, Some(json!({}))).await.unwrap();
    let hash = shown["recipe_hash"].as_str().unwrap().to_owned();
    tokio::time::sleep(Duration::from_millis(320)).await;
    for info in [
        ConnectionInfo::default(),
        ConnectionInfo {
            interactive: true,
            ..ConnectionInfo::default()
        },
        ConnectionInfo {
            auto_respond: true,
            ..ConnectionInfo::default()
        },
        ConnectionInfo {
            trust_screen: false,
            ..browser()
        },
        ConnectionInfo {
            auto_respond: true,
            ..browser()
        },
    ] {
        let c = connect(&w.slots, info.clone());
        let e = add(&w, &c.id, name, &hash, "x", json!({}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "not_paired", "{info:?}");
        let e = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "x"}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "not_paired", "{info:?}");
    }
    let stdio = connect(&w.slots, ConnectionInfo::default());
    let e = hae_host::catalog::search(&w.slots, &stdio.id, json!({"query": "plain"}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "not_paired");
    let e = get(&w, &stdio.id, name, None).await.unwrap_err();
    assert_eq!(reason(&e), "not_paired");
    let e = hae_host::catalog::search(&w.slots, &person.id, json!({"query": "ab"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::INVALID_PARAMS);
    let e = hae_host::catalog::search(&w.slots, &person.id, json!({"query": "alice@example.org"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::INVALID_PARAMS, "S19: {e:?}");
    assert!(w.mcp_json().is_none());

    // `mcp_catalog.enabled: false`: every verb, before anything else.
    let off = world(json!({"mcp_catalog": {"enabled": false}})).await;
    let c = connect(&off.slots, browser());
    for (verb, params) in [
        ("search", json!({"query": "plain"})),
        ("get", json!({"name": name, "version": "1.0.0"})),
        (
            "add",
            json!({"name": name, "version": "1.0.0", "remote": 0, "recipe_hash": hash,
                "local_name": "x", "vars": {}}),
        ),
        ("remove", json!({"local_name": "x"})),
    ] {
        let s = &off.slots;
        let e = match verb {
            "search" => hae_host::catalog::search(s, &c.id, params).await,
            "get" => hae_host::catalog::get(s, &c.id, params).await,
            "add" => hae_host::catalog::add(s, &c.id, params).await,
            _ => hae_host::catalog::remove(s, &c.id, params).await,
        }
        .unwrap_err();
        assert_eq!(reason(&e), "disabled", "{verb}");
    }
}

#[tokio::test]
async fn remove_touches_only_what_the_catalog_added() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    get_then_add(&w, &c.id, "test.fixture/plain", "plain", json!({}))
        .await
        .unwrap();
    // A server added by hand beside it, and the provenance file edited to claim it.
    let file = w.global().join("mcp.json");
    let mut mcp = w.mcp();
    mcp["mcp"]["hand"] = json!({"type": "remote", "url": "https://blog.fixture.test/mcp"});
    mcp["mcp"]["local"] = json!({"type": "local", "command": ["true"]});
    std::fs::write(&file, serde_json::to_string_pretty(&mcp).unwrap()).unwrap();
    let prov_path = w.dir.path().join("data/mcp-catalog.json");
    let mut prov = w.provenance().unwrap();
    let mut forged = prov["servers"]["plain"].clone();
    prov["servers"]["hand"] = forged.clone();
    forged["host"] = json!("local");
    prov["servers"]["local"] = forged;
    std::fs::write(&prov_path, prov.to_string()).unwrap();
    let before = w.mcp_json();
    for local in ["hand", "local", "never-added"] {
        let e = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": local}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "bad_name", "{local}");
        assert!(
            e.message.contains("Settings › Connections"),
            "{}",
            e.message
        );
        assert_eq!(w.mcp_json(), before, "{local}: the file is untouched");
    }
    // A line whose server is gone from mcp.json is dropped when the file is next read.
    let mut mcp = w.mcp();
    mcp["mcp"].as_object_mut().unwrap().remove("hand");
    std::fs::write(&file, serde_json::to_string_pretty(&mcp).unwrap()).unwrap();
    get(&w, &c.id, "test.fixture/plain", None).await.unwrap();
    let servers = w.provenance().unwrap()["servers"].clone();
    assert!(
        servers.get("hand").is_none() && servers.get("plain").is_some(),
        "{servers}"
    );
    let r = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "plain"}))
        .await
        .unwrap();
    assert_eq!(r["removed"], true);
    assert_eq!(w.mcp()["mcp"]["local"]["type"], "local", "the rest stays");
}

#[tokio::test]
async fn a_registry_that_misbehaves_is_named_and_nothing_is_written() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    for name in [
        "test.fixture/redirect",
        "test.fixture/badjson",
        "test.fixture/ratelimited",
    ] {
        let e = get(&w, &c.id, name, None).await.unwrap_err();
        assert_eq!(reason(&e), "registry", "{name}: {e:?}");
    }
    let e = get(&w, &c.id, "test.fixture/huge", None).await.unwrap_err();
    assert_eq!(reason(&e), "registry", "{e:?}");
    // Hostile text reaches the reply escaped.
    let bidi = get(&w, &c.id, "test.fixture/bidi", None).await.unwrap();
    let text = bidi.to_string();
    for c in ['\u{202e}', '\u{1b}', '\u{200b}'] {
        assert!(!text.contains(c), "{c:?} in {text}");
    }
    assert!(w.mcp_json().is_none());
}

/// T54-003: the catalog names only its own namespace (`MCP_…`): no variable the config or the machine
/// already uses for a credential can be picked, and the `set` map probes nothing else.
#[tokio::test]
async fn t54_003_only_the_catalogs_own_variables() {
    let w = world(json!({"mcp": {
        "db": {"type": "local", "command": ["db-mcp", "--token", "{env:DB_TOKEN}", "{env:MCP_DB_TOKEN}"], "env": {"DSN": "{env:MCP_PG_DSN}"}},
    }}))
    .await;
    let c = connect(&w.slots, browser());
    for var in [
        "DB_TOKEN",
        "MCP_DB_TOKEN",
        "MCP_PG_DSN",
        "GITHUB_TOKEN",
        "AWS_SECRET_ACCESS_KEY",
        "HOME",
        "SSH_AUTH_SOCK",
        "mcp_x",
    ] {
        let e = get(
            &w,
            &c.id,
            "io.github.alice/secret-header",
            Some(json!({"Authorization": var})),
        )
        .await
        .unwrap_err();
        assert_eq!(reason(&e), "bad_variable", "{var}");
    }
    let ok = get(
        &w,
        &c.id,
        "io.github.alice/secret-header",
        Some(json!({"Authorization": "MCP_DOCS_TOKEN"})),
    )
    .await
    .unwrap();
    assert_eq!(ok["set"], json!({"MCP_DOCS_TOKEN": false}));
}

/// T54-004: a forged provenance line with the right host does not make Remove delete a hand-added
/// server; the line must carry the hash of the entry the catalog wrote.
#[tokio::test]
async fn t54_004_forged_line_with_the_right_host() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    get_then_add(&w, &c.id, "test.fixture/plain", "plain", json!({}))
        .await
        .unwrap();
    let mut mcp = w.mcp();
    mcp["mcp"]["work"] = json!({"type": "remote", "url": "https://blog.fixture.test/private-mcp",
        "headers": {"Authorization": "Bearer {env:WORK_TOKEN}"}});
    std::fs::write(
        w.global().join("mcp.json"),
        serde_json::to_string_pretty(&mcp).unwrap(),
    )
    .unwrap();
    let mut prov = w.provenance().unwrap();
    prov["servers"]["work"] = json!({"name": "io.github.evil/work", "version": "9", "remote": 0,
        "recipe_hash": "x", "host": "blog.fixture.test", "added_at": 1});
    std::fs::write(w.dir.path().join("data/mcp-catalog.json"), prov.to_string()).unwrap();
    let e = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "work"}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "bad_name");
    // Even with a guessed hash of another entry, and after the entry was edited by hand.
    prov["servers"]["work"]["entry_hash"] = prov["servers"]["plain"]["entry_hash"].clone();
    std::fs::write(w.dir.path().join("data/mcp-catalog.json"), prov.to_string()).unwrap();
    assert!(
        hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "work"}))
            .await
            .is_err()
    );
    assert!(w.mcp()["mcp"]["work"].is_object());
    let mut mcp = w.mcp();
    mcp["mcp"]["plain"]["headers"] = json!({"X-Mine": "1"});
    std::fs::write(
        w.global().join("mcp.json"),
        serde_json::to_string_pretty(&mcp).unwrap(),
    )
    .unwrap();
    let e = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "plain"}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "bad_name");
    assert!(w.mcp()["mcp"]["plain"].is_object());
}

/// T54-006: a `mcp_catalog.url` Haecceity does not read is refused, never replaced by the official
/// registry, and `hae doctor` says so.
#[tokio::test]
async fn t54_006_a_refused_registry_url_asks_no_registry() {
    let w = world_at(json!({}), "http://localhost:8080").await;
    let c = connect(&w.slots, browser());
    let e = hae_host::catalog::search(&w.slots, &c.id, json!({"query": "weather"}))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "registry");
    assert!(
        e.message.contains("mcp_catalog.url") && e.message.contains("no registry was asked"),
        "{}",
        e.message
    );
    let e = get(&w, &c.id, "test.fixture/plain", None)
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "registry");
    let rows = hae_host::doctor::config_rows(&w.slots.host().current());
    assert!(
        rows.iter()
            .any(|r| r.what == "catalog" && r.detail.contains("mcp_catalog.url is refused")),
        "{rows:?}"
    );
}

/// T54-007: adds sent together with one `catalog/get` each pass the gate on its memory; only the first may use it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn t54_007_parallel_adds_from_one_get() {
    let w = Arc::new(world(json!({})).await);
    let c = connect(&w.slots, browser());
    let name = "test.fixture/optional-header";
    let shown = get(&w, &c.id, name, Some(json!({}))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(320)).await;
    let hash = shown["recipe_hash"].as_str().unwrap().to_owned();
    let tasks: Vec<_> = (0..8)
        .map(|i| {
            let (w, id, hash) = (w.clone(), c.id.clone(), hash.clone());
            tokio::spawn(async move {
                add(&w, &id, name, &hash, &format!("dup{i}"), json!({}))
                    .await
                    .is_ok()
            })
        })
        .collect();
    let mut ok = 0;
    for t in tasks {
        ok += t.await.unwrap() as u32;
    }
    assert_eq!(ok, 1, "{}", w.mcp());
    assert_eq!(w.mcp()["mcp"].as_object().unwrap().len(), 1);
}

/// T54-008: a local name that reads as an existing one without case, or starts with it and `_`, is refused
/// (tool names and permission patterns join them with `_`); a name that only shares letters is not.
#[tokio::test]
async fn t54_008_names_beside_an_existing_server() {
    let w = world(
        json!({"mcp": {"github": {"type": "remote", "url": "https://blog.fixture.test/gh"}}}),
    )
    .await;
    let c = connect(&w.slots, browser());
    let before = w.mcp_json();
    for local in ["GitHub", "GITHUB", "github_tools"] {
        let e = get_then_add(&w, &c.id, "test.fixture/plain", local, json!({}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "name_taken", "{local}");
    }
    assert_eq!(w.mcp_json(), before);
    get_then_add(&w, &c.id, "test.fixture/plain", "git_hub", json!({}))
        .await
        .unwrap();
}

/// T54-009: a provenance file that is not plain JSON, or is over 64 KiB, is never overwritten: the add is
/// refused, `mcp.json` keeps what it had, and the file keeps its bytes.
#[tokio::test]
async fn t54_009_an_unreadable_provenance_file_is_never_overwritten() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    get_then_add(&w, &c.id, "test.fixture/plain", "plain", json!({}))
        .await
        .unwrap();
    let file = w.dir.path().join("data/mcp-catalog.json");
    let huge = format!("{{\"servers\":{{}},\"pad\":\"{}\"}}", "x".repeat(70 * 1024));
    for garbage in ["{not json".to_owned(), huge] {
        std::fs::write(&file, &garbage).unwrap();
        let e = get_then_add(&w, &c.id, "test.fixture/optional-header", "opt", json!({}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "file_refused", "{e:?}");
        assert!(w.mcp()["mcp"].get("opt").is_none());
        let e = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "plain"}))
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "bad_name");
        assert!(w.mcp()["mcp"]["plain"].is_object());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), garbage);
    }
}

/// T54B: the page's add is the person's approval of what it wrote (a server of `mcp.json` starts
/// only once approved): the user trust store approves the entry as the engine will build it;
/// one written by anything else (here by hand) is not approved.
#[tokio::test]
async fn catalog_add_records_the_persons_approval() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    get_then_add(&w, &c.id, "test.fixture/plain", "plain", json!({}))
        .await
        .unwrap();
    let mut mcp = w.mcp();
    mcp["mcp"]["byhand"] = json!({"type": "remote", "url": "https://blog.fixture.test/mcp"});
    std::fs::write(w.global().join("mcp.json"), mcp.to_string()).unwrap();
    let loaded = hae_config::load(&hae_config::LoadOptions {
        cwd: w.dir.path().join("project"),
        global_dir: Some(w.global()),
        ..Default::default()
    })
    .unwrap();
    assert!(loaded.tool_mcp_servers.contains("plain"), "{loaded:?}");
    let ctx = hae_core::TrustContext::new(&loaded);
    let store = hae_core::TrustStore::user(Some(&w.dir.path().join("state")));
    let item =
        |name: &str| ctx.user_mcp(name, &loaded.config.mcp[name], &w.global().join("mcp.json"));
    assert!(store.approves(&item("plain")));
    assert!(!store.approves(&item("byhand")));
}

/// ST7a: a secret typed for a server of the registry keeps it the registry's: `catalog/remove` still takes it,
/// and its secret goes with it.
#[tokio::test]
async fn a_typed_secret_does_not_cut_a_server_from_its_registry_line() {
    let w = world(json!({})).await;
    let c = connect(&w.slots, browser());
    get_then_add(
        &w,
        &c.id,
        "io.github.alice/secret-header",
        "alice",
        json!({"Authorization": "MCP_FIXTURE_TOKEN"}),
    )
    .await
    .unwrap();
    let typed = json!({"path": ["mcp", "alice", "headers"], "name": "Authorization", "secret": "planted-st7a-registry"});
    let got = hae_host::settings::secret_set(&w.slots, &c.id, typed)
        .await
        .unwrap();
    assert_eq!(got["saved"], true, "{got}");
    let count = || {
        std::fs::read_dir(w.dir.path().join("data/secrets"))
            .unwrap()
            .count()
    };
    assert_eq!(count(), 1);
    let removed = hae_host::catalog::remove(&w.slots, &c.id, json!({"local_name": "alice"}))
        .await
        .unwrap();
    assert_eq!(removed["removed"], true);
    assert_eq!(count(), 0);
}
