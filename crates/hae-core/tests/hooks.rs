//! Hooks (docs/design/V0.1-EXTENSIONS.md §B4): user `sh` commands on `session_start`,
//! `pre_tool`, `post_tool` and `turn_end`, deciding with exit 2; project hooks are pending trust
//! items until `Op::TrustDecide` approves them (TR2).
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use futures::future::BoxFuture;
use hae_config::{LoadOptions, LoadedConfig};
use hae_core::{EngineDeps, SessionStore};
use hae_protocol::{AgentEvent, Message, Op, ReminderKind, ToolDefinition, TrustDecision, TurnEnd};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};

/// `count {}` → `counted`, counting its executions.
#[derive(Default)]
struct CountTool(AtomicUsize);

impl Tool for CountTool {
    fn name(&self) -> &str {
        "count"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "count".into(),
            description: "count".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(ToolOutput {
                title: "count".into(),
                output: "counted".into(),
                metadata: Value::Null,
            })
        })
    }
}

fn hook(event: &str, command: &str) -> Value {
    json!({"event": event, "command": command})
}

fn reminders(events: &[AgentEvent]) -> Vec<ReminderKind> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Reminder { kind } => Some(*kind),
            _ => None,
        })
        .collect()
}

fn hook_runs(events: &[AgentEvent]) -> Vec<(String, String, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::HookFinished {
                id, event, outcome, ..
            } => Some((id.clone(), event.clone(), outcome.clone())),
            _ => None,
        })
        .collect()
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
async fn pre_tool_exit_2_blocks_the_call() {
    let count = Arc::new(CountTool::default());
    let mut h = Harness::start(
        vec![calls(&[("c", "count", "{}")]), text("ok")],
        registry(vec![count.clone()]),
        json!({"hooks": {
            "no": {"event": "pre_tool", "tools": ["COUNT"], "command": "echo 'not now' >&2; exit 2"},
            "other": {"event": "pre_tool", "tools": ["echo"], "command": "exit 2"},
        }}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(count.0.load(Ordering::SeqCst), 0, "{events:?}");
    let requests = h.provider.requests();
    assert_eq!(
        tool_results(&requests[1]),
        [("c".into(), "Blocked by hook no: not now".into())]
    );
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::ToolCallFinished { is_error: true, output, .. } if output.starts_with("Blocked by hook no")
    )));
    // A decision, not a failure: the answer that follows gets no failed-command reminder.
    assert_eq!(reminders(&events), [ReminderKind::Hook]);
    assert_eq!(requests.len(), 2);
    assert_eq!(
        hook_runs(&events),
        [("no".into(), "pre_tool".into(), "block".into())]
    );
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::HookFinished { tool_call_id: Some(id), exit_code: Some(2), .. } if id == "c"
    )));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}

