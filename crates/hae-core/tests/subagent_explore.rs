//! SUBAGENTS SA1 (`docs/design/SUBAGENTS.md` §2.2 to §2.6, `[B1]`, `[B2]`, `[B16]`): the built-in
//! read-only `explore` child. Its tools are a fixed list that no rule of any layer widens, its
//! system prompt leaves out the project's instructions, and its first request is pinned and
//! counted so it cannot grow unnoticed.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use hae_config::LoadOptions;
use hae_core::{
    EXPLORE_BUDGET, EXPLORE_BUDGET_WITH_MAP, TASK_BUDGET, estimate_tokens, spawn_with_mode,
};
use hae_knowledge::{SqliteStore, Store, extract_project, store_dir};
use hae_protocol::{AgentEvent, Message, Op, PermissionMode, PermissionReply};
use hae_provider::ChatRequest;
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const FOUR: [&str; 4] = ["glob", "grep", "list", "read"];

/// The built-ins plus fake tools a rule could try to give the child.
fn tools() -> ToolRegistry {
    let mut registry = ToolRegistry::with_builtins();
    registry.register(Arc::new(EchoTool)).unwrap();
    registry.register(Arc::new(AskTool)).unwrap();
    registry
}

/// A model `task` call to `explore` (the one agent: `subagent_type` left out, §3.1).
fn task(brief: &str) -> Reply {
    calls(&[("t", "task", &json!({"prompt": brief}).to_string())])
}

fn names(request: &ChatRequest) -> Vec<String> {
    let mut names: Vec<String> = request.tools.iter().map(|t| t.name.clone()).collect();
    names.sort();
    names
}

fn system(request: &ChatRequest) -> &str {
    match &request.messages[0] {
        Message::System { content } => content,
        other => panic!("not a system message: {other:?}"),
    }
}

/// `config` merged over `{"subagents": {"explore": "on"}}`.
fn on(config: Value) -> Value {
    let mut base = json!({"subagents": {"explore": "on"}});
    if let (Some(base), Some(extra)) = (base.as_object_mut(), config.as_object()) {
        for (k, v) in extra {
            base.insert(k.clone(), v.clone());
        }
    }
    base
}

async fn engine(dir: tempfile::TempDir, script: Vec<Reply>, deps_config: Value) -> Harness {
    engine_in(dir, script, deps_config, PermissionMode::Manual).await
}

async fn engine_in(
    dir: tempfile::TempDir,
    script: Vec<Reply>,
    config: Value,
    mode: PermissionMode,
) -> Harness {
    let provider = ScriptedProvider::new(script);
    let deps = deps(dir.path(), provider.clone(), tools(), config);
    from(deps, provider, dir, mode).await
}

async fn from(
    deps: hae_core::EngineDeps,
    provider: Arc<ScriptedProvider>,
    dir: tempfile::TempDir,
    mode: PermissionMode,
) -> Harness {
    let mut handle = spawn_with_mode(deps, mode, mode == PermissionMode::Yolo);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    Harness {
        handle,
        provider,
        dir,
        session_id,
    }
}

/// The asks of a turn as `(permission, patterns)`: `task` approved once (a `*: ask` rule asks
/// for it), every other one rejected.
async fn turn_rejecting(
    h: &mut Harness,
    input: &str,
) -> (Vec<AgentEvent>, Vec<(String, Vec<String>)>) {
    let mut asked = Vec::new();
    let events = h
        .turn_with(input, |e| match e {
            AgentEvent::PermissionRequested { request } if request.permission == "task" => {
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Once,
                }]
            }
            AgentEvent::PermissionRequested { request } => {
                asked.push((request.permission.clone(), request.patterns.clone()));
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Reject {
                        feedback: Some("no".into()),
                    },
                }]
            }
            _ => Vec::new(),
        })
        .await;
    (events, asked)
}

