//! SUBAGENTS SA3 (§5): the caps on a turn's children (count, tokens, wall time, the brief) and
//! how a capped or interrupted child is stopped (`[B8]` to `[B11]`, T66-001).

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures::future::BoxFuture;
use hae_protocol::{AgentEvent, Op, PermissionReply, ToolDefinition, TurnEnd};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};

const BRIEF: &str = "Find where the parser lives in src.";

/// `review` and `scout`, two writing agents, with `subagents` settings.
fn config(subagents: Value) -> Value {
    json!({
        "agent": {
            "review": {"mode": "subagent", "description": "Reviews code.", "prompt": "You review code."},
            "scout": {"mode": "subagent", "description": "Searches the codebase."},
        },
        "subagents": subagents,
    })
}

/// `nap {seconds}`: sleeps on the (paused) clock, then answers `rested`.
struct NapTool;

impl Tool for NapTool {
    fn name(&self) -> &str {
        "nap"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "nap".into(),
            description: "test tool nap".into(),
            parameters: json!({"type": "object", "properties": {"seconds": {"type": "integer"}}}),
        }
    }

    fn execute(&self, args: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let seconds = args["seconds"].as_u64().unwrap_or(1);
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            Ok(ToolOutput {
                title: "nap".into(),
                output: "rested".into(),
                metadata: Value::Null,
            })
        })
    }
}

fn tools() -> ToolRegistry {
    let mut registry = ToolRegistry::with_builtins();
    registry.register(Arc::new(EchoTool)).unwrap();
    registry.register(Arc::new(AskTool)).unwrap();
    registry.register(Arc::new(WaitTool::default())).unwrap();
    registry.register(Arc::new(NapTool)).unwrap();
    registry
}

fn task(id: &str, agent: &str, prompt: &str) -> (String, String, String) {
    let args = json!({"description": "look around", "subagent_type": agent, "prompt": prompt});
    (id.into(), "task".into(), args.to_string())
}

fn step(list: &[(String, String, String)]) -> Reply {
    let refs: Vec<(&str, &str, &str)> = list
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    calls(&refs)
}

/// `(output, is_error)` of the top-level `ToolCallFinished` of `call_id`.
fn finished(events: &[AgentEvent], call_id: &str) -> (String, bool) {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id: id,
                output,
                is_error,
                ..
            } if id == call_id => Some((output.clone(), *is_error)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no ToolCallFinished for {call_id}"))
}

fn started_children(events: &[AgentEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, AgentEvent::Subagent { event, .. } if matches!(**event, AgentEvent::TurnStarted)))
        .count()
}

