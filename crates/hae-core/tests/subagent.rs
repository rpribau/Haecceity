//! Subagents (design §B3): the `task` tool, the child engine, inherited restrictions, wrapped
//! events, reply routing, interrupts, one child at a time, and usage.

mod common;

use std::sync::Arc;

use common::*;
use hae_protocol::{
    AgentEvent, Evidence, Gap, Message, Op, PermissionMode, PermissionReply, TurnEnd,
};
use hae_provider::{ChatRequest, ProviderError};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const REVIEW: &str = "Reviews the current diff for bugs. Read-only.";

fn config() -> Value {
    json!({"agent": {
        "review": {"mode": "subagent", "description": REVIEW, "prompt": "You review code."},
        "explore": {"mode": "subagent", "description": "Searches the codebase."},
    }})
}

/// Built-ins plus the fake `echo`, `ask` and `wait`.
fn tools() -> ToolRegistry {
    let mut registry = ToolRegistry::with_builtins();
    registry.register(Arc::new(EchoTool)).unwrap();
    registry.register(Arc::new(AskTool)).unwrap();
    registry.register(Arc::new(WaitTool::default())).unwrap();
    registry
}

fn task(id: &str, agent: &str, prompt: &str) -> (String, String, String) {
    let args = json!({"description": "Review the diff", "subagent_type": agent, "prompt": prompt});
    (id.into(), "task".into(), args.to_string())
}

fn calls_owned(list: &[(String, String, String)]) -> Reply {
    let refs: Vec<(&str, &str, &str)> = list
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    calls(&refs)
}

fn tool_names(request: &ChatRequest) -> Vec<String> {
    request.tools.iter().map(|t| t.name.clone()).collect()
}

/// `(session_id, inner event)` of every `Subagent` event.
fn wrapped(events: &[AgentEvent]) -> Vec<(String, AgentEvent)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Subagent {
                session_id, event, ..
            } => Some((session_id.clone(), (**event).clone())),
            _ => None,
        })
        .collect()
}

/// The top-level `ToolCallFinished` of `call_id`: `(output, is_error, metadata)`.
fn finished(events: &[AgentEvent], call_id: &str) -> (String, bool, Value) {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id: id,
                output,
                is_error,
                metadata,
                ..
            } if id == call_id => Some((output.clone(), *is_error, metadata.clone())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no ToolCallFinished for {call_id}: {events:?}"))
}

#[tokio::test]
async fn no_task_tool_with_only_builtin_agents() {
    let mut h = Harness::start(vec![text("hi")], tools(), json!({})).await;
    h.turn("hello").await;
    assert!(!tool_names(&h.provider.requests()[0]).contains(&"task".to_owned()));
}

#[tokio::test]
async fn task_tool_lists_both_agents() {
    let mut h = Harness::start(vec![text("hi")], tools(), config()).await;
    h.turn("hello").await;
    let request = &h.provider.requests()[0];
    let task = request.tools.iter().find(|t| t.name == "task").unwrap();
    assert!(
        task.description
            .starts_with("Run a subagent: a separate agent"),
        "{}",
        task.description
    );
    assert!(task.description.ends_with(&format!(
        "\n\nAgents (`subagent_type`):\n- explore: Searches the codebase.\n- review: {REVIEW}"
    )));
    assert_eq!(
        task.parameters,
        json!({
            "type": "object",
            "properties": {
                "description": { "type": "string", "description": "Optional: a short (3-5 words) description of the task" },
                "prompt": { "type": "string", "description": "The complete task for the agent, and what to report back" },
                "subagent_type": { "type": "string", "enum": ["explore", "review"], "description": "Which agent runs the task" }
            },
            "required": ["prompt", "subagent_type"]
        })
    );
}

