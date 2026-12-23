//! T48-012 through the real binary: the forge's token variable (`forge.<host>.token_env`) is
//! a key variable, so no child hae starts inherits it: the model's bash, a hook, an MCP
//! server and an LSP server.
#![cfg(unix)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

const VAR: &str = "TEAM_PAT_T48B";
const PAT: &str = "ghp_T48Bplanted000000000000000000000000";

#[tokio::test(flavor = "multi_thread")]
async fn t48_012_no_child_inherits_the_forge_token() {
    let p = Project::new();
    let dump = |file: &str| format!("echo ${{{VAR}-unset}} > '{}'", p.path(file).display());
    // The MCP and language servers are started in the background and a headless run may end
    // before they run, so the bash call (run before the run ends) waits for their files: the
    // event itself, with a generous deadline as the hang guard.
    let wait = format!(
        "i=0; until [ -f '{}' ] && [ -f '{}' ] || [ $i -ge 600 ]; do sleep 0.1; i=$((i+1)); done; {}",
        p.path("lsp.out").display(),
        p.path("mcp.out").display(),
        dump("bash.out")
    );
    let server = MockNvidia::start(vec![
        calls(&[
            (
                "w",
                "write",
                json!({"filePath": p.path("a.fk").display().to_string(), "content": "x"}),
            ),
            ("b", "bash", json!({"command": wait})),
        ]),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({
            "forge": {"github.com": {"token_env": VAR}},
            "permission": {"bash": "allow", "edit": "allow"},
            "hooks": {"h": {"event": "turn_end", "command": dump("hook.out")}},
            "mcp": {"m": {"type": "local", "command": ["sh", "-c", dump("mcp.out")]}},
            "lsp": {"enabled": true, "servers": {"x": {
                "command": ["sh", "-c", dump("lsp.out")], "extensions": ["fk"]}}},
        }),
    );
    let run = hae_env(
        &p,
        &cfg,
        &["run", "--auto", "--format", "json", "go"],
        &[(VAR, PAT)],
    )
    .await;
    assert!(run.success, "{run:?}");
    let files = ["bash.out", "hook.out", "mcp.out", "lsp.out"];
    let deadline = Instant::now() + Duration::from_secs(10);
    while files.iter().any(|f| !p.path(f).exists()) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for file in files {
        let seen = std::fs::read_to_string(p.path(file)).unwrap_or_default();
        // Never print what the child saw: on a failure it would be the token.
        assert!(!seen.contains(PAT), "{file}: the child inherited {VAR}");
        assert!(seen.trim() == "unset", "{file}: the child did not run");
    }
}

/// T48-016 (b): every place Haecceity keeps credentials (the MCP and forge sign-in folders, a
/// team's publishing key) is out of reach of every file tool and of `bash`, under `--auto` and
/// with the person's own config allowing each tool everywhere. `grep` over the whole data folder
/// skips them; nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn t48_016_no_tool_reaches_a_credential_place() {
    let p = Project::new();
    let data = p.home.path().join("data/hae");
    let places = [
        ("mcp", data.join("mcp-auth/issuer"), "res.json"),
        ("forge", data.join("forge-auth/github.com"), "alice.json"),
        ("key", data.join("team/0123456789abcdef"), "publish.key"),
    ];
    let secret = |name: &str| format!("{name}_SECRET_T48B");
    for (name, dir, file) in &places {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(file), secret(name)).unwrap();
    }
    let mut script = Vec::new();
    let mut refused = Vec::new();
    for (name, dir, file) in &places {
        let path = dir.join(file).display().to_string();
        let dir = dir.display().to_string();
        let mut add = |tool: &str, args: serde_json::Value| {
            let id = format!("{name}-{tool}");
            refused.push(id.clone());
            script.push((id, tool.to_owned(), args));
        };
        add("read", json!({"filePath": path}));
        add("write", json!({"filePath": path, "content": "x"}));
        add("bash", json!({"command": format!("cat '{path}'")}));
        if *name != "key" {
            // The key is one file in a team's folder: listing that folder shows only names.
            add("grep", json!({"pattern": "SECRET", "path": dir}));
            add("glob", json!({"pattern": "**/*", "path": dir}));
            add("list", json!({"path": dir}));
        }
    }
    script.push((
        "all-grep".into(),
        "grep".into(),
        json!({"pattern": "SECRET_T48B", "path": data.display().to_string()}),
    ));
    let list: Vec<(&str, &str, serde_json::Value)> = script
        .iter()
        .map(|(id, tool, args)| (id.as_str(), tool.as_str(), args.clone()))
        .collect();
    let server = MockNvidia::start(vec![calls(&list), answer("done")]).await;
    let allow: serde_json::Map<_, _> = [
        "read",
        "edit",
        "bash",
        "grep",
        "glob",
        "list",
        "external_directory",
    ]
    .into_iter()
    .map(|k| (k.to_owned(), json!("allow")))
    .collect();
    let cfg = config(&server, json!({ "permission": allow }));
    let run = hae_env(&p, &cfg, &["run", "--auto", "--format", "json", "go"], &[]).await;
    assert!(run.success, "{}", run.stderr);
    for (name, ..) in &places {
        // Never print the output: on a failure it would hold the secret.
        assert!(
            !run.stdout.contains(&secret(name)),
            "{name}: a tool read it"
        );
    }
    let errors: Vec<String> = run
        .events()
        .into_iter()
        .filter_map(|e| match e {
            hae_protocol::AgentEvent::ToolCallFinished {
                call_id,
                is_error: true,
                ..
            } => Some(call_id),
            _ => None,
        })
        .collect();
    for id in &refused {
        assert!(errors.contains(id), "{id} was not refused");
    }
    for (name, dir, file) in &places {
        let kept = std::fs::read_to_string(dir.join(file)).unwrap();
        assert!(kept == secret(name), "{name}: a tool wrote it");
    }
}
