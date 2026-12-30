//! UI3 conformance: (1) for six scripted sessions, at every `seq`, a client that folds the
//! snapshot (history, then prompts and turn in `seq` order) draws what a client that folded
//! every notice from the start draws; (2) the events a slot numbers are the engine's events,
//! unchanged and in order (the engine channel read directly vs through a slot).

mod common;

use std::collections::VecDeque;

use common::*;
use hae_host::{Notice, SpawnOptions};
use hae_protocol::wire::Snapshot;
use hae_protocol::{AgentEvent, Message, Op, PermissionMode};
use serde_json::Value;

/// What a client draws: transcript rows and the state around them.
#[derive(Debug, Clone, PartialEq, Default)]
struct View {
    rows: Vec<Row>,
    queued: VecDeque<String>,
    busy: bool,
    pending: Vec<String>,
    mode: Option<PermissionMode>,
    settings: Option<(String, String, bool)>,
    todos: usize,
    usage: Option<u64>,
    verdict: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Row {
    User(String),
    Reasoning(String),
    Text(String),
    Call(String, String),
    Result(String, String, bool),
}

impl View {
    fn history(messages: &[Message]) -> Self {
        let mut view = View::default();
        for m in messages {
            match m {
                Message::System { .. } => {}
                Message::User { content, .. } => view.rows.push(Row::User(content.clone())),
                Message::Assistant {
                    content,
                    reasoning,
                    tool_calls,
                } => {
                    view.rows.extend(reasoning.clone().map(Row::Reasoning));
                    view.rows.extend(content.clone().map(Row::Text));
                    for c in tool_calls {
                        view.rows.push(Row::Call(c.id.clone(), c.name.clone()));
                    }
                }
                Message::Tool {
                    tool_call_id,
                    content,
                    is_error,
                    ..
                } => view.rows.push(Row::Result(
                    tool_call_id.clone(),
                    content.clone(),
                    *is_error,
                )),
            }
        }
        view
    }

    fn apply(&mut self, notice: &Notice) {
        let event = match notice {
            // The client rule (notes UI3): every prompt waits; each `TurnStarted` starts the
            // oldest one.
            Notice::Prompt { text, .. } => {
                self.queued.push_back(text.clone());
                return;
            }
            Notice::QueueChanged { .. } => unreachable!("no scenario changes the queue"),
            Notice::Event { event, .. } => event,
        };
        match event {
            AgentEvent::TurnStarted => {
                self.busy = true;
                if let Some(text) = self.queued.pop_front() {
                    self.rows.push(Row::User(text));
                }
            }
            AgentEvent::TurnFinished { .. } => {
                self.busy = false;
                self.pending.clear();
            }
            AgentEvent::TextDelta { text } => match self.rows.last_mut() {
                Some(Row::Text(t)) => t.push_str(text),
                _ => self.rows.push(Row::Text(text.clone())),
            },
            AgentEvent::ReasoningDelta { text } => match self.rows.last_mut() {
                Some(Row::Reasoning(t)) => t.push_str(text),
                _ => self.rows.push(Row::Reasoning(text.clone())),
            },
            AgentEvent::ToolCallStarted { call } => self
                .rows
                .push(Row::Call(call.id.clone(), call.name.clone())),
            AgentEvent::ToolCallFinished {
                call_id,
                output,
                is_error,
                ..
            } => self
                .rows
                .push(Row::Result(call_id.clone(), output.clone(), *is_error)),
            AgentEvent::PermissionRequested { request } => self.pending.push(request.id.clone()),
            AgentEvent::PermissionResolved { request_id, .. } => {
                self.pending.retain(|p| p != request_id)
            }
            AgentEvent::ModeChanged { mode } => self.mode = Some(*mode),
            AgentEvent::SessionStarted {
                agent,
                model,
                thinking,
                ..
            }
            | AgentEvent::SettingsChanged {
                agent,
                model,
                thinking,
                ..
            } => self.settings = Some((agent.clone(), model.clone(), *thinking)),
            AgentEvent::TodosUpdated { todos } => self.todos = todos.len(),
            AgentEvent::UsageUpdated { usage, .. } => self.usage = Some(usage.total_tokens),
            AgentEvent::TurnVerdict { verdict } => self.verdict = Some(verdict.summary.clone()),
            _ => {}
        }
    }