#[tokio::test]
async fn delegation_returns_the_child_answer_wrapped() {
    let script = vec![
        calls_owned(&[task("call_1", "review", "Review src/parser.rs.")]),
        calls(&[("c1", "echo", r#"{"text": "looked"}"#)]),
        text("parser.rs:3 off by one"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config()).await;
    let events = h.turn("review it").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    // Exactly one top-level TurnFinished: the child's is wrapped.
    let top = events
        .iter()
        .filter(|e| matches!(e, AgentEvent::TurnFinished { .. }))
        .count();
    assert_eq!(top, 1);
    let (output, is_error, metadata) = finished(&events, "call_1");
    assert!(!is_error);
    assert_eq!(
        output,
        "<task agent=\"review\" status=\"completed\" evidence=\"no_change\">\nparser.rs:3 off by one\n</task>"
    );
    assert_eq!(metadata["agent"], "review");
    assert_eq!(metadata["steps"], 2);
    assert_eq!(metadata["usage"]["total_tokens"], 200);
    let child = metadata["session_id"].as_str().unwrap();
    assert_ne!(child, h.session_id);
    let inner = wrapped(&events);
    assert!(inner.iter().all(|(s, _)| s == child));
    assert!(matches!(inner.first(), Some((_, AgentEvent::TurnStarted))));
    assert!(matches!(
        inner.last(),
        Some((
            _,
            AgentEvent::TurnFinished {
                reason: TurnEnd::Completed
            }
        ))
    ));

    // The child request: the agent's prompt as system prompt, only the task as history, no
    // `task` or `todowrite` tool.
    let requests = h.provider.requests();
    let child_request = &requests[1];
    match &child_request.messages[..] {
        [Message::System { content }, Message::User { content: user }] => {
            assert!(content.starts_with("You review code."), "{content}");
            assert_eq!(user, "Review src/parser.rs.");
        }
        other => panic!("{other:?}"),
    }
    let names = tool_names(child_request);
    assert!(!names.contains(&"task".to_owned()), "{names:?}");
    assert!(!names.contains(&"todowrite".to_owned()), "{names:?}");
    assert!(names.contains(&"echo".to_owned()));

    // Usage: 3 parent-and-child requests of 100 tokens plus the parent's last one.
    let dir = h.shutdown().await;
    let store = hae_core::SessionStore {
        dir: dir.path().join("sessions"),
    };
    let sessions = store.list().unwrap();
    assert_eq!(sessions.len(), 1, "the child is not persisted");
    let session = store.load(&sessions[0].id).unwrap();
    assert_eq!(session.total_usage.total_tokens, 400);
}

#[tokio::test]
async fn a_child_whose_last_run_failed_is_tagged_failing_and_the_parent_gets_a_gap() {
    let script = vec![
        calls_owned(&[task("t", "explore", "Fix it.")]),
        calls(&[("w", "write", r#"{"filePath":"a.txt","content":"x"}"#)]),
        // The time a model takes; the write lands in this call's tree delta, not the next one's.
        calls(&[("s", "bash", r#"{"command":"sleep 0.3"}"#)]),
        calls(&[(
            "b",
            "bash",
            r#"{"command":"sh -c 'echo boom >&2; exit 3'"}"#,
        )]),
        text("fixed"),
        // The child's `FailedCommand` reminder (0.1) asks once more.
        text("it fails"),
        text("done"),
    ];
    let mut config = config();
    config["permission"] = json!("allow");
    let mut h = Harness::start(script, tools(), config).await;
    let events = h.turn("go").await;
    let (output, is_error, _) = finished(&events, "t");
    assert!(!is_error);
    assert_eq!(
        output,
        "<task agent=\"explore\" status=\"completed\" evidence=\"failing\">\nit fails\n</task>"
    );
    // The parent's own verdict (not the wrapped child's) counts the child's run and says the
    // child's evidence is negative.
    let verdict = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(verdict.evidence, Evidence::Failing, "{verdict:?}");
    assert_eq!(verdict.gaps, [Gap::SubagentUnknown], "{verdict:?}");
}

#[tokio::test]
async fn no_evidence_attribute_with_verify_report_off() {
    let script = vec![
        calls_owned(&[task("t", "review", "Look.")]),
        text("nothing"),
        text("done"),
    ];
    let mut config = config();
    config["verify"] = json!({"report": false});
    let mut h = Harness::start(script, tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(
        finished(&events, "t").0,
        "<task agent=\"review\" status=\"completed\">\nnothing\n</task>"
    );
}

#[tokio::test]
async fn plan_caller_denies_child_edits() {
    let script = vec![
        calls_owned(&[task("call_1", "review", "Fix it.")]),
        calls(&[("c1", "write", r#"{"filePath": "a.txt", "content": "x"}"#)]),
        text("could not write"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config()).await;
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    let events = h.turn("fix it").await;
    let child_request = &h.provider.requests()[1];
    let names = tool_names(child_request);
    assert!(!names.contains(&"write".to_owned()), "{names:?}");
    assert!(!names.contains(&"edit".to_owned()), "{names:?}");
    let result = wrapped(&events)
        .into_iter()
        .find_map(|(_, e)| match e {
            AgentEvent::ToolCallFinished { output, .. } => Some(output),
            _ => None,
        })
        .unwrap();
    assert!(result.starts_with("Permission denied: edit"), "{result}");
    assert!(!h.project().join("a.txt").exists());
}

#[tokio::test]
async fn child_cannot_call_task() {
    let script = vec![
        calls_owned(&[task("call_1", "review", "Delegate.")]),
        calls_owned(&[task("c1", "explore", "Nested.")]),
        text("no nesting"),
        text("stopping"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config()).await;
    let events = h.turn("go").await;
    // The child's error draws the failed-command reminder; no third session appears.
    let sessions: std::collections::BTreeSet<String> =
        wrapped(&events).into_iter().map(|(s, _)| s).collect();
    assert_eq!(sessions.len(), 1, "no grandchild");
    assert_eq!(h.provider.requests().len(), 5);
    let (_, inner) = wrapped(&events)
        .into_iter()
        .find(|(_, e)| matches!(e, AgentEvent::ToolCallFinished { .. }))
        .unwrap();
    let AgentEvent::ToolCallFinished {
        output, is_error, ..
    } = inner
    else {
        unreachable!()
    };
    assert!(is_error);
    assert!(output.contains("unknown tool `task`"), "{output}");
}

#[tokio::test]
async fn child_ask_is_unwrapped_and_its_reply_resolves() {
    let script = vec![
        calls_owned(&[task("call_1", "review", "Ask.")]),
        calls(&[("c1", "ask", r#"{"pattern": "x"}"#)]),
        text("asked"),
        text("done"),
    ];
    let mut config = config();
    config["permission"] = json!({"ask": "ask"});
    let mut h = Harness::start(script, tools(), config).await;
    let parent = h.session_id.clone();
    let mut asked = None;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { request } => {
                asked = Some(request.session_id.clone());
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Once,
                }]
            }
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let asked = asked.expect("the child asked");
    assert_ne!(asked, parent);
    let (output, is_error, metadata) = finished(&events, "call_1");
    assert!(!is_error, "{output}");
    assert_eq!(metadata["session_id"], asked.as_str());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::PermissionResolved { .. })),
        "resolution is unwrapped too"
    );
}

#[tokio::test]
async fn interrupt_during_the_child_cancels_the_task() {
    let script = vec![
        calls_owned(&[task("call_1", "review", "Wait.")]),
        calls(&[("c1", "wait", "{}")]),
    ];
    let mut h = Harness::start(script, tools(), config()).await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::Subagent { event, .. }
                if matches!(**event, AgentEvent::ToolCallStarted { .. }) =>
            {
                vec![Op::Interrupt]
            }
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    let (output, is_error, _) = finished(&events, "call_1");
    assert!(is_error);
    assert_eq!(output, "[Tool execution was interrupted]");
}

#[tokio::test]
async fn parallel_tasks_run_one_after_the_other() {
    let script = vec![
        calls_owned(&[
            task("call_1", "review", "First."),
            task("call_2", "explore", "Second."),
        ]),
        text("one"),
        text("two"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config()).await;
    let events = h.turn("go").await;
    let order: Vec<(String, &str)> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Subagent {
                parent_call_id,
                event,
                ..
            } => match **event {
                AgentEvent::TurnStarted => Some((parent_call_id.clone(), "started")),
                AgentEvent::TurnFinished { .. } => Some((parent_call_id.clone(), "finished")),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        order,
        vec![
            ("call_1".to_owned(), "started"),
            ("call_1".to_owned(), "finished"),
            ("call_2".to_owned(), "started"),
            ("call_2".to_owned(), "finished"),
        ]
    );
    assert!(finished(&events, "call_1").0.contains("\none\n"));
    assert!(finished(&events, "call_2").0.contains("\ntwo\n"));
}

#[tokio::test]
async fn child_failure_is_a_tool_error() {
    let script = vec![
        calls_owned(&[task("call_1", "review", "Fail.")]),
        Reply::Error(ProviderError::BadRequest {
            message: "bad".into(),
        }),
        text("it failed"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config()).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let (output, is_error, _) = finished(&events, "call_1");
    assert!(is_error);
    assert!(output.starts_with("Subagent review failed: "), "{output}");
}

#[tokio::test]
async fn task_denied_by_the_caller_rules() {
    let mut config = config();
    config["permission"] = json!({"task": {"review": "deny"}});
    let script = vec![
        calls_owned(&[task("call_1", "review", "Go.")]),
        text("denied"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config).await;
    let events = h.turn("go").await;
    let task = h.provider.requests()[0]
        .tools
        .iter()
        .find(|t| t.name == "task")
        .cloned()
        .unwrap();
    assert!(!task.description.contains("- review:"));
    let (output, is_error, _) = finished(&events, "call_1");
    assert!(is_error);
    // `review` is no longer in the enum, so the schema refuses it before the permission check.
    assert!(output.contains("explore"), "{output}");
    assert!(wrapped(&events).is_empty(), "no child ran");
}

/// The child shares plan mode (T39-001): its read-only `bash` runs unasked, a writing one is
/// denied unasked and changes nothing.
#[tokio::test]
async fn plan_caller_child_bash_is_read_only() {
    let script = vec![
        calls_owned(&[task("call_1", "review", "Run ls.")]),
        calls(&[("c1", "bash", r#"{"command": "ls", "description": "list"}"#)]),
        calls(&[(
            "c2",
            "bash",
            r#"{"command": "touch pwned", "description": "x"}"#,
        )]),
        text("not allowed"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config()).await;
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    let mut asked = Vec::new();
    h.turn_with("go", |e| match e {
        AgentEvent::PermissionRequested { request } => {
            asked.push(request.permission.clone());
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
    assert!(asked.is_empty(), "{asked:?}");
    assert!(!h.project().join("pwned").exists());
}
