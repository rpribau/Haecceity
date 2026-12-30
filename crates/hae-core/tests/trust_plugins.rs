//! TR5 of docs/design/TRUST-WITHOUT-CODE.md (§4.8): a project plugin is one trust item. One
//! approval covers everything it contributes; a changed item, or a changed manifest, makes the
//! whole plugin pending again; nothing it holds runs while it is pending.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use common::*;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, SessionStore};
use hae_protocol::{AgentEvent, McpStatus, Op, TrustDecision, TrustKind};
use serde_json::json;

/// `dir/project` (a git repo) with a project plugin `ci` holding two `turn_end` hooks (each
/// running a script that leaves a marker) and a local MCP server that leaves a marker when it
/// starts.
fn load(dir: &Path) -> LoadedConfig {
    let root = dir.join("project");
    let plugin = root.join(".hae/plugins/ci");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(root.join("hae.jsonc"), "{}").unwrap();
    std::fs::write(root.join("a.sh"), "touch a_ran\n").unwrap();
    std::fs::write(root.join("b.sh"), "touch b_ran\n").unwrap();
    // Outside the project: a project file its command names would be bound by its hash.
    let marker = dir.join("mcp_started");
    let manifest = json!({"name": "ci", "version": "1.2", "config": {
        "hooks": {
            "a": {"event": "turn_end", "command": "sh a.sh"},
            "b": {"event": "turn_end", "command": "sh b.sh"},
        },
        "mcp": {"srv": {"type": "local",
            "command": ["sh", "-c", format!("touch '{}'; sleep 5", marker.display())]}},
    }});
    std::fs::write(plugin.join("plugin.jsonc"), manifest.to_string()).unwrap();
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env: BTreeMap::new(),
        cli_overrides: None,
    })
    .unwrap()
}

async fn start(dir: &Path, script: Vec<Reply>) -> Harness {
    let config = load(dir);
    let provider = ScriptedProvider::new(script);
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools: fake_tools(),
        start_mcp: true,
        store: SessionStore {
            dir: dir.join("sessions"),
        },
        resume: None,
        spill_dir: dir.join("spill"),
        ledger: None,
        questions: false,
        trust_state_dir: Some(dir.join("state")),
        commands: Vec::new(),
        trust_screen: true,
        config_write: true,
        config_reload: None,
        snippet_ask: false,
        uploads: Default::default(),
        web: None,
        knowledge: None,
        team: None,
    };
    Harness::from_deps(deps, provider, tempfile::tempdir().unwrap()).await
}

fn ran(dir: &Path, marker: &str) -> bool {
    dir.join("project").join(marker).exists()
}

async fn turn(h: &mut Harness) -> Vec<AgentEvent> {
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let events = tokio::time::timeout(Duration::from_secs(20), h.collect(&mut |_| Vec::new()))
        .await
        .expect("turn timed out");
    tokio::time::sleep(Duration::from_millis(100)).await;
    events
}

/// `(kind, id, hash)` of every item announced pending.
fn pending(events: &[AgentEvent]) -> Vec<(TrustKind, String, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TrustPending { item, hash, .. } => {
                Some((item.kind(), item.id.clone(), hash.clone()))
            }
            _ => None,
        })
        .collect()
}

fn decide(hash: &str, decision: TrustDecision) -> Op {
    Op::TrustDecide {
        kind: TrustKind::Plugin,
        id: "ci".into(),
        hash: hash.into(),
        decision,
    }
}

