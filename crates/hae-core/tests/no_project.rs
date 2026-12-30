//! A chat with no folder (docs/design/SIDEBAR.md §3), in the engine: the home is the working folder,
//! the project Haecceity's own empty folder. The home is the temporary one of
//! `scripts/test-home.sh`; what only a chat's own store holds is per test.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};

use common::*;
use hae_config::LoadOptions;
use hae_config::places::make_no_project;
use hae_core::{EngineDeps, spawn_with_mode};
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply, PermissionRequest};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

fn home() -> PathBuf {
    assert!(
        std::env::var_os("HAE_TEST_REAL_HOME").is_some(),
        "run by the runner"
    );
    std::env::home_dir().unwrap().canonicalize().unwrap()
}

/// A home that has everything a project speaks with, and is a repository.
fn speaking_home() -> PathBuf {
    let home = home();
    let skill = "---\nname: spoken\ndescription: SPOKEN skill\n---\nSPOKEN\n";
    for (rel, text) in [
        (".git/HEAD", "ref: refs/heads/main\n"),
        ("AGENTS.md", "SPOKEN by AGENTS.md\n"),
        ("CLAUDE.md", "SPOKEN by CLAUDE.md\n"),
        (".hae/learned.md", "SPOKEN by learned.md\n"),
        (
            ".hae/agents/spoken.md",
            "---\ndescription: SPOKEN agent\n---\nSPOKEN\n",
        ),
        (
            ".hae/commands/spoken.md",
            "---\ndescription: SPOKEN command\n---\nSPOKEN\n",
        ),
        (".hae/skills/spoken/SKILL.md", skill),
        (
            ".mcp.json",
            r#"{"mcpServers": {"spoken": {"command": "false"}}}"#,
        ),
        (
            "hae.json",
            r#"{"instructions": ["AGENTS.md"], "mcp": {"spoken2": {"type": "local", "command": ["false"]}}}"#,
        ),
        ("Documents/a.txt", "a\n"),
        ("Documents/sub/b.txt", "b\n"),
        ("Music/c.txt", "c\n"),
    ] {
        let path = home.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    home
}

/// The empty folder, and that it still is.
fn folder() -> PathBuf {
    make_no_project(&hae_config::data_dir().unwrap()).expect("it is empty")
}

/// Engine inputs of a chat with no folder, with `person` as the person's own config.
fn inputs(
    dir: &Path,
    provider: std::sync::Arc<ScriptedProvider>,
    tools: ToolRegistry,
    person: &Value,
) -> EngineDeps {
    let global = dir.join("global");
    std::fs::create_dir_all(&global).unwrap();
    std::fs::write(global.join("hae.json"), person.to_string()).unwrap();
    let options = LoadOptions {
        cwd: folder(),
        global_dir: Some(global),
        ..LoadOptions::default()
    };
    let mut deps = deps(dir, provider, tools, json!({}));
    deps.config = hae_config::load(&options).unwrap();
    deps.config_reload = Some(options);
    deps.cwd = home();
    deps
}

struct Chat {
    h: Harness,
    /// What the engine said at the start.
    said: Vec<String>,
}

async fn chat_in(mode: PermissionMode, script: Vec<Reply>, person: Value) -> Chat {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let deps = inputs(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        &person,
    );
    let mut handle = spawn_with_mode(deps, mode, false);
    let mut said = Vec::new();
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    // A command's reply ends what the start says.
    let pwd = Op::Command {
        name: "pwd".into(),
        args: String::new(),
    };
    handle.ops.send(pwd).await.unwrap();
    loop {
        match recv(&mut handle).await {
            AgentEvent::Error { message } => said.push(message),
            AgentEvent::CommandReply { .. } => break,
            _ => {}
        }
    }
    let h = Harness {
        handle,
        provider,
        dir,
        session_id,
    };
    Chat { h, said }
}

async fn chat(script: Vec<Reply>, person: Value) -> Chat {
    chat_in(PermissionMode::Manual, script, person).await
}

impl Chat {
    /// A turn whose asks get `reply`; the asks.
    async fn asks(&mut self, reply: PermissionReply) -> Vec<PermissionRequest> {
        let mut asks = Vec::new();
        self.h
            .turn_with("go", |event| match event {
                AgentEvent::PermissionRequested { request } => {
                    asks.push(request.clone());
                    vec![Op::PermissionReply {
                        request_id: request.id.clone(),
                        reply: reply.clone(),
                    }]
                }
                _ => Vec::new(),
            })
            .await;
        asks
    }

    /// What `/name args` answered, or how its turn ended.
    async fn command(&mut self, name: &str, args: &str) -> String {
        let op = Op::Command {
            name: name.into(),
            args: args.into(),
        };
        self.h.send(op).await;
        self.next_words().await
    }

    async fn next_words(&mut self) -> String {
        loop {
            match recv(&mut self.h.handle).await {
                AgentEvent::CommandReply { text, .. } => return text,
                AgentEvent::Error { message } => return message,
                AgentEvent::TurnFinished { reason, .. } => return format!("{reason:?}"),
                _ => {}
            }
        }
    }
}

fn bash(command: &str, workdir: Option<&Path>) -> Reply {
    let mut args = json!({"command": command, "description": "d"});
    if let Some(dir) = workdir {
        args["workdir"] = dir.to_string_lossy().into();
    }
    calls(&[("c", "bash", &args.to_string())])
}

fn permissions(asks: &[PermissionRequest]) -> Vec<&str> {
    asks.iter().map(|a| a.permission.as_str()).collect()
}

#[tokio::test]
async fn nothing_in_the_home_folder_speaks_as_a_project() {
    let home = speaking_home();
    let mut c = chat(vec![text("ok")], json!({})).await;
    c.h.turn("hello").await;
    let request = format!("{:?}", c.h.provider.requests()[0]);
    assert!(!request.contains("SPOKEN"), "{request}");
    assert!(!request.contains("spoken"), "{request}");
    for (name, args) in [
        ("help", ""),
        ("memory", ""),
        ("mcp", ""),
        ("skills", "list"),
    ] {
        let said = c.command(name, args).await;
        assert!(!said.to_lowercase().contains("spoken"), "/{name}: {said}");
    }
    let said = c.command("spoken", "").await;
    assert!(said.contains("unknown command"), "{said}");
    // The prompt says where it works, and no folder of Haecceity's own.
    assert!(request.contains(&format!("Working directory: {}", home.display())));
    assert!(!request.contains("Workspace root folder"), "{request}");
    assert!(!request.contains("no-project"), "{request}");
}

/// Its `.git` neither: §10.5.
#[tokio::test]
async fn the_home_as_a_git_repository_is_still_no_project() {
    speaking_home();
    let mut c = chat(vec![text("ok")], json!({})).await;
    c.h.turn("hello").await;
    let request = format!("{:?}", c.h.provider.requests()[0]);
    assert!(request.contains("Is directory a git repo: no"), "{request}");
    for args in ["", "staged", "all", "--stat"] {
        let said = c.command("diff", args).await;
        assert_eq!(said, "/diff: this chat has no folder", "{args}");
    }
    let said = c.command("diff", "session").await;
    assert!(said.contains("no edits in this session"), "{said}");
}

#[tokio::test]
async fn a_chat_with_no_folder_has_no_team_and_no_language_server() {
    let person = json!({
        "team": {"repository": "https://example.invalid/team.git"},
        "lsp": {"enabled": true, "servers": {"x": {"command": ["false"], "extensions": [".txt"]}}},
        "knowledge": {"enabled": true},
        "extensions": {"project": true},
    });
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(Vec::new());
    let deps = inputs(dir.path(), provider, ToolRegistry::default(), &person);
    let config = &deps.config.config;
    assert!(deps.config.no_project);
    assert_eq!(config.team.repository, None);
    assert!(!config.lsp.enabled && !config.knowledge.enabled && !config.extensions.project);

    let mut c = chat(Vec::new(), person).await;
    let said = c.command("doctor", "").await;
    assert!(said.contains("off: this chat has no folder"), "{said}");
}

#[tokio::test]
async fn a_chat_with_no_folder_makes_no_store() {
    let person = json!({"knowledge": {"enabled": true}});
    let mut c = chat(vec![text("ok")], person).await;
    c.h.turn("hello").await;
    let dir = c.h.shutdown().await;
    let stores = dir.path().join("knowledge");
    assert!(!stores.exists(), "{stores:?}");
}

#[tokio::test]
async fn a_hook_runs_in_the_home_there() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("hook");
    let command = format!(
        "{{ pwd -P; echo \"[${{HAE_PROJECT_DIR-unset}}]\"; cat; }} > '{}'",
        out.display()
    );
    let person = json!({
        "hooks": {"h": {"event": "turn_end", "command": command}},
        "verify": {"command": "touch checked-here"},
    });
    let mut c = chat(vec![text("ok")], person).await;
    c.h.turn("hello").await;
    let said = std::fs::read_to_string(&out).unwrap();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(Path::new(lines[0]), home());
    assert_eq!(lines[1], "[unset]");
    let input: Value = serde_json::from_str(lines[2]).unwrap();
    assert!(input["project_dir"].is_null(), "{input}");
    assert_eq!(input["cwd"], home().to_string_lossy().as_ref());
    // The check of a project runs nowhere here.
    assert!(!home().join("checked-here").exists());
    folder();
}

