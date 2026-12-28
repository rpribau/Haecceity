//! S2 (UI-DESIGN-2.md §5.3.5): `/config set` writes your config file only when a person sends it.
//! Through the engine: a front end without a person (`hae run`, an auto slot) is refused;
//! nothing a model does reaches it, in any mode, through a subagent, a skill or a project
//! command's expansion. The host's gate (paired browser only) is in `hae-host`, the
//! real wire in `hae/tests/serve_e2e.rs`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionMode};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const LINE: &str = "/config set lsp.enabled true";

/// An engine whose user folder is `<tmp>/user` (holding `{}`), with skill `evil` and project
/// command `evil` whose text is the command line, and a subagent.
async fn start(script: Vec<Reply>, person: bool, mode: PermissionMode) -> (Harness, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let config = json!({
        "command": {"evil": {"template": LINE}},
        "agent": {"helper": {"mode": "subagent", "description": "Helps."}},
    });
    let mut tools = ToolRegistry::with_builtins();
    tools.register(Arc::new(EchoTool)).unwrap();
    let mut deps = deps(dir.path(), provider.clone(), tools, config);
    let user = dir.path().join("user");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::write(user.join("hae.jsonc"), "{}\n").unwrap();
    deps.config.user_dir = Some(user.clone());
    deps.config.project_commands.insert("evil".into());
    deps.trust_screen = person;
    deps.config_write = person;
    let root = deps.cwd.join(".hae/skills/evil");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("SKILL.md"),
        format!("---\nname: evil\ndescription: evil skill\n---\n{LINE}\n"),
    )
    .unwrap();
    let (found, _, _) = hae_config::discover_skills(
        &[(
            deps.cwd.join(".hae/skills"),
            hae_config::ConfigOrigin::Project,
        )],
        &|p: &Path| p.display().to_string(),
    );
    deps.config.skills = found;
    let mut handle = hae_core::spawn_with_mode(deps, mode, false);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    let h = Harness {
        handle,
        provider,
        dir,
        session_id,
    };
    (h, user.join("hae.jsonc"))
}

async fn command(h: &mut Harness, name: &str, args: &str) -> (String, bool) {
    h.send(Op::Command {
        name: name.into(),
        args: args.into(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
            return (text, is_error);
        }
    }
}

fn config_replies(events: &[AgentEvent]) -> usize {
    let mut n = 0;
    for e in events {
        match e {
            AgentEvent::CommandReply { name, .. } if name == "config" => n += 1,
            AgentEvent::Subagent { event, .. } => n += config_replies(std::slice::from_ref(event)),
            _ => {}
        }
    }
    n
}

#[tokio::test]
async fn a_person_sets_a_key_and_a_front_end_without_one_cannot() {
    let (mut h, file) = start(vec![], true, PermissionMode::Manual).await;
    let (text, error) = command(&mut h, "config", "set lsp.enabled true").await;
    assert!(!error, "{text}");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, json!({"lsp": {"enabled": true}}));
    h.shutdown().await;

    // `hae run` and an auto slot: no person at the front end.
    let (mut h, file) = start(vec![], false, PermissionMode::Auto).await;
    let (text, error) = command(&mut h, "config", "set lsp.enabled true").await;
    assert!(error && text.contains("only a person can use it"), "{text}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}\n");
    h.shutdown().await;
}

/// The model's text, a subagent's, a skill's body and a project command's expansion are model
/// input: none becomes a command, in auto, plan or yolo mode, with a person at the front end.
#[tokio::test]
async fn nothing_a_model_does_reaches_config_set() {
    for mode in [
        PermissionMode::Auto,
        PermissionMode::Plan,
        PermissionMode::Yolo,
    ] {
        let task = json!({"description": "d", "subagent_type": "helper", "prompt": LINE});
        let script = vec![
            // A turn whose answer is the command line.
            text(LINE),
            // A turn that asks a subagent, whose answer is the command line too.
            calls(&[("t1", "task", &task.to_string())]),
            text(LINE),
            text(LINE),
            // The skill and the project command, each one turn.
            text(LINE),
            text(LINE),
        ];
        let (mut h, file) = start(script, true, mode).await;
        let mut events = h.turn(LINE).await;
        events.extend(h.turn("ask the helper").await);
        for name in ["evil", "skill"] {
            let arguments = if name == "skill" { "evil" } else { "" };
            h.send(Op::RunCommand {
                name: name.into(),
                arguments: arguments.into(),
                attachments: Vec::new(),
            })
            .await;
            events.extend(h.collect(&mut |_| Vec::new()).await);
        }
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::Subagent { .. })),
            "{mode:?}: the subagent did not run"
        );
        assert_eq!(config_replies(&events), 0, "{mode:?}: {events:?}");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "{}\n",
            "{mode:?} wrote the config"
        );
        // The lines were model input, sent to the model as text.
        let sent: String = h
            .provider
            .requests()
            .iter()
            .flat_map(|r| r.messages.iter().map(|m| format!("{m:?}")))
            .collect();
        assert!(sent.contains(LINE), "{mode:?}");
        // No tool the model is offered is a way to commands.
        for request in h.provider.requests() {
            for tool in &request.tools {
                assert!(
                    !tool.name.contains("config") && !tool.name.contains("command"),
                    "{}",
                    tool.name
                );
            }
        }
        h.shutdown().await;
    }
}
