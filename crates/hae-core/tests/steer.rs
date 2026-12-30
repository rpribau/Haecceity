//! 0.3.2 AT4 (ATTACH-STEER-IMAGES.md §9, `[A10]` to `[A15]`, `[A28]`): a steer cuts the running step
//! and the same turn goes on with the person's instruction; Esc still ends the turn at any moment.

mod common;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use futures::future::BoxFuture;
use hae_core::{EngineDeps, TraceRecord};
use hae_protocol::{
    AgentEvent, CallClass, Evidence, Message, Op, PermissionMode, PermissionReply, ReminderKind,
    TurnEnd, Verdict,
};
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError, ProviderEvent};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

const REMINDER: &str = "<system-reminder>The person interrupted this turn";
const CUT: &str = "[Tool execution was interrupted]";
const NOT_RUN: &str = "Not run: the person redirected the turn.";

fn steer(text: &str) -> Op {
    Op::Steer {
        text: text.into(),
        attachments: Vec::new(),
    }
}

fn input(text: &str) -> Op {
    Op::UserInput {
        text: text.into(),
        attachments: Vec::new(),
    }
}

/// `hold`: once it runs it sends its ops itself, so they never come before the call has started,
/// then waits for ever.
#[derive(Default)]
struct HoldTool {
    ops: Arc<Mutex<Option<mpsc::Sender<Op>>>>,
    send: Mutex<VecDeque<Vec<Op>>>,
}

impl HoldTool {
    /// `send` goes out at the first call; a later call only waits, unless the test adds more.
    fn new(send: Vec<Op>) -> Arc<Self> {
        Arc::new(Self {
            send: Mutex::new([send].into()),
            ..Self::default()
        })
    }
}

fn definition(name: &str) -> hae_protocol::ToolDefinition {
    hae_protocol::ToolDefinition {
        name: name.into(),
        description: format!("test tool {name}"),
        parameters: json!({"type": "object", "properties": {}}),
    }
}

impl Tool for HoldTool {
    fn name(&self) -> &str {
        "hold"
    }

    fn definition(&self) -> hae_protocol::ToolDefinition {
        definition("hold")
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let ops = self.ops.lock().unwrap().clone().expect("the test's ops");
            let send = self.send.lock().unwrap().pop_front();
            for op in send.unwrap_or_default() {
                ops.send(op).await.unwrap();
            }
            std::future::pending().await
        })
    }
}

/// `fail`: always the same error, after longer than the trace's slack for a file's time.
struct FailTool;

impl Tool for FailTool {
    fn name(&self) -> &str {
        "fail"
    }

    fn definition(&self) -> hae_protocol::ToolDefinition {
        definition("fail")
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(250)).await;
            Err(ToolError::Failed("no such thing".into()))
        })
    }
}

fn tools(hold: &Arc<HoldTool>) -> ToolRegistry {
    let mut registry = ToolRegistry::with_builtins();
    registry.register(Arc::new(EchoTool)).unwrap();
    registry.register(Arc::new(AskTool)).unwrap();
    registry.register(Arc::new(FailTool)).unwrap();
    registry.register(hold.clone()).unwrap();
    registry
}

async fn start(script: Vec<Reply>, hold: &Arc<HoldTool>, config: Value) -> Harness {
    let h = Harness::start(script, tools(hold), config).await;
    *hold.ops.lock().unwrap() = Some(h.handle.ops.clone());
    h
}

fn sent(request: &ChatRequest) -> Vec<(&'static str, String)> {
    (request.messages.iter())
        .map(|m| match m {
            Message::System { .. } => ("system", String::new()),
            Message::User { content, .. } => ("user", content.clone()),
            Message::Assistant { content, .. } => {
                ("assistant", content.clone().unwrap_or_default())
            }
            Message::Tool { content, .. } => ("tool", content.clone()),
        })
        .collect()
}