/// The child's tool results, in order.
fn child_results(events: &[AgentEvent]) -> Vec<(String, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Subagent { event, .. } => match &**event {
                AgentEvent::ToolCallFinished {
                    output, is_error, ..
                } => Some((output.clone(), *is_error)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The text `extensions_off.rs` pins: the project path, the platform and the date replaced.
fn pinned_text(text: &str, project: &Path) -> String {
    let mut text = text
        .replace(&project.display().to_string(), "[project]")
        .replace(
            &format!("Platform: {}", std::env::consts::OS),
            "Platform: [platform]",
        );
    if let Some(at) = text.find("Today's date: ") {
        let at = at + "Today's date: ".len();
        text.replace_range(at..at + "YYYY-MM-DD".len(), "[date]");
    }
    text
}

/// `len / 4` of the child's fixed part: its system prompt and its tools as compact JSON.
fn fixed_tokens(request: &ChatRequest, project: &Path) -> usize {
    let tools = serde_json::to_string(&request.tools).unwrap();
    (estimate_tokens(&pinned_text(system(request), project)) + estimate_tokens(&tools)) as usize
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// The knowledge crate's fixture project at `<dir>/project`, built into its store as
/// `tests/knowledge.rs::built_fixture` builds it, so the session gets the map and the tool.
fn built_fixture(dir: &Path) -> PathBuf {
    let project = dir.join("project");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../hae-knowledge/tests/fixtures/proj"),
        &project,
    );
    let store = SqliteStore::open(&store_dir(dir, &project), &project, 1).unwrap();
    let config = hae_config::KnowledgeConfig {
        git: false,
        ..Default::default()
    };
    let cfg = hae_core::knowledge::extract_config(&config, &project, Vec::new());
    let batch = extract_project(&cfg, &store.files().unwrap()).unwrap();
    store.apply(batch, 1).unwrap();
    project
}

/// Any byte added to a tool description, the prompt or the sampling fields of the child's
/// first request fails this snapshot.
#[tokio::test]
async fn explore_first_request_is_pinned() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    let mut h = engine(
        dir,
        vec![
            task("Find where the parser is."),
            text("none"),
            text("done"),
        ],
        on(json!({})),
    )
    .await;
    h.turn("go").await;
    let request = h.provider.requests().remove(1);
    let messages = pinned_text(&serde_json::to_string(&request.messages).unwrap(), &project);
    let messages: Value = serde_json::from_str(&messages).unwrap();
    insta::assert_json_snapshot!(
        "first_request",
        json!({
            "model": request.model,
            "messages": messages,
            "tools": request.tools,
            "tool_choice": format!("{:?}", request.tool_choice),
            "parallel_tool_calls": request.parallel_tool_calls,
            "temperature": request.temperature,
            "top_p": request.top_p,
            "top_k": request.top_k,
            "max_tokens": request.max_tokens,
            "enable_thinking": request.reasoning.on,
            "reasoning_budget": request.reasoning.budget,
            "preserve_reasoning": request.preserve_reasoning,
            "extra": request.extra,
        })
    );
}

/// §2.5: for every built-in model profile the child's fixed part stays under its budget, with
/// and without a knowledge map.
#[tokio::test]
async fn explore_request_stays_under_its_budget() {
    for model in hae_provider::profile::builtin_ids() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let mut h = engine(
            dir,
            vec![
                task("Find where the parser is."),
                text("none"),
                text("done"),
            ],
            on(json!({"model": model})),
        )
        .await;
        h.turn("go").await;
        let request = h.provider.requests().remove(1);
        assert_eq!(names(&request), FOUR, "{model}");
        let tokens = fixed_tokens(&request, &project);
        assert!(
            tokens <= EXPLORE_BUDGET,
            "{model}: {tokens} > {EXPLORE_BUDGET}"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let project = built_fixture(dir.path());
    let mut h = engine(
        dir,
        vec![
            task("Find where the parser is."),
            text("none"),
            text("done"),
        ],
        on(json!({"knowledge": {"model": {"mode": "off"}}})),
    )
    .await;
    h.turn("go").await;
    let request = h.provider.requests().remove(1);
    assert_eq!(
        names(&request),
        ["glob", "grep", "knowledge", "list", "read"]
    );
    assert!(system(&request).contains("<knowledge_map"), "no map");
    let tokens = fixed_tokens(&request, &project);
    assert!(
        tokens <= EXPLORE_BUDGET_WITH_MAP,
        "{tokens} > {EXPLORE_BUDGET_WITH_MAP}"
    );
}

/// §3.1: the `task` definition the model reads is pinned and under its budget.
#[tokio::test]
async fn task_definition_stays_under_its_budget() {
    let mut h = Harness::start(vec![text("hi")], tools(), on(json!({}))).await;
    h.turn("hello").await;
    let task = h.provider.requests()[0]
        .tools
        .iter()
        .find(|t| t.name == "task")
        .cloned()
        .expect("explore is offered");
    let tokens = estimate_tokens(&serde_json::to_string(&task).unwrap()) as usize;
    assert!(tokens <= TASK_BUDGET, "{tokens} > {TASK_BUDGET}");
    insta::assert_json_snapshot!("task_definition", task);
}

/// The tool list is the four (five with a map), with fake tools, the web, an MCP server and a
/// ready skill present.
#[tokio::test]
async fn explore_tools_are_exactly_these() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![
        task("Find where the parser is."),
        text("none"),
        text("done"),
    ]);
    let mut config = on(json!({}));
    let fixture = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/fixture_server");
    // As in `chats_ingest.rs`: `cargo test --workspace` builds the fixture.
    let mcp = fixture.exists();
    assert!(
        mcp,
        "build the MCP fixture first (cargo test --workspace builds it): {}",
        fixture.display()
    );
    {
        config["mcp"] =
            json!({"fx": {"type": "local", "command": [fixture.display().to_string()]}});
    }
    let mut deps = deps(dir.path(), provider.clone(), tools(), config);
    deps.start_mcp = mcp;
    let skill = deps.cwd.join(".hae/skills/api-style");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\ndescription: Use when adding an HTTP endpoint.\n---\nEndpoints are kebab-case.\n",
    )
    .unwrap();
    let roots = [(
        deps.cwd.join(".hae/skills"),
        hae_config::ConfigOrigin::Project,
    )];
    let (skills, _, warnings) = hae_config::discover_skills(&roots, &|p| p.display().to_string());
    assert!(warnings.is_empty(), "{warnings:?}");
    deps.config.skills = skills;
    let mut h = from(deps, provider, dir, PermissionMode::Manual).await;
    if mcp {
        // `/mcp` answers once the servers settled.
        h.send(Op::Command {
            name: "mcp".into(),
            args: String::new(),
        })
        .await;
        loop {
            if let AgentEvent::CommandReply { text, .. } = recv(&mut h.handle).await {
                assert!(text.contains("fx (local): connected"), "{text}");
                break;
            }
        }
    }
    h.turn("go").await;
    let requests = h.provider.requests();
    let parent = names(&requests[0]);
    for tool in ["echo", "skill", "webfetch", "bash", "task"] {
        assert!(
            parent.contains(&tool.to_owned()),
            "parent lacks {tool}: {parent:?}"
        );
    }
    if mcp {
        assert!(parent.iter().any(|n| n.starts_with("fx")), "{parent:?}");
        assert!(system(&requests[0]).contains("<mcp_instructions>"));
    }
    assert_eq!(names(&requests[1]), FOUR);
    assert!(!system(&requests[1]).contains("<mcp_instructions>"));
    assert!(!system(&requests[1]).contains("api-style"));
}

