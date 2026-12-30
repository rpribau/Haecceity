//! CM3: `/agents`, `/hooks`, `/plugins`, `/tools` through a running engine, on a config the real
//! loader read from a user layer and a project layer; project items carry `[project]`.

mod common;

use std::path::Path;

use common::*;
use hae_config::LoadOptions;
use hae_protocol::{AgentEvent, Op};
use hae_tools::ToolRegistry;
use serde_json::json;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

async fn ask(h: &mut Harness, name: &str) -> (String, serde_json::Value) {
    h.send(Op::Command {
        name: name.into(),
        args: String::new(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply {
            text,
            is_error,
            data,
            ..
        } = recv(&mut h.handle).await
        {
            assert!(!is_error, "/{name}: {text}");
            return (text, data);
        }
    }
}

#[tokio::test]
async fn lists_show_origins_and_mark_project_items() {
    let dir = tempfile::tempdir().unwrap();
    let (root, global) = (dir.path().join("project"), dir.path().join("global"));
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(
        &global.join("hae.jsonc"),
        &json!({
            "agent": {"scout": {"mode": "subagent", "description": "reads code"}},
            "hooks": {"notify": {"event": "turn_end", "command": "notify-send done"}},
        })
        .to_string(),
    );
    write(
        &root.join("hae.jsonc"),
        &json!({
            "agent": {"fixer": {"mode": "primary", "description": "a project agent"}},
            "hooks": {"fmt": {"event": "post_tool", "command": "cargo fmt", "tools": ["edit"]}},
        })
        .to_string(),
    );
    write(
        &root.join(".hae/plugins/lint/plugin.json"),
        &json!({"name": "lint", "version": "0.3.0", "hae_plugin": 1}).to_string(),
    );
    let loaded = hae_config::load(&LoadOptions {
        cwd: root.clone(),
        global_dir: Some(global),
        env: Default::default(),
        cli_overrides: None,
    })
    .unwrap();
    let provider = ScriptedProvider::new(vec![]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    deps.config = loaded;
    let mut h = Harness::from_deps(deps, provider, dir).await;

    let (text, data) = ask(&mut h, "agents").await;
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("* build  primary  built-in"), "{text}");
    // SUBAGENTS SA1: the built-in `explore` is listed like any subagent.
    assert!(
        lines[1].starts_with("  explore  subagent  built-in"),
        "{text}"
    );
    assert_eq!(
        lines[2],
        "  fixer  primary  project [project]  a project agent"
    );
    assert_eq!(lines[3], "  scout  subagent  user  reads code");
    assert_eq!(data["agents"][0]["current"], true);

    let (text, _) = ask(&mut h, "hooks").await;
    assert_eq!(
        text,
        "fmt  post_tool (edit)  project [project]\nnotify  turn_end  user"
    );
    assert!(!text.contains("cargo fmt"), "the command is not shown");

    let (text, data) = ask(&mut h, "plugins").await;
    assert_eq!(
        text,
        "lint 0.3.0  adds nothing  .hae/plugins/lint [project]"
    );
    assert_eq!(data["plugins"][0]["project"], true);

    let (text, data) = ask(&mut h, "tools").await;
    assert!(text.starts_with("built-in\n"), "{text}");
    let names: Vec<&str> = data["builtin"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for tool in ["bash", "edit", "read", "write"] {
        assert!(names.contains(&tool), "{names:?}");
    }
}
