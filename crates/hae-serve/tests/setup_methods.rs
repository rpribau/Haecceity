//! The set-up verbs over the wire (`setup/status`, `local`, `models`, `key_set`, `key_remove`;
//! 0.3.1 §5.4, §2.2) and their gate: stdio answers `OP_NOT_ALLOWED` to every one; the two key
//! methods need a paired browser a person reads with the trust screen, not auto-responding; a
//! refusal never quotes the key. This file is FR2's (`docs/design/V0.3.1.md` §7.2).

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use hae_host::{ConnectionInfo, Host, Slots, SlotsConfig};
use hae_protocol::wire::codes;
use hae_serve::Server;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PLANTED: &str = "planted-key-3Rt8Vb2Nq6Ws";

/// Slots over a set-up host on temporary folders, with an environment of the test's own.
fn slots(dir: &std::path::Path) -> Slots {
    let project = dir.join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(
        dir.join("global/hae.jsonc"),
        r#"{"learn": {"ledger": false}, "knowledge": {"enabled": false}}"#,
    )
    .unwrap();
    let p = |d: &str| dir.join(d).display().to_string();
    let env = BTreeMap::from([
        ("HOME".to_owned(), p("home")),
        ("XDG_DATA_HOME".to_owned(), p("data")),
        ("PATH".to_owned(), p("bin")),
        ("HAE_NO_REAL_CLAUDE".to_owned(), "1".to_owned()),
    ]);
    let load = hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(dir.join("global")),
        env,
        cli_overrides: None,
    };
    let loaded = hae_config::load(&load).unwrap();
    let set = hae_host::providers(&loaded, &load);
    let host = Host::setup_in(
        loaded,
        set,
        project,
        hae_serve::web_commands(),
        dir.join("data/hae"),
        Some(dir.join("state")),
    )
    .unwrap();
    Slots::new(Arc::new(host), SlotsConfig::default())
}

fn server(dir: &std::path::Path) -> Arc<Server> {
    Server::with_slots(common::options(0), Arc::new(|_| {}), slots(dir))
}

/// Sends each line over a stdio connection and returns the answer to each, in order.
async fn answers(server: &Arc<Server>, requests: &[Value]) -> Vec<Value> {
    let (mut tx, server_in) = tokio::io::duplex(1 << 20);
    let (server_out, client_out) = tokio::io::duplex(1 << 20);
    tokio::spawn(hae_serve::stdio::serve_stdio(
        server.clone(),
        BufReader::new(server_in),
        server_out,
    ));
    let mut lines = BufReader::new(client_out).lines();
    let mut out = Vec::new();
    for request in requests {
        tx.write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        let line = tokio::time::timeout(Duration::from_secs(10), lines.next_line())
            .await
            .expect("an answer within 10 s")
            .unwrap()
            .expect("the server closed");
        out.push(serde_json::from_str(&line).unwrap());
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_reaches_no_set_up_verb() {
    let dir = tempfile::tempdir().unwrap();
    let server = server(dir.path());
    let mut requests = vec![json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}})];
    for (i, (method, params)) in [
        ("setup/status", json!({})),
        ("setup/local", json!({})),
        ("setup/models", json!({"provider": "nvidia"})),
        (
            "setup/key_set",
            json!({"provider": "openai", "key": PLANTED, "check": false}),
        ),
        ("setup/key_remove", json!({"provider": "openai"})),
    ]
    .into_iter()
    .enumerate()
    {
        requests.push(json!({"jsonrpc": "2.0", "id": i + 2, "method": method, "params": params}));
    }
    let got = answers(&server, &requests).await;
    assert!(got[0]["result"]["setup_needed"].is_null(), "{}", got[0]);
    for (request, answer) in requests.iter().zip(&got).skip(1) {
        assert_eq!(answer["id"], request["id"], "{answer}");
        assert_eq!(
            answer["error"]["code"],
            json!(codes::OP_NOT_ALLOWED),
            "{}: {answer}",
            request["method"]
        );
        // R11: a refusal never echoes the key it was sent.
        assert!(!answer.to_string().contains(PLANTED), "{answer}");
    }
    assert!(!dir.path().join("data/hae/model-keys").exists());
}

fn browser() -> ConnectionInfo {
    ConnectionInfo {
        paired: true,
        interactive: true,
        trust_screen: true,
        auto_respond: false,
    }
}