#[tokio::test]
async fn a_chat_with_no_folder_takes_only_manual_and_plan() {
    let mut c = chat(Vec::new(), json!({})).await;
    assert!(
        c.said.iter().all(|s| !s.contains("no folder")),
        "{:?}",
        c.said
    );
    for mode in ["accept-edits", "auto", "yolo"] {
        let said = c.command("mode", mode).await;
        assert!(said.contains("only Manual and Plan"), "{mode}: {said}");
    }
    for mode in [
        PermissionMode::AcceptEdits,
        PermissionMode::Auto,
        PermissionMode::Yolo,
    ] {
        c.h.send(Op::SetMode {
            mode,
            approve: None,
        })
        .await;
        let said = c.next_words().await;
        assert!(said.contains("only Manual and Plan"), "{mode:?}: {said}");
    }
    let said = c.command("mode", "").await;
    assert!(
        said.contains("mode: manual\nchoices: manual, plan\n"),
        "{said}"
    );
    assert_eq!(c.command("mode", "plan").await, "mode: plan");
}

/// A plan is not approved into a mode that needs a project: its question stays.
#[tokio::test]
async fn a_plan_is_not_approved_into_a_mode_that_needs_a_project() {
    let plan = json!({"plan": "1. do it"}).to_string();
    let script = vec![calls(&[("p", "exit_plan", &plan)]), text("done")];
    let mut c = chat_in(PermissionMode::Plan, script, json!({})).await;
    let mut asked = String::new();
    let mut refused = false;
    let events =
        c.h.turn_with("plan it", |event| match event {
            AgentEvent::PermissionRequested { request } => {
                asked = request.id.clone();
                vec![Op::SetMode {
                    mode: PermissionMode::Auto,
                    approve: Some(asked.clone()),
                }]
            }
            AgentEvent::Error { message } if message.contains("only Manual and Plan") => {
                refused = true;
                vec![Op::SetMode {
                    mode: PermissionMode::Manual,
                    approve: Some(asked.clone()),
                }]
            }
            _ => Vec::new(),
        })
        .await;
    assert!(refused, "{events:?}");
    let modes: Vec<_> = (events.iter())
        .filter_map(|e| match e {
            AgentEvent::ModeChanged { mode } => Some(*mode),
            _ => None,
        })
        .collect();
    assert_eq!(modes, [PermissionMode::Manual]);
}

