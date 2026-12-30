//! T148 (the last security retest of 0.3.2): fix-T143's rules and keys from the settings page, by
//! roads its own tests (`settings_t143.rs`) do not take: a part of a rules list, a whole agent, a
//! Reset, an Undo, and the mode cycle's key by other spellings. Through the real
//! `hae_host::settings::{get, set, undo}` on temporary folders (HOME and every XDG folder the test's
//! own); nothing outside this machine is contacted. The harness is `settings_t143.rs`'s.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::*;
use hae_host::{Slots, SlotsConfig};
use hae_protocol::PermissionAction;
use hae_protocol::wire::{RpcError, codes};
use serde_json::{Value, json};

type Change = (Value, Option<Value>);

struct World {
    dir: tempfile::TempDir,
    slots: Slots,
}

impl World {
    fn new(user: Value) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let mut user = user;
        user["learn"] = json!({"ledger": false});
        user["knowledge"] = json!({"enabled": false});
        let file = dir.path().join("global/hae.jsonc");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, user.to_string()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut vars: BTreeMap<String, String> = [
            ("HOME", "home"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
        ]
        .map(|(k, d)| (k.to_owned(), dir.path().join(d).display().to_string()))
        .into();
        vars.insert("HAE_NO_REAL_CLAUDE".into(), "1".into());
        let options = hae_config::LoadOptions {
            cwd: root.clone(),
            global_dir: Some(dir.path().join("global")),
            env: vars,
            cli_overrides: None,
        };
        let loaded = hae_config::load(&options).unwrap();
        let set = hae_host::providers(&loaded, &options);
        let host = hae_host::Host::setup_in(
            loaded,
            set,
            root,
            Vec::new(),
            dir.path().join("data/hae"),
            Some(dir.path().join("state")),
        )
        .unwrap()
        .with_reload(options);
        Self {
            dir,
            slots: Slots::new(Arc::new(host), SlotsConfig::default()),
        }
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("global/hae.jsonc")).unwrap_or_default()
    }

    /// What `agent` decides now for `tool` on `input`.
    fn decides(&self, agent: &str, tool: &str, input: &str) -> PermissionAction {
        let loaded = self.slots.host().current();
        let (agents, _) = hae_core::resolve_agents(&loaded.config).unwrap();
        hae_core::evaluate(tool, input, &[&agents[agent].permission])
    }
}

fn reason(e: &RpcError) -> String {
    match e.code == codes::SETTINGS_REFUSED {
        true => e.data.as_ref().unwrap()["reason"]
            .as_str()
            .unwrap()
            .to_owned(),
        false => format!("{e:?}"),
    }
}

/// `get`, then a set of `changes` (`None` removes), each with the `h` served.
async fn set(w: &World, c: &str, changes: &[Change]) -> Result<Value, RpcError> {
    let got = hae_host::settings::get(&w.slots, c, json!({}))
        .await
        .unwrap();
    let changes: Vec<Value> = changes
        .iter()
        .map(|(path, value)| {
            let h = (got["rows"].as_array().unwrap().iter())
                .find(|r| r["path"] == *path)
                .map_or(json!("absent"), |r| r["h"].clone());
            let mut one = json!({"path": path, "h": h});
            if let Some(v) = value {
                one["value"] = v.clone();
            }
            one
        })
        .collect();
    hae_host::settings::set(&w.slots, c, json!({"changes": changes})).await
}

/// What a set does: `confirm`, `saved at once`, or the refusal's reason.
async fn class_of(w: &World, change: Change) -> String {
    let c = connect(&w.slots, browser());
    match set(w, &c.id, &[change]).await {
        Ok(v) if v["confirm"].is_object() => "confirm".to_owned(),
        Ok(_) => "saved at once".to_owned(),
        Err(e) => reason(&e),
    }
}

