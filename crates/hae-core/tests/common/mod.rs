//! Test doubles: a scripted `Provider`, fake tools and an engine harness.
#![allow(dead_code)]

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{StreamExt, stream};
use hae_config::{Config, LoadedConfig};
use hae_core::{EngineDeps, EngineHandle, SessionStore, spawn};
use hae_protocol::{AgentEvent, FinishReason, Op, ToolCall, ToolDefinition, Usage};
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError, ProviderEvent};
use hae_tools::{PermissionAsk, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

/// One scripted answer to `stream_chat`.
pub enum Reply {
    Events(Vec<ProviderEvent>),
    Error(ProviderError),
    /// Yield the events, then never end.
    Stall(Vec<ProviderEvent>),
    /// Yield the events, then go idle for `IDLE_MS` and fail as the provider's idle watchdog does.
    IdleAfter(Vec<ProviderEvent>),
    /// Yield the events, then fail with the error, as a body that breaks mid-stream does.
    FailAfter(Vec<ProviderEvent>, ProviderError),
}

/// Stands in for `stream_idle_timeout_ms` in tests, so a stall costs milliseconds.
pub const IDLE_MS: u64 = 50;

#[derive(Default)]
pub struct ScriptedProvider {
    replies: Mutex<VecDeque<Reply>>,
    pub requests: Mutex<Vec<ChatRequest>>,
}

impl ScriptedProvider {
    pub fn new(replies: Vec<Reply>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            requests: Mutex::default(),
        })
    }

    pub fn push(&self, reply: Reply) {
        self.replies.lock().unwrap().push_back(reply);
    }

    pub fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Provider for ScriptedProvider {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        self.requests.lock().unwrap().push(request);
        let reply = self.replies.lock().unwrap().pop_front();
        Box::pin(async move {
            match reply {
                Some(Reply::Events(events)) => Ok(stream::iter(events.into_iter().map(Ok)).boxed()),
                Some(Reply::Stall(events)) => Ok(stream::iter(events.into_iter().map(Ok))
                    .chain(stream::pending())
                    .boxed()),
                Some(Reply::IdleAfter(events)) => Ok(stream::iter(events.into_iter().map(Ok))
                    .chain(stream::once(async {
                        tokio::time::sleep(Duration::from_millis(IDLE_MS)).await;
                        Err(ProviderError::StreamIdle { ms: IDLE_MS })
                    }))
                    .boxed()),
                Some(Reply::FailAfter(events, error)) => {
                    Ok(stream::iter(events.into_iter().map(Ok))
                        .chain(stream::once(async move { Err(error) }))
                        .boxed())
                }
                Some(Reply::Error(e)) => Err(e),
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

pub fn usage(total: u64) -> Usage {
    Usage {
        prompt_tokens: total / 2,
        completion_tokens: total - total / 2,
        reasoning_tokens: 0,
        total_tokens: total,
        cached_tokens: 0,
    }
}

/// A text answer.
pub fn text(s: &str) -> Reply {
    Reply::Events(vec![
        ProviderEvent::TextDelta(s.into()),
        ProviderEvent::Usage(usage(100)),
        ProviderEvent::Finish(FinishReason::Stop),
    ])
}

pub fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: arguments.into(),
    }
}

/// Tool calls, finishing with `finish`.
pub fn calls_with(calls: &[(&str, &str, &str)], finish: FinishReason) -> Reply {
    let mut events: Vec<ProviderEvent> = calls
        .iter()
        .map(|(id, name, args)| ProviderEvent::ToolCall(call(id, name, args)))
        .collect();
    events.push(ProviderEvent::Usage(usage(100)));
    events.push(ProviderEvent::Finish(finish));
    Reply::Events(events)
}

pub fn calls(calls: &[(&str, &str, &str)]) -> Reply {
    calls_with(calls, FinishReason::ToolCalls)
}

fn definition(name: &str, parameters: Value) -> ToolDefinition {
    ToolDefinition {
        name: name.into(),
        description: format!("test tool {name}"),
        parameters,
    }
}

/// `echo {text}` → `text`.
pub struct EchoTool;

impl Tool for EchoTool {
    fn name(&self) -> &str {
        "echo"
    }

    fn definition(&self) -> ToolDefinition {
        definition(
            "echo",
            json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}),
        )
    }

    fn execute(&self, args: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            Ok(ToolOutput {
                title: "echo".into(),
                output: args["text"].as_str().unwrap_or_default().to_owned(),
                metadata: Value::Null,
            })
        })
    }
}