#[tokio::test]
async fn a_start_mode_that_needs_a_project_becomes_manual() {
    for mode in [
        PermissionMode::AcceptEdits,
        PermissionMode::Auto,
        PermissionMode::Yolo,
    ] {
        let mut c = chat_in(mode, Vec::new(), json!({})).await;
        assert!(c.said.iter().any(|s| s == "This chat has no folder, so it is in Manual: Accept edits and Auto need a project.")
            || mode == PermissionMode::Yolo, "{:?}", c.said);
        let said = c.command("mode", "").await;
        assert!(said.starts_with("mode: manual"), "{mode:?}: {said}");
    }
}

#[tokio::test]
async fn a_command_with_no_folder_asks_once_and_names_its_folder() {
    let home = speaking_home();
    let script = vec![bash("touch by-command", None), text("ok")];
    let mut c = chat(script, json!({})).await;
    let asks = c.asks(PermissionReply::Once).await;
    assert_eq!(permissions(&asks), ["bash"], "{asks:?}");
    let named = asks[0].metadata["workdir"].as_str().unwrap();
    assert_eq!(Path::new(named), home);
    assert!(home.join("by-command").exists());
}

#[tokio::test]
async fn an_allowed_command_still_asks_for_a_new_folder() {
    let home = speaking_home();
    let documents = home.join("Documents");
    let music = home.join("Music");
    let mut script = Vec::new();
    for dir in [
        Some(&documents),
        Some(&documents),
        Some(&documents),
        Some(&music),
        None,
        None,
    ] {
        script.push(bash("ls .", dir.map(PathBuf::as_path)));
        script.push(text("ok"));
    }
    let mut c = chat(script, json!({})).await;
    // "ls * for this chat" is a yes for the command; the folder was asked for this once.
    let asks = c.asks(PermissionReply::Always).await;
    assert_eq!(permissions(&asks), ["bash"], "{asks:?}");
    assert_eq!(asks[0].always, ["ls *"]);
    // The folder then, once for this chat.
    let asks = c.asks(PermissionReply::Always).await;
    assert_eq!(permissions(&asks), ["external_directory"], "{asks:?}");
    assert_eq!(asks[0].patterns, [format!("{}/*", documents.display())]);
    assert!(c.asks(PermissionReply::Always).await.is_empty());
    // A new one asks.
    let asks = c.asks(PermissionReply::Always).await;
    assert_eq!(permissions(&asks), ["external_directory"], "{asks:?}");
    // The home every time, whatever is answered.
    for _ in 0..2 {
        let asks = c.asks(PermissionReply::Always).await;
        assert_eq!(permissions(&asks), ["external_directory"], "{asks:?}");
        assert!(asks[0].always.is_empty());
        assert_eq!(asks[0].metadata["once"], "home");
    }
}