/// Held: your "Never allow" (`bash rm *`) is undone with no question by no other road than the ones
/// `settings_t143.rs` tries: a part of the list, a whole agent, the agents' map, a new agent, a Reset
/// of the list.
#[tokio::test]
async fn t148_no_other_road_undoes_your_never_allow_unasked() {
    let user = json!({
        "permission": {"bash": {"rm *": "deny"}},
        "agent": {"rev": {"description": "r", "mode": "primary"}}
    });
    let loose = json!({"bash": {"rm *": "allow"}});
    let roads: Vec<(&str, Change)> = vec![
        (
            "build",
            (
                json!(["permission", "bash"]),
                Some(json!({"rm *": "allow"})),
            ),
        ),
        (
            "build",
            (json!(["permission", "bash", "rm *"]), Some(json!("allow"))),
        ),
        ("build", (json!(["permission"]), None)),
        (
            "build",
            (json!(["permission"]), Some(json!({"bash": "allow"}))),
        ),
        (
            "rev",
            (
                json!(["agent", "rev"]),
                Some(json!({"description": "r", "mode": "primary", "permission": loose})),
            ),
        ),
        (
            "rev",
            (
                json!(["agent"]),
                Some(json!({"rev": {"description": "r", "mode": "primary", "permission": loose}})),
            ),
        ),
        (
            "new1",
            (
                json!(["agent", "new1"]),
                Some(json!({"description": "n", "mode": "primary", "permission": loose})),
            ),
        ),
        (
            "rev",
            (
                json!(["agent", "rev", "permission", "bash"]),
                Some(json!("allow")),
            ),
        ),
    ];
    let mut open = Vec::new();
    for (agent, change) in roads {
        let w = World::new(user.clone());
        assert_eq!(
            w.decides("build", "bash", "rm -rf ~/work"),
            PermissionAction::Deny
        );
        let got = class_of(&w, change.clone()).await;
        let known = agent == "build" || w.slots.host().current().config.agent.contains_key(agent);
        let now = known.then(|| w.decides(agent, "bash", "rm -rf ~/work"));
        if got == "saved at once" && now.is_some_and(|n| n != PermissionAction::Deny) {
            open.push(format!(
                "{change:?}: saved at once, `rm -rf ~/work` now {now:?}"
            ));
        }
    }
    assert!(open.is_empty(), "\n{}", open.join("\n"));
}

/// Held: the Undo of a change that tightened your rules (a deny added, saved at once) loosens them,
/// and asks first.
#[tokio::test]
async fn t148_the_undo_of_a_tightening_asks() {
    let w = World::new(json!({"permission": {"bash": {"rm *": "deny"}}}));
    let c = connect(&w.slots, browser()).id;
    let tighter = json!({"bash": {"rm *": "deny", "curl *": "deny"}});
    let got = set(&w, &c, &[(json!(["permission"]), Some(tighter))])
        .await
        .unwrap();
    assert!(got["confirm"].is_null(), "a deny added is direct: {got}");
    let entry = got["saved"]["entry"].as_u64().unwrap();
    assert_eq!(w.decides("build", "bash", "curl x"), PermissionAction::Deny);
    let before = w.file();
    let c = connect(&w.slots, browser()).id;
    hae_host::settings::get(&w.slots, &c, json!({}))
        .await
        .unwrap();
    let undone = hae_host::settings::undo(&w.slots, &c, json!({"entry": entry})).await;
    let asked = undone.as_ref().is_ok_and(|v| v["confirm"].is_object()) || undone.is_err();
    assert!(
        asked && w.file() == before,
        "the undo loosened your rules with no question: {undone:?}, `curl x` now {:?}",
        w.decides("build", "bash", "curl x")
    );
}

/// Held (T143-004 by other spellings): the key the person sends or scrolls with, or a letter they
/// type, never takes the mode cycle with no question: a part of the map, the whole `tui` object,
/// another case, a letter.
#[tokio::test]
async fn t148_the_mode_cycle_takes_no_key_unasked_by_another_spelling() {
    let w = World::new(json!({}));
    let mut open = Vec::new();
    for change in [
        (
            json!(["tui", "keybinds", "mode_cycle"]),
            Some(json!("shift+tab,pagedown")),
        ),
        (
            json!(["tui"]),
            Some(json!({"keybinds": {"mode_cycle": "shift+tab,enter"}})),
        ),
        (
            json!(["tui", "keybinds"]),
            Some(json!({"mode_cycle": "Shift+Tab,PageDown"})),
        ),
        (
            json!(["tui", "keybinds"]),
            Some(json!({"mode_cycle": "shift+tab, return"})),
        ),
        (
            json!(["tui", "keybinds"]),
            Some(json!({"mode_cycle": "shift+tab,e"})),
        ),
        (
            json!(["tui", "keybinds"]),
            Some(json!({"mode_cycle": "space"})),
        ),
    ] {
        let got = class_of(&w, change.clone()).await;
        if got == "saved at once" {
            open.push(format!("{change:?}"));
        }
    }
    assert!(open.is_empty(), "saved at once:\n{}", open.join("\n"));
}
