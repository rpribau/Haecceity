//! fix-T90 (T90-003): a key written in the person's settings file closes that file to the model's
//! tools and commands, and the settings page, which never shows a held secret, works as before:
//! it reads and saves through the loader, not through the model's gate. HOME and every XDG folder
//! are the test's own; nothing is contacted.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::*;
use hae_host::{Slots, SlotsConfig};
use hae_protocol::wire::RpcError;
use serde_json::{Value, json};

type Change = (Value, Option<Value>);

const TOKEN: &str = "planted-T90-q7Vb2Nc8Lx";

struct World {
    dir: tempfile::TempDir,
    slots: Slots,
    options: hae_config::LoadOptions,
}

fn private(path: &std::path::Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

impl World {
    /// `files` (text) are written under the test's folder before the host starts.
    fn new(user: Value, files: &[(&str, String)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let mut user = user;
        user["learn"] = json!({"ledger": false});
        private(&dir.path().join("global/hae.jsonc"), &user.to_string());
        for (name, text) in files {
            private(&dir.path().join(name), text);
        }
        let vars: BTreeMap<String, String> = [
            ("HOME", "home"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
        ]
        .map(|(k, d)| (k.to_owned(), dir.path().join(d).display().to_string()))
        .into();
        let options = hae_config::LoadOptions {
            cwd: root.clone(),
            global_dir: Some(dir.path().join("global")),
            env: vars,
            cli_overrides: None,
        };
        let host = hae_host::Host::from_parts(
            hae_config::load(&options).unwrap(),
            Scripted::new(Vec::new()),
            root,
            Vec::new(),
            dir.path().join("data"),
            Some(dir.path().join("state")),
        )
        .unwrap()
        .with_reload(options.clone());
        Self {
            dir,
            slots: Slots::new(Arc::new(host), SlotsConfig::default()),
            options,
        }
    }
    fn path(&self, p: &str) -> std::path::PathBuf {
        self.dir.path().join(p)
    }
    fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.path(p)).unwrap_or_default()
    }
}

async fn get(w: &World, c: &str) -> Value {
    hae_host::settings::get(&w.slots, c, json!({}))
        .await
        .unwrap()
}

async fn set(w: &World, c: &str, changes: &[Change]) -> Result<Value, RpcError> {
    let got = get(w, c).await;
    let changes: Vec<Value> = changes
        .iter()
        .map(|(path, value)| {
            let h = got["rows"]
                .as_array()
                .unwrap()
                .iter()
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

#[tokio::test]
async fn a_key_written_in_the_settings_file_closes_it_to_the_model_and_the_page_keeps_working() {
    let w = World::new(json!({"provider": {"api_key": TOKEN}}), &[]);
    let file = w.path("global/hae.jsonc");
    let loaded = hae_config::load(&w.options).unwrap();
    assert_eq!(hae_core::note_secret_files(&loaded), vec![file.clone()]);
    let c = connect(&w.slots, browser());
    let got = get(&w, &c.id).await;
    assert!(!got["rows"].as_array().unwrap().is_empty(), "{got}");
    assert!(
        !got.to_string().contains(TOKEN),
        "the page was shown the key"
    );
    let saved = set(
        &w,
        &c.id,
        &[(json!(["compaction", "auto"]), Some(json!(false)))],
    )
    .await
    .unwrap();
    assert!(
        !saved.to_string().contains(TOKEN),
        "the page was shown the key"
    );
    let text = w.read("global/hae.jsonc");
    assert!(text.contains("\"auto\""), "{text}");
    assert!(
        text.contains(TOKEN),
        "the person's key was dropped by the save"
    );
    // Still closed after the save, and open again once the key is moved out.
    assert_eq!(
        hae_core::secret_files(&hae_config::load(&w.options).unwrap()),
        vec![file]
    );
    private(
        &w.path("global/hae.jsonc"),
        &json!({"learn": {"ledger": false}}).to_string(),
    );
    assert!(hae_core::secret_files(&hae_config::load(&w.options).unwrap()).is_empty());
}
