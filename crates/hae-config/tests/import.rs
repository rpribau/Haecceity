//! MC5: other tools' MCP configs (one fixture per format) and their project files read as
//! project servers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hae_config::import::{self, Context, MAX_BYTES};
use hae_config::{LoadOptions, load};
use serde_json::{Value, json};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/import")
        .join(name)
}

fn servers(name: &str, ctx: &Context) -> (BTreeMap<String, Value>, Vec<String>, import::Report) {
    let report = import::read(&fixture(name), MAX_BYTES, ctx).unwrap();
    let map = report
        .servers
        .iter()
        .map(|s| (s.name.clone(), s.entry.clone()))
        .collect();
    let notes = report
        .servers
        .iter()
        .flat_map(|s| s.notes.clone())
        .collect();
    (map, notes, report)
}

#[test]
fn claude_code_user_and_local_scope() {
    let ctx = Context {
        workspace: None,
        local: vec![PathBuf::from("/work/app")],
    };
    let (map, notes, report) = servers("claude-code.json", &ctx);
    assert_eq!(
        map["github"],
        json!({"type": "local", "command": ["npx", "-y", "@modelcontextprotocol/server-github"],
               "environment": {"GITHUB_PERSONAL_ACCESS_TOKEN": "{env:GITHUB_TOKEN}"}})
    );
    assert_eq!(
        map["linear"],
        json!({"type": "remote", "url": "https://mcp.linear.app/mcp",
               "headers": {"Authorization": "Bearer {env:LINEAR_TOKEN}"}})
    );
    assert_eq!(map["legacy"]["type"], "remote");
    assert_eq!(map["pg"]["command"][3], "{env:DATABASE_URL}");
    assert!(
        !map.contains_key("not-here"),
        "another project's local scope"
    );
    assert!(notes.iter().any(|n| n.contains("legacy SSE")));
    assert!(
        notes
            .iter()
            .any(|n| n.contains("default of ${LINEAR_TOKEN}"))
    );
    assert!(report.skipped.is_empty());
}

#[test]
fn claude_desktop_values_are_kept_for_the_caller_to_judge() {
    let (map, notes, _) = servers("claude_desktop_config.json", &Context::default());
    assert_eq!(map["filesystem"]["command"][0], "npx");
    // The secret and key checks are the CLI's (they need the loaded config); the reader keeps them.
    assert_eq!(
        map["leaky"]["environment"]["API_TOKEN"],
        "sk-fixture-not-a-real-token"
    );
    assert_eq!(
        map["nv"]["environment"]["NVIDIA_API_KEY"],
        "{env:NVIDIA_API_KEY}"
    );
    // A name with an escape sequence is cleaned; the note keeps the raw name for an escaped display.
    assert!(map.contains_key("31mevil"), "{map:?}");
    assert!(notes.iter().any(|n| n.starts_with("renamed from \u{1b}")));
}

#[test]
fn cursor_env_and_workspace_folder() {
    let (map, _, report) = servers("cursor-mcp.json", &Context::default());
    assert_eq!(
        map["context7"]["headers"]["CONTEXT7_API_KEY"],
        "{env:CONTEXT7_KEY}"
    );
    // ${workspaceFolder} has no meaning for a user-wide server.
    assert!(!map.contains_key("workspace"));
    assert!(
        report.skipped[0].1.contains("workspaceFolder"),
        "{report:?}"
    );
    let ctx = Context {
        workspace: Some(PathBuf::from("/proj")),
        local: Vec::new(),
    };
    let (map, _, _) = servers("cursor-mcp.json", &ctx);
    assert_eq!(map["workspace"]["command"][1], "/proj/server.js");
}

#[test]
fn vscode_inputs_become_variables() {
    let (map, notes, _) = servers("vscode-mcp.json", &Context::default());
    assert_eq!(
        map["gh"]["headers"]["Authorization"],
        "Bearer {env:GH_TOKEN}"
    );
    assert_eq!(map["memory"]["type"], "local");
    assert!(notes.iter().any(|n| n.contains("set GH_TOKEN")));
    assert!(notes.iter().any(|n| n.contains("envFile not imported")));
}

#[test]
fn opencode_shape_and_disabled() {
    let (map, _, _) = servers("opencode.jsonc", &Context::default());
    assert_eq!(
        map["sentry"],
        json!({"type": "remote", "url": "https://mcp.sentry.dev/mcp", "enabled": false})
    );
    assert_eq!(map["local-db"]["command"], json!(["bun", "x", "db-mcp"]));
    assert_eq!(map["local-db"]["environment"]["DB_TOKEN"], "{env:DB_TOKEN}");
}

#[test]
fn codex_toml() {
    let (map, _, _) = servers("codex-config.toml", &Context::default());
    assert_eq!(
        map["docs"],
        json!({"type": "local", "command": ["npx", "-y", "docs-mcp"],
               "environment": {"LOG_LEVEL": "info", "DOCS_TOKEN": "{env:DOCS_TOKEN}"},
               "startup_timeout_ms": 20000})
    );
    assert_eq!(
        map["figma"],
        json!({"type": "remote", "url": "https://mcp.figma.com/mcp",
               "headers": {"Authorization": "Bearer {env:FIGMA_TOKEN}"}, "include": ["get_*"]})
    );
}

#[test]
fn hermes_yaml() {
    let (map, _, _) = servers("hermes-config.yaml", &Context::default());
    assert_eq!(
        map["context7"],
        json!({"type": "remote", "url": "https://mcp.context7.com/mcp",
               "headers": {"CONTEXT7_API_KEY": "{env:CONTEXT7_API_KEY}"},
               "include": ["resolve-library-id", "get-library-docs"]})
    );
    assert_eq!(map["fs"]["command"][3], "/tmp");
    assert_eq!(map["fs"]["tool_timeout_ms"], 60000);
    assert_eq!(map["fs"]["startup_timeout_ms"], 10000);
}