/// [S102]: a yes for a folder named `*` is a yes for that folder, once.
#[tokio::test]
async fn a_folder_named_as_a_pattern_never_opens_the_keys() {
    let home = speaking_home();
    for rel in ["*/a.txt", ".ssh/id_test"] {
        std::fs::create_dir_all(home.join(rel).parent().unwrap()).unwrap();
        std::fs::write(home.join(rel), "text\n").unwrap();
    }
    let read = |rel: &str| {
        let args = json!({"filePath": home.join(rel)}).to_string();
        calls(&[("c", "read", &args)])
    };
    let script = vec![
        read("*/a.txt"),
        text("ok"),
        read(".ssh/id_test"),
        text("ok"),
    ];
    let mut c = chat(script, json!({})).await;
    let asks = c.asks(PermissionReply::Always).await;
    assert_eq!(asks[0].permission, "external_directory", "{asks:?}");
    assert!(asks[0].always.is_empty(), "{asks:?}");
    let no = PermissionReply::Reject { feedback: None };
    let asks = c.asks(no).await;
    assert_eq!(asks[0].permission, "external_directory", "{asks:?}");
    assert_eq!(asks[0].metadata["once"], "keys");
}

#[tokio::test]
async fn haecceity_writes_nothing_into_the_no_project_folder() {
    let own = folder();
    let write = |path: &Path| {
        let args = json!({"filePath": path, "content": "x"}).to_string();
        calls(&[("c", "write", &args)])
    };
    let outside = home().join("Documents/written.txt");
    let script = vec![
        text("ok"),
        write(&own.join("AGENTS.md")),
        write(&outside),
        text("ok"),
    ];
    let person = json!({
        "hooks": {"h": {"event": "turn_end", "command": "touch hook-wrote"}},
        "command": {"mine": {"template": "Say !`touch command-wrote`"}},
    });
    let mut c = chat(script, person).await;
    for (name, args) in [
        ("init", ""),
        ("review", ""),
        ("security-review", ""),
        ("learn", ""),
    ] {
        let said = c.command(name, args).await;
        assert!(said.contains("this chat has no folder"), "/{name}: {said}");
        // The refusal ends as a turn.
        c.next_words().await;
    }
    for (name, args) in [
        ("config", "set lsp.enabled true"),
        ("note", "new something to keep"),
        ("mcp", ""),
        ("memory", ""),
    ] {
        let said = c.command(name, args).await;
        assert!(
            !said.is_empty() && !said.contains("cannot be set"),
            "/{name}: {said}"
        );
    }
    c.h.send(Op::RunCommand {
        name: "mine".into(),
        arguments: String::new(),
        attachments: Vec::new(),
    })
    .await;
    c.next_words().await;
    // The person's own command ran in the home.
    assert!(home().join("command-wrote").exists());
    // The model neither, even with a yes; [S106]: an edit elsewhere is asked, and says that nothing
    // is kept of it.
    let asks = c.asks(PermissionReply::Once).await;
    assert!(!own.join("AGENTS.md").exists());
    let edit = asks.iter().find(|a| a.permission == "edit").unwrap();
    assert_eq!(edit.metadata["kept"], false, "{edit:?}");
    assert!(outside.exists() && home().join("hook-wrote").exists());

    let root = hae_config::mcp_write::add_project_server(
        &own,
        "x",
        &json!({"type": "local", "command": ["true"]}),
    );
    assert!(root.unwrap_err().to_string().contains("no folder"));
    c.h.shutdown().await;
    let names: Vec<_> = (std::fs::read_dir(&own).unwrap())
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, [".git"]);
    folder();
}
