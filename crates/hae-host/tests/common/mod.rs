//! Test doubles for the host: a scripted provider and a host on temporary folders.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{StreamExt, stream};
use hae_host::{ConnectionInfo, Control, Host, Notice, Slots, SlotsConfig};
use hae_protocol::wire::{AttachResult, SessionOpenParams, SessionOpenResult};
use hae_protocol::{AgentEvent, FinishReason, ToolCall, Usage};
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError, ProviderEvent};
use tokio::sync::{Notify, mpsc};

/// One scripted answer: its events, then the stream ends (or never ends with `stall`).
pub struct Reply {
    pub events: Vec<ProviderEvent>,
    pub stall: bool,
    /// Holds the answer until the test opens the gate (a turn that stays busy while the test queues a prompt).
    pub gate: Option<Arc<Notify>>,
}

#[derive(Default)]
pub struct Scripted {
    replies: Mutex<VecDeque<Reply>>,
}

impl Scripted {
    pub fn new(replies: Vec<Reply>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
        })
    }

    pub fn push(&self, reply: Reply) {
        self.replies.lock().unwrap().push_back(reply);
    }
}

impl Provider for Scripted {
    fn stream_chat(&self, _: ChatRequest) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        let reply = self.replies.lock().unwrap().pop_front();
        Box::pin(async move {
            match reply {
                Some(Reply {
                    events,
                    stall,
                    gate,
                }) => {
                    if let Some(gate) = gate {
                        gate.notified().await;
                    }
                    let events = stream::iter(events.into_iter().map(Ok));
                    Ok(if stall {
                        events.chain(stream::pending()).boxed()
                    } else {
                        events.boxed()
                    })
                }
                None => Err(ProviderError::BadRequest {
                    message: "script exhausted".into(),
                }),
            }
        })
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub fn usage() -> Usage {
    Usage {
        prompt_tokens: 50,
        completion_tokens: 50,
        reasoning_tokens: 0,
        total_tokens: 100,
        cached_tokens: 0,
    }
}

/// A text answer in `parts` deltas.
pub fn text(parts: &[&str]) -> Reply {
    let mut events: Vec<ProviderEvent> = parts
        .iter()
        .map(|p| ProviderEvent::TextDelta((*p).into()))
        .collect();
    events.push(ProviderEvent::Usage(usage()));
    events.push(ProviderEvent::Finish(FinishReason::Stop));
    Reply {
        events,
        stall: false,
        gate: None,
    }
}

/// Reasoning, then text.
pub fn thought(reasoning: &[&str], answer: &str) -> Reply {
    let mut events: Vec<ProviderEvent> = reasoning
        .iter()
        .map(|p| ProviderEvent::ReasoningDelta((*p).into()))
        .collect();
    events.push(ProviderEvent::TextDelta(answer.into()));
    events.push(ProviderEvent::Usage(usage()));
    events.push(ProviderEvent::Finish(FinishReason::Stop));
    Reply {
        events,
        stall: false,
        gate: None,
    }
}

/// One tool call per `(id, name, arguments)`.
pub fn calls(calls: &[(&str, &str, &str)]) -> Reply {
    let mut events: Vec<ProviderEvent> = calls
        .iter()
        .map(|(id, name, args)| {
            ProviderEvent::ToolCall(ToolCall {
                id: (*id).into(),
                name: (*name).into(),
                arguments: (*args).into(),
            })
        })
        .collect();
    events.push(ProviderEvent::Usage(usage()));
    events.push(ProviderEvent::Finish(FinishReason::ToolCalls));
    Reply {
        events,
        stall: false,
        gate: None,
    }
}

/// A host on temporary folders: `project/` (a git repository), `global/`, `data/`, `state/`.
pub struct Env {
    pub dir: tempfile::TempDir,
    pub provider: Arc<Scripted>,
    pub slots: Slots,
}

impl Env {
    pub fn project(&self) -> std::path::PathBuf {
        self.dir.path().join("project")
    }
}

/// `project_config` is written as the project's `hae.jsonc` when given.
pub fn env_with(replies: Vec<Reply>, project_config: Option<&str>, config: SlotsConfig) -> Env {
    env_global(
        replies,
        project_config,
        config,
        r#"{"learn": {"ledger": false}}"#,
    )
}

/// `env_with`, with `global` as the person's own `hae.jsonc`.
pub fn env_global(
    replies: Vec<Reply>,
    project_config: Option<&str>,
    config: SlotsConfig,
    global: &str,
) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    std::fs::write(dir.path().join("global/hae.jsonc"), global).unwrap();
    if let Some(text) = project_config {
        std::fs::write(project.join("hae.jsonc"), text).unwrap();
    }
    // The web engine's first-use notice (WE9, §1.5) was seen; the recorded transcripts stay the same.
    std::fs::create_dir_all(dir.path().join("data/web")).unwrap();
    std::fs::write(dir.path().join("data/web/notice-shown"), "").unwrap();
    let loaded = hae_config::load(&hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(dir.path().join("global")),
        ..hae_config::LoadOptions::default()
    })
    .unwrap();
    let provider = Scripted::new(replies);
    let host = Host::from_parts(
        loaded,
        provider.clone(),
        project,
        Vec::new(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap();
    Env {
        dir,
        provider,
        slots: Slots::new(Arc::new(host), config),
    }
}

pub fn env(replies: Vec<Reply>) -> Env {
    env_with(replies, None, SlotsConfig::default())
}

pub fn browser() -> ConnectionInfo {
    ConnectionInfo {
        paired: true,
        interactive: true,
        trust_screen: true,
        auto_respond: false,
    }
}

/// A connected client: its id, control channel and the subscriptions it holds.
pub struct Client {
    pub id: String,
    pub control: mpsc::UnboundedReceiver<Control>,
}

pub fn connect(slots: &Slots, info: ConnectionInfo) -> Client {
    let (id, control) = slots.connect(info);
    Client { id, control }
}

pub async fn open(
    slots: &Slots,
    client: &Client,
    params: SessionOpenParams,
) -> (SessionOpenResult, mpsc::Receiver<Notice>) {
    slots.open(&client.id, params).await.unwrap()
}

pub fn new_session() -> SessionOpenParams {
    SessionOpenParams {
        resume: None,
        latest: None,
        mode: None,
    }
}

/// The next notice, or a panic after 10 s.
pub async fn next(rx: &mut mpsc::Receiver<Notice>) -> Notice {
    tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .expect("no notice within 10 s")
        .expect("subscription ended")
}

/// Notices up to and including the first `TurnFinished`.
pub async fn until_finished(rx: &mut mpsc::Receiver<Notice>) -> Vec<Notice> {
    let mut out = Vec::new();
    loop {
        let notice = next(rx).await;
        let done = matches!(
            &notice,
            Notice::Event {
                event: AgentEvent::TurnFinished { .. },
                ..
            }
        );
        out.push(notice);
        if done {
            return out;
        }
    }
}

/// Notices until one matches `pred` (included).
pub async fn until(
    rx: &mut mpsc::Receiver<Notice>,
    pred: impl Fn(&AgentEvent) -> bool,
) -> Vec<Notice> {
    let mut out = Vec::new();
    loop {
        let notice = next(rx).await;
        let hit = matches!(&notice, Notice::Event { event, .. } if pred(event));
        out.push(notice);
        if hit {
            return out;
        }
    }
}

pub fn snapshot_of(answer: AttachResult) -> hae_protocol::wire::Snapshot {
    match answer {
        AttachResult::Snapshot { snapshot } => *snapshot,
        AttachResult::Replay { .. } => panic!("expected a snapshot"),
    }
}

/// One of the six scripted sessions: its notices from `seq` 1 (a replay from 0) and the session
/// file as it was at each `TurnFinished` (`seq` → messages).
pub struct Recorded {
    pub env: Env,
    pub slot: String,
    pub notices: Vec<hae_host::Notice>,
    pub files: std::collections::HashMap<u64, Vec<hae_protocol::Message>>,
}

pub const SCENARIOS: [&str; 7] = [
    "two_text_turns",
    "reasoning",
    "tool_call",
    "permission_ask",
    "queued_prompt",
    "mode_and_todos",
    "subagent",
];

/// Runs scenario `name` through a slot and records it.
pub async fn record(name: &str) -> Recorded {
    use hae_protocol::{Op, PermissionReply};
    let bash = serde_json::json!({"command": "echo hi", "description": "say hi"}).to_string();
    let read_ok = serde_json::json!({"filePath": "notes.txt"}).to_string();
    let todos = serde_json::json!({"todos": [{"content": "check", "status": "pending", "priority": "high"}]})
        .to_string();
    let task = serde_json::json!({"description": "find hello", "prompt": "Find the word hello in this project and report where it is."})
        .to_string();
    let grep = serde_json::json!({"pattern": "hello"}).to_string();
    let (mut replies, prompts): (Vec<Reply>, Vec<&str>) = match name {
        "two_text_turns" => (
            vec![
                text(&["Hello", ", ", "world."]),
                text(&["Second ", "answer."]),
            ],
            vec!["hi", "again"],
        ),
        "reasoning" => (
            vec![thought(&["Let me ", "think."], "Done.")],
            vec!["think"],
        ),
        "tool_call" => (
            vec![
                calls(&[("c1", "read", &read_ok)]),
                text(&["It says hello."]),
            ],
            vec!["read notes"],
        ),
        "permission_ask" => (
            vec![calls(&[("c1", "bash", &bash)]), text(&["Ran it."])],
            vec!["run echo"],
        ),
        "queued_prompt" => (
            vec![text(&["First."]), text(&["Second."])],
            vec!["one", "two"],
        ),
        "mode_and_todos" => (
            vec![calls(&[("c1", "todowrite", &todos)]), text(&["Planned."])],
            vec!["plan it"],
        ),
        // SA7c: the model hands a search to the built-in `explore`; the child searches once and reports.
        "subagent" => (
            vec![
                calls(&[("t1", "task", &task)]),
                calls(&[("g1", "grep", &grep)]),
                text(&["notes.txt:1 hello"]),
                text(&["It says hello."]),
            ],
            vec!["find hello"],
        ),
        other => panic!("unknown scenario {other}"),
    };
    // queued_prompt: the first answer waits at this gate, so the second prompt arrives while its turn is busy.
    let gate = Arc::new(Notify::new());
    if name == "queued_prompt" {
        replies[0].gate = Some(gate.clone());
    }
    // `explore` is not offered on the default Nemotron profile ([Q2]): the person's own config turns it on.
    let env = if name == "subagent" {
        env_global(
            replies,
            None,
            SlotsConfig::default(),
            r#"{"learn": {"ledger": false}, "subagents": {"explore": "on"}}"#,
        )
    } else {
        env(replies)
    };
    std::fs::write(env.project().join("notes.txt"), "hello\n").unwrap();
    let client = connect(&env.slots, browser());
    let (open, _opener) = open(&env.slots, &client, new_session()).await;
    let slot = open.slot.clone();
    let (_, mut rx) = env.slots.attach(&client.id, &slot, Some(0)).unwrap();
    let store = env.slots.host().store().clone();
    let session_id = open.snapshot.session_id.clone();
    let mut notices: Vec<hae_host::Notice> = Vec::new();
    let mut files = std::collections::HashMap::new();
    let mut finished_at = Vec::new();
    // Everything up to the open.
    while notices.last().map_or(0, |n| n.seq()) < open.snapshot.seq {
        notices.push(next(&mut rx).await);
    }
    // And whatever start-up still sends, until 200 ms pass quietly.
    while let Ok(Some(notice)) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await {
        notices.push(notice);
    }
    if name == "mode_and_todos" {
        env.slots
            .op(
                &client.id,
                &slot,
                Op::Command {
                    name: "mode".into(),
                    args: "auto".into(),
                },
            )
            .await
            .unwrap();
        // The op returns once the engine has the command, not once it ran: a prompt sent now could be
        // numbered first. Wait for the mode change, so the script's order holds: `/mode auto`, then the prompt.
        loop {
            let notice = next(&mut rx).await;
            let changed = matches!(
                &notice,
                hae_host::Notice::Event {
                    event: AgentEvent::ModeChanged { .. },
                    ..
                }
            );
            notices.push(notice);
            if changed {
                break;
            }
        }
    }
    let send = |text: &str| {
        let text = text.to_owned();
        let slots = env.slots.clone();
        let (conn, slot) = (client.id.clone(), slot.clone());
        async move {
            slots
                .op(
                    &conn,
                    &slot,
                    Op::UserInput {
                        text,
                        attachments: Vec::new(),
                    },
                )
                .await
                .unwrap()
        }
    };
    if name == "queued_prompt" {
        send(prompts[0]).await;
        // Wait until the first step has started (the engine then waits at the gate for its answer), so the
        // second prompt is queued while the turn is busy.
        loop {
            let notice = next(&mut rx).await;
            let started = matches!(
                &notice,
                hae_host::Notice::Event {
                    event: AgentEvent::StepStarted { .. },
                    ..
                }
            );
            notices.push(notice);
            if started {
                break;
            }
        }
        send(prompts[1]).await;
        gate.notify_one();
    }
    for (turn, prompt) in prompts.iter().enumerate() {
        if name != "queued_prompt" {
            send(prompt).await;
        }
        loop {
            let notice = next(&mut rx).await;
            let seq = notice.seq();
            let finished = matches!(
                &notice,
                hae_host::Notice::Event {
                    event: AgentEvent::TurnFinished { .. },
                    ..
                }
            );
            if let hae_host::Notice::Event {
                event: AgentEvent::PermissionRequested { request },
                ..
            } = &notice
            {
                env.slots
                    .op(
                        &client.id,
                        &slot,
                        Op::PermissionReply {
                            request_id: request.id.clone(),
                            // Rejected with feedback: an error row, and the turn goes on.
                            reply: PermissionReply::Reject {
                                feedback: Some("not now".into()),
                            },
                        },
                    )
                    .await
                    .unwrap();
            }
            notices.push(notice);
            if finished {
                finished_at.push((turn, seq));
                break;
            }
        }
    }
    // The file at the t-th `TurnFinished`: the final file up to the (t+1)-th user message (no
    // compaction in these scripts). Read once at the end, so no race with a queued turn.
    let messages = store.load(&session_id).unwrap().messages;
    let users: Vec<usize> = (0..messages.len())
        .filter(|&i| matches!(messages[i], hae_protocol::Message::User { .. }))
        .collect();
    for (turn, seq) in finished_at {
        let end = users.get(turn + 1).copied().unwrap_or(messages.len());
        files.insert(seq, messages[..end].to_vec());
    }
    Recorded {
        env,
        slot,
        notices,
        files,
    }
}
