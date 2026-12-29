//! T134 (test-RT134): the names of the variables that hold a key, which every child of `hae` and a
//! terminal of the page lose (T30-004, T124-002), against the addresses T118-003 counts as secret.
//! A temporary config folder each, planted values only.

use std::path::Path;

use hae_config::{LoadOptions, load};

const PASS: &str = "T134PLANTEDGATEWAYPASS0042";
const KEY: &str = "T134PLANTEDSERVERKEY0042";

fn loaded(global: &str) -> hae_config::LoadedConfig {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let dir = tmp.path().join("global");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(Path::new(&dir).join("hae.json"), global).unwrap();
    load(&LoadOptions {
        cwd: repo,
        global_dir: Some(dir),
        env: [
            ("T134_GW_PASS".to_owned(), PASS.to_owned()),
            ("T134_MCP_KEY".to_owned(), KEY.to_owned()),
        ]
        .into(),
        cli_overrides: None,
    })
    .unwrap()
}

/// T118-003 counts the user info of a provider's `base_url` (and a remote server's address)
/// as a secret: the settings file is closed to the model and the value hidden in what it is shown.
/// When the person writes that secret as `{env:NAME}` (the way the guide gives for every key),
/// `NAME` must be among `key_names`, the list every child of `hae` (a `bash` command of the agent,
/// its jobs, hooks, servers) and every terminal of the page loses (it is: a guard).
#[test]
fn a_key_in_an_address_is_hidden_from_children() {
    let loaded = loaded(
        r#"{
            "providers": { "gw": { "base_url": "https://bot:{env:T134_GW_PASS}@gw.invalid/v1" } },
            "mcp": { "docs": { "type": "remote", "url": "https://docs.invalid/mcp?api_key={env:T134_MCP_KEY}" } }
        }"#,
    );
    let base = (loaded.config.provider_config("gw"))
        .map(|p| p.base_url)
        .unwrap_or_default();
    assert!(base.contains(PASS), "the address is read: {base}");
    let hidden: Vec<&String> = loaded.key_names.iter().collect();
    println!("T134 key_names: {hidden:?}");
    for name in ["T134_GW_PASS", "T134_MCP_KEY"] {
        assert!(
            loaded.key_names.contains(name),
            "{name} holds a secret of an address and is handed to every child: {hidden:?}"
        );
    }
}