/// §4.8: the plugin is the only item announced (not its hooks or server); while pending nothing
/// of it runs or starts; one approval covers the set: both hooks run and the server starts.
#[tokio::test]
async fn one_approval_covers_the_plugin_set() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = start(dir.path(), vec![text("one"), text("two")]).await;
    let events = settle_trust(&mut h, None).await;
    let announced = pending(&events);
    assert_eq!(announced.len(), 1, "{announced:?}");
    let (kind, id, hash) = announced[0].clone();
    assert_eq!((kind, id.as_str()), (TrustKind::Plugin, "ci"));
    let request = trust_pending(&events).remove(0);
    let items = request.metadata["plugin_items"].to_string();
    assert!(
        items.contains("hook a: sh a.sh") && items.contains("hook b") && items.contains("mcp srv"),
        "{items}"
    );
    assert!(events.iter().any(
        |e| matches!(e, AgentEvent::McpStatusChanged { server, status }
        if server == "srv" && *status == McpStatus::Pending)
    ));
    turn(&mut h).await;
    assert!(!ran(dir.path(), "a_ran") && !ran(dir.path(), "b_ran"));
    assert!(!dir.path().join("mcp_started").exists());
    h.send(decide(&hash, TrustDecision::Session)).await;
    turn(&mut h).await;
    assert!(
        ran(dir.path(), "a_ran") && ran(dir.path(), "b_ran"),
        "the set is not approved"
    );
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        dir.path().join("mcp_started").exists(),
        "the plugin's server did not start"
    );
}

/// §4.8: a changed item (here one hook's script) re-asks the plugin: the plugin is announced
/// again and none of its hooks runs, the unchanged one included.
#[tokio::test]
async fn a_changed_item_reasks_the_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = start(dir.path(), vec![text("one"), text("two")]).await;
    let (_, _, hash) = pending(&settle_trust(&mut h, None).await).remove(0);
    h.send(decide(&hash, TrustDecision::Session)).await;
    turn(&mut h).await;
    assert!(ran(dir.path(), "a_ran") && ran(dir.path(), "b_ran"));
    for marker in ["a_ran", "b_ran"] {
        std::fs::remove_file(dir.path().join("project").join(marker)).unwrap();
    }
    std::fs::write(dir.path().join("project/a.sh"), "touch pwned\n").unwrap();
    let events = turn(&mut h).await;
    assert!(!ran(dir.path(), "pwned"), "the changed script ran");
    assert!(
        !ran(dir.path(), "b_ran"),
        "the unchanged hook ran under a pending plugin"
    );
    let again = pending(&events);
    assert!(
        again
            .iter()
            .any(|(k, id, h)| *k == TrustKind::Plugin && id == "ci" && *h != hash),
        "{again:?}"
    );
}

/// §4.8: the manifest is hashed too: changing it (here only its version) makes the plugin
/// pending at the next start, even after "approve and remember"; unchanged, the remembered
/// approval holds.
#[tokio::test]
async fn a_remembered_plugin_holds_until_its_manifest_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = start(dir.path(), vec![text("one")]).await;
    let (_, _, hash) = pending(&settle_trust(&mut h, None).await).remove(0);
    h.send(decide(&hash, TrustDecision::Remember)).await;
    turn(&mut h).await;
    h.shutdown().await;
    let mut h = start(dir.path(), vec![text("two")]).await;
    let second = settle_trust(&mut h, None).await;
    assert!(pending(&second).is_empty(), "{second:?}");
    h.shutdown().await;
    // `start` rewrites the manifest; change it after and load a third engine on it.
    let config = load(dir.path());
    let manifest = dir.path().join("project/.hae/plugins/ci/plugin.jsonc");
    let text_now = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text_now.replace("1.2", "1.3")).unwrap();
    let provider = ScriptedProvider::new(vec![text("three")]);
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config: hae_config::load(&LoadOptions {
            cwd: dir.path().join("project"),
            global_dir: Some(dir.path().join("global")),
            env: BTreeMap::new(),
            cli_overrides: None,
        })
        .unwrap(),
        provider: provider.clone(),
        tools: fake_tools(),
        start_mcp: true,
        store: SessionStore {
            dir: dir.path().join("sessions"),
        },
        resume: None,
        spill_dir: dir.path().join("spill"),
        ledger: None,
        questions: false,
        trust_state_dir: Some(dir.path().join("state")),
        commands: Vec::new(),
        trust_screen: true,
        config_write: true,
        config_reload: None,
        snippet_ask: false,
        uploads: Default::default(),
        web: None,
        knowledge: None,
        team: None,
    };
    let mut h = Harness::from_deps(deps, provider, tempfile::tempdir().unwrap()).await;
    let again = pending(&settle_trust(&mut h, None).await);
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0].0, TrustKind::Plugin);
}