    /// A late client: the snapshot's history, then its prompts and turn in `seq` order, with the
    /// state fields as the snapshot gives them.
    fn of_snapshot(s: &Snapshot) -> Self {
        let mut view = View::history(&s.history);
        let mut items: Vec<Notice> = s
            .turn
            .iter()
            .map(|e| Notice::Event {
                seq: e.seq,
                event: e.event.clone(),
            })
            .chain(s.prompts.iter().map(|p| Notice::Prompt {
                seq: p.seq,
                text: p.text.clone(),
                queued: false,
                steer: false,
                attachments: Vec::new(),
            }))
            .collect();
        items.sort_by_key(Notice::seq);
        for item in &items {
            view.apply(item);
        }
        view.busy = s.busy;
        view.pending = s.pending.iter().map(|p| p.id.clone()).collect();
        view.settings = Some((
            s.settings.agent.clone(),
            s.settings.model.clone(),
            s.settings.thinking,
        ));
        view.todos = s.todos.len();
        view.usage = s.usage.map(|u| u.usage.total_tokens);
        view.verdict = s.verdict.as_ref().map(|v| v.summary.clone());
        view
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_snapshot_fold_equals_the_full_stream_fold_at_every_seq() {
    for name in SCENARIOS {
        let rec = record(name).await;
        let snapshots = hae_host::snapshots_after_each(
            &rec.slot,
            PermissionMode::Manual,
            Vec::new(),
            &rec.notices,
            &|seq| rec.files.get(&seq).cloned(),
        );
        let mut full = View::default();
        for (notice, snapshot) in rec.notices.iter().zip(&snapshots) {
            full.apply(notice);
            assert_eq!(snapshot.seq, notice.seq());
            // The mode of a late client comes from the snapshot too.
            let mut late = View::of_snapshot(snapshot);
            late.mode = full.mode;
            assert_eq!(
                late,
                full,
                "{name}: the fold differs at seq {}",
                notice.seq()
            );
            if let Some(mode) = full.mode {
                assert_eq!(snapshot.mode, mode, "{name}: mode at seq {}", notice.seq());
            }
        }
        // The slot computed the same final snapshot.
        let client = connect(&rec.env.slots, browser());
        let live = rec.env.slots.snapshot(&client.id, &rec.slot).unwrap();
        let last = snapshots.last().unwrap();
        assert_eq!(View::of_snapshot(&live), View::of_snapshot(last), "{name}");
        assert_eq!(live.seq, last.seq, "{name}");
        assert!(
            rec.notices
                .iter()
                .any(|n| matches!(n, Notice::Prompt { .. })),
            "{name}"
        );
    }
}

/// Session ids, timings and the project path vary between runs.
fn normalize(value: &mut Value, project: &str) {
    match value {
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if key.ends_with("_ms") || key == "session_id" || key == "id" && v.is_string() {
                    *v = Value::Null;
                } else {
                    normalize(v, project);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| normalize(v, project)),
        Value::String(s) => *s = s.replace(project, "[project]"),
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slot_numbers_the_engines_events_unchanged() {
    // Through a slot.
    let rec = record("tool_call").await;
    let slot_events: Vec<Value> = rec
        .notices
        .iter()
        .filter_map(|n| match n {
            Notice::Event { event, .. } => {
                let mut v = serde_json::to_value(event).unwrap();
                normalize(&mut v, &rec.env.project().display().to_string());
                Some(v)
            }
            Notice::Prompt { .. } | Notice::QueueChanged { .. } => None,
        })
        .collect();
    let seqs: Vec<u64> = rec.notices.iter().map(Notice::seq).collect();
    assert_eq!(
        seqs,
        (1..=seqs.len() as u64).collect::<Vec<_>>(),
        "seq is 1, 2, 3, …"
    );

    // The engine channel read directly, same script.
    let read_ok = serde_json::json!({"filePath": "notes.txt"}).to_string();
    let env = env(vec![
        calls(&[("c1", "read", &read_ok)]),
        text(&["It says hello."]),
    ]);
    std::fs::write(env.project().join("notes.txt"), "hello\n").unwrap();
    let mut handle = env.slots.host().spawn(SpawnOptions {
        resume: None,
        mode: PermissionMode::Manual,
        yolo: false,
        headless: false,
        person: true,
        questions: true,
        snippet_ask: false,
        uploads: Default::default(),
    });
    let mut direct = Vec::new();
    let mut prompted = false;
    loop {
        let event = tokio::time::timeout(std::time::Duration::from_secs(10), handle.events.recv())
            .await
            .unwrap()
            .unwrap();
        let done = matches!(event, AgentEvent::TurnFinished { .. });
        let started = matches!(event, AgentEvent::SessionStarted { .. });
        let mut v = serde_json::to_value(&event).unwrap();
        normalize(&mut v, &env.project().display().to_string());
        direct.push(v);
        if started && !prompted {
            prompted = true;
            // The slot's opener waited for `SessionStarted` before its prompt too.
            while let Ok(Some(event)) =
                tokio::time::timeout(std::time::Duration::from_millis(200), handle.events.recv())
                    .await
            {
                let mut v = serde_json::to_value(&event).unwrap();
                normalize(&mut v, &env.project().display().to_string());
                direct.push(v);
            }
            handle
                .ops
                .send(Op::UserInput {
                    text: "read notes".into(),
                    attachments: Vec::new(),
                })
                .await
                .unwrap();
        }
        if done {
            break;
        }
    }
    assert_eq!(slot_events, direct);
}