/// `ask {pattern}`: asks permission `ask` for `pattern` (always = `pattern`), returns `done`.
pub struct AskTool;

impl Tool for AskTool {
    fn name(&self) -> &str {
        "ask"
    }

    fn definition(&self) -> ToolDefinition {
        definition(
            "ask",
            json!({"type": "object", "properties": {"pattern": {"type": "string"}}, "required": ["pattern"]}),
        )
    }

    fn execute(
        &self,
        args: Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let pattern = args["pattern"].as_str().unwrap_or_default().to_owned();
            ctx.permissions
                .ask(PermissionAsk {
                    permission: "ask".into(),
                    patterns: vec![pattern.clone()],
                    always: vec![pattern],
                    metadata: Value::Null,
                })
                .await?;
            Ok(ToolOutput {
                title: "ask".into(),
                output: "done".into(),
                metadata: Value::Null,
            })
        })
    }
}

/// `wait`: records its cancel token, then waits for it.
#[derive(Default)]
pub struct WaitTool {
    pub token: Arc<Mutex<Option<CancellationToken>>>,
}

impl Tool for WaitTool {
    fn name(&self) -> &str {
        "wait"
    }

    fn definition(&self) -> ToolDefinition {
        definition("wait", json!({"type": "object", "properties": {}}))
    }

    fn execute(&self, _: Value, ctx: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            *self.token.lock().unwrap() = Some(ctx.cancel.clone());
            ctx.cancel.cancelled().await;
            Err(ToolError::Cancelled)
        })
    }
}

pub fn registry(tools: Vec<Arc<dyn Tool>>) -> ToolRegistry {
    let mut registry = ToolRegistry::default();
    for tool in tools {
        registry.register(tool).unwrap();
    }
    registry
}

pub fn fake_tools() -> ToolRegistry {
    registry(vec![Arc::new(EchoTool), Arc::new(AskTool)])
}

/// Engine inputs rooted in `dir` (`project/`, `sessions/`, `spill/`).
pub fn deps(
    dir: &Path,
    provider: Arc<ScriptedProvider>,
    tools: ToolRegistry,
    config: Value,
) -> EngineDeps {
    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let config: Config = serde_json::from_value(config).unwrap();
    EngineDeps {
        config: LoadedConfig {
            config,
            layers: Vec::new(),
            project_root: project.clone(),
            project_mcp_servers: BTreeSet::new(),
            warnings: Vec::new(),
            ..LoadedConfig::default()
        },
        provider,
        tools,
        start_mcp: false,
        store: SessionStore {
            dir: dir.join("sessions"),
        },
        resume: None,
        cwd: project,
        spill_dir: dir.join("spill"),
        ledger: None,
        questions: false,
        trust_state_dir: None,
        commands: Vec::new(),
        trust_screen: true,
        config_write: true,
        config_reload: None,
        snippet_ask: false,
        uploads: Default::default(),
        web: Some(web_stack(dir)),
        knowledge: None,
        team: None,
    }
}

/// A web engine as a real front end has one (WE9: both web tools offered), over a real fetcher
/// that nothing in these tests calls; its cache is under `dir`.
pub fn web_stack(dir: &Path) -> Arc<hae_core::web::WebStack> {
    let net = hae_net::Net::new(hae_net::NetConfig {
        allow: Default::default(),
        deny: Default::default(),
        cache_dir: dir.join("web-cache"),
        cache_max_bytes: 0,
        log_file: None,
        global_inflight: 1,
    })
    .unwrap();
    Arc::new(hae_core::web::WebStack::given(net, Default::default()).unwrap())
}

pub struct Harness {
    pub handle: EngineHandle,
    pub provider: Arc<ScriptedProvider>,
    pub dir: tempfile::TempDir,
    pub session_id: String,
}

impl Harness {
    pub async fn start(script: Vec<Reply>, tools: ToolRegistry, config: Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let provider = ScriptedProvider::new(script);
        let deps = deps(dir.path(), provider.clone(), tools, config);
        Self::from_deps(deps, provider, dir).await
    }

