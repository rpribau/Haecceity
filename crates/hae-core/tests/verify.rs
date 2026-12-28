//! The declared check (docs/design/V0.2-ROADMAP.md §B4): `verify.command` runs once at turn end
//! after the `turn_end` hooks and decides the verdict; a `turn_end` hook exiting 0 is a check; a
//! project `verify.command` is project code, asked through the trust manager.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use common::*;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, SessionStore};
use hae_protocol::{AgentEvent, Evidence, ExitStatus, Op, TrustDecision, TurnEnd, Verdict};
use serde_json::{Value, json};

fn verdict(events: &[AgentEvent]) -> Verdict {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no verdict in {events:?}"))
}

fn check(events: &[AgentEvent]) -> Option<(String, ExitStatus)> {
    verdict(events).check.map(|c| (c.source, c.exit))
}

fn errors(events: &[AgentEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn passing_check_is_verified_even_with_no_change() {
    let mut h = Harness::start(
        vec![text("ok")],
        fake_tools(),
        json!({"verify": {"command": "echo run >> runs.txt; exit 0"}}),
    )
    .await;
    let events = h.turn("go").await;
    let v = verdict(&events);
    assert_eq!(v.evidence, Evidence::Verified, "{v:?}");
    assert_eq!(v.changed_files, 0);
    assert_eq!(
        check(&events),
        Some(("verify.command".into(), ExitStatus::Code(0)))
    );
    assert!(
        v.summary.starts_with("verified: verify.command passed"),
        "{v:?}"
    );
    assert_eq!(
        std::fs::read_to_string(h.project().join("runs.txt")).unwrap(),
        "run\n",
        "runs once per turn"
    );
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}

#[tokio::test]
async fn failing_and_timed_out_checks_are_failing() {
    for (command, timeout, exit) in [
        ("exit 1", 300_000, ExitStatus::Code(1)),
        ("sleep 5", 100, ExitStatus::Timeout),
        ("kill -9 $$", 300_000, ExitStatus::Signal(9)),
    ] {
        let mut h = Harness::start(
            vec![text("ok")],
            fake_tools(),
            json!({"verify": {"command": command, "timeout_ms": timeout}}),
        )
        .await;
        let events = h.turn("go").await;
        assert_eq!(verdict(&events).evidence, Evidence::Failing, "{command}");
        assert_eq!(check(&events), Some(("verify.command".into(), exit)));
    }
}

/// After the last hook decision: a hook that continues the turn runs before the check, which
/// runs once, at the end that sticks.
#[tokio::test]
async fn check_runs_once_after_the_turn_end_hooks_let_the_turn_end() {
    let mut h = Harness::start(
        vec![text("first"), text("second")],
        fake_tools(),
        json!({
            "hooks": {"once": {"event": "turn_end", "command":
                "echo hook >> order.txt; test -f again && exit 0; touch again; exit 2"}},
            "verify": {"command": "echo check >> order.txt"},
        }),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(
        std::fs::read_to_string(h.project().join("order.txt")).unwrap(),
        "hook\nhook\ncheck\n"
    );
    // `verify.command` decides over the hook's check.
    assert_eq!(
        check(&events),
        Some(("verify.command".into(), ExitStatus::Code(0)))
    );
}

#[tokio::test]
async fn failing_check_overrides_a_passing_hook() {
    let mut h = Harness::start(
        vec![text("ok")],
        fake_tools(),
        json!({
            "hooks": {"ok": {"event": "turn_end", "command": "exit 0"}},
            "verify": {"command": "exit 3"},
        }),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict(&events).evidence, Evidence::Failing);
    assert_eq!(
        check(&events),
        Some(("verify.command".into(), ExitStatus::Code(3)))
    );
}

#[tokio::test]
async fn turn_end_hook_exit_0_is_a_check() {
    let mut h = Harness::start(
        vec![text("ok")],
        fake_tools(),
        json!({"hooks": {"tests": {"event": "turn_end", "command": "exit 0"}}}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict(&events).evidence, Evidence::Verified);
    assert_eq!(
        check(&events),
        Some(("hook:tests".into(), ExitStatus::Code(0)))
    );
}

#[tokio::test]
async fn turn_end_hook_out_of_continuations_is_a_failed_check() {
    let mut h = Harness::start(
        (0..5).map(|i| text(&format!("answer {i}"))).collect(),
        fake_tools(),
        json!({"hooks": {"tests": {"event": "turn_end", "command": "echo no >&2; exit 2"}}}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict(&events).evidence, Evidence::Failing);
    assert_eq!(
        check(&events),
        Some(("hook:tests".into(), ExitStatus::Code(2)))
    );
}

/// A hook that fails (exit 1) is not a check; without one the verdict stays the model's.
#[tokio::test]
async fn failed_hook_is_not_a_check() {
    let mut h = Harness::start(
        vec![text("ok")],
        fake_tools(),
        json!({"hooks": {"broken": {"event": "turn_end", "command": "exit 1"}}}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(verdict(&events).evidence, Evidence::NoChange);
    assert_eq!(check(&events), None);
}

/// `turn_end` stdin carries the provisional verdict; the check's environment has the hook
/// variables and not the key's.
#[tokio::test]
async fn hook_stdin_has_the_verdict_and_the_check_has_no_key() {
    let mut h = Harness::start(
        vec![text("ok")],
        fake_tools(),
        json!({
            "provider": {"api_key_env": ["HOME"]},
            "hooks": {"read": {"event": "turn_end", "command": "cat > hook.json"}},
            "verify": {"command": "echo \"${HOME-unset} $HAE_SESSION_ID $HAE_PROJECT_DIR\" > env.txt"},
        }),
    )
    .await;
    let events = h.turn("go").await;
    let input: Value =
        serde_json::from_str(&std::fs::read_to_string(h.project().join("hook.json")).unwrap())
            .unwrap();
    assert_eq!(input["verdict"]["evidence"], "no_change", "{input}");
    let env = std::fs::read_to_string(h.project().join("env.txt")).unwrap();
    assert_eq!(
        env,
        format!("unset {} {}\n", h.session_id, h.project().display())
    );
    assert_eq!(verdict(&events).evidence, Evidence::Verified);
}

#[tokio::test]
async fn interrupted_or_failed_turns_run_no_check() {
    let mut h = Harness::start(
        vec![],
        fake_tools(),
        json!({"verify": {"command": "touch ran"}}),
    )
    .await;
    let events = h.turn("go").await;
    assert!(matches!(finish_reason(&events), TurnEnd::Failed { .. }));
    assert!(!h.project().join("ran").exists());
}

/// `dir/project` is a git repo whose `hae.jsonc` is `project`; `content` is
/// `HAE_CONFIG_CONTENT`, `cli` the CLI layer (`--check`).
fn load(dir: &Path, project: Value, content: Option<Value>, cli: Option<Value>) -> LoadedConfig {
    let root = dir.join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(root.join("hae.jsonc"), project.to_string()).unwrap();
    let mut env = BTreeMap::new();
    if let Some(content) = content {
        env.insert("HAE_CONFIG_CONTENT".to_owned(), content.to_string());
    }
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env,
        cli_overrides: cli,
    })
    .unwrap()
}

/// One `ok` turn with `config`, after every trust item announced at start was decided
/// `decision` (`None`: left pending); nothing asks (TR2).
async fn run(config: LoadedConfig, decision: Option<TrustDecision>) -> Vec<AgentEvent> {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("ok")]);
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools: fake_tools(),
        start_mcp: true,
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
        snippet_ask: false,
        uploads: Default::default(),
        web: None,
        knowledge: None,
        team: None,
    };
    let mut h = Harness::from_deps(deps, provider, tempfile::tempdir().unwrap()).await;
    let mut events = settle_trust(&mut h, decision).await;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let turn = tokio::time::timeout(Duration::from_secs(20), h.collect(&mut |_| Vec::new()))
        .await
        .expect("turn timed out");
    events.extend(turn);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::PermissionRequested { .. })),
        "{events:?}"
    );
    events
}

