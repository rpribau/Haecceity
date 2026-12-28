//! `hae acp` (UI6, `docs/design/UI.md` §5): the Agent Client Protocol v1 on stdio, so an
//! editor that speaks it (Zed, JetBrains, Neovim plug-ins) can be a front end for Haecceity.
//!
//! The adapter is one host connection on [`Slots`] in process (one ACP session = one slot): every
//! gate stays where UI3 put it. The connection is interactive but never paired, so nothing sent
//! from the editor can decide trust: a pending trust item stays pending (the editor is told to
//! approve it in `hae` itself), and an ask whose permission is project code offers only
//! "reject". A permission is answered only by the editor's response to that request, once (the
//! host refuses a second answer). MCP servers the editor offers are ignored: Haecceity's own config
//! rules. The editor's file system and terminal are not used: the built-in tools run here, under
//! their own path and permission rules.

pub mod map;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent_client_protocol::v1::schema as acp;
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, Client, Error};
use futures::{SinkExt, TryStreamExt};
use hae_host::{ConnectionInfo, Host, Notice, Slots, SlotsConfig};
use hae_protocol::catalog::CommandInfo;
use hae_protocol::wire::{AttachResult, RpcError, SessionOpenParams, Settings, Snapshot, codes};
use hae_protocol::{
    AgentEvent, Op, PermissionMode, PermissionRequest, TrustKind, TrustStatus, visible,
};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

use map::Until;

/// Longest line read from the editor (as `hae serve`'s 4 MiB message limit): a longer one is
/// an error, never buffered.
pub const MAX_LINE: usize = 4 << 20;

/// Longest prompt, in bytes of text.
pub const MAX_PROMPT: usize = 1 << 20;

/// Live sessions of one `hae acp`; at the limit the oldest idle one is closed (saved) and
/// reopened when the editor prompts it again.
pub const MAX_LIVE: usize = 8;

/// Runs the adapter on stdin and stdout until the editor closes stdin; every session is saved.
/// The exit status: 0, or 1 when the connection failed.
pub async fn run_stdio(host: Host) -> u8 {
    match serve(host, tokio::io::stdin(), tokio::io::stdout()).await {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!("acp: {e}");
            eprintln!("hae acp: {e}");
            1
        }
    }
}