    pub async fn from_deps(
        deps: EngineDeps,
        provider: Arc<ScriptedProvider>,
        dir: tempfile::TempDir,
    ) -> Self {
        let mut handle = spawn(deps);
        let session_id = match recv(&mut handle).await {
            AgentEvent::SessionStarted { session_id, .. } => session_id,
            other => panic!("expected SessionStarted, got {other:?}"),
        };
        Self {
            handle,
            provider,
            dir,
            session_id,
        }
    }

    pub fn project(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    pub fn store(&self) -> SessionStore {
        SessionStore {
            dir: self.dir.path().join("sessions"),
        }
    }

    pub async fn send(&self, op: Op) {
        self.handle.ops.send(op).await.unwrap();
    }

    /// Send `input` and collect events up to `TurnFinished`; `on_event` may answer with ops.
    pub async fn turn_with(
        &mut self,
        input: &str,
        mut on_event: impl FnMut(&AgentEvent) -> Vec<Op>,
    ) -> Vec<AgentEvent> {
        self.send(Op::UserInput {
            text: input.into(),
            attachments: Vec::new(),
        })
        .await;
        self.collect(&mut on_event).await
    }

    pub async fn turn(&mut self, input: &str) -> Vec<AgentEvent> {
        self.turn_with(input, |_| Vec::new()).await
    }

    pub async fn collect(
        &mut self,
        on_event: &mut impl FnMut(&AgentEvent) -> Vec<Op>,
    ) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        loop {
            let event = recv(&mut self.handle).await;
            for op in on_event(&event) {
                self.send(op).await;
            }
            let done = matches!(event, AgentEvent::TurnFinished { .. });
            events.push(event);
            if done {
                return events;
            }
        }
    }

    pub async fn shutdown(self) -> tempfile::TempDir {
        self.send(Op::Shutdown).await;
        self.handle.task.await.unwrap();
        self.dir
    }
}

/// `turn` without the 30 s receive timeout, for tests on a paused clock, where a simulated
/// backoff longer than that would time out first.
pub async fn turn_untimed(h: &mut Harness, input: &str) -> Vec<AgentEvent> {
    h.send(Op::UserInput {
        text: input.into(),
        attachments: Vec::new(),
    })
    .await;
    let mut events = Vec::new();
    loop {
        let event = h.handle.events.recv().await.expect("engine stopped");
        let done = matches!(event, AgentEvent::TurnFinished { .. });
        events.push(event);
        if done {
            return events;
        }
    }
}

pub async fn recv(handle: &mut EngineHandle) -> AgentEvent {
    tokio::time::timeout(Duration::from_secs(30), handle.events.recv())
        .await
        .expect("timed out waiting for an engine event")
        .expect("engine stopped")
}

