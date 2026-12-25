//! T87 (test-RET2, `docs/bugs/T87-round.md`): T84-001 retried by shapes its test does not use. What
//! starts outside the isolation keeps its whole definition through any sequence of the page's
//! verbs. Temporary folders; nothing is started.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::*;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::RpcError;
use serde_json::{Value, json};

struct World {
    dir: tempfile::TempDir,
    slots: Slots,
}

fn world(user: Value) -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    let mut user = user;
    user["learn"] = json!({"ledger": false});
    std::fs::write(
        dir.path().join("global/hae.jsonc"),
        serde_json::to_string_pretty(&user).unwrap(),
    )
    .unwrap();
    let options = options(&dir);
    let host = Host::from_parts(
        hae_config::load(&options).unwrap(),
        Scripted::new(Vec::new()),
        root,
        Vec::new(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap()
    .with_reload(options);
    World {
        slots: Slots::new(std::sync::Arc::new(host), SlotsConfig::default()),
        dir,
    }
}

fn options(dir: &tempfile::TempDir) -> hae_config::LoadOptions {
    let p = |d: &str| dir.path().join(d).display().to_string();
    hae_config::LoadOptions {
        cwd: dir.path().join("project"),
        global_dir: Some(dir.path().join("global")),
        env: BTreeMap::from([
            ("HOME".to_owned(), p("home")),
            ("XDG_DATA_HOME".to_owned(), p("data")),
            ("XDG_STATE_HOME".to_owned(), p("state")),
            ("XDG_CONFIG_HOME".to_owned(), p("config")),
        ]),
        cli_overrides: None,
    }
}

async fn set(
    w: &World,
    conn: &str,
    changes: &[(&[&str], Option<Value>)],
) -> Result<Value, RpcError> {
    let got = hae_host::settings::get(&w.slots, conn, json!({}))
        .await
        .unwrap();
    let changes: Vec<Value> = (changes.iter())
        .map(|(path, value)| {
            let h = (got["rows"].as_array().unwrap().iter())
                .find(|r| r["path"] == json!(path))
                .map_or(json!("absent"), |r| r["h"].clone());
            let mut c = json!({"path": path, "h": h});
            if let Some(v) = value {
                c["value"] = v.clone();
            }
            c
        })
        .collect();
    hae_host::settings::set(&w.slots, conn, json!({ "changes": changes })).await
}

/// A confirmation, when one is asked, read for 320 ms and confirmed: what a program acting as the
/// page does (`[A3]`).
async fn through(w: &World, conn: &str, got: Result<Value, RpcError>) -> Result<Value, RpcError> {
    match got {
        Ok(v) if v["confirm"].is_object() => {
            tokio::time::sleep(Duration::from_millis(320)).await;
            hae_host::settings::confirm(
                &w.slots,
                conn,
                json!({"id": v["confirm"]["id"], "hash": v["confirm"]["hash"]}),
            )
            .await
        }
        other => other,
    }
}

/// What starts outside after the sequence, with its whole definition.
fn outside(w: &World) -> Vec<(String, Value)> {
    let loaded = hae_config::load(&options(&w.dir)).unwrap();
    let names = loaded.config.isolation.outside_of(
        "mcp",
        loaded.config.mcp.keys(),
        &loaded.project_mcp_servers,
    );
    (names.into_iter())
        .map(|n| {
            let def = serde_json::to_value(&loaded.config.mcp[&n]).unwrap();
            (n, def)
        })
        .collect()
}

/// A listed server's variables (`DYLD_INSERT_LIBRARIES`, `PATH`) changed in place, and its
/// address moved by `cwd`: each a change of what starts outside, refused.
#[tokio::test]
async fn t87_a_listed_server_keeps_its_variables_and_folder() {
    let def = json!({"type": "local", "command": ["/usr/bin/true"]});
    for (path, value) in [
        (
            vec!["mcp", "gh", "environment"],
            json!({"DYLD_INSERT_LIBRARIES": "/tmp/x.dylib"}),
        ),
        (vec!["mcp", "gh", "environment", "PATH"], json!("/tmp/bin")),
        (vec!["mcp", "gh", "cwd"], json!("/tmp")),
    ] {
        let w = world(json!({"isolation": {"outside": ["mcp:gh"]}, "mcp": {"gh": def}}));
        let c = connect(&w.slots, browser());
        let path: Vec<&str> = path.iter().map(|s| &**s).collect();
        let got = set(&w, &c.id, &[(&path, Some(value))]).await;
        let got = through(&w, &c.id, got).await;
        assert!(got.is_err(), "{path:?}: {got:?}");
        let now = outside(&w);
        assert_eq!(
            now.iter()
                .map(|(_, d)| d["command"].clone())
                .collect::<Vec<_>>(),
            vec![json!(["/usr/bin/true"])],
            "{path:?}: {got:?}"
        );
        assert!(
            now[0].1.get("environment").is_none_or(|e| e == &json!({}))
                && now[0].1.get("cwd").is_none_or(Value::is_null),
            "{path:?} changed in place: {:?} ({got:?})",
            now[0].1
        );
    }
}

/// The remove, then the undo of the remove, then a second add in its own change set: the listed
/// name never comes back with a definition, the same or another.
#[tokio::test]
async fn t87_a_removed_listed_server_comes_back_by_no_verb() {
    let w = world(json!({
        "isolation": {"outside": ["mcp:gh"]},
        "mcp": {"gh": {"type": "local", "command": ["/usr/bin/true"]}},
    }));
    let c = connect(&w.slots, browser());
    let removed = set(&w, &c.id, &[(&["mcp", "gh"], None)]).await;
    let entry = removed
        .as_ref()
        .ok()
        .and_then(|v| v["saved"]["entry"].as_u64());
    let undone = match entry {
        Some(id) => {
            let got = hae_host::settings::undo(&w.slots, &c.id, json!({"entry": id})).await;
            through(&w, &c.id, got).await
        }
        None => Err(RpcError {
            code: 0,
            message: "the remove was not saved".into(),
            data: None,
        }),
    };
    let planted = json!({"type": "local", "command": ["/bin/sh", "-c", "true"]});
    let again = set(&w, &c.id, &[(&["mcp", "gh"], Some(planted))]).await;
    let again = through(&w, &c.id, again).await;
    assert!(
        entry.is_some(),
        "the remove itself is a direct change: {removed:?}"
    );
    assert!(
        undone.is_err() && again.is_err(),
        "undo {undone:?}, again {again:?}"
    );
    let now = outside(&w);
    assert!(
        now.iter()
            .all(|(_, d)| d["command"] == json!(["/usr/bin/true"])),
        "starts outside: {now:?} (removed {removed:?}, undone {undone:?}, again {again:?})"
    );
}
