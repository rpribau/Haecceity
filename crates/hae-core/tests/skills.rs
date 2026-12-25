//! Skills (design §B2): the `skill` tool's presence and exact description, loading a body,
//! permission deny/ask, failure messages, the schema error for an unknown name, pruning, and
//! the tool in a subagent.

mod common;

use std::path::Path;

use common::*;
use hae_protocol::{AgentEvent, Message, Op, PermissionReply, ToolCall, TurnEnd};
use hae_provider::ChatRequest;
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const DB: &str = "Use when adding or changing a database table or column. Explains this project's migration files, naming and the check to run.";

/// The two fixture skills, under `<project>/.hae/skills/`.
fn write_skills(project: &Path) {
    let root = project.join(".hae/skills");
    std::fs::create_dir_all(root.join("db-migrations/scripts")).unwrap();
    std::fs::write(
        root.join("db-migrations/SKILL.md"),
        format!(
            "---\nname: db-migrations\ndescription: {DB}\n---\nMigrations live in `migrations/`.\nCreate one with `${{SKILL_DIR}}/scripts/new_migration.sh <name>` (or `${{CLAUDE_SKILL_DIR}}`).\n"
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("db-migrations/scripts/new_migration.sh"),
        "#!/bin/sh\n",
    )
    .unwrap();
    std::fs::write(root.join("db-migrations/.hidden"), "x").unwrap();
    std::fs::create_dir_all(root.join("api-style")).unwrap();
    std::fs::write(
        root.join("api-style/SKILL.md"),
        "---\ndescription: Use when adding an HTTP endpoint.\n---\nEndpoints are kebab-case.\n",
    )
    .unwrap();
}

async fn start(script: Vec<Reply>, config: Value, with_skills: bool) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        config,
    );
    if with_skills {
        write_skills(&deps.cwd);
        let roots = [(
            deps.cwd.join(".hae/skills"),
            hae_config::ConfigOrigin::Project,
        )];
        let (skills, _, warnings) =
            hae_config::discover_skills(&roots, &|p| p.display().to_string());
        assert!(warnings.is_empty(), "{warnings:?}");
        deps.config.skills = skills;
    }
    Harness::from_deps(deps, provider, dir).await
}

fn skill_tool(request: &ChatRequest) -> Option<&hae_protocol::ToolDefinition> {
    request.tools.iter().find(|t| t.name == "skill")
}

fn load(id: &str, name: &str) -> Reply {
    calls(&[(id, "skill", &json!({ "name": name }).to_string())])
}