/// `type` tag of each event.
pub fn kinds(events: &[AgentEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            serde_json::to_value(e).unwrap()["type"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

pub fn finish_reason(events: &[AgentEvent]) -> hae_protocol::TurnEnd {
    match events.last() {
        Some(AgentEvent::TurnFinished { reason }) => reason.clone(),
        other => panic!("last event is not TurnFinished: {other:?}"),
    }
}

/// `(tool_call_id, content)` of every tool message in a request.
pub fn tool_results(request: &ChatRequest) -> Vec<(String, String)> {
    request
        .messages
        .iter()
        .filter_map(|m| match m {
            hae_protocol::Message::Tool {
                tool_call_id,
                content,
                ..
            } => Some((tool_call_id.clone(), content.clone())),
            _ => None,
        })
        .collect()
}

/// The id of the barrier `Op::TrustDecide`: no such item exists, so the engine answers it with
/// one `Error` naming it, after every op sent before it.
const BARRIER: &str = "test-barrier";

/// TR2: send a barrier and collect events until its answer, sending `Op::TrustDecide` with
/// `decision` (when `Some`) for each `TrustPending` seen. Every item the engine announces at
/// start is announced before it reads its first op, so one call after `start` sees them all.
pub async fn settle_trust(
    h: &mut Harness,
    decision: Option<hae_protocol::TrustDecision>,
) -> Vec<AgentEvent> {
    // An unknown command is queued behind every op sent before it and always answered (a trust
    // decision is not: Reject and Forget apply on arrival, T42-002, and a front end without the
    // trust screen is refused at once, T42-007).
    let barrier = || Op::Command {
        name: BARRIER.into(),
        args: String::new(),
    };
    let is_barrier = |e: &AgentEvent| matches!(e, AgentEvent::CommandReply { text, .. } if text.contains(BARRIER));
    let mut events = Vec::new();
    let mut pending = Vec::new();
    h.send(barrier()).await;
    loop {
        let event = recv(&mut h.handle).await;
        if let AgentEvent::TrustPending { item, hash, .. } = &event {
            pending.push((item.kind(), item.id.clone(), hash.clone()));
        }
        let done = is_barrier(&event);
        events.push(event);
        if done {
            break;
        }
    }
    let Some(decision) = decision else {
        return events;
    };
    for (kind, id, hash) in pending {
        h.send(Op::TrustDecide {
            kind,
            id,
            hash,
            decision,
        })
        .await;
    }
    h.send(barrier()).await;
    loop {
        let event = recv(&mut h.handle).await;
        let done = is_barrier(&event);
        events.push(event);
        if done {
            return events;
        }
    }
}

/// The trust items announced in `events`, as their dialog request (permission, patterns,
/// metadata).
pub fn trust_pending(events: &[AgentEvent]) -> Vec<hae_protocol::PermissionRequest> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TrustPending { request, .. } => Some((**request).clone()),
            _ => None,
        })
        .collect()
}

/// SUBAGENTS SA4: a provider for children that run at the same time. A request goes to the script
/// whose key its first user message contains, else to `parent`, so the order in which the engine
/// interleaves the children never changes who gets which answer.
pub struct Routed {
    pub parent: Arc<ScriptedProvider>,
    pub children: Vec<(&'static str, Arc<ScriptedProvider>)>,
}

impl Provider for Routed {
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        let first = request.messages.iter().find_map(|m| match m {
            hae_protocol::Message::User { content, .. } => Some(content.clone()),
            _ => None,
        });
        let first = first.unwrap_or_default();
        let child = self.children.iter().find(|(key, _)| first.contains(key));
        child.map_or(&self.parent, |(_, p)| p).stream_chat(request)
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// `meet {n, ms}`: `met` once `n` calls are inside at the same time, `alone` after `ms`.
#[derive(Default)]
pub struct MeetTool {
    inside: tokio::sync::watch::Sender<u64>,
}

impl Tool for MeetTool {
    fn name(&self) -> &str {
        "meet"
    }

    fn definition(&self) -> ToolDefinition {
        definition(
            "meet",
            json!({"type": "object", "properties": {"n": {"type": "integer"}, "ms": {"type": "integer"}}}),
        )
    }

    fn execute(&self, args: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let n = args["n"].as_u64().unwrap_or(2);
            let ms = args["ms"].as_u64().unwrap_or(10_000);
            let mut seen = self.inside.subscribe();
            self.inside.send_modify(|i| *i += 1);
            // The count never falls, so everyone who met sees it.
            let met = tokio::time::timeout(Duration::from_millis(ms), seen.wait_for(|i| *i >= n));
            let met = met.await.is_ok();
            if !met {
                self.inside.send_modify(|i| *i -= 1);
            }
            Ok(ToolOutput {
                title: "meet".into(),
                output: if met { "met" } else { "alone" }.into(),
                metadata: Value::Null,
            })
        })
    }
}

/// The most children of `events` that ran at the same time.
pub fn most_at_once(events: &[AgentEvent]) -> usize {
    let (mut now, mut most) = (0usize, 0);
    for event in events {
        if let AgentEvent::Subagent { event, .. } = event {
            match **event {
                AgentEvent::TurnStarted => now += 1,
                AgentEvent::TurnFinished { .. } => now -= 1,
                _ => {}
            }
        }
        most = most.max(now);
    }
    most
}

/// The MCP fixture server (`cargo test --workspace` builds it).
pub fn mcp_fixture() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let target = exe.parent().unwrap().parent().unwrap();
    let fixture = target.join("examples/fixture_server");
    assert!(
        fixture.exists(),
        "build the MCP fixture first (cargo test --workspace builds it): {}",
        fixture.display()
    );
    fixture
}
