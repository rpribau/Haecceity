//! T29 regressions: a session file exists only after its first prompt (T29-001), and plan's
//! edit/write deny holds against general and project rules (T29-003; since v0.2.1 plan is a
//! permission mode whose edit deny no rule changes, a non-project agent rule included). The
//! permission cases load real layers through `hae_config::load`, as `trust_t25.rs` does.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::*;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, Session, SessionStore};
use hae_protocol::{AgentEvent, Message, Op, PermissionMode, PermissionReply};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

#[test]
fn latest_is_the_newest_session_of_the_project_with_a_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().join("sessions"),
    };
    let session = |id: &str, project: &str, prompted: bool, updated_at: u64| Session {
        id: id.into(),
        project: Some(project.into()),
        messages: if prompted {
            vec![Message::User {
                content: "hi".into(),
            }]
        } else {
            Vec::new()
        },
        updated_at,
        ..Session::default()
    };
    store.save(&session("ses_old", "/p", true, 1)).unwrap();
    store.save(&session("ses_other", "/q", true, 3)).unwrap();
    store.save(&session("ses_empty", "/p", false, 4)).unwrap();
    store.save(&session("ses_new", "/p", true, 2)).unwrap();
    let found = store.latest(Path::new("/p")).unwrap().unwrap();
    assert_eq!(found.id, "ses_new");
    assert!(store.latest(Path::new("/nowhere")).unwrap().is_none());
}

/// T51-010: `--continue` names a newer session file it cannot read before falling back.
#[test]
fn latest_noting_names_a_newer_unreadable_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().join("sessions"),
    };
    store
        .save(&Session {
            id: "ses_old".into(),
            project: Some("/p".into()),
            messages: vec![Message::User {
                content: "hi".into(),
            }],
            updated_at: 1,
            ..Session::default()
        })
        .unwrap();
    let bad = store.dir.join("ses_bad.json");
    std::fs::write(&bad, "{\"garbage").unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&bad)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let (found, skipped) = store.latest_noting(Path::new("/p")).unwrap();
    assert_eq!(found.unwrap().id, "ses_old");
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert!(
        skipped[0].contains("ses_bad.json was skipped: "),
        "{skipped:?}"
    );
    // An unreadable file older than the chosen session is not mentioned.
    let early = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    std::fs::File::options()
        .write(true)
        .open(&bad)
        .unwrap()
        .set_modified(early)
        .unwrap();
    assert!(store.latest_noting(Path::new("/p")).unwrap().1.is_empty());
}

#[tokio::test]
async fn a_session_is_not_written_before_its_first_prompt() {
    let h = Harness::start(vec![], ToolRegistry::with_builtins(), json!({})).await;
    let store = h.store();
    // Shutdown waits for the engine task, so a save made right after `SessionStarted` is seen.
    // The returned tempdir holds the store, so it lives until the check.
    let _dir = h.shutdown().await;
    assert!(store.list().unwrap().is_empty());
}

/// `dir/project` (a git repo) holding `project` as `hae.jsonc`, and `global` as the user
/// layer (`dir/global/hae.jsonc`).
fn load(dir: &Path, global: Option<Value>, project: Value) -> LoadedConfig {
    let root = dir.join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(root.join("hae.jsonc"), project.to_string()).unwrap();
    if let Some(global) = global {
        std::fs::write(dir.join("global/hae.jsonc"), global.to_string()).unwrap();
    }
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env: BTreeMap::new(),
        cli_overrides: None,
    })
    .unwrap()
}

/// Whether plan mode asked for permission to write a file, and whether the file was written. A
/// request is rejected, so a turn that asks cannot write.
async fn plan_write(global: Option<Value>, project: Value) -> (bool, bool) {
    let dir = tempfile::tempdir().unwrap();
    let config = load(dir.path(), global, project);
    let target = config.project_root.join("out.txt");
    let provider = ScriptedProvider::new(vec![
        calls(&[(
            "c1",
            "write",
            &json!({"filePath": target, "content": "x"}).to_string(),
        )]),
        text("done"),
    ]);
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools: ToolRegistry::with_builtins(),
        start_mcp: false,
        store: SessionStore {
            dir: dir.path().join("sessions"),
        },
        resume: None,
        spill_dir: dir.path().join("spill"),
        ledger: None,
        questions: false,
        trust_state_dir: None,
        commands: Vec::new(),
        trust_screen: true,
        config_write: true,
        config_reload: None,
        web: None,
        knowledge: None,
        team: None,
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut h = Harness::from_deps(deps, provider, tmp).await;
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    let events = h
        .turn_with("write it", |event| match event {
            AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject { feedback: None },
            }],
            _ => Vec::new(),
        })
        .await;
    let asked = events
        .iter()
        .any(|e| matches!(e, AgentEvent::PermissionRequested { .. }));
    (asked, target.exists())
}

#[tokio::test]
async fn a_global_permission_does_not_loosen_plans_edit_deny() {
    // T29-003: `edit: ask` in the user layer made `plan` ask instead of deny.
    assert_eq!(
        plan_write(Some(json!({"permission": {"edit": "ask"}})), json!({})).await,
        (false, false)
    );
    // A project layer's general `allow` cannot loosen it either.
    assert_eq!(
        plan_write(None, json!({"permission": {"edit": "allow"}})).await,
        (false, false)
    );
}

/// v0.2.1 §B2: plan mode's edit deny is a hard check, so the user's own agent rule no longer
/// changes it (the old `plan` agent's could).
#[tokio::test]
async fn an_explicit_user_agent_rule_does_not_change_plans_edit_deny() {
    let user = json!({"agent": {"build": {"permission": {"edit": "allow"}}}});
    assert_eq!(plan_write(Some(user), json!({})).await, (false, false));
}

#[tokio::test]
async fn a_project_agent_rule_cannot_change_plans_edit_deny() {
    let project = json!({"agent": {"build": {"permission": {"edit": "allow"}}}});
    assert_eq!(plan_write(None, project).await, (false, false));
}