/// The `subagent` records of the session's trace.
fn subagent_records(dir: &std::path::Path) -> Vec<Value> {
    let traces = dir.join("traces");
    let file = std::fs::read_dir(&traces).unwrap().next().unwrap().unwrap();
    std::fs::read_to_string(file.path())
        .unwrap()
        .lines()
        .filter(|l| l.contains("\"subagent\""))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// SA7d: the limit the call's child hit, as its record keeps it for the front ends.
fn limit(events: &[AgentEvent], id: &str) -> u64 {
    let found = events.iter().find_map(|e| match e {
        AgentEvent::ToolCallFinished {
            call_id, metadata, ..
        } if call_id == id => metadata["children"][0]["limit"].as_u64(),
        _ => None,
    });
    found.expect("a limit in the record")
}

#[tokio::test]
async fn the_ninth_child_of_a_turn_is_refused_by_name() {
    // Nine calls in one step run at the same time: a check made before the place is taken
    // would let all of them pass (`[B8]`).
    let list: Vec<_> = (1..=9)
        .map(|i| {
            task(
                &format!("t{i}"),
                "review",
                &format!("Review part {i} of src."),
            )
        })
        .collect();
    let mut script = vec![step(&list)];
    script.extend((1..=8).map(|i| text(&format!("report {i}"))));
    // The refusal is an error result: the parent gets its one reminder, then ends.
    script.extend([text("done"), text("done")]);
    let mut h = Harness::start(script, tools(), config(json!({}))).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(started_children(&events), 8);
    let refused: Vec<String> = (1..=9)
        .map(|i| finished(&events, &format!("t{i}")))
        .filter(|(_, error)| *error)
        .map(|(output, _)| output)
        .collect();
    assert_eq!(
        refused,
        ["task: 8 subagents already ran in this turn (the limit). Do the rest yourself."]
    );
}

#[tokio::test]
async fn a_new_turn_starts_with_a_fresh_count() {
    let script = vec![
        step(&[task("a", "review", BRIEF)]),
        text("one"),
        step(&[task("b", "scout", "Find every caller of parse in src.")]),
        text("refused, so I stop"),
        text("stopped"),
        step(&[task("c", "scout", "Find every caller of parse in src.")]),
        text("two"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({"per_turn": 1}))).await;
    let events = h.turn("go").await;
    assert!(!finished(&events, "a").1);
    let (output, error) = finished(&events, "b");
    assert!(error);
    assert_eq!(
        output,
        "task: 1 subagents already ran in this turn (the limit). Do the rest yourself."
    );
    // The same brief, refused for the count, may run in the next turn.
    let events = h.turn("again").await;
    let (output, error) = finished(&events, "c");
    assert!(!error, "{output}");
}

#[tokio::test]
async fn a_short_brief_is_refused_and_does_not_count() {
    let script = vec![
        step(&[task("short", "review", "Look.")]),
        step(&[task("cjk", "review", "找解析器")]),
        step(&[task("ok", "review", BRIEF)]),
        text("report"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({"per_turn": 1}))).await;
    let events = h.turn("go").await;
    let advice = "The subagent sees nothing of this conversation: say what to find, where to look and what to report.";
    assert_eq!(
        finished(&events, "short"),
        (format!("task: the brief has 1 word. {advice}"), true)
    );
    // `[B11]`: no spaces in Chinese; 4 characters are still too few.
    assert_eq!(
        finished(&events, "cjk"),
        (format!("task: the brief has 4 characters. {advice}"), true)
    );
    // Neither took the one place of the turn.
    let (output, error) = finished(&events, "ok");
    assert!(!error, "{output}");
}

#[tokio::test]
async fn the_same_brief_twice_is_refused() {
    let script = vec![
        // The first try fails: it may be tried again (`[B8]`).
        step(&[task("fail", "review", BRIEF)]),
        Reply::Error(hae_provider::ProviderError::BadRequest {
            message: "boom".into(),
        }),
        step(&[task("again", "review", BRIEF)]),
        text("report"),
        // White space does not make it new.
        step(&[task(
            "twice",
            "review",
            "Find where  the parser\nlives in src.",
        )]),
        // Another agent with the same brief is another task.
        step(&[task("other", "scout", BRIEF)]),
        text("scout report"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({}))).await;
    let events = h.turn("go").await;
    assert!(finished(&events, "fail").1);
    assert!(!finished(&events, "again").1);
    assert_eq!(
        finished(&events, "twice"),
        (
            "task: this same task already ran in this turn. Use its report above.".into(),
            true
        )
    );
    assert!(!finished(&events, "other").1);
}

#[tokio::test(start_paused = true)]
async fn a_child_past_its_time_gets_one_last_step_then_is_dropped() {
    let script = vec![
        step(&[task("t", "review", BRIEF)]),
        // The child's first step outlives its 5 s.
        calls(&[("n", "nap", r#"{"seconds": 8}"#)]),
        // Its last step: tools off.
        text("found src/parser.rs before the time ran out"),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({"seconds": 5}))).await;
    let events = turn_untimed(&mut h, "go").await;
    let (output, error) = finished(&events, "t");
    assert!(!error, "{output}");
    assert!(
        output.starts_with("<task agent=\"review\" status=\"timeout\""),
        "{output}"
    );
    assert!(output.contains("\nfound src/parser.rs before the time ran out\n</task>\n"));
    assert!(
        output.ends_with(
            "The subagent was stopped after 5 s. Its report may be incomplete; check it."
        )
    );
    assert_eq!(limit(&events, "t"), 5);
    let last = &h.provider.requests()[2];
    let prompt = format!("{:?}", last.messages.last());
    assert!(
        prompt.contains("MAXIMUM STEPS REACHED"),
        "tools off: {prompt}"
    );
    let dir = h.shutdown().await;
    assert_eq!(subagent_records(dir.path())[0]["cut"], "timeout");

    // A child stuck in one call past deadline + 60 s is cancelled, waited for, then reported.
    let script = vec![
        step(&[task("t", "review", BRIEF)]),
        calls(&[("w", "wait", "{}")]),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({"seconds": 5}))).await;
    let events = turn_untimed(&mut h, "go").await;
    let (output, error) = finished(&events, "t");
    assert!(!error, "{output}");
    assert!(output.contains("status=\"timeout\""), "{output}");
    assert!(output.contains("tokens=\"100\""), "{output}");
    // Its own run ended: the child's TurnFinished and trace record were written.
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::Subagent { event, .. }
        if matches!(**event, AgentEvent::TurnFinished { reason: TurnEnd::Interrupted })))
    );
    let dir = h.shutdown().await;
    let record = &subagent_records(dir.path())[0];
    assert_eq!(record["cut"], "timeout");
    assert_eq!(record["end"], "interrupted");
    assert_eq!(record["prompt_tokens"], 50);
}