/// Speaks ACP v1 on `input`/`output` (newline-delimited JSON-RPC) for `host`'s project.
pub async fn serve<R, W>(host: Host, input: R, output: W) -> Result<(), Error>
where
    R: tokio::io::AsyncRead + Send + 'static,
    W: tokio::io::AsyncWrite + Send + 'static,
{
    let root = host.project_root().to_path_buf();
    let slots = Slots::new(
        Arc::new(host),
        SlotsConfig {
            max_live: MAX_LIVE,
            yolo_allowed: false,
            ..SlotsConfig::default()
        },
    );
    // Interactive (a person answers asks in the editor), never paired: no trust decision.
    let (conn, control) = slots.connect(ConnectionInfo {
        interactive: true,
        ..ConnectionInfo::default()
    });
    // Resyncs are handled by re-attaching (`forward`); the session list is the editor's.
    drop(control);
    let catalogs = slots.host().catalogs();
    let core: Vec<CommandInfo> = catalogs
        .core_builtins
        .iter()
        .map(CommandInfo::builtin)
        .collect();
    let adapter = Arc::new(Adapter {
        commands: map::commands(&core, &catalogs.commands),
        slots: slots.clone(),
        conn,
        root: root.canonicalize().unwrap_or(root),
        sessions: Mutex::default(),
    });
    let incoming = FramedRead::new(input, LinesCodec::new_with_max_length(MAX_LINE))
        .map_err(std::io::Error::other);
    let outgoing = SinkExt::<String>::sink_map_err(
        FramedWrite::new(output, LinesCodec::new()),
        std::io::Error::other,
    );
    let (a2, a3, a4, a5, a6, a7) = (
        adapter.clone(),
        adapter.clone(),
        adapter.clone(),
        adapter.clone(),
        adapter.clone(),
        adapter,
    );
    let result = Agent
        .v1()
        .name("hae")
        .on_receive_request(
            async move |req: acp::InitializeRequest,
                        responder: Responder<acp::InitializeResponse>,
                        _cx: ConnectionTo<Client>| {
                responder.respond(initialize(&req))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::NewSessionRequest,
                        responder: Responder<acp::NewSessionResponse>,
                        cx: ConnectionTo<Client>| {
                let a = a2.clone();
                tokio::spawn(async move { a.new_session(req, responder, cx).await });
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::LoadSessionRequest,
                        responder: Responder<acp::LoadSessionResponse>,
                        cx: ConnectionTo<Client>| {
                let a = a3.clone();
                tokio::spawn(async move { a.load_session(req, responder, cx).await });
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::PromptRequest,
                        responder: Responder<acp::PromptResponse>,
                        cx: ConnectionTo<Client>| {
                let a = a4.clone();
                tokio::spawn(async move { a.prompt(req, responder, cx).await });
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::SetSessionModeRequest,
                        responder: Responder<acp::SetSessionModeResponse>,
                        _cx: ConnectionTo<Client>| {
                let a = a5.clone();
                tokio::spawn(async move {
                    let answer = a.set_mode(&req).await;
                    let _ = responder.respond_with_result(answer);
                });
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::SetSessionConfigOptionRequest,
                        responder: Responder<acp::SetSessionConfigOptionResponse>,
                        _cx: ConnectionTo<Client>| {
                let a = a6.clone();
                tokio::spawn(async move {
                    let answer = a.set_config(&req).await;
                    let _ = responder.respond_with_result(answer);
                });
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_notification(
            async move |note: acp::CancelNotification, _cx: ConnectionTo<Client>| {
                let a = a7.clone();
                tokio::spawn(async move { a.cancel(&note.session_id.to_string()).await });
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_to(agent_client_protocol::Lines::new(outgoing, incoming))
        .await;
    slots.shutdown().await;
    result
}

/// Protocol v1 whatever the editor asks (an agent answers its own latest version when it does not
/// support the one asked). Text prompts only; no MCP servers from the editor; `session/load`.
fn initialize(_req: &acp::InitializeRequest) -> acp::InitializeResponse {
    acp::InitializeResponse::new(agent_client_protocol::schema::ProtocolVersion::V1)
        .agent_capabilities(
            acp::AgentCapabilities::new()
                .load_session(true)
                .prompt_capabilities(acp::PromptCapabilities::new()),
        )
        .agent_info(
            acp::Implementation::new("hae", env!("CARGO_PKG_VERSION"))
                .title("Haecceity".to_owned()),
        )
}

fn rpc(e: &RpcError) -> Error {
    Error::new(i32::try_from(e.code).unwrap_or(-32603), e.message.clone())
}

fn invalid(message: &str) -> Error {
    Error::invalid_params().data(json!({ "message": message }))
}

/// A session id the editor sent: Haecceity's own form (letters, digits, `_`, `-`; ≤ 128; not
/// starting with `.`), checked before the store sees it.
fn session_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The prompt that runs, and when it ends.
struct Waiter {
    responder: Responder<acp::PromptResponse>,
    until: Until,
}

#[derive(Default)]
struct View {
    settings: Option<Settings>,
    mode: Option<PermissionMode>,
    /// Tool calls the editor has seen (`tool_call` sent).
    tools: HashSet<String>,
    /// Trust items the editor was told about.
    trust_told: HashSet<(TrustKind, String)>,
    /// Open `session/request_permission`s by Haecceity request id.
    asks: HashMap<String, tokio::task::AbortHandle>,
    waiter: Option<Waiter>,
    last_seq: u64,
    /// A prompt ran: the session is saved and can be closed and resumed.
    saved: bool,
}

struct Session {
    id: String,
    cx: ConnectionTo<Client>,
    /// The slot showing it; `None` after the adapter closed it to make room.
    slot: Mutex<Option<String>>,
    view: Mutex<View>,
}

impl Session {
    fn update(&self, update: acp::SessionUpdate) {
        let _ = self
            .cx
            .send_notification(acp::SessionNotification::new(self.id.clone(), update));
    }

    fn say(&self, text: impl Into<String>) {
        self.update(acp::SessionUpdate::AgentMessageChunk(map::chunk(text)));
    }

    fn slot(&self) -> Option<String> {
        lock(&self.slot).clone()
    }
}

struct Adapter {
    slots: Slots,
    conn: String,
    root: PathBuf,
    commands: Vec<CommandInfo>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Adapter {
    fn session(&self, id: &str) -> Result<Arc<Session>, Error> {
        lock(&self.sessions)
            .get(id)
            .cloned()
            .ok_or_else(|| invalid("unknown session"))
    }

    /// `cwd` must be this project (the folder `hae acp` started in, or inside it).
    fn check_cwd(&self, cwd: &std::path::Path) -> Result<(), Error> {
        if !cwd.is_absolute() {
            return Err(invalid("cwd must be an absolute path"));
        }
        match cwd.canonicalize() {
            Ok(path) if path.starts_with(&self.root) => Ok(()),
            _ => Err(invalid(&format!(
                "hae acp serves {}; start it in the project you open",
                self.root.display()
            ))),
        }
    }

    /// Opens a slot, closing this adapter's oldest idle session when the limit is reached.
    async fn open(
        &self,
        resume: Option<String>,
    ) -> Result<(Snapshot, mpsc::Receiver<Notice>, String), Error> {
        let params = || SessionOpenParams {
            resume: resume.clone(),
            ..SessionOpenParams::default()
        };
        let opened = match self.slots.open(&self.conn, params()).await {
            Err(e) if e.code == codes::SLOT_LIMIT && self.make_room().await => {
                self.slots.open(&self.conn, params()).await
            }
            other => other,
        };
        let (result, rx) = opened.map_err(|e| rpc(&e))?;
        Ok((result.snapshot, rx, result.slot))
    }

    async fn make_room(&self) -> bool {
        let idle: Option<(Arc<Session>, String)> = lock(&self.sessions)
            .values()
            .filter(|s| {
                let view = lock(&s.view);
                view.waiter.is_none() && view.saved
            })
            .find_map(|s| Some((s.clone(), s.slot()?)));
        let Some((session, slot)) = idle else {
            return false;
        };
        *lock(&session.slot) = None;
        let _ = self.slots.detach(&self.conn, &slot);
        self.slots.close(&self.conn, &slot).await.is_ok()
    }

    /// Registers the session under `snapshot`'s id. Its forwarder starts after the answer, so no
    /// update names a session the editor has not been told about.
    fn start(&self, cx: ConnectionTo<Client>, snapshot: &Snapshot, slot: String) -> Arc<Session> {
        let session = Arc::new(Session {
            id: snapshot.session_id.clone(),
            cx,
            slot: Mutex::new(Some(slot.clone())),
            view: Mutex::new(View {
                settings: Some(snapshot.settings.clone()),
                mode: Some(snapshot.mode),
                last_seq: snapshot.seq,
                saved: !snapshot.history.is_empty(),
                ..View::default()
            }),
        });
        // A session loaded again replaces the earlier entry (its forwarder stops).
        lock(&self.sessions).insert(session.id.clone(), session.clone());
        session
    }

    fn setup(&self, session: &Session) -> (acp::SessionModeState, Vec<acp::SessionConfigOption>) {
        let view = lock(&session.view);
        let mode = view.mode.unwrap_or(PermissionMode::Manual);
        let settings = view.settings.clone().unwrap_or_else(|| Settings {
            agent: String::new(),
            model: String::new(),
            thinking: false,
            reasoning_budget: None,
        });
        (
            map::modes(mode),
            map::config_options(&settings, mode, &self.slots.host().models()),
        )
    }

    /// After the answer to `session/new`/`load`: the commands, and the trust items that wait.
    fn after_setup(&self, session: &Session, snapshot: &Snapshot) {
        session.update(acp::SessionUpdate::AvailableCommandsUpdate(
            acp::AvailableCommandsUpdate::new(map::available_commands(&self.commands)),
        ));
        let pending: Vec<(TrustKind, String)> = (snapshot.trust.iter())
            .filter(|e| e.status == TrustStatus::Pending)
            .map(|e| (e.item.kind(), e.item.id.clone()))
            .collect();
        let fresh: Vec<(TrustKind, String)> = {
            let mut view = lock(&session.view);
            (pending.into_iter())
                .filter(|k| view.trust_told.insert(k.clone()))
                .collect()
        };
        // Each item by name, as `TrustPending` says it: an item that waited before the snapshot is told here, one
        // announced after it there, and the editor reads the same either way (UID-W7: the count alone named none).
        for (kind, id) in fresh {
            session.say(trust_notice(kind, &id));
        }
        // T60-007 (`[SA15]`): an isolation that is not fully on is said in the editor too, where a
        // server's stderr is rarely read.
        if let Some(line) =
            hae_config::child::isolation().and_then(hae_config::child::Mode::start_line)
        {
            session.say(format!("\n\n⚠ {line}\n\n"));
        }
    }

    async fn new_session(
        self: Arc<Self>,
        req: acp::NewSessionRequest,
        responder: Responder<acp::NewSessionResponse>,
        cx: ConnectionTo<Client>,
    ) {
        if let Err(e) = self.check_cwd(&req.cwd) {
            let _ = responder.respond_with_error(e);
            return;
        }
        let (snapshot, rx, slot) = match self.open(None).await {
            Ok(opened) => opened,
            Err(e) => {
                let _ = responder.respond_with_error(e);
                return;
            }
        };
        let session = self.start(cx, &snapshot, slot.clone());
        let (modes, options) = self.setup(&session);
        let _ = responder.respond(
            acp::NewSessionResponse::new(session.id.clone())
                .modes(modes)
                .config_options(options),
        );
        self.after_setup(&session, &snapshot);
        tokio::spawn(self.clone().forward(session, slot, rx));
    }

    async fn load_session(
        self: Arc<Self>,
        req: acp::LoadSessionRequest,
        responder: Responder<acp::LoadSessionResponse>,
        cx: ConnectionTo<Client>,
    ) {
        let id = req.session_id.to_string();
        if !session_id_ok(&id) {
            let _ = responder.respond_with_error(invalid("unknown session"));
            return;
        }
        if let Err(e) = self.check_cwd(&req.cwd) {
            let _ = responder.respond_with_error(e);
            return;
        }
        if let Some(old) = lock(&self.sessions).remove(&id) {
            *lock(&old.slot) = None;
        }
        let (snapshot, rx, slot) = match self.open(Some(id)).await {
            Ok(opened) => opened,
            Err(e) => {
                let _ = responder.respond_with_error(e);
                return;
            }
        };
        let session = self.start(cx, &snapshot, slot.clone());
        // The whole conversation first, then the answer (ACP session setup).
        for update in map::replay(&snapshot.history) {
            if let acp::SessionUpdate::ToolCall(call) = &update {
                lock(&session.view)
                    .tools
                    .insert(call.tool_call_id.to_string());
            }
            session.update(update);
        }
        let (modes, options) = self.setup(&session);
        let _ = responder.respond(
            acp::LoadSessionResponse::new()
                .modes(modes)
                .config_options(options),
        );
        self.after_setup(&session, &snapshot);
        tokio::spawn(self.clone().forward(session, slot, rx));
    }

    /// The session's slot, reopening it (resumed) when the adapter closed it to make room.
    async fn live_slot(self: &Arc<Self>, session: &Arc<Session>) -> Result<String, Error> {
        if let Some(slot) = session.slot() {
            return Ok(slot);
        }
        let (snapshot, rx, slot) = self.open(Some(session.id.clone())).await?;
        *lock(&session.slot) = Some(slot.clone());
        {
            let mut view = lock(&session.view);
            view.last_seq = snapshot.seq;
            view.settings = Some(snapshot.settings.clone());
            view.mode = Some(snapshot.mode);
        }
        tokio::spawn(self.clone().forward(session.clone(), slot.clone(), rx));
        Ok(slot)
    }

    async fn prompt(
        self: Arc<Self>,
        req: acp::PromptRequest,
        responder: Responder<acp::PromptResponse>,
        _cx: ConnectionTo<Client>,
    ) {
        let session = match self.session(&req.session_id.to_string()) {
            Ok(s) => s,
            Err(e) => {
                let _ = responder.respond_with_error(e);
                return;
            }
        };
        let text = match prompt_text(&req.prompt) {
            Ok(text) => text,
            Err(e) => {
                let _ = responder.respond_with_error(e);
                return;
            }
        };
        let (op, until) = map::slash(&text, &self.commands).unwrap_or((
            Op::UserInput {
                text,
                attachments: Vec::new(),
            },
            Until::Turn,
        ));
        if let Op::Command { name, .. } = &op
            && map::EDITOR_OWNS.contains(&name.as_str())
        {
            session.say(format!(
                "/{name} is not available here: start, load and branch sessions in the editor.\n"
            ));
            let _ = responder.respond(acp::PromptResponse::new(acp::StopReason::EndTurn));
            return;
        }
        let slot = match self.live_slot(&session).await {
            Ok(slot) => slot,
            Err(e) => {
                let _ = responder.respond_with_error(e);
                return;
            }
        };
        {
            let mut view = lock(&session.view);
            if view.waiter.is_some() {
                drop(view);
                let _ = responder.respond_with_error(
                    Error::invalid_request()
                        .data(json!({ "message": "a prompt is already running in this session" })),
                );
                return;
            }
            view.waiter = Some(Waiter { responder, until });
            view.saved = true;
        }
        if let Err(e) = self.slots.op(&self.conn, &slot, op).await
            && let Some(waiter) = lock(&session.view).waiter.take()
        {
            let _ = waiter.responder.respond_with_error(rpc(&e));
        }
    }

    async fn cancel(&self, id: &str) {
        let Ok(session) = self.session(id) else {
            return;
        };
        if let Some(slot) = session.slot() {
            let _ = self.slots.op(&self.conn, &slot, Op::Interrupt).await;
        }
    }

    async fn set_mode(
        self: Arc<Self>,
        req: &acp::SetSessionModeRequest,
    ) -> Result<acp::SetSessionModeResponse, Error> {
        let session = self.session(&req.session_id.to_string())?;
        let mode = map::mode_from_id(&req.mode_id.to_string()).ok_or_else(|| invalid("modeId"))?;
        let slot = self.live_slot(&session).await?;
        self.slots
            .op(
                &self.conn,
                &slot,
                Op::SetMode {
                    mode,
                    approve: None,
                },
            )
            .await
            .map_err(|e| rpc(&e))?;
        Ok(acp::SetSessionModeResponse::new())
    }

    async fn set_config(
        self: Arc<Self>,
        req: &acp::SetSessionConfigOptionRequest,
    ) -> Result<acp::SetSessionConfigOptionResponse, Error> {
        let session = self.session(&req.session_id.to_string())?;
        let value = req
            .value
            .as_value_id()
            .ok_or_else(|| invalid("value"))?
            .to_string();
        let models = &self.slots.host().models();
        let (settings, mode) = {
            let view = lock(&session.view);
            (
                view.settings.clone(),
                view.mode.unwrap_or(PermissionMode::Manual),
            )
        };
        let settings = settings.ok_or_else(|| invalid("session not started"))?;
        let op = map::set_config(&req.config_id.to_string(), &value, &settings, models)
            .ok_or_else(|| invalid("configId or value"))?;
        let slot = self.live_slot(&session).await?;
        self.slots
            .op(&self.conn, &slot, op.clone())
            .await
            .map_err(|e| rpc(&e))?;
        // The engine applies it next; the answer shows the value chosen.
        let (mut settings, mut mode) = (settings, mode);
        match op {
            Op::SetMode { mode: m, .. } => mode = m,
            Op::SetModel {
                model,
                thinking,
                reasoning_budget,
            } => {
                settings.model = model;
                if let Some(thinking) = thinking {
                    settings.thinking = thinking;
                    settings.reasoning_budget = reasoning_budget;
                }
            }
            _ => {}
        }
        Ok(acp::SetSessionConfigOptionResponse::new(
            map::config_options(&settings, mode, models),
        ))
    }

    /// Reads the slot's notices into `session/update`s until the slot ends (or this session was
    /// replaced). A dropped subscription (a resync) is re-attached from the replay ring.
    async fn forward(
        self: Arc<Self>,
        session: Arc<Session>,
        slot: String,
        mut rx: mpsc::Receiver<Notice>,
    ) {
        loop {
            while let Some(notice) = rx.recv().await {
                if session.slot().as_deref() != Some(slot.as_str()) {
                    return;
                }
                let seq = notice.seq();
                if let Notice::Event { event, .. } = notice {
                    self.on_event(&session, &slot, event);
                }
                lock(&session.view).last_seq = seq;
            }
            if session.slot().as_deref() != Some(slot.as_str()) {
                return;
            }
            let after = lock(&session.view).last_seq;
            match self.slots.attach(&self.conn, &slot, Some(after)) {
                Ok((AttachResult::Replay { .. }, next)) => rx = next,
                Ok((AttachResult::Snapshot { snapshot }, next)) => {
                    lock(&session.view).last_seq = snapshot.seq;
                    rx = next;
                }
                Err(_) => break,
            }
        }
        // The slot ended (closed or the engine stopped).
        *lock(&session.slot) = None;
        if let Some(waiter) = lock(&session.view).waiter.take() {
            let _ = waiter
                .responder
                .respond_with_error(Error::internal_error().data(json!({
                    "message": "the session stopped"
                })));
        }
    }

    fn config_update(&self, session: &Session) {
        let (_, options) = self.setup(session);
        session.update(acp::SessionUpdate::ConfigOptionUpdate(
            acp::ConfigOptionUpdate::new(options),
        ));
    }

    /// Answers the running prompt if it ends at `until` (`None`: whatever it waits for, as does
    /// a failed turn).
    fn finish(
        &self,
        session: &Session,
        until: Option<Until>,
        answer: Result<acp::StopReason, String>,
    ) {
        let waiter = {
            let mut view = lock(&session.view);
            match &view.waiter {
                Some(w) if until.is_none_or(|u| u == w.until) || answer.is_err() => {
                    view.waiter.take()
                }
                _ => None,
            }
        };
        if let Some(waiter) = waiter {
            let _ = match answer {
                Ok(reason) => waiter.responder.respond(acp::PromptResponse::new(reason)),
                Err(message) => waiter.responder.respond_with_error(
                    Error::internal_error().data(json!({ "message": message })),
                ),
            };
        }
    }

    fn on_event(self: &Arc<Self>, session: &Arc<Session>, slot: &str, event: AgentEvent) {
        match event {
            AgentEvent::TextDelta { text } => {
                session.update(acp::SessionUpdate::AgentMessageChunk(map::chunk(
                    map::clean(&text),
                )));
            }
            AgentEvent::ReasoningDelta { text } => {
                session.update(acp::SessionUpdate::AgentThoughtChunk(map::chunk(
                    map::clean(&text),
                )));
            }
            AgentEvent::ToolCallStarted { call } => {
                lock(&session.view).tools.insert(call.id.clone());
                session.update(acp::SessionUpdate::ToolCall(map::tool_started(&call)));
            }
            AgentEvent::ToolCallFinished {
                call_id,
                title,
                output,
                is_error,
                metadata,
            } => {
                session.update(acp::SessionUpdate::ToolCallUpdate(map::tool_finished(
                    &call_id, &title, &output, is_error, &metadata,
                )));
            }
            AgentEvent::PermissionRequested { request } => self.ask(session, slot, request),
            AgentEvent::PermissionResolved { request_id, .. } => {
                // Answered elsewhere or its turn ended: withdraw the editor's question.
                if let Some(task) = lock(&session.view).asks.remove(&request_id) {
                    task.abort();
                }
            }
            AgentEvent::TodosUpdated { todos } => {
                session.update(acp::SessionUpdate::Plan(map::plan(&todos)));
            }
            AgentEvent::TrustPending { item, .. } => {
                let key = (item.kind(), item.id.clone());
                if lock(&session.view).trust_told.insert(key) {
                    session.say(trust_notice(item.kind(), &item.id));
                }
            }
            AgentEvent::TurnVerdict { verdict } => {
                let mut meta = serde_json::Map::new();
                meta.insert("hae".into(), json!({ "verdict": verdict }));
                session.update(acp::SessionUpdate::AgentMessageChunk(
                    map::chunk(format!("\n\n{}", visible(&verdict.summary))).meta(meta),
                ));
            }
            AgentEvent::Error { message } => {
                session.say(format!("\n\n⚠ {}\n\n", visible(&message)))
            }
            AgentEvent::CommandReply { text, is_error, .. } => {
                session.say(map::clean(&text));
                // No turn follows an error reply (`/plan <task>` refused).
                let until = if is_error { None } else { Some(Until::Reply) };
                self.finish(session, until, Ok(acp::StopReason::EndTurn));
            }
            AgentEvent::TurnFinished { reason } => {
                self.finish(session, Some(Until::Turn), map::stop_reason(&reason));
            }
            AgentEvent::ModeChanged { mode } => {
                lock(&session.view).mode = Some(mode);
                session.update(acp::SessionUpdate::CurrentModeUpdate(
                    acp::CurrentModeUpdate::new(mode.as_str()),
                ));
                self.config_update(session);
            }
            AgentEvent::SessionStarted {
                agent,
                model,
                thinking,
                reasoning_budget,
                ..
            }
            | AgentEvent::SettingsChanged {
                agent,
                model,
                thinking,
                reasoning_budget,
            } => {
                lock(&session.view).settings = Some(Settings {
                    agent,
                    model,
                    thinking,
                    reasoning_budget,
                });
                self.config_update(session);
            }
            _ => {}
        }
    }

    /// `session/request_permission` in its own task: the answer is the editor's response to this
    /// request only, sent to the host once; the host's gates still apply to it.
    fn ask(self: &Arc<Self>, session: &Arc<Session>, slot: &str, request: PermissionRequest) {
        let call = map::ask_call_id(&request);
        if lock(&session.view).tools.insert(call) {
            session.update(acp::SessionUpdate::ToolCall(map::ask_tool_call(&request)));
        }
        let question = map::ask(&session.id, &request);
        let (adapter, cx, slot) = (self.clone(), session.cx.clone(), slot.to_owned());
        let id = request.id.clone();
        let task = tokio::spawn(async move {
            let response = cx.send_request(question).block_task().await;
            let selected = match &response {
                Ok(r) => match &r.outcome {
                    acp::RequestPermissionOutcome::Selected(s) => Some(s.option_id.to_string()),
                    _ => None,
                },
                Err(_) => None,
            };
            let op = map::answer(&request, selected.as_deref());
            if let Err(e) = adapter.slots.op(&adapter.conn, &slot, op).await {
                tracing::debug!(
                    code = e.code,
                    "acp: permission answer not taken: {}",
                    e.message
                );
            }
        });
        lock(&session.view).asks.insert(id, task.abort_handle());
    }
}

/// The prompt's text: text blocks as they are, a resource link as its name and address (never
/// read here); images, audio and embedded resources were not offered at `initialize`.
fn prompt_text(blocks: &[acp::ContentBlock]) -> Result<String, Error> {
    let mut text = String::new();
    for block in blocks {
        match block {
            acp::ContentBlock::Text(t) => text.push_str(&t.text),
            acp::ContentBlock::ResourceLink(link) => {
                text.push_str(&format!("[{}]({})", link.name, link.uri));
            }
            _ => return Err(invalid("only text and resource links are accepted")),
        }
        if text.len() > MAX_PROMPT {
            return Err(invalid("the prompt is too long"));
        }
    }
    if text.trim().is_empty() {
        return Err(invalid("the prompt is empty"));
    }
    Ok(text)
}

/// What the editor is told about a project item that waits (the only way to approve it is ours).
fn trust_notice(kind: TrustKind, id: &str) -> String {
    format!(
        "\n\n⚠ Project {} `{}` waits for approval: run `hae` or `hae serve` in this \
         project and open Trust. It does not run until then: Haecceity never approves project code \
         from an editor.\n\n",
        visible(&format!("{kind:?}").to_lowercase()),
        visible(id),
    )
}