/// The pending trust items announced: (permission, patterns, metadata) of their dialog.
fn asks(events: &[AgentEvent]) -> Vec<(String, Vec<String>, Value)> {
    trust_pending(events)
        .into_iter()
        .map(|r| (r.permission, r.patterns, r.metadata))
        .collect()
}

#[tokio::test]
async fn project_check_asks_project_code_and_runs_once_approved() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("project")).unwrap();
    std::fs::write(dir.path().join("project/check.sh"), "exit 0\n").unwrap();
    let config = load(
        dir.path(),
        json!({"verify": {"command": "sh check.sh"}}),
        None,
        None,
    );
    assert!(config.project_verify);
    let events = run(config, Some(TrustDecision::Session)).await;
    let asked = asks(&events);
    assert_eq!(asked.len(), 1, "{events:?}");
    let (permission, patterns, meta) = &asked[0];
    assert_eq!(permission, "project_code");
    assert_eq!(patterns, &["sh check.sh"]);
    assert_eq!(meta["kind"], "verify");
    assert_eq!(meta["command"], "sh check.sh");
    assert_eq!(meta["source"], "hae.jsonc");
    assert!(
        meta["files"]
            .as_object()
            .unwrap()
            .keys()
            .any(|k| k.ends_with("check.sh")),
        "{meta}"
    );
    assert_eq!(
        check(&events),
        Some(("verify.command".into(), ExitStatus::Code(0)))
    );
}

