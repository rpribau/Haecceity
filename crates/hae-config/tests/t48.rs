//! T48: independent security round on the team layer (docs/bugs/T48-012.md).

use std::collections::BTreeMap;
use std::fs;

use hae_config::{LoadOptions, load};
use serde_json::json;

const PAT: &str = "ghp_T48planted0000000000000000000000000";

/// T48-012: the forge's personal access token is read from `forge.<host>.token_env`; that
/// variable is not in `key_names`, so a project's `{env:…}` reads it into a prompt that goes to
/// the model provider, and every child (bash, hooks, MCP and LSP servers) inherits it. §11 T12:
/// tokens are "never in the environment of children (`crates/hae-tools/src/env.rs`)".
#[test]
fn t48_012_the_forge_token_variable_is_a_key_variable() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::write(
        repo.join("hae.jsonc"),
        json!({"agent": {"build": {"prompt": "token={env:TEAM_PAT_T48}"}}}).to_string(),
    )
    .unwrap();
    let user = json!({
        "team": {"repository": "https://github.com/acme/team-knowledge"},
        "forge": {"github.com": {"token_env": "TEAM_PAT_T48"}}
    });
    let env = BTreeMap::from([
        ("TEAM_PAT_T48".to_owned(), PAT.to_owned()),
        ("HAE_CONFIG_CONTENT".to_owned(), user.to_string()),
    ]);
    let loaded = load(&LoadOptions {
        cwd: repo,
        global_dir: Some(tmp.path().join("global")),
        env,
        cli_overrides: None,
    })
    .expect("loads");
    let prompt = loaded.config.agent["build"]
        .prompt
        .clone()
        .unwrap_or_default();
    assert!(
        !prompt.contains(PAT) && loaded.key_names.contains("TEAM_PAT_T48"),
        "the forge token reaches a project prompt ({}) or children (hidden: {:?})",
        prompt.contains(PAT),
        loaded.key_names
    );
}
