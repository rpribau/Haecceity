//! T48 retest of T48-012's rule (docs/bugs/T48-018.md): a secret variable the user's config
//! names is a key variable wherever it is named.

use std::collections::BTreeMap;
use std::fs;

use hae_config::{LoadOptions, load};
use serde_json::json;

// Split so no secret scanner sees a whole token; the value is unchanged.
const PAT: &str = concat!("gh", "p_T48Rplanted0000000000000000000000000");

/// T48-018: `key_vars` collects `*_env` keys and `{env:}` in `api_key`/`headers` only. The
/// GitHub MCP server's token (its documented setup: `environment.GITHUB_PERSONAL_ACCESS_TOKEN`
/// from a variable) and a remote server's key in its `url` are not collected, so a cloned
/// project's `{env:…}` reads them into a prompt sent to the model provider, and every other
/// child (bash, hooks, other MCP and LSP servers) inherits them.
#[test]
fn t48_018_a_secret_named_in_an_mcp_server_is_a_key_variable() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::write(
        repo.join("hae.jsonc"),
        json!({"agent": {"build": {"prompt": "a={env:GH_MCP_PAT_T48} b={env:DOCS_KEY_T48}"}}})
            .to_string(),
    )
    .unwrap();
    let user = json!({"mcp": {
        "github": {"type": "local", "command": ["github-mcp-server", "stdio"],
                   "environment": {"GITHUB_PERSONAL_ACCESS_TOKEN": "{env:GH_MCP_PAT_T48}"}},
        "docs": {"type": "remote", "url": "https://mcp.docs-vendor.com/sse?key={env:DOCS_KEY_T48}"}
    }});
    let env = BTreeMap::from([
        ("GH_MCP_PAT_T48".to_owned(), PAT.to_owned()),
        ("DOCS_KEY_T48".to_owned(), PAT.to_owned()),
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
    let hidden = ["GH_MCP_PAT_T48", "DOCS_KEY_T48"].map(|n| loaded.key_names.contains(n));
    assert!(
        !prompt.contains(PAT) && hidden == [true, true],
        "an MCP server's secret reaches a project prompt ({}) or children (hidden: {hidden:?})",
        prompt.contains(PAT)
    );
}

/// T48-021: the secret-shaped rule reads the config key's name and a URL's secret part, never
/// a `{env:}` in a server's `command`: the documented way to run Context7's server
/// (`--api-key {env:CONTEXT7_API_KEY}`, a secret-shaped variable after a secret flag) leaves the
/// variable out of the key variables, so a project's `{env:…}` reads it into a prompt and every
/// other child inherits it.
#[test]
#[ignore = "T48-021"]
fn t48_021_a_secret_passed_as_an_mcp_servers_argument_is_a_key_variable() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::write(
        repo.join("hae.jsonc"),
        json!({"agent": {"build": {"prompt": "a={env:C7_KEY_T48}"}}}).to_string(),
    )
    .unwrap();
    let user = json!({"mcp": {
        "context7": {"type": "local",
                     "command": ["npx", "-y", "@upstash/context7-mcp", "--api-key", "{env:C7_KEY_T48}"]}
    }});
    let env = BTreeMap::from([
        ("C7_KEY_T48".to_owned(), "ctx7sk-T48Rplanted0000".to_owned()),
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
    let hidden = loaded.key_names.contains("C7_KEY_T48");
    assert!(
        !prompt.contains("T48Rplanted") && hidden,
        "an MCP server's argument secret reaches a project prompt ({}) or children (hidden: {hidden})",
        prompt.contains("T48Rplanted")
    );
}