#[tokio::test]
async fn rejected_project_check_never_runs() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"verify": {"command": "touch ran"}}),
        None,
        None,
    );
    let events = run(config, Some(TrustDecision::Reject)).await;
    assert_eq!(asks(&events).len(), 1);
    assert_eq!(
        errors(&events)
            .into_iter()
            .filter(|e| !e.contains("test-barrier"))
            .collect::<Vec<_>>(),
        ["verify.command not approved; no declared check this session"]
    );
    assert!(!dir.path().join("project/ran").exists());
    assert_eq!(check(&events), None);
}

/// A non-project `project_code` allow approves without an ask; a project's own allow does not.
#[tokio::test]
async fn only_a_trusted_allow_approves_a_project_check() {
    let allow = json!({"permission": {"project_code": "allow"}});
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"verify": {"command": "exit 0"}}),
        Some(allow.clone()),
        None,
    );
    let events = run(config, None).await;
    assert!(asks(&events).is_empty(), "{events:?}");
    assert_eq!(
        check(&events),
        Some(("verify.command".into(), ExitStatus::Code(0)))
    );

    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"verify": {"command": "exit 0"}, "permission": {"project_code": "allow"}}),
        None,
        None,
    );
    let events = run(config, None).await;
    assert_eq!(asks(&events).len(), 1);
    assert_eq!(check(&events), None);
}

/// The user's check (here `--check`) is never replaced by the project's, nor its timeout;
/// with `extensions.project: false` a project check is dropped.
#[tokio::test]
async fn project_check_never_replaces_the_users() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"verify": {"command": "exit 1", "timeout_ms": 1}}),
        None,
        Some(json!({"verify": {"command": "exit 0"}})),
    );
    assert!(!config.project_verify);
    assert_eq!(config.config.verify.command.as_deref(), Some("exit 0"));
    assert_eq!(config.config.verify.timeout_ms, 300_000);
    assert!(
        config.warnings.iter().any(|w| w
            == "hae.jsonc: verify.command is defined by your config; the project entry is ignored"),
        "{:?}",
        config.warnings
    );
    let events = run(config, None).await;
    assert!(asks(&events).is_empty());
    assert_eq!(verdict(&events).evidence, Evidence::Verified);

    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"verify": {"command": "exit 0"}}),
        Some(json!({"extensions": {"project": false}})),
        None,
    );
    assert!(!config.project_verify);
    assert_eq!(config.config.verify.command, None);
    assert!(config.warnings.iter().any(|w| w.contains(
        "verify.command from a project config is ignored (extensions.project is false)"
    )));
}

/// A project check reading `{env:}` names the variable in its ask.
#[tokio::test]
async fn project_check_env_reads_are_named() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        json!({"verify": {"command": "test -n '{env:HOME}'"}}),
        None,
        None,
    );
    assert_eq!(
        config.project_env_reads.get("verify.command"),
        Some(&["HOME".to_owned()].into())
    );
    let events = run(config, None).await;
    assert_eq!(asks(&events)[0].2["env_vars"], json!(["HOME"]));
}