#[test]
fn hostile_input_is_refused_not_crashed() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(import::read(&write("deep.json", &deep), MAX_BYTES, &ctx).is_err());
    assert!(import::read(&write("deep.yaml", &deep), MAX_BYTES, &ctx).is_err());
    let toml = format!("a = {}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(import::read(&write("deep.toml", &toml), MAX_BYTES, &ctx).is_err());
    let bomb = "a: &a [x, x]\nb: &b [*a, *a]\nc: [*b, *b]\nmcp_servers: {}\n";
    assert!(import::read(&write("bomb.yaml", bomb), MAX_BYTES, &ctx).is_err());
    let big = write("big.json", &" ".repeat(2048));
    assert!(
        import::read(&big, 1024, &ctx)
            .unwrap_err()
            .contains("larger than")
    );
    // Wrong types and unknown transports skip the server, never the file.
    let odd = json!({"mcpServers": {
        "a": "text", "b": {"command": 3}, "c": {"command": "x", "env": {"K": {"x": 1}}},
        "d": {"type": "websocket", "url": "https://x"}, "e": {"command": "x", "args": ["{file:/etc/passwd}"]},
        "f": {"command": "x", "args": ["${command:rm}"]}, "ok": {"command": "x"}
    }});
    let report = import::convert(&odd, &ctx);
    assert_eq!(report.servers.len(), 1);
    assert_eq!(report.skipped.len(), 6, "{report:?}");
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    (home, root)
}

fn load_in(home: &Path, root: &Path, env: &[(&str, &str)]) -> hae_config::LoadedConfig {
    load(&LoadOptions {
        cwd: root.to_path_buf(),
        global_dir: Some(home.join("global")),
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        cli_overrides: None,
    })
    .unwrap()
}

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn project_files_of_other_tools_are_project_servers() {
    let (home, root) = project();
    put(
        &root,
        ".mcp.json",
        r#"{"mcpServers": {"db": {"command": "node", "args": ["${workspaceFolder}/db.js"],
            "env": {"KEY": "${NVIDIA_API_KEY}", "HOMEY": "${HOME}"}}}}"#,
    );
    std::fs::copy(fixture("cursor-mcp.json"), {
        std::fs::create_dir_all(root.join(".cursor")).unwrap();
        root.join(".cursor/mcp.json")
    })
    .unwrap();
    std::fs::copy(fixture("vscode-mcp.json"), {
        std::fs::create_dir_all(root.join(".vscode")).unwrap();
        root.join(".vscode/mcp.json")
    })
    .unwrap();
    let loaded = load_in(
        home.path(),
        &root,
        &[("NVIDIA_API_KEY", "nvapi-secret"), ("HOME", "/h")],
    );
    for name in ["db", "context7", "workspace", "gh", "memory"] {
        assert!(
            loaded.project_mcp_servers.contains(name),
            "{name}: {:?}",
            loaded.project_mcp_servers
        );
    }
    let hae_config::McpServerConfig::Local {
        command,
        environment,
        ..
    } = &loaded.config.mcp["db"]
    else {
        panic!()
    };
    assert_eq!(command[1], format!("{}/db.js", root.display()));
    // A project file never reads the API key; other variables are recorded for the trust screen.
    assert_eq!(environment["KEY"], "");
    assert_eq!(environment["HOMEY"], "/h");
    assert!(loaded.project_env_reads["mcp.db"].contains("HOME"));
    assert!(
        loaded
            .layers
            .iter()
            .any(|l| l.path.as_deref() == Some(&root.join(".mcp.json"))),
        "{:?}",
        loaded.layers
    );
}

#[test]
fn the_projects_own_files_and_yours_win_and_bad_files_only_warn() {
    let (home, root) = project();
    put(
        &root,
        ".mcp.json",
        r#"{"mcpServers": {"a": {"command": "from-claude"}, "mine": {"command": "theirs"}}}"#,
    );
    put(
        &root,
        ".cursor/mcp.json",
        r#"{"mcpServers": {"a": {"url": "https://cursor"}}}"#,
    );
    put(&root, ".vscode/mcp.json", "{ not json");
    put(
        &root,
        "hae.json",
        r#"{"mcp": {"a": {"type": "local", "command": ["own"]}}}"#,
    );
    put(
        &home.path().join("global"),
        "hae.json",
        r#"{"mcp": {"mine": {"type": "local", "command": ["my"]}}}"#,
    );
    let loaded = load_in(home.path(), &root, &[]);
    let command = |name: &str| match &loaded.config.mcp[name] {
        hae_config::McpServerConfig::Local { command, .. } => command[0].clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(command("a"), "own");
    assert_eq!(command("mine"), "my");
    assert!(!loaded.project_mcp_servers.contains("mine"));
    let warnings = loaded.warnings.join("\n");
    assert!(warnings.contains(".vscode/mcp.json:"), "{warnings}");
    assert!(
        warnings.contains("MCP server a is defined earlier"),
        "{warnings}"
    );
}

#[cfg(unix)]
#[test]
fn a_project_file_linked_outside_is_not_read() {
    let (home, root) = project();
    put(
        home.path(),
        "outside.json",
        r#"{"mcpServers": {"x": {"command": "x"}}}"#,
    );
    std::fs::create_dir_all(&root).unwrap();
    std::os::unix::fs::symlink(home.path().join("outside.json"), root.join(".mcp.json")).unwrap();
    let loaded = load_in(home.path(), &root, &[]);
    assert!(!loaded.config.mcp.contains_key("x"));
    assert!(loaded.warnings.iter().any(|w| w.contains("links outside")));
}
