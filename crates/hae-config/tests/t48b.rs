//! T48B's key-variable rule (T48-012, T48-018): a variable the person's own config feeds a
//! secret from is a key variable, by one rule: a `*_env` key, a `headers` object, a string under
//! a secret-shaped name, or the user info, query or fragment of a URL.

use std::collections::BTreeMap;
use std::fs;

use hae_config::{LoadOptions, load};
use serde_json::json;

#[test]
fn a_secret_is_a_key_variable_wherever_the_config_sends_it() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let user = json!({
        "mcp": {
            "a": {"type": "remote", "url": "https://u:{env:URL_PASS_T48B}@{env:URL_HOST_T48B}/mcp#{env:URL_FRAG_T48B}"},
            "b": {"type": "local", "command": ["x"], "environment": {"WORK_DIR": "{env:WORK_DIR_T48B}"}}
        },
        "lsp": {"servers": {"x": {"command": ["x"], "extensions": ["x"],
            "env": {"API_TOKEN": "{env:LSP_TOKEN_T48B}"}}}}
    });
    let env = BTreeMap::from([("HAE_CONFIG_CONTENT".to_owned(), user.to_string())]);
    let loaded = load(&LoadOptions {
        cwd: repo,
        global_dir: Some(tmp.path().join("global")),
        env,
        cli_overrides: None,
    })
    .expect("loads");
    for name in ["URL_PASS_T48B", "URL_FRAG_T48B", "LSP_TOKEN_T48B"] {
        assert!(loaded.key_names.contains(name), "{name} is a secret");
    }
    // A host and a value under a plain name are not secrets: projects and children keep them.
    for name in ["URL_HOST_T48B", "WORK_DIR_T48B"] {
        assert!(!loaded.key_names.contains(name), "{name} is not a secret");
    }
}

#[test]
fn a_url_keeps_its_secrets_where_safe_url_cuts_it() {
    use hae_protocol::text::{safe_url, url_secrets};
    let url = "https://me:pw@host:8443/p/q?key=k1#frag";
    assert_eq!(safe_url(url), "https://host:8443/p/q");
    assert_eq!(url_secrets(url), "me:pw?key=k1#frag");
    assert_eq!(url_secrets("https://host/p"), "");
    assert_eq!(url_secrets("no url ?key=x"), "");
}