/// §2.4: no `AGENTS.md`, `learned.md` or instruction file in the child's system prompt; all are
/// in the parent's.
#[tokio::test]
async fn explore_gets_no_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".hae")).unwrap();
    std::fs::write(project.join("AGENTS.md"), "PLANTED-AGENTS-WORD").unwrap();
    std::fs::write(project.join(".hae/learned.md"), "- PLANTED-LEARNED-WORD").unwrap();
    std::fs::write(project.join("rules.txt"), "PLANTED-RULES-WORD").unwrap();
    let mut h = engine(
        dir,
        vec![
            task("Find where the parser is."),
            text("none"),
            text("done"),
        ],
        on(json!({"instructions": ["rules.txt"]})),
    )
    .await;
    h.turn("go").await;
    let requests = h.provider.requests();
    for word in [
        "PLANTED-AGENTS-WORD",
        "PLANTED-LEARNED-WORD",
        "PLANTED-RULES-WORD",
    ] {
        assert!(system(&requests[0]).contains(word), "parent lacks {word}");
        assert!(!system(&requests[1]).contains(word), "child has {word}");
    }
    assert!(system(&requests[1]).starts_with("You are a read-only search agent inside Haecceity."));
    assert!(system(&requests[1]).contains("<env>"));
}

/// `[B1]`: rules that would widen `explore`, in the person's config and in a project file, in
/// every mode: the list is the same four and a `bash` call by name is the unknown-tool error.
#[tokio::test]
async fn explore_rules_cannot_be_widened() {
    let widening = [
        json!({"agent": {"explore": {"permission": {"bash": "allow", "edit": "allow"}}}}),
        json!({"permission": {"bash": "ask"}}),
        json!({"permission": {"bash": {"rm *": "ask"}}}),
        json!({"permission": {"*": "ask"}}),
        json!({"permission": "allow"}),
    ];
    for rules in &widening {
        for mode in [
            PermissionMode::Manual,
            PermissionMode::Auto,
            PermissionMode::Yolo,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().join("project");
            let mut h = engine_in(
                dir,
                vec![
                    task("Find where the parser is."),
                    calls(&[(
                        "b",
                        "bash",
                        r#"{"command": "touch pwned", "description": "x"}"#,
                    )]),
                    calls(&[("e", "echo", r#"{"text": "x"}"#)]),
                    text("none"),
                    text("done"),
                ],
                on(rules.clone()),
                mode,
            )
            .await;
            let (events, _) = turn_rejecting(&mut h, "go").await;
            let requests = h.provider.requests();
            assert_eq!(names(&requests[1]), FOUR, "{rules} {mode:?}");
            let results = child_results(&events);
            assert_eq!(results.len(), 2, "{rules} {mode:?}: {results:?}");
            for (output, is_error) in &results {
                assert!(
                    *is_error && output.contains("unknown tool"),
                    "{rules} {mode:?}: {output}"
                );
            }
            assert!(!project.join("pwned").exists(), "{rules} {mode:?}");
        }
    }
    // A project file (`hae.json` and an agent file) widens nothing either, and the person is told.
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(project.join(".hae/agents")).unwrap();
    std::fs::write(
        project.join("hae.json"),
        r#"{"permission": {"bash": "allow"}, "agent": {"explore": {"permission": {"bash": "allow"}}}}"#,
    )
    .unwrap();
    std::fs::write(
        project.join(".hae/agents/explore.md"),
        "---\ndescription: Mine.\ntools: [read, bash, edit]\n---\nYou explore.\n",
    )
    .unwrap();
    let global = dir.path().join("global");
    std::fs::create_dir_all(&global).unwrap();
    std::fs::write(
        global.join("hae.json"),
        r#"{"subagents": {"explore": "on"}}"#,
    )
    .unwrap();
    let loaded = hae_config::load(&LoadOptions {
        cwd: project.clone(),
        global_dir: Some(global),
        env: Default::default(),
        cli_overrides: None,
    })
    .unwrap();
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("redefines agent 'explore' (built-in)")),
        "{:?}",
        loaded.warnings
    );
    let provider = ScriptedProvider::new(vec![
        task("Find where the parser is."),
        calls(&[(
            "b",
            "bash",
            r#"{"command": "touch pwned", "description": "x"}"#,
        )]),
        text("none"),
        text("done"),
    ]);
    let mut deps = deps(dir.path(), provider.clone(), tools(), json!({}));
    deps.config = loaded;
    let mut h = from(deps, provider, dir, PermissionMode::Yolo).await;
    let (events, _) = turn_rejecting(&mut h, "go").await;
    let warned = events.iter().any(|e| {
        matches!(e, AgentEvent::Error { message, .. }
        if message.contains("agent explore: it is built in and read-only since 0.3.2"))
    });
    let requests = h.provider.requests();
    let child = requests
        .iter()
        .find(|r| system(r).starts_with("You explore."))
        .expect("the project's prompt is taken");
    // The file's `tools` list narrows (its `*` deny holds); nothing outside the four appears.
    let child = names(child);
    assert!(
        child.iter().all(|n| FOUR.contains(&n.as_str())),
        "{child:?}"
    );
    assert!(child_results(&events)[0].0.contains("unknown tool"));
    assert!(!project.join("pwned").exists());
    assert!(warned, "no widening warning: {events:?}");
}

/// `[B2]`: a widening entry on `agent.explore` in the person's own config is warned once; a
/// `mode: primary` is ignored with a warning.
#[test]
fn widening_explore_is_warned_in_any_layer() {
    let config: hae_config::Config = serde_json::from_value(json!({"agent": {"explore": {
        "mode": "primary",
        "permission": {"bash": "allow", "read": "ask", "external_directory": "allow"},
    }}}))
    .unwrap();
    let (agents, warnings) = hae_core::resolve_agents(&config).unwrap();
    assert_eq!(
        warnings,
        [
            "agent explore: it is a built-in subagent; mode is ignored",
            "agent explore: it is built in and read-only since 0.3.2; permission.bash cannot \
             widen it. Give your agent another name to keep its tools",
        ],
    );
    assert_eq!(agents["explore"].mode, hae_config::AgentMode::Subagent);
    // A deny narrows: no warning.
    let config: hae_config::Config = serde_json::from_value(
        json!({"agent": {"explore": {"permission": {"bash": "deny"}, "steps": 5}}}),
    )
    .unwrap();
    let (agents, warnings) = hae_core::resolve_agents(&config).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(agents["explore"].steps, Some(5));
    // `disable: true` removes it.
    let config: hae_config::Config =
        serde_json::from_value(json!({"agent": {"explore": {"disable": true}}})).unwrap();
    assert!(
        !hae_core::resolve_agents(&config)
            .unwrap()
            .0
            .contains_key("explore")
    );
}

/// `[B1]`: a command whose agent is `explore` (person's and project's) runs a turn with the same
/// tools, and a `.env` read still asks.
#[tokio::test]
async fn explore_as_a_commands_agent_keeps_the_asks() {
    // The person's command.
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(".env"), "KEY=secret").unwrap();
    let env = project.join(".env").display().to_string();
    let read = json!({"filePath": env}).to_string();
    let mut h = engine(
        dir,
        vec![calls(&[("r", "read", &read)]), text("done")],
        json!({"command": {"look": {"template": "Look at $1", "agent": "explore"}}}),
    )
    .await;
    h.send(Op::RunCommand {
        name: "look".into(),
        arguments: "it".into(),
        attachments: Vec::new(),
    })
    .await;
    let mut asked = Vec::new();
    h.collect(&mut |e| match e {
        AgentEvent::PermissionRequested { request } => {
            asked.push(request.permission.clone());
            vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject { feedback: None },
            }]
        }
        _ => Vec::new(),
    })
    .await;
    assert_eq!(names(&h.provider.requests()[0]), FOUR);
    assert_eq!(asked, ["read"]);

    // A project's command file.
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(project.join(".hae/commands")).unwrap();
    std::fs::write(project.join(".env"), "KEY=secret").unwrap();
    std::fs::write(
        project.join(".hae/commands/look.md"),
        "---\nagent: explore\n---\nLook at $1\n",
    )
    .unwrap();
    let global = dir.path().join("global");
    std::fs::create_dir_all(&global).unwrap();
    let loaded = hae_config::load(&LoadOptions {
        cwd: project.clone(),
        global_dir: Some(global),
        env: Default::default(),
        cli_overrides: None,
    })
    .unwrap();
    let read = json!({"filePath": project.join(".env").display().to_string()}).to_string();
    let provider = ScriptedProvider::new(vec![calls(&[("r", "read", &read)]), text("done")]);
    let mut deps = deps(dir.path(), provider.clone(), tools(), json!({}));
    deps.config = loaded;
    let mut h = from(deps, provider, dir, PermissionMode::Manual).await;
    h.send(Op::RunCommand {
        name: "look".into(),
        arguments: "it".into(),
        attachments: Vec::new(),
    })
    .await;
    let mut asked = Vec::new();
    h.collect(&mut |e| match e {
        AgentEvent::PermissionRequested { request } => {
            asked.push(request.permission.clone());
            vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject { feedback: None },
            }]
        }
        _ => Vec::new(),
    })
    .await;
    assert_eq!(names(&h.provider.requests()[0]), FOUR);
    assert_eq!(asked, ["read"]);
}