#[tokio::test]
async fn pre_tool_exit_0_and_failures_proceed() {
    let count = Arc::new(CountTool::default());
    let mut h = Harness::start(
        vec![calls(&[("c", "count", "{}")]), text("ok")],
        registry(vec![count.clone()]),
        json!({"hooks": {
            "a": hook("pre_tool", "exit 0"),
            "b": hook("pre_tool", "echo broken >&2; exit 1"),
            "c": {"event": "pre_tool", "command": "sleep 5", "timeout_ms": 100},
        }}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(count.0.load(Ordering::SeqCst), 1, "{events:?}");
    assert_eq!(
        hook_runs(&events),
        [
            ("a".into(), "pre_tool".into(), "proceed".into()),
            ("b".into(), "pre_tool".into(), "failed".into()),
            ("c".into(), "pre_tool".into(), "timeout".into()),
        ]
    );
    assert_eq!(
        errors(&events),
        [
            "hook b failed: exit 1: broken",
            "hook c failed: timed out after 100 ms"
        ]
    );
}

#[tokio::test]
async fn post_tool_exit_2_appends_to_the_result() {
    let mut h = Harness::start(
        vec![
            calls(&[("e", "echo", r#"{"text":"hi"}"#), ("a", "ask", r#"{"pattern":"x"}"#)]),
            text("ok"),
        ],
        fake_tools(),
        json!({
            "permission": {"ask": "allow"},
            "hooks": {
                "lint": {"event": "post_tool", "tools": ["echo"], "command": "echo 'lint: 1 warning' >&2; exit 2"},
                "quiet": hook("post_tool", "echo ignored"),
            },
        }),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(
        tool_results(&h.provider.requests()[1]),
        [
            (
                "e".into(),
                "hi\n\n<system-reminder>\nHook lint: lint: 1 warning\n</system-reminder>".into()
            ),
            ("a".into(), "done".into()),
        ]
    );
    assert_eq!(reminders(&events), [ReminderKind::Hook]);
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::ToolCallFinished { call_id, output, .. } if call_id == "e" && output.contains("Hook lint")
    )));
}

#[tokio::test]
async fn turn_end_exit_2_continues_at_most_three_times() {
    let mut h = Harness::start(
        (0..5).map(|i| text(&format!("answer {i}"))).collect(),
        fake_tools(),
        json!({"hooks": {"tests-pass": hook("turn_end", "echo '2 tests failed' >&2; exit 2")}}),
    )
    .await;
    let events = h.turn("go").await;
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 4, "{events:?}");
    assert!(matches!(
        requests[1].messages.last(),
        Some(Message::User { content, .. }) if content == "<system-reminder>\nHook tests-pass: 2 tests failed\n</system-reminder>"
    ));
    assert_eq!(reminders(&events), [ReminderKind::Hook; 3]);
    assert_eq!(
        errors(&events),
        ["hook tests-pass asked to continue 3 times; ending the turn"]
    );
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}

#[tokio::test]
async fn turn_end_does_not_run_when_the_turn_fails() {
    let mut h = Harness::start(
        Vec::new(),
        fake_tools(),
        json!({"hooks": {"t": hook("turn_end", "touch ran")}}),
    )
    .await;
    let events = h.turn("go").await;
    assert!(matches!(finish_reason(&events), TurnEnd::Failed { .. }));
    assert!(hook_runs(&events).is_empty(), "{events:?}");
    assert!(!h.project().join("ran").exists());
}

#[tokio::test]
async fn session_start_stdout_reaches_the_system_prompt() {
    let mut h = Harness::start(
        vec![text("ok")],
        fake_tools(),
        json!({"hooks": {
            "git-context": hook("session_start", "echo 'branch: main'; echo 'stderr' >&2; exit 2"),
            "silent": hook("session_start", "true"),
            "big": hook("session_start", "yes abcdefghi | head -n 600"),
        }}),
    )
    .await;
    let events = h.turn("go").await;
    let Message::System { content } = &h.provider.requests()[0].messages[0] else {
        panic!("no system message")
    };
    assert!(
        content.contains("Instructions from: hook git-context\nbranch: main\n"),
        "{content}"
    );
    assert!(!content.contains("hook silent"), "{content}");
    // 6 000 bytes are cut to whole lines within 4 KiB.
    let big = content
        .split("Instructions from: hook big\n")
        .nth(1)
        .unwrap();
    let kept = big.lines().take_while(|l| *l == "abcdefghi").count();
    assert_eq!(kept, 409, "{big}");
    assert!(reminders(&events).is_empty());
}

/// The stdin object of each event (golden), as a hook script sees it.
#[tokio::test]
async fn stdin_shape_per_event() {
    let save = |name: &str| format!("cat > {name}.json");
    let mut h = Harness::start(
        vec![
            calls(&[("e", "echo", r#"{"text":"hi"}"#)]),
            text("all done"),
        ],
        fake_tools(),
        json!({"hooks": {
            "a": hook("session_start", &save("session_start")),
            "b": hook("pre_tool", &save("pre_tool")),
            "c": hook("post_tool", &save("post_tool")),
            "d": hook("turn_end", &save("turn_end")),
        }}),
    )
    .await;
    h.turn("go").await;
    let project = h.project();
    let read = |name: &str| -> Value {
        serde_json::from_str(
            &std::fs::read_to_string(project.join(format!("{name}.json"))).unwrap(),
        )
        .unwrap()
    };
    let common = |event: &str| {
        json!({
            "hook_event_name": event,
            "session_id": h.session_id,
            "cwd": project,
            "project_dir": project,
            "agent": "build",
            "model": "nvidia/nemotron-3-ultra-550b-a55b",
        })
    };
    let with = |event: &str, fields: Value| {
        let mut value = common(event);
        value
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        value
    };
    assert_eq!(
        read("session_start"),
        with("session_start", json!({"source": "startup"}))
    );
    assert_eq!(
        read("pre_tool"),
        with(
            "pre_tool",
            json!({"tool_name": "echo", "tool_input": {"text": "hi"}, "tool_use_id": "e"})
        )
    );
    assert_eq!(
        read("post_tool"),
        with(
            "post_tool",
            json!({
                "tool_name": "echo",
                "tool_input": {"text": "hi"},
                "tool_use_id": "e",
                "tool_response": {"output": "hi", "is_error": false, "metadata": null},
            })
        )
    );
    // V6: the provisional verdict rides along (pinned in `tests/verify.rs`).
    let mut turn_end = read("turn_end");
    assert_eq!(turn_end["verdict"]["evidence"], "no_change", "{turn_end}");
    turn_end.as_object_mut().unwrap().remove("verdict");
    assert_eq!(
        turn_end,
        with(
            "turn_end",
            json!({"last_assistant_message": "all done", "continuations": 0})
        )
    );
}

/// Claude Code's documented `PreToolUse` example (a Python validator of bash commands), with
/// its tool name lower-cased as hae's: it blocks `grep` and names `rg` instead.
#[tokio::test]
async fn claude_code_example_script_blocks_bash() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("bash_command_validator.py");
    std::fs::write(
        &script,
        r#"import json, re, sys
_VALIDATION_RULES = [
    (r"^grep\b(?!.*\|)", "Use 'rg' (ripgrep) instead of 'grep' for better performance and features"),
    (r"^find\s+\S+\s+-name\b", "Use 'rg --files | rg pattern' or 'rg --files -g pattern' instead of 'find -name' for better performance"),
]
def _validate_command(command):
    return [message for pattern, message in _VALIDATION_RULES if re.search(pattern, command)]
input_data = json.load(sys.stdin)
if input_data.get("tool_name") != "bash":
    sys.exit(0)
command = input_data.get("tool_input", {}).get("command", "")
issues = _validate_command(command)
if issues:
    for message in issues:
        print(f"* {message}", file=sys.stderr)
    sys.exit(2)
"#,
    )
    .unwrap();
    let mut h = Harness::start(
        vec![
            calls(&[
                ("g", "bash", r#"{"command":"grep -r foo ."}"#),
                ("l", "bash", r#"{"command":"echo listed"}"#),
            ]),
            text("ok"),
        ],
        ToolRegistry::with_builtins(),
        json!({"hooks": {"validator": {
            "event": "pre_tool",
            "command": format!("python3 '{}'", script.display()),
        }}}),
    )
    .await;
    h.turn("go").await;
    let results = tool_results(&h.provider.requests()[1]);
    assert_eq!(
        results[0],
        (
            "g".into(),
            "Blocked by hook validator: * Use 'rg' (ripgrep) instead of 'grep' for better performance and features".into()
        )
    );
    assert!(results[1].1.contains("listed"), "{results:?}");
}

/// The API key variables (`provider.api_key_env`) are not in a hook's environment.
#[tokio::test]
async fn api_key_is_not_in_the_hook_environment() {
    let mut h = Harness::start(
        vec![text("ok")],
        fake_tools(),
        json!({
            "provider": {"api_key_env": ["HOME"]},
            "hooks": {"env": hook("turn_end", "echo \"${HOME-unset} $HAE_HOOK_EVENT\" > env.txt")},
        }),
    )
    .await;
    h.turn("go").await;
    assert_eq!(
        std::fs::read_to_string(h.project().join("env.txt")).unwrap(),
        "unset turn_end\n"
    );
}

/// `dir/global` holds `global` (if any), `dir/project` is a git repo whose
/// `hae.jsonc` is `project`; `content` is `HAE_CONFIG_CONTENT`.
fn load(dir: &Path, global: Option<Value>, project: Value, content: Option<Value>) -> LoadedConfig {
    let root = dir.join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("global")).unwrap();
    std::fs::write(root.join("hae.jsonc"), project.to_string()).unwrap();
    if let Some(global) = global {
        std::fs::write(dir.join("global/hae.jsonc"), global.to_string()).unwrap();
    }
    let mut env = BTreeMap::new();
    if let Some(content) = content {
        env.insert("HAE_CONFIG_CONTENT".to_owned(), content.to_string());
    }
    hae_config::load(&LoadOptions {
        cwd: root,
        global_dir: Some(dir.join("global")),
        env,
        cli_overrides: None,
    })
    .unwrap()
}

/// One turn (`count` then `ok`) with `config`, after every trust item announced at start was
/// decided `decision` (`None`: left pending). Returns the events from `SessionStarted` on
/// (excluded) and how often `count` ran.
async fn run_project(
    config: LoadedConfig,
    decision: Option<TrustDecision>,
) -> (Vec<AgentEvent>, usize) {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![calls(&[("c", "count", "{}")]), text("ok")]);
    let count = Arc::new(CountTool::default());
    let deps = EngineDeps {
        cwd: config.project_root.clone(),
        config,
        provider: provider.clone(),
        tools: registry(vec![count.clone()]),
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
    // Nothing asks any more: a permission request here would be a dialog (TR2).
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
    (events, count.0.load(Ordering::SeqCst))
}

/// The pending trust items announced: (permission, patterns, metadata) of their dialog.
fn asks(events: &[AgentEvent]) -> Vec<(String, Vec<String>, Value)> {
    trust_pending(events)
        .into_iter()
        .map(|r| (r.permission, r.patterns, r.metadata))
        .collect()
}

const BLOCK: &str = "exit 2";

#[tokio::test]
async fn project_hook_is_pending_and_runs_once_approved() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        None,
        json!({"hooks": {"veto": hook("pre_tool", BLOCK)}}),
        None,
    );
    let (events, count) = run_project(config, Some(TrustDecision::Session)).await;
    assert_eq!(
        asks(&events),
        [(
            "project_code".into(),
            vec![BLOCK.into()],
            json!({"kind": "hook", "id": "veto", "event": "pre_tool", "command": BLOCK, "env_vars": null,
                "source": "hae.jsonc", "plugin": null}),
        )]
    );
    assert_eq!(count, 0, "{events:?}");
}

#[tokio::test]
async fn rejected_project_hook_is_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        None,
        json!({"hooks": {"veto": hook("pre_tool", BLOCK)}}),
        None,
    );
    let (events, count) = run_project(config, Some(TrustDecision::Reject)).await;
    assert_eq!(asks(&events).len(), 1);
    assert_eq!(count, 1, "{events:?}");
    assert!(hook_runs(&events).is_empty());
    // Left pending (no decision) it does not run either.
    let dir = tempfile::tempdir().unwrap();
    let config = load(
        dir.path(),
        None,
        json!({"hooks": {"veto": hook("pre_tool", BLOCK)}}),
        None,
    );
    let (events, count) = run_project(config, None).await;
    assert_eq!(asks(&events).len(), 1);
    assert_eq!(count, 1, "{events:?}");
    assert!(hook_runs(&events).is_empty());
}

#[tokio::test]
async fn project_permission_allow_does_not_approve_project_hook() {
    for project in [
        json!({"hooks": {"veto": hook("pre_tool", BLOCK)}, "permission": "allow"}),
        json!({"hooks": {"veto": hook("pre_tool", BLOCK)}, "agent": {"build": {"permission": {"project_code": "allow"}}}}),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = load(dir.path(), None, project, None);
        let (events, count) = run_project(config, None).await;
        assert_eq!(asks(&events).len(), 1, "{events:?}");
        assert_eq!(count, 1, "{events:?}");
    }
}

#[tokio::test]
async fn trusted_allow_approves_project_hook_and_global_hooks_are_trusted() {
    let allow = json!({"permission": {"project_code": "allow"}});
    let hooks = json!({"hooks": {"veto": hook("pre_tool", BLOCK)}});
    for (global, project, content) in [
        (None, hooks.clone(), Some(allow.clone())),
        (Some(allow), hooks.clone(), None),
        (Some(hooks), json!({}), None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = load(dir.path(), global, project, content);
        let (events, count) = run_project(config, None).await;
        assert!(asks(&events).is_empty(), "{events:?}");
        assert_eq!(count, 0, "{events:?}");
    }
}

/// A project plugin's hook asks `project_code` like a project hook; a global plugin's runs
/// unasked, with `HAE_PLUGIN_DIR` set to its directory (design §B5).
#[tokio::test]
async fn project_plugin_hook_asks_and_global_plugin_hook_runs() {
    for global in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let plugin = match global {
            true => dir.path().join("global/plugins/veto"),
            false => dir.path().join("project/.hae/plugins/veto"),
        };
        std::fs::create_dir_all(&plugin).unwrap();
        let command = "echo \"$HAE_PLUGIN_DIR\" > \"$HAE_PROJECT_DIR/plugin_dir.txt\"; exit 2";
        let manifest =
            json!({"name": "veto", "config": {"hooks": {"veto": hook("pre_tool", command)}}});
        std::fs::write(plugin.join("plugin.jsonc"), manifest.to_string()).unwrap();
        let config = load(dir.path(), None, json!({}), None);
        let (events, count) = run_project(config, None).await;
        let asked: Vec<_> = asks(&events).into_iter().map(|(key, ..)| key).collect();
        let ran = std::fs::read_to_string(dir.path().join("project/plugin_dir.txt"));
        if global {
            assert!(asked.is_empty(), "{events:?}");
            assert_eq!(count, 0, "{events:?}");
            assert_eq!(ran.unwrap().trim_end(), plugin.display().to_string());
        } else {
            assert_eq!(asked, ["project_code"], "{events:?}");
            assert_eq!(count, 1, "{events:?}");
            assert!(ran.is_err(), "an unapproved plugin hook ran");
        }
    }
}

/// A subagent's tool call fires `pre_tool`/`post_tool` with its own session and
/// `parent_session_id`; `turn_end` runs for the caller's turn only (design §B3, §B4).
#[tokio::test]
async fn child_calls_fire_tool_hooks_with_parent_session_id() {
    let task = json!({"subagent_type": "review", "prompt": "Echo in this project."}).to_string();
    let mut h = Harness::start(
        vec![
            calls(&[("t", "task", &task)]),
            calls(&[("e", "echo", r#"{"text":"hi"}"#)]),
            text("child done"),
            text("all done"),
        ],
        fake_tools(),
        json!({
            "agent": {"review": {"mode": "subagent", "description": "Reviews."}},
            "hooks": {
                "pre": {"event": "pre_tool", "tools": ["echo"], "command": "cat > pre_tool.json"},
                "post": {"event": "post_tool", "tools": ["echo"], "command": "cat > post_tool.json"},
                "end": hook("turn_end", "cat >> turn_end.jsonl"),
            },
        }),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let child = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id, metadata, ..
            } if call_id == "t" => metadata["session_id"].as_str().map(str::to_owned),
            _ => None,
        })
        .expect("the task call finished");
    let project = h.project();
    for name in ["pre_tool", "post_tool"] {
        let input: Value = serde_json::from_str(
            &std::fs::read_to_string(project.join(format!("{name}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(input["session_id"], child.as_str(), "{name}");
        assert_eq!(input["parent_session_id"], h.session_id.as_str(), "{name}");
        assert_eq!(input["agent"], "review", "{name}");
    }
    let ends = std::fs::read_to_string(project.join("turn_end.jsonl")).unwrap();
    let ends: Vec<Value> = ends
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(ends.len(), 1, "turn_end ran for the caller only: {ends:?}");
    assert_eq!(ends[0]["session_id"], h.session_id.as_str());
    assert!(ends[0].get("parent_session_id").is_none());
    // The child's hook runs are reported inside its wrapped events.
    let wrapped_hooks = events
        .iter()
        .filter(|e| matches!(e, AgentEvent::Subagent { event, .. } if matches!(**event, AgentEvent::HookFinished { .. })))
        .count();
    assert_eq!(wrapped_hooks, 2);
}