fn results(events: &[AgentEvent]) -> Vec<(String, String, bool)> {
    (events.iter())
        .filter_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id,
                output,
                is_error,
                ..
            } => Some((call_id.clone(), output.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

fn steered(events: &[AgentEvent]) -> Vec<(String, u32)> {
    (events.iter())
        .filter_map(|e| match e {
            AgentEvent::Steered { text, cancelled } => Some((text.clone(), *cancelled)),
            _ => None,
        })
        .collect()
}

fn count(events: &[AgentEvent], kind: &str) -> usize {
    kinds(events).iter().filter(|k| *k == kind).count()
}

fn records(h: &Harness) -> Vec<TraceRecord> {
    let file = h.dir.path().join(format!("traces/{}.jsonl", h.session_id));
    let text = std::fs::read_to_string(file).unwrap();
    (text.lines().skip(1))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn steer_notes(records: &[TraceRecord]) -> Vec<String> {
    (records.iter())
        .filter_map(|r| match r {
            TraceRecord::Note { text, .. } if text.starts_with("steer:") => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn verdict(events: &[AgentEvent]) -> Verdict {
    (events.iter())
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.clone()),
            _ => None,
        })
        .expect("a verdict")
}

/// Sends `ops` once `file` exists.
fn when(h: &Harness, file: PathBuf, ops: Vec<Op>) {
    let tx = h.handle.ops.clone();
    tokio::spawn(async move {
        while !file.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        for op in ops {
            tx.send(op).await.unwrap();
        }
    });
}

/// A `bash` call that writes `files`, says it runs, and would go on for a minute.
fn long_command(files: &str) -> String {
    let command = format!("{files} touch \"$PWD/../running\"; sleep 60");
    json!({"command": command, "description": "long"}).to_string()
}

fn allow_all() -> Value {
    json!({"permission": {"*": "allow", "external_directory": "allow"}})
}

#[tokio::test]
async fn a_steer_cuts_the_stream_and_the_same_turn_goes_on() {
    let script = vec![
        Reply::Stall(vec![
            ProviderEvent::ReasoningDelta("thinking".into()),
            ProviderEvent::TextDelta("half an ans".into()),
        ]),
        text("the parser it is"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h
        .turn_with("fix everything", |e| match e {
            AgentEvent::TextDelta { text } if text == "half an ans" => {
                vec![steer("only the parser")]
            }
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(steered(&events), [("only the parser".to_owned(), 0)]);
    // One turn; after the cut step's last event comes `Steered`, then the next step.
    let kinds = kinds(&events);
    assert_eq!(count(&events, "turn_started"), 1, "{kinds:?}");
    let at = kinds.iter().position(|k| k == "steered").unwrap();
    assert_eq!(kinds[at + 1], "step_started", "{kinds:?}");
    let sent = sent(&h.provider.requests()[1]);
    assert_eq!(sent[2], ("assistant", "half an ans".to_owned()));
    assert_eq!(sent[3].0, "user");
    assert!(sent[3].1.starts_with(REMINDER), "{sent:?}");
    assert!(sent[3].1.ends_with("</system-reminder>\n\nonly the parser"));
    assert_eq!(sent.len(), 4, "{sent:?}");
}

#[tokio::test]
async fn finished_calls_and_their_results_are_kept() {
    let hold = HoldTool::new(vec![steer("stop there")]);
    let script = vec![
        calls(&[("e", "echo", r#"{"text": "first"}"#)]),
        calls(&[("f", "echo", r#"{"text": "second"}"#), ("h", "hold", "{}")]),
        text("ok"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(
        results(&events),
        [
            ("e".to_owned(), "first".to_owned(), false),
            ("f".to_owned(), "second".to_owned(), false),
            ("h".to_owned(), CUT.to_owned(), true),
        ]
    );
    assert_eq!(steered(&events), [("stop there".to_owned(), 1)]);
    let sent = tool_results(h.provider.requests().last().unwrap());
    let outputs: Vec<&str> = sent.iter().map(|(_, o)| o.as_str()).collect();
    assert_eq!(outputs, ["first", "second", CUT]);
}

#[tokio::test]
async fn a_running_command_is_cancelled_and_its_result_says_so() {
    let hold = HoldTool::new(Vec::new());
    let script = vec![
        calls(&[("b", "bash", &long_command(""))]),
        text("stopped, on it"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    when(&h, h.dir.path().join("running"), vec![steer("not that")]);
    let started = Instant::now();
    let events = h.turn("go").await;
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(results(&events), [("b".to_owned(), CUT.to_owned(), true)]);
    assert_eq!(steered(&events), [("not that".to_owned(), 1)]);
}

/// `[A13]`: a call that had not started does not run, says so, and a `task` among them waits none
/// of its grace.
#[tokio::test]
async fn a_call_not_started_is_not_run_and_waits_no_grace() {
    let hold = HoldTool::new(vec![steer("no more")]);
    let write = json!({"filePath": "late.txt", "content": "x"}).to_string();
    let task = json!({"prompt": "look", "description": "look"}).to_string();
    let script = vec![
        calls(&[
            ("h", "hold", "{}"),
            ("w", "write", &write),
            ("t", "task", &task),
        ]),
        text("ok"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    let started = Instant::now();
    let events = h.turn("go").await;
    // The grace of a `task` is five seconds.
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(
        results(&events),
        [
            ("h".to_owned(), CUT.to_owned(), true),
            ("w".to_owned(), NOT_RUN.to_owned(), true),
            ("t".to_owned(), NOT_RUN.to_owned(), true),
        ]
    );
    assert!(!h.project().join("late.txt").exists());
    assert_eq!(steered(&events), [("no more".to_owned(), 1)]);
    assert_eq!(
        steer_notes(&records(&h)),
        [
            "steer: the person redirected the turn at step 1; 1 call cancelled (hold), 2 not run; 7 characters"
        ]
    );
}

#[tokio::test]
async fn every_tool_call_of_the_cut_step_has_a_result() {
    let hold = HoldTool::new(vec![steer("no")]);
    let script = vec![
        calls(&[
            ("a", "echo", r#"{"text": "x"}"#),
            ("b", "hold", "{}"),
            ("c", "echo", r#"{"text": "y"}"#),
            ("d", "nowhere", "{not json"),
        ]),
        text("ok"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    h.turn("go").await;
    let store = h.store();
    let id = h.session_id.clone();
    let requests = h.provider.requests();
    let _dir = h.shutdown().await;
    for messages in [
        requests[1].messages.clone(),
        store.load(&id).unwrap().messages,
    ] {
        let mut open: Vec<String> = Vec::new();
        for m in &messages {
            match m {
                Message::Assistant { tool_calls, .. } => {
                    assert!(open.is_empty(), "{open:?} have no result");
                    open = tool_calls.iter().map(|c| c.id.clone()).collect();
                }
                Message::Tool { tool_call_id, .. } => {
                    assert_eq!(&open.remove(0), tool_call_id);
                }
                Message::User { .. } => assert!(open.is_empty(), "{open:?} have no result"),
                Message::System { .. } => {}
            }
        }
    }
}

#[tokio::test]
async fn the_instruction_is_stored_with_its_mark_and_is_not_a_turn_start() {
    let hold = HoldTool::new(vec![steer("only the parser")]);
    let script = vec![
        calls(&[("h", "hold", "{}")]),
        text("ok"),
        text("second turn"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    h.turn("one").await;
    h.turn("two").await;
    let (store, id) = (h.store(), h.session_id.clone());
    let _dir = h.shutdown().await;
    let session = store.load(&id).unwrap();
    let users: Vec<(&str, bool)> = (session.messages.iter())
        .filter_map(|m| match m {
            Message::User { content, steer, .. } => Some((content.as_str(), *steer)),
            _ => None,
        })
        .collect();
    assert_eq!(users.len(), 3, "{users:?}");
    assert_eq!((users[0], users[2]), (("one", false), ("two", false)));
    assert!(users[1].1 && users[1].0.starts_with(REMINDER), "{users:?}");
    let starts = hae_core::knowledge::turn_starts(&session);
    let texts: Vec<&str> = (starts.iter())
        .map(|i| match &session.messages[*i] {
            Message::User { content, .. } => content.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(texts, ["one", "two"]);
    // The mark alone says it too.
    let mut marked = session.clone();
    for m in &mut marked.messages {
        if let Message::User {
            content,
            steer: true,
            typed: None,
            ..
        } = m
        {
            *content = "no reminder".into();
        }
    }
    assert_eq!(hae_core::knowledge::turn_starts(&marked), starts);
}

/// 0.3.1 reads the file without the mark: its rule (`starts_a_turn`) is the reminder at the start.
#[tokio::test]
async fn an_older_reader_does_not_count_a_steer_as_a_turn() {
    let hold = HoldTool::new(vec![steer("only the parser")]);
    let script = vec![calls(&[("h", "hold", "{}")]), text("ok")];
    let mut h = start(script, &hold, allow_all()).await;
    h.turn("one").await;
    let file = h.store().dir.join(format!("{}.json", h.session_id));
    let _dir = h.shutdown().await;
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(saved["format_version"], 2, "{saved}");
    let turns: Vec<&str> = (saved["messages"].as_array().unwrap().iter())
        .filter(|m| m["role"] == "user")
        .map(|m| m["content"].as_str().unwrap())
        .filter(|c| !c.starts_with("<system-reminder>"))
        .collect();
    assert_eq!(turns, ["one"]);
}

#[tokio::test]
async fn a_steer_with_nothing_running_is_a_message() {
    let mut h = Harness::start(vec![text("hi")], fake_tools(), json!({})).await;
    h.send(steer("hello")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(steered(&events).is_empty());
    assert_eq!(count(&events, "turn_started"), 1);
    assert_eq!(sent(&h.provider.requests()[0])[1], ("user", "hello".into()));
    let (store, id) = (h.store(), h.session_id.clone());
    let _dir = h.shutdown().await;
    assert!(matches!(
        &store.load(&id).unwrap().messages[0],
        Message::User { steer: false, .. }
    ));
}

#[tokio::test]
async fn two_steers_are_applied_in_order() {
    let hold = HoldTool::new(vec![steer("first"), steer("then this")]);
    let script = vec![calls(&[("h", "hold", "{}")]), text("ok"), text("spare")];
    let mut h = start(script, &hold, allow_all()).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let texts: Vec<String> = steered(&events).into_iter().map(|(t, _)| t).collect();
    assert_eq!(texts, ["first", "then this"]);
    assert_eq!(count(&events, "turn_started"), 1);
    let last = sent(h.provider.requests().last().unwrap());
    let at = |s: &str| last.iter().position(|(_, c)| c.ends_with(s)).unwrap();
    assert!(at("\n\nfirst") < at("\n\nthen this"), "{last:?}");
}

#[tokio::test]
async fn esc_after_a_steer_ends_the_turn() {
    let hold = HoldTool::new(vec![steer("on it")]);
    let script = vec![
        calls(&[("h", "hold", "{}")]),
        Reply::Stall(vec![ProviderEvent::TextDelta("going on".into())]),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::TextDelta { .. } => vec![Op::Interrupt],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    assert_eq!(steered(&events).len(), 1);
}

/// `[A10]`: the Esc right behind a steer, before the next step has a token of its own.
#[tokio::test]
async fn esc_between_a_steer_and_the_next_step_ends_the_turn() {
    for round in 0..20 {
        let hold = HoldTool::new(vec![steer("on it"), Op::Interrupt]);
        let script = vec![
            calls(&[("h", "hold", "{}")]),
            Reply::Stall(vec![ProviderEvent::TextDelta("too late".into())]),
        ];
        let mut h = start(script, &hold, allow_all()).await;
        let events = h.turn("go").await;
        assert_eq!(finish_reason(&events), TurnEnd::Interrupted, "{round}");
        let said = events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { .. }));
        assert!(!said, "round {round}: a step ran after Esc");
        h.handle.task.abort();
    }
}

#[tokio::test]
async fn an_open_ask_is_closed_unanswered() {
    let script = vec![
        calls(&[("a", "ask", r#"{"pattern":"x"}"#)]),
        text("fine, not that"),
    ];
    let config = json!({"permission": {"ask": "ask"}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { .. } => vec![steer("not that")],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let at = |f: &dyn Fn(&AgentEvent) -> bool| events.iter().position(f).unwrap();
    let closed = at(&|e| {
        matches!(e, AgentEvent::PermissionResolved { reply, .. }
            if *reply == PermissionReply::Reject { feedback: None })
    });
    assert!(closed < at(&|e| matches!(e, AgentEvent::Steered { .. })));
    assert_eq!(results(&events), [("a".to_owned(), CUT.to_owned(), true)]);
}

#[tokio::test]
async fn queued_prompts_wait_for_the_turn_as_before() {
    let hold = HoldTool::new(vec![input("queued"), steer("now this")]);
    let script = vec![
        calls(&[("h", "hold", "{}")]),
        text("this"),
        text("the queued one"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    let first = h.turn("go").await;
    assert_eq!(steered(&first).len(), 1);
    assert_eq!(finish_reason(&first), TurnEnd::Completed);
    let second = h.collect(&mut |_| Vec::new()).await;
    assert!(steered(&second).is_empty());
    let last = sent(h.provider.requests().last().unwrap());
    assert_eq!(last.last().unwrap(), &("user", "queued".to_owned()));
}

#[tokio::test]
async fn the_trace_has_one_turn_and_one_steer_note() {
    let hold = HoldTool::new(vec![steer("the secret plan")]);
    let script = vec![
        calls(&[("e", "echo", r#"{"text": "x"}"#)]),
        calls(&[("h", "hold", "{}")]),
        text("ok"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    h.turn("go").await;
    let records = records(&h);
    let turns = (records.iter()).filter(|r| matches!(r, TraceRecord::Turn { .. }));
    assert_eq!(turns.count(), 1, "{records:?}");
    assert_eq!(
        steer_notes(&records),
        ["steer: the person redirected the turn at step 2; 1 call cancelled (hold); 15 characters"]
    );
    let called: Vec<(&str, u32)> = (records.iter())
        .filter_map(|r| match r {
            TraceRecord::Call { tool, turn, .. } => Some((tool.as_str(), *turn)),
            _ => None,
        })
        .collect();
    assert_eq!(called, [("echo", 1), ("hold", 1)]);
}

/// One verdict, over the calls before and after the steer.
#[tokio::test]
async fn the_verdict_covers_the_whole_turn() {
    let hold = HoldTool::new(vec![steer("go on")]);
    let write = json!({"filePath": "a.txt", "content": "x"}).to_string();
    let check = json!({"command": "sh -c 'exit 0'", "description": "x"}).to_string();
    let script = vec![
        calls(&[("w", "write", &write)]),
        calls(&[("h", "hold", "{}")]),
        calls(&[("b", "bash", &check)]),
        text("ok"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    let events = h.turn("go").await;
    assert_eq!(count(&events, "turn_verdict"), 1);
    let v = verdict(&events);
    assert_eq!(v.evidence, Evidence::Checked, "{}", v.summary);
    assert_eq!(v.last_change.unwrap().path.as_deref(), Some("a.txt"));
    assert_eq!(v.last_run.unwrap().program.as_deref(), Some("sh"));
}

/// `[A15]`: the audit left it open. The cut command is no run; what it had changed still is a change.
#[tokio::test]
async fn a_call_cut_by_a_steer_is_no_failed_check_in_the_verdict() {
    for (files, evidence, changed) in [
        ("", Evidence::Unchecked, 1),
        ("echo x > half.txt;", Evidence::Unchecked, 2),
    ] {
        let hold = HoldTool::new(Vec::new());
        let write = json!({"filePath": "a.txt", "content": "x"}).to_string();
        let script = vec![
            calls(&[("w", "write", &write)]),
            calls(&[("f", "fail", "{}")]),
            calls(&[("b", "bash", &long_command(files))]),
            text("ok, leaving it"),
            text("spare"),
        ];
        let mut config = allow_all();
        config["verify"] = json!({"remind": false});
        let mut h = start(script, &hold, config).await;
        when(&h, h.dir.path().join("running"), vec![steer("leave it")]);
        let events = h.turn("go").await;
        assert_eq!(finish_reason(&events), TurnEnd::Completed);
        let v = verdict(&events);
        assert_eq!(v.evidence, evidence, "{}", v.summary);
        assert!(v.last_run.is_none(), "{:?}", v.last_run);
        assert_eq!(v.changed_files, changed, "{}", v.summary);
        let cut = (records(&h).into_iter())
            .find_map(|r| match r {
                TraceRecord::Call { tool, class, .. } if tool == "bash" => Some(class),
                _ => None,
            })
            .unwrap();
        let expected = match changed {
            1 => CallClass::Other,
            _ => CallClass::Change,
        };
        assert_eq!(cut, expected);
    }
}

/// A subagent ends with its `task` call, and its own cut command is no failed check either.
#[tokio::test]
async fn a_child_is_cancelled_with_its_task_call() {
    let hold = HoldTool::new(Vec::new());
    let write = json!({"filePath": "a.txt", "content": "x"}).to_string();
    let task =
        json!({"prompt": "Run the long one.", "description": "x", "subagent_type": "review"})
            .to_string();
    let script = vec![
        calls(&[("w", "write", &write)]),
        calls(&[("t", "task", &task)]),
        calls(&[("b", "bash", &long_command(""))]),
        text("ok, without it"),
        text("spare"),
    ];
    let mut config = allow_all();
    config["verify"] = json!({"remind": false});
    config["agent"] = json!({"review": {"mode": "subagent", "description": "Reviews code."}});
    let mut h = start(script, &hold, config).await;
    when(&h, h.dir.path().join("running"), vec![steer("without it")]);
    let started = Instant::now();
    let events = h.turn("go").await;
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(steered(&events), [("without it".to_owned(), 1)]);
    assert_eq!(results(&events)[1], ("t".into(), CUT.into(), true));
    let child_ended = events.iter().any(|e| {
        matches!(e, AgentEvent::Subagent { event, .. } if matches!(
            &**event, AgentEvent::TurnFinished { reason: TurnEnd::Interrupted }))
    });
    assert!(child_ended, "{:?}", kinds(&events));
    let v = verdict(&events);
    assert_eq!(v.evidence, Evidence::Unchecked, "{}", v.summary);
    assert!(
        records(&h)
            .iter()
            .any(|r| matches!(r, TraceRecord::Subagent { end, .. } if end == "interrupted"))
    );
}

/// `[A12]`: the person's cut is no failure to push past, and no repeated call.
#[tokio::test]
async fn a_steer_does_not_raise_the_failed_command_reminder_or_the_doom_ask() {
    let hold = HoldTool::new(vec![steer("one")]);
    let more = [vec![steer("two")], vec![steer("three")]];
    hold.send.lock().unwrap().extend(more);
    let script = vec![
        calls(&[("f", "fail", "{}")]),
        calls(&[("1", "hold", "{}")]),
        // The same call again: cut again.
        calls(&[("2", "hold", "{}")]),
        // And a third time: no doom ask before it runs.
        calls(&[("3", "hold", "{}")]),
        text("stopping here"),
        text("spare"),
    ];
    let mut h = start(script, &hold, allow_all()).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(steered(&events).len(), 3);
    assert_eq!(count(&events, "permission_requested"), 0, "a doom ask");
    let reminded = events.iter().any(|e| {
        matches!(
            e,
            AgentEvent::Reminder {
                kind: ReminderKind::FailedCommand | ReminderKind::RepeatedError
            }
        )
    });
    assert!(!reminded, "{:?}", kinds(&events));
}

/// `[A28]`: a tool whose work nothing can stop. The turn goes on while it still runs.
struct Unkillable {
    ops: Arc<Mutex<Option<mpsc::Sender<Op>>>>,
    running: Arc<AtomicBool>,
    end: Arc<Notify>,
}

impl Tool for Unkillable {
    fn name(&self) -> &str {
        "unkillable"
    }

    fn definition(&self) -> hae_protocol::ToolDefinition {
        definition("unkillable")
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let (running, end) = (self.running.clone(), self.end.clone());
            running.store(true, Ordering::SeqCst);
            // Its own task: dropping the call does not stop it, as a refused signal would not.
            let work = tokio::spawn(async move {
                end.notified().await;
                running.store(false, Ordering::SeqCst);
            });
            let ops = self.ops.lock().unwrap().clone().unwrap();
            ops.send(steer("go on without it")).await.unwrap();
            let _ = work.await;
            Err(ToolError::Failed("ended".into()))
        })
    }
}

#[tokio::test]
async fn a_steer_goes_on_when_the_command_does_not_die() {
    let (running, end) = (Arc::new(AtomicBool::new(false)), Arc::new(Notify::new()));
    let ops = Arc::new(Mutex::new(None));
    let tool = Unkillable {
        ops: ops.clone(),
        running: running.clone(),
        end: end.clone(),
    };
    let script = vec![calls(&[("u", "unkillable", "{}")]), text("went on")];
    let mut h = Harness::start(script, registry(vec![Arc::new(tool)]), json!({})).await;
    *ops.lock().unwrap() = Some(h.handle.ops.clone());
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(running.load(Ordering::SeqCst), "the work still runs");
    assert_eq!(results(&events), [("u".to_owned(), CUT.to_owned(), true)]);
    let told = sent(h.provider.requests().last().unwrap());
    assert!(told.last().unwrap().1.contains("or still be running"));
    end.notify_one();
}

/// Holds the answer to request number `at` until the test lets it go.
struct Gated {
    inner: Arc<ScriptedProvider>,
    at: usize,
    go: Notify,
}

impl Provider for Gated {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        let hold = self.inner.requests().len() == self.at;
        let answer = self.inner.stream_chat(request);
        Box::pin(async move {
            if hold {
                self.go.notified().await;
            }
            answer.await
        })
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// `[A11]`: no turn runs, so the steer cuts nothing: it is a message after the compaction.
#[tokio::test]
async fn a_steer_during_a_manual_compaction_cancels_nothing() {
    let inner = ScriptedProvider::new(vec![text("hi"), text("the summary"), text("answer")]);
    let gated = Arc::new(Gated {
        inner: inner.clone(),
        at: 1,
        go: Notify::new(),
    });
    let dir = tempfile::tempdir().unwrap();
    let deps = EngineDeps {
        provider: gated.clone(),
        ..deps(dir.path(), inner.clone(), fake_tools(), json!({}))
    };
    let mut h = Harness::from_deps(deps, inner, dir).await;
    h.turn("hello").await;
    h.send(Op::Compact).await;
    let mut events = Vec::new();
    loop {
        let event = recv(&mut h.handle).await;
        match &event {
            AgentEvent::CompactionStarted { .. } => {
                h.send(steer("after it")).await;
                // The router answers this one at once, so it has the steer when it is seen.
                h.send(Op::SetMode {
                    mode: PermissionMode::AcceptEdits,
                    approve: None,
                })
                .await;
            }
            AgentEvent::ModeChanged { .. } => gated.go.notify_one(),
            _ => {}
        }
        let done = matches!(event, AgentEvent::TurnFinished { .. });
        events.push(event);
        if done {
            break;
        }
    }
    let kinds = kinds(&events);
    let at = |k: &str| kinds.iter().position(|x| x == k).unwrap();
    assert!(at("mode_changed") < at("compaction_finished"), "{kinds:?}");
    assert!(at("compaction_finished") < at("turn_started"), "{kinds:?}");
    assert!(steered(&events).is_empty() && !kinds.contains(&"error".to_owned()));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let last = sent(h.provider.requests().last().unwrap());
    assert_eq!(last.last().unwrap(), &("user", "after it".to_owned()));
}

/// `[A11]`: the loop is over and the turn's check runs. The steer is not lost and does not cut the
/// check; it is the next turn, before the prompt queued earlier.
#[tokio::test]
async fn a_steer_that_arrives_as_the_turn_ends_is_the_next_turn_before_the_queue() {
    let check = "touch checking; while [ ! -f go ]; do sleep 0.02; done";
    let config = json!({"verify": {"command": check}});
    let script = vec![text("one"), text("two"), text("three")];
    let mut h = Harness::start(script, fake_tools(), config).await;
    let project = h.project();
    when(
        &h,
        project.join("checking"),
        vec![
            input("queued"),
            steer("late"),
            Op::SetMode {
                mode: PermissionMode::AcceptEdits,
                approve: None,
            },
        ],
    );
    let first = h
        .turn_with("go", |e| {
            if matches!(e, AgentEvent::ModeChanged { .. }) {
                std::fs::write(project.join("go"), "").unwrap();
            }
            Vec::new()
        })
        .await;
    assert_eq!(finish_reason(&first), TurnEnd::Completed);
    assert!(steered(&first).is_empty());
    assert_eq!(
        verdict(&first).evidence,
        Evidence::Verified,
        "the check ran to its end"
    );
    for (said, request) in [("late", 1), ("queued", 2)] {
        let events = h.collect(&mut |_| Vec::new()).await;
        assert!(steered(&events).is_empty());
        let sent = sent(&h.provider.requests()[request]);
        assert_eq!(sent.last().unwrap(), &("user", said.to_owned()));
    }
}

/// §9.2 step 6: the ask for a file outside the project is open when the steer comes.
#[tokio::test]
async fn a_steer_while_attachments_resolve_cuts_the_resolving() {
    let mut h = Harness::start(vec![text("ok")], tools(&HoldTool::new(vec![])), json!({})).await;
    std::fs::write(h.dir.path().join("outside.txt"), "OUTSIDE").unwrap();
    let mut asks = 0;
    let events = h
        .turn_with("look at @../outside.txt please", |e| match e {
            AgentEvent::PermissionRequested { .. } => {
                asks += 1;
                vec![steer("never mind the file")]
            }
            _ => Vec::new(),
        })
        .await;
    assert_eq!(asks, 1);
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(count(&events, "turn_started"), 1);
    assert_eq!(steered(&events).len(), 1);
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 1, "both messages go in one request");
    let sent = sent(&requests[0]);
    let users: Vec<&str> = (sent.iter())
        .filter(|(role, _)| *role == "user")
        .map(|(_, c)| c.as_str())
        .collect();
    assert_eq!(users.len(), 2, "{users:?}");
    assert!(users[0].starts_with("look at @../outside.txt please"));
    assert!(users[1].ends_with("\n\nnever mind the file"));
    assert!(!users.concat().contains("OUTSIDE"));
    assert_eq!(
        steer_notes(&records(&h)),
        [
            "steer: the person redirected the turn before its first step; 0 calls cancelled; 19 characters"
        ]
    );
}

/// A steer's own `@file` is read as a message's is, through the person's gate.
#[tokio::test]
async fn a_steers_file_goes_with_it() {
    let hold = HoldTool::new(vec![steer("use @plan.md")]);
    let script = vec![calls(&[("h", "hold", "{}")]), text("ok")];
    let mut h = start(script, &hold, allow_all()).await;
    std::fs::write(h.project().join("plan.md"), "THE PLAN").unwrap();
    h.turn("go").await;
    let sent = sent(h.provider.requests().last().unwrap());
    let (_, last) = sent.last().unwrap();
    assert!(last.starts_with(REMINDER), "{last}");
    let head = hae_protocol::text::ATTACHED_HEAD;
    let block = format!("\n\nuse @plan.md\n\n{head}\n\n<file path=\"plan.md\" ");
    assert!(last.contains(&block), "{last}");
    assert!(last.contains("THE PLAN"), "{last}");
}

/// §9.6: no person at the engine (a run, an editor, an auto slot).
async fn refused(config_write: bool) {
    let hold = HoldTool::new(vec![steer("mine"), Op::Interrupt]);
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![calls(&[("h", "hold", "{}")])]);
    let deps = EngineDeps {
        config_write,
        ..deps(dir.path(), provider.clone(), tools(&hold), allow_all())
    };
    let mut h = Harness::from_deps(deps, provider, dir).await;
    *hold.ops.lock().unwrap() = Some(h.handle.ops.clone());
    let events = h.turn("go").await;
    let errors: Vec<&str> = (events.iter())
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(errors, ["steer is a person's act: not taken here"]);
    assert!(steered(&events).is_empty());
    // Only the Esc behind it ended the turn; nothing of the steer waits.
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    h.send(steer("still not")).await;
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::Error { message } => {
                assert_eq!(message, "steer is a person's act: not taken here");
                break;
            }
            AgentEvent::TurnStarted => panic!("a refused steer started a turn"),
            _ => {}
        }
    }
    let sent = format!("{:?}", h.provider.requests());
    assert!(!sent.contains("mine"));
}

#[tokio::test]
async fn a_steer_under_the_sessions_mark_or_unattended_is_refused() {
    refused(false).await;
    // The mark is this process's environment: the same test program, started as a session's child.
    let run = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "marked_child_refuses_a_steer", "--ignored"])
        .env(hae_protocol::UNDER_SESSION, "1")
        .output()
        .await
        .unwrap();
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && out.contains("1 passed"), "{out}");
}

#[tokio::test]
#[ignore = "run by a_steer_under_the_sessions_mark_or_unattended_is_refused, with the mark set"]
async fn marked_child_refuses_a_steer() {
    if std::env::var_os(hae_protocol::UNDER_SESSION).is_some() {
        refused(true).await;
    }
}

/// The turn still waits for a server to connect. A person's `@agent` has not started its call yet, so
/// the call does not run (`[A13]`: the exit before the first step).
#[tokio::test]
async fn a_steer_before_the_first_step_stops_a_persons_task() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("as you say")]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        tools(&HoldTool::new(vec![])),
        json!({
            "agent": {"review": {"mode": "subagent", "description": "Reviews code."}},
            "mcp": {"slow": {"type": "local", "command": ["sleep", "60"], "timeout_ms": 1500}},
        }),
    );
    deps.start_mcp = true;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let events = h
        .turn_with("@review look", |e| match e {
            AgentEvent::TurnStarted => vec![steer("no, just tell me")],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(steered(&events), [("no, just tell me".to_owned(), 0)]);
    assert!(results(&events).is_empty(), "{:?}", kinds(&events));
    assert_eq!(h.provider.requests().len(), 1);
}

/// The compaction inside a turn (`[A13]`).
#[tokio::test]
async fn a_steer_cuts_the_turns_own_compaction() {
    let overflow = Reply::Error(ProviderError::ContextOverflow {
        message: "maximum context length exceeded".into(),
    });
    let script = vec![overflow, Reply::Stall(Vec::new()), text("short answer")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::CompactionStarted { .. } => vec![steer("just say yes")],
            _ => Vec::new(),
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(steered(&events).len(), 1);
    assert_eq!(count(&events, "compaction_finished"), 0);
}

/// The `turn_end` hooks (`[A13]`): the answer is kept and the turn goes on.
#[tokio::test]
async fn a_steer_cuts_a_turn_end_hook() {
    let hook = json!({"event": "turn_end", "command": "[ -f again ] || { touch again; touch ../running; sleep 60; }"});
    let script = vec![text("done"), text("done too")];
    let mut h = Harness::start(script, fake_tools(), json!({"hooks": {"slow": hook}})).await;
    when(
        &h,
        h.dir.path().join("running"),
        vec![steer("one more thing")],
    );
    let started = Instant::now();
    let events = h.turn("go").await;
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(steered(&events).len(), 1);
    let last = sent(h.provider.requests().last().unwrap());
    assert_eq!(last[2], ("assistant", "done".to_owned()));
}

/// T114: Esc and a steer cut a real command: its children are gone and nothing is left writing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn esc_and_a_steer_stop_what_a_real_command_started() {
    for op in [Op::Interrupt, steer("stop that")] {
        let at = tempfile::tempdir().unwrap();
        let tick = at.path().join("tick");
        let command = format!(
            "sh -c 'sh -c \"while :; do echo x >> {t}; sleep 0.05; done\" & wait' & wait",
            t = tick.display()
        );
        let args = json!({ "command": command }).to_string();
        let script = vec![calls(&[("b", "bash", &args)]), text("done")];
        let mut h = Harness::start(script, ToolRegistry::with_builtins(), allow_all()).await;
        let (ops, seen) = (h.handle.ops.clone(), tick.clone());
        tokio::spawn(async move {
            while !seen.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            ops.send(op).await.unwrap();
        });
        h.turn("go").await;
        let size = || std::fs::metadata(&tick).unwrap().len();
        let start = Instant::now();
        loop {
            let before = size();
            tokio::time::sleep(Duration::from_millis(300)).await;
            if size() == before {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(8), "still writing");
        }
    }
}