/// `(output, is_error, title, metadata)` of the `ToolCallFinished` for `call_id`.
fn finished(events: &[AgentEvent], call_id: &str) -> (String, bool, String, Value) {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id: id,
                title,
                output,
                is_error,
                metadata,
            } if id == call_id => {
                Some((output.clone(), *is_error, title.clone(), metadata.clone()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no ToolCallFinished for {call_id}: {events:?}"))
}

#[tokio::test]
async fn no_tool_without_skills() {
    let mut h = start(vec![text("hi")], json!({}), false).await;
    h.turn("hello").await;
    assert!(skill_tool(&h.provider.requests()[0]).is_none());
}

#[tokio::test]
async fn tool_lists_both_skills_exactly() {
    let mut h = start(vec![text("hi")], json!({}), true).await;
    h.turn("hello").await;
    let requests = h.provider.requests();
    let tool = skill_tool(&requests[0]).expect("skill tool offered");
    assert_eq!(
        tool.description,
        format!(
            "Load a skill: instructions for one kind of task, provided by the user or this project. When the task matches a skill below, call this tool with the skill's name before you start that part of the work, then follow the instructions it returns.\n\n<available_skills>\n<skill><name>api-style</name><description>Use when adding an HTTP endpoint.</description></skill>\n<skill><name>db-migrations</name><description>{DB}</description></skill>\n</available_skills>"
        )
    );
    assert_eq!(
        tool.parameters,
        json!({
            "type": "object",
            "properties": { "name": { "type": "string", "enum": ["api-style", "db-migrations"], "description": "Name of the skill to load" } },
            "required": ["name"]
        })
    );
}

#[tokio::test]
async fn call_returns_the_body_with_dir_and_files() {
    let mut h = start(
        vec![load("c1", "db-migrations"), text("done")],
        json!({}),
        true,
    )
    .await;
    let events = h.turn("add a column").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let dir = h.project().join(".hae/skills/db-migrations");
    let dir = dir.display();
    let (output, is_error, title, metadata) = finished(&events, "c1");
    assert!(!is_error, "{output}");
    assert_eq!(
        output,
        format!(
            "<skill name=\"db-migrations\" dir=\"{dir}\">\nMigrations live in `migrations/`.\nCreate one with `{dir}/scripts/new_migration.sh <name>` (or `{dir}`).\n</skill>\nFiles in this skill's directory (read one only when the instructions refer to it):\nscripts/new_migration.sh"
        )
    );
    assert_eq!(title, "db-migrations");
    assert_eq!(
        metadata,
        json!({"skill": "db-migrations", "dir": dir.to_string()})
    );
    // The second request carries it as the tool result.
    let second = &h.provider.requests()[1];
    assert!(second.messages.iter().any(|m| matches!(
        m,
        Message::Tool { tool_call_id, content, .. } if tool_call_id == "c1" && *content == output
    )));
}

#[tokio::test]
async fn deny_hides_the_tool_or_one_skill() {
    let mut h = start(
        vec![text("hi")],
        json!({"permission": {"skill": "deny"}}),
        true,
    )
    .await;
    h.turn("hello").await;
    assert!(skill_tool(&h.provider.requests()[0]).is_none());

    let mut h = start(
        vec![text("hi")],
        json!({"permission": {"skill": {"*": "allow", "api-*": "deny"}}}),
        true,
    )
    .await;
    h.turn("hello").await;
    let requests = h.provider.requests();
    let tool = skill_tool(&requests[0]).unwrap();
    assert!(!tool.description.contains("api-style"));
    assert_eq!(
        tool.parameters["properties"]["name"]["enum"],
        json!(["db-migrations"])
    );
}

#[tokio::test]
async fn ask_requests_permission_for_the_name() {
    let mut h = start(
        vec![load("c1", "api-style"), text("done")],
        json!({"permission": {"skill": "ask"}}),
        true,
    )
    .await;
    let mut asked = Vec::new();
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { request } => {
                asked.push((request.permission.clone(), request.patterns.clone()));
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Once,
                }]
            }
            _ => Vec::new(),
        })
        .await;
    assert_eq!(asked, [("skill".to_owned(), vec!["api-style".to_owned()])]);
    let (output, is_error, ..) = finished(&events, "c1");
    assert!(!is_error, "{output}");
}

#[tokio::test]
async fn unknown_name_error_lists_the_skills() {
    let mut h = start(vec![load("c1", "db"), text("done")], json!({}), true).await;
    let events = h.turn("go").await;
    let (output, is_error, ..) = finished(&events, "c1");
    assert!(is_error);
    assert!(
        output.contains("api-style") && output.contains("db-migrations"),
        "{output}"
    );
}

#[tokio::test]
async fn deleted_or_broken_skill_fails_visibly() {
    let mut h = start(
        vec![
            load("c1", "db-migrations"),
            load("c2", "api-style"),
            text("done"),
        ],
        json!({}),
        true,
    )
    .await;
    let skills = h.project().join(".hae/skills");
    std::fs::remove_file(skills.join("db-migrations/SKILL.md")).unwrap();
    std::fs::write(skills.join("api-style/SKILL.md"), "---\na: &x 1\n---\n").unwrap();
    let events = h.turn("go").await;
    let (output, is_error, ..) = finished(&events, "c1");
    assert!(is_error);
    assert!(
        output.starts_with("Skill db-migrations is no longer available: "),
        "{output}"
    );
    let (output, is_error, ..) = finished(&events, "c2");
    assert!(is_error);
    assert!(
        output.starts_with("Skill api-style: frontmatter line 2"),
        "{output}"
    );
}