#[tokio::test(start_paused = true)]
async fn the_clock_stops_while_the_child_waits_for_the_person() {
    let script = vec![
        step(&[task("t", "review", BRIEF)]),
        calls(&[("a", "ask", r#"{"pattern": "x"}"#)]),
        text("asked and found it"),
        text("done"),
    ];
    let mut cfg = config(json!({"seconds": 5}));
    cfg["permission"] = json!({"ask": "ask"});
    let mut h = Harness::start(script, tools(), cfg).await;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let mut events = Vec::new();
    loop {
        let event = h.handle.events.recv().await.expect("engine stopped");
        if let AgentEvent::PermissionRequested { request } = &event {
            // Ten minutes in the dialog, twice the child's time and past its hard stop.
            tokio::time::sleep(Duration::from_secs(600)).await;
            h.send(Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Once,
            })
            .await;
        }
        let done = matches!(event, AgentEvent::TurnFinished { .. });
        events.push(event);
        if done {
            break;
        }
    }
    let (output, error) = finished(&events, "t");
    assert!(!error, "{output}");
    assert!(output.contains("status=\"completed\""), "{output}");
    assert!(output.contains("\nasked and found it\n"), "{output}");
}

#[tokio::test]
async fn the_token_budget_stops_running_children_and_refuses_new_ones() {
    let script = vec![
        step(&[task("t", "review", BRIEF)]),
        // 100 tokens: the budget of 100 is used, the next step is the child's last.
        calls(&[("e", "echo", r#"{"text": "hi"}"#)]),
        text("what I found so far"),
        step(&[task("u", "scout", "Find every caller of parse in src.")]),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({"tokens_per_turn": 100}))).await;
    let events = h.turn("go").await;
    let (output, error) = finished(&events, "t");
    assert!(!error, "{output}");
    assert!(output.contains("status=\"budget\""), "{output}");
    assert!(output.ends_with(
        "The subagent was stopped: this turn's subagent token limit (100) is used up. Its report may be incomplete; check it."
    ));
    assert_eq!(limit(&events, "t"), 100);
    assert_eq!(
        finished(&events, "u"),
        (
            "task: the subagents of this turn used 100 tokens (the limit). Do the rest yourself."
                .into(),
            true
        )
    );
    assert_eq!(started_children(&events), 1);
}

#[tokio::test(start_paused = true)]
async fn a_hard_stop_still_reports_the_files_read() {
    let script = vec![
        step(&[task("t", "review", BRIEF)]),
        calls(&[("r", "read", r#"{"filePath": "src/parser.rs"}"#)]),
        calls(&[("w", "wait", "{}")]),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({"seconds": 5}))).await;
    std::fs::create_dir_all(h.project().join("src")).unwrap();
    std::fs::write(h.project().join("src/parser.rs"), "fn parse() {}\n").unwrap();
    let events = turn_untimed(&mut h, "go").await;
    let (output, error) = finished(&events, "t");
    assert!(!error, "{output}");
    assert!(output.contains("status=\"timeout\""), "{output}");
    assert!(
        output.contains("\n<files read=\"src/parser.rs\" changed=\"none\"/>\n"),
        "{output}"
    );
}

/// T66-001: the tokens of a child the person interrupts are in the session's total, and the
/// child, waited for, writes its trace record.
#[tokio::test]
async fn an_interrupted_childs_tokens_are_counted() {
    let script = vec![
        step(&[task("t", "review", BRIEF)]),
        calls(&[("w", "wait", "{}")]),
    ];
    let mut h = Harness::start(script, tools(), config(json!({}))).await;
    let id = h.session_id.clone();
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
    assert_eq!(
        finished(&events, "t"),
        ("[Tool execution was interrupted]".into(), true)
    );
    let session = h.store().load(&id).unwrap();
    // The parent's 100 and the child's 100.
    assert_eq!(session.total_usage.total_tokens, 200);
    let dir = h.shutdown().await;
    let record = &subagent_records(dir.path())[0];
    assert_eq!(record["end"], "interrupted");
    assert_eq!(record["prompt_tokens"], 50);
    assert!(record.get("cut").is_none(), "{record}");
}

/// A model cannot reset a cap: only a person's new turn does (`TurnChildren::reset` has one
/// caller, `Engine::turn`). Here the count holds across the parent's steps, after a refusal.
#[tokio::test]
async fn no_step_or_retry_of_the_model_resets_the_count() {
    let script = vec![
        step(&[task("a", "review", BRIEF)]),
        text("one"),
        step(&[task("b", "scout", "Find every caller of parse in src.")]),
        step(&[task("c", "scout", "Find every test of parse in tests.")]),
        text("done"),
    ];
    let mut h = Harness::start(script, tools(), config(json!({"per_turn": 1}))).await;
    let events = h.turn("go").await;
    assert!(!finished(&events, "a").1);
    assert!(finished(&events, "b").1);
    assert!(finished(&events, "c").1);
    assert_eq!(started_children(&events), 1);
}

/// The grace a cancelled `task` call gets is for its child only: Esc at the call's own dialog
/// ends the turn at once, the dialog closed.
#[tokio::test]
async fn interrupt_at_the_task_ask_does_not_wait() {
    let script = vec![step(&[task("t", "review", BRIEF)])];
    let mut cfg = config(json!({}));
    cfg["permission"] = json!({"task": "ask"});
    let mut h = Harness::start(script, tools(), cfg).await;
    let start = std::time::Instant::now();
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { .. } => vec![Op::Interrupt],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::PermissionResolved { .. }))
    );
    assert_eq!(started_children(&events), 0);
}