fn reason(answer: &Result<Value, hae_protocol::wire::RpcError>) -> String {
    let e = answer.as_ref().unwrap_err();
    assert!(!format!("{e:?}").contains(PLANTED), "{e:?}");
    assert_eq!(e.code, codes::SETUP_REFUSED, "{e:?}");
    e.data.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_paired_browser_with_the_trust_screen_sets_a_key() {
    let dir = tempfile::tempdir().unwrap();
    let slots = slots(dir.path());
    let key = json!({"provider": "openai", "key": PLANTED, "check": false});
    for info in [
        ConnectionInfo {
            auto_respond: true,
            ..browser()
        },
        ConnectionInfo {
            trust_screen: false,
            ..browser()
        },
        ConnectionInfo {
            interactive: false,
            ..browser()
        },
    ] {
        let (conn, _rx) = slots.connect(info.clone());
        let got = hae_host::setup::key_set(&slots, &conn, key.clone()).await;
        assert_eq!(reason(&got), "not_paired", "{info:?}");
        let got = hae_host::setup::key_remove(&slots, &conn, json!({"provider": "openai"})).await;
        assert_eq!(reason(&got), "not_paired", "{info:?}");
        // Status is any paired connection's.
        assert!(
            hae_host::setup::status(&slots, &conn, json!({}))
                .await
                .is_ok()
        );
    }
    let (conn, _rx) = slots.connect(ConnectionInfo {
        interactive: false,
        ..browser()
    });
    let got = hae_host::setup::models(&slots, &conn, json!({"provider": "nvidia"})).await;
    assert_eq!(got.unwrap_err().code, codes::OP_NOT_ALLOWED);
    assert!(!dir.path().join("data/hae/model-keys").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_refusals_of_key_set() {
    let dir = tempfile::tempdir().unwrap();
    let slots = slots(dir.path());
    let (conn, _rx) = slots.connect(browser());
    let set =
        |provider: &str, key: Value| json!({"provider": provider, "key": key, "check": false});
    let cases = [
        (set("acme", json!(PLANTED)), "unknown_provider"),
        (set("ollama", json!(PLANTED)), "no_key_needed"),
        (set("openai", json!("")), "bad_key"),
        (set("openai", json!("k".repeat(600))), "bad_key"),
        (
            set("openai", json!(format!("{PLANTED}\nsecond-line"))),
            "bad_key",
        ),
    ];
    for (params, want) in cases {
        let got = hae_host::setup::key_set(&slots, &conn, params.clone()).await;
        assert_eq!(reason(&got), want, "{params}");
    }
    // A key of the wrong type, or a field too many: the fixed sentence, never serde's words.
    for params in [
        json!({"provider": "openai", "key": 7_123_456_789_u64, "check": false}),
        json!({"provider": "openai", "key": [PLANTED], "check": false}),
        json!({"provider": "openai", "key": PLANTED}),
    ] {
        let e = hae_host::setup::key_set(&slots, &conn, params.clone())
            .await
            .unwrap_err();
        assert_eq!(e.code, codes::INVALID_PARAMS, "{params}");
        let text = format!("{e:?}");
        assert!(
            !text.contains(PLANTED) && !text.contains("7123456789"),
            "{text}"
        );
        assert!(
            e.message.starts_with("invalid params: setup/key_set takes"),
            "{text}"
        );
    }
    let e = hae_host::setup::models(&slots, &conn, json!({"provider": "acme"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::INVALID_PARAMS);
    assert!(!dir.path().join("data/hae/model-keys/keys.json").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_browser_saves_and_removes_a_key_and_status_shows_its_source_only() {
    let dir = tempfile::tempdir().unwrap();
    let slots = slots(dir.path());
    let (conn, _rx) = slots.connect(browser());
    let saved = hae_host::setup::key_set(
        &slots,
        &conn,
        json!({"provider": "openai", "key": format!("  {PLANTED}\n"), "check": false}),
    )
    .await
    .unwrap();
    assert_eq!(saved, json!({"saved": true}));
    let file = dir.path().join("data/hae/model-keys/keys.json");
    assert!(std::fs::read_to_string(&file).unwrap().contains(PLANTED));
    let status = hae_host::setup::status(&slots, &conn, json!({}))
        .await
        .unwrap();
    assert!(!status.to_string().contains(PLANTED), "{status}");
    let openai = status["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "openai")
        .unwrap();
    assert_eq!(openai["key_source"], "file");
    assert_eq!(
        status["key_file"],
        json!(file.display().to_string()),
        "{status}"
    );
    let removed = hae_host::setup::key_remove(&slots, &conn, json!({"provider": "openai"}))
        .await
        .unwrap();
    assert_eq!(removed["removed"], true);
    assert_eq!(removed["provider"]["key"], "not_set");
    assert!(!file.exists());
}