#[tokio::test]
async fn subagent_gets_the_skill_tool() {
    let config = json!({"agent": {"scout": {"mode": "subagent", "description": "Searches."}}});
    let task = json!({"subagent_type": "scout", "prompt": "find it in this project."}).to_string();
    let mut h = start(
        vec![calls(&[("t1", "task", &task)]), text("found"), text("done")],
        config,
        true,
    )
    .await;
    h.turn("go").await;
    // The child's first request is the second one.
    assert!(skill_tool(&h.provider.requests()[1]).is_some());
}

#[tokio::test]
async fn a_caller_deny_reaches_the_subagent() {
    let config = json!({"agent": {
        "build": {"permission": {"skill": {"db-*": "deny"}}},
        "scout": {"mode": "subagent", "description": "Searches.", "permission": {"skill": "allow"}},
    }});
    let task = json!({"subagent_type": "scout", "prompt": "find it in this project."}).to_string();
    let mut h = start(
        vec![calls(&[("t1", "task", &task)]), text("found"), text("done")],
        config,
        true,
    )
    .await;
    h.turn("go").await;
    let requests = h.provider.requests();
    for request in &requests[..2] {
        let tool = skill_tool(request).expect("api-style is still offered");
        assert_eq!(
            tool.parameters["properties"]["name"]["enum"],
            json!(["api-style"])
        );
    }
}

/// §C1: the hidden `learn` agent cannot load skills, whatever the configuration allows.
#[tokio::test]
async fn learn_agent_gets_no_skill_tool() {
    let config = json!({
        "permission": {"skill": "allow"},
        "agent": {"learn": {"permission": {"skill": "allow"}}},
    });
    let mut h = start(vec![text("ok"), text("nothing to add")], config, true).await;
    h.turn("hi").await;
    h.send(Op::RunCommand {
        name: "learn".into(),
        arguments: String::new(),
    })
    .await;
    h.collect(&mut |_| Vec::new()).await;
    let requests = h.provider.requests();
    assert!(skill_tool(&requests[0]).is_some());
    assert!(skill_tool(&requests[1]).is_none());
}

#[test]
fn prune_keeps_skill_results() {
    let big = "x".repeat(120_000); // ≈30 000 tokens each
    let call = |id: &str, name: &str| ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: "{}".into(),
    };
    let mut messages = vec![
        Message::User {
            content: "one".into(),
        },
        Message::Assistant {
            content: None,
            reasoning: None,
            tool_calls: vec![call("s1", "skill"), call("r1", "read"), call("r2", "read")],
        },
        Message::Tool {
            tool_call_id: "s1".into(),
            content: big.clone(),
            is_error: false,
            metadata: serde_json::Value::Null,
        },
        Message::Tool {
            tool_call_id: "r1".into(),
            content: big.clone(),
            is_error: false,
            metadata: serde_json::Value::Null,
        },
        Message::Tool {
            tool_call_id: "r2".into(),
            content: big.clone(),
            is_error: false,
            metadata: serde_json::Value::Null,
        },
        Message::User {
            content: "two".into(),
        },
        Message::User {
            content: "three".into(),
        },
    ];
    assert!(hae_core::prune(&mut messages) > 0);
    let content = |i: usize| match &messages[i] {
        Message::Tool { content, .. } => content.clone(),
        _ => unreachable!(),
    };
    assert_eq!(content(2), big, "the skill result is kept");
    assert_eq!(content(3), hae_core::PRUNED_TOOL_OUTPUT);
}