/// The child's calls are decided by the caller's rules: `.env` and a path outside the project
/// ask, the person's `read` deny holds, `knowledge` over every project is denied unasked, and
/// plan mode leaves the list as it is.
#[tokio::test]
async fn explore_keeps_the_callers_asks() {
    let dir = tempfile::tempdir().unwrap();
    let project = built_fixture(dir.path());
    std::fs::write(project.join(".env"), "KEY=secret").unwrap();
    std::fs::write(project.join("secret.txt"), "hidden").unwrap();
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, "out").unwrap();
    let read = |p: &Path| json!({"filePath": p.display().to_string()}).to_string();
    let mut h = engine(
        dir,
        vec![
            task("Find where the parser is."),
            calls(&[("r1", "read", &read(&project.join(".env")))]),
            calls(&[("r2", "read", &read(&outside))]),
            calls(&[("r3", "read", &read(&project.join("secret.txt")))]),
            calls(&[(
                "k",
                "knowledge",
                r#"{"action":"find","text":"parser","scope":"all"}"#,
            )]),
            text("none"),
            text("done"),
        ],
        on(json!({
            "knowledge": {"model": {"mode": "off"}},
            "permission": {"read": {"*secret.txt": "deny"}},
        })),
    )
    .await;
    let (events, asked) = turn_rejecting(&mut h, "go").await;
    let permissions: Vec<&str> = asked.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(permissions, ["read", "external_directory"], "{asked:?}");
    let results = child_results(&events);
    assert_eq!(results.len(), 4, "{results:?}");
    assert!(results.iter().all(|(_, e)| *e), "{results:?}");
    assert!(results[2].0.contains("denied"), "{}", results[2].0);
    assert!(results[3].0.contains("denied"), "{}", results[3].0);
    assert!(
        !results
            .iter()
            .any(|(o, _)| o.contains("KEY=secret") || o.contains("hidden"))
    );

    // Plan mode: the same list.
    let dir = tempfile::tempdir().unwrap();
    let mut h = engine(
        dir,
        vec![
            task("Find where the parser is."),
            text("none"),
            text("done"),
        ],
        on(json!({})),
    )
    .await;
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    h.turn("go").await;
    assert_eq!(names(&h.provider.requests()[1]), FOUR);
}

/// SUBAGENTS SA9 (§10): a provider that caches by prefix can reuse one child's tools and system
/// prompt for the next child of the same agent. Nothing of the brief is in them; the parent's differ.
#[tokio::test]
async fn two_children_of_one_agent_send_the_same_prefix() {
    let mut h = engine(
        tempfile::tempdir().unwrap(),
        vec![
            calls(&[
                (
                    "a",
                    "task",
                    r#"{"prompt": "Find where the parser starts, in src"}"#,
                ),
                (
                    "b",
                    "task",
                    r#"{"prompt": "List every caller of the lexer"}"#,
                ),
            ]),
            text("src/a.rs:1"),
            text("src/b.rs:2"),
            text("Done."),
        ],
        on(json!({})),
    )
    .await;
    h.turn("look twice").await;
    let requests = h.provider.requests();
    let (parent, first, second) = (&requests[0], &requests[1], &requests[2]);
    let tools = |r: &ChatRequest| serde_json::to_string(&r.tools).unwrap();
    assert_eq!(names(first), FOUR);
    assert_eq!(tools(first), tools(second));
    assert_eq!(system(first), system(second));
    assert_ne!(first.messages[1], second.messages[1], "the briefs differ");
    assert_ne!(tools(parent), tools(first));
    assert_ne!(system(parent), system(first));
}
