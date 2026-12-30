//! Slots (UI3, `docs/design/UI.md` §2.2; WIRE-V1 §4-§6): the host owns engines as slots, numbers
//! their events, keeps a replay ring and a snapshot per slot, fans events out to any number of
//! subscribers without ever waiting for one, and gates the ops that answer asks or decide trust.
//! No transport: a server (UI4b) maps its connections and JSON-RPC methods onto [`Slots`].
//!
//! Locks: one `std` mutex for the slot table and one per slot, never held across an `await`; the
//! reader task only `try_send`s, so a stalled client cannot delay an engine.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hae_core::CoreError;
use hae_protocol::catalog::{ChatState, SessionSummary};
use hae_protocol::wire::{
    AttachResult, CloseReason, ClosedParams, Notification, PlacesRefusal, ResyncParams,
    ResyncReason, RpcError, SessionEventParams, SessionListParams, SessionListResult,
    SessionOpenParams, SessionOpenResult, SessionPromptParams, SessionQueueChangedParams,
    SessionQueueEditParams, SessionRenameParams, Snapshot, TeamExportParams, TeamExportResult,
    TrustListResult, codes,
};
use hae_protocol::{
    AgentEvent, AttachKind, AttachRef, Attached, Op, PermissionMode, QueueChange, TrustDecision,
    TrustKind, TurnEnd, keys, visible,
};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::gate::{self, ConnectionInfo, Listing, Served};
use crate::ring::{RING_BYTES, RING_EVENTS, Replay, Ring};
use crate::snapshot::State;
use crate::{Host, SpawnOptions};

/// One numbered thing a slot's subscribers receive, in `seq` order.
#[derive(Debug, Clone, PartialEq)]
// The event is the common case; boxing it would add an allocation per notice.
#[allow(clippy::large_enum_variant)]
pub enum Notice {
    /// `session/event`.
    Event { seq: u64, event: AgentEvent },
    /// `session/prompt`: a prompt the slot accepted.
    Prompt {
        seq: u64,
        text: String,
        queued: bool,
        /// Sent as a steer: the intent. `AgentEvent::Steered` says that it steered (`[A16]`).
        steer: bool,
        /// Kind and name only.
        attachments: Vec<Attached>,
    },
    /// `session/queue_changed`: what became of the waiting prompt whose own `seq` is `prompt`.
    QueueChanged {
        seq: u64,
        prompt: u64,
        change: QueueChange,
        text: Option<String>,
    },
}

impl Notice {
    pub fn seq(&self) -> u64 {
        match self {
            Self::Event { seq, .. } | Self::Prompt { seq, .. } | Self::QueueChanged { seq, .. } => {
                *seq
            }
        }
    }

    /// The JSON-RPC notification of this notice in `slot`.
    pub fn notification(&self, slot: &str) -> Notification {
        let (method, params) = match self {
            Self::Event { seq, event } => (
                "session/event",
                serde_json::to_value(SessionEventParams {
                    slot: slot.to_owned(),
                    seq: *seq,
                    event: event.clone(),
                }),
            ),
            Self::Prompt {
                seq,
                text,
                queued,
                steer,
                attachments,
            } => (
                "session/prompt",
                serde_json::to_value(SessionPromptParams {
                    slot: slot.to_owned(),
                    seq: *seq,
                    text: text.clone(),
                    queued: *queued,
                    attachments: attachments.clone(),
                    steer: *steer,
                }),
            ),
            Self::QueueChanged {
                seq,
                prompt,
                change,
                text,
            } => (
                "session/queue_changed",
                serde_json::to_value(SessionQueueChangedParams {
                    slot: slot.to_owned(),
                    seq: *seq,
                    prompt: *prompt,
                    change: *change,
                    text: text.clone(),
                }),
            ),
        };
        Notification {
            jsonrpc: hae_protocol::wire::JsonRpc::V2,
            method: method.to_owned(),
            params: params.unwrap_or_default(),
        }
    }

    /// Bytes of its serialized form (the ring's budget).
    pub(crate) fn size(&self) -> usize {
        match self {
            Self::Event { event, .. } => serde_json::to_string(event).map_or(0, |s| s.len()),
            Self::Prompt {
                text, attachments, ..
            } => text.len() + 64 + attachments.iter().map(|a| a.name.len() + 64).sum::<usize>(),
            Self::QueueChanged { text, .. } => text.as_ref().map_or(0, String::len) + 64,
        }
    }
}

/// Per-connection messages that are not a slot's numbered notices.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// `session/resync`: this connection's queue for `slot` overflowed and was dropped.
    Resync(ResyncParams),
    /// `session/closed`.
    Closed(ClosedParams),
    /// `host/sessions_changed`.
    SessionsChanged,
    /// 0.3.2 ST2: `settings/changed`, to every other paired connection after a settings write.
    SettingsChanged(hae_protocol::wire::SettingsChangedParams),
}

/// Limits and switches of a [`Slots`].
#[derive(Debug, Clone)]
pub struct SlotsConfig {
    /// `max_live_sessions` (WIRE §3).
    pub max_live: usize,
    /// A slot with no subscriber and no turn closes after this long.
    pub idle_after: Duration,
    /// A closed tab ends its chat for the team after this long with nobody at it (T106-004): a
    /// reload or a lost connection is back sooner.
    pub left_after: Duration,
    /// Notices queued per subscription before it is dropped (WIRE §6).
    pub queue: usize,
    pub ring_bytes: usize,
    pub ring_events: usize,
    /// The server started with `--yolo` and passed its checks.
    pub yolo_allowed: bool,
    /// `--permission-mode`: how a new chat starts, over `tui.permission_mode` (T119-001).
    pub start_mode: Option<PermissionMode>,
    /// How long a closing slot's engine gets to stop.
    pub close_wait: Duration,
    /// SIDEBAR.md R26: one of several engines of a window or a `hae serve`: it opens only the chats of
    /// its own place.
    pub under_parent: bool,
    /// SIDEBAR.md R27: a command of the agent can reach this server's port, so the engine with no folder
    /// tells of no other place and changes none (it goes with `under_parent`).
    pub one_place: bool,
}

impl Default for SlotsConfig {
    fn default() -> Self {
        Self {
            max_live: 4,
            idle_after: Duration::from_secs(600),
            left_after: Duration::from_secs(10),
            queue: 2048,
            ring_bytes: RING_BYTES,
            ring_events: RING_EVENTS,
            yolo_allowed: false,
            start_mode: None,
            close_wait: Duration::from_secs(5),
            under_parent: false,
            one_place: false,
        }
    }
}

/// One `TrustDecide` the gate passed (trust design §8.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustLogEntry {
    pub connection_id: String,
    pub kind: TrustKind,
    pub id: String,
    pub decision: hae_protocol::TrustDecision,
}

struct Conn {
    info: ConnectionInfo,
    control: mpsc::UnboundedSender<Control>,
    /// The last `trust/list` per slot.
    listings: HashMap<String, Listing>,
    /// MC3: what `catalog/get` served on this connection, `(name, version)` → hash and time.
    catalog: HashMap<(String, String), Served>,
    /// R13: when its uploads of the last minute came.
    uploads: VecDeque<Instant>,
}

/// Records of `catalog/get` a connection keeps; the oldest goes first.
const CATALOG_MEMORY: usize = 64;

struct Sub {
    conn: String,
    tx: mpsc::Sender<Notice>,
    control: mpsc::UnboundedSender<Control>,
}

struct Live {
    state: State,
    ring: Ring,
    subs: Vec<Sub>,
    /// Last attach or detach; the idle clock.
    touched: Instant,
    /// The engine sent `SessionStarted`; `open` waits for it.
    started: Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
    /// Set by `close_slot`: the reason `session/closed` gives.
    closing: Option<CloseReason>,
    /// The `seq` of each `Op::UserInput` sent to this slot's engine, in the order it gets them: the
    /// engine's `nth` is the place here, from 1. A slot has one engine, so a new engine counts anew.
    numbered: Vec<u64>,
    /// Its last turn failed.
    failed: bool,
}

impl Live {
    /// What the chat does, for its row in every list.
    fn chat_state(&self) -> Option<ChatState> {
        if !self.state.pending.is_empty() {
            Some(ChatState::Waiting)
        } else if self.state.busy {
            Some(ChatState::Running)
        } else {
            self.failed.then_some(ChatState::Failed)
        }
    }
}

struct Slot {
    id: String,
    ops: mpsc::Sender<Op>,
    /// Stops the engine when it does not stop by itself within `close_wait`.
    abort: tokio::task::AbortHandle,
    reader: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The `auto_respond` connection that opened it, if any.
    auto_owner: Option<String>,
    /// A person drives its engine (`SpawnOptions::person`).
    person: bool,
    /// 0.3.2: the person's uploads to this chat not sent yet, shared with its engine.
    uploads: hae_core::attach::Uploads,
    live: Mutex<Live>,
}

/// What the verbs on one chat's pictures and uploads need of it (0.3.2, [`Slots::subscribed`]).
pub struct Subscribed {
    pub conn: ConnectionInfo,
    pub auto: bool,
    /// The slot's own; never a client's word.
    pub session_id: String,
    pub uploads: hae_core::attach::Uploads,
}

#[derive(Default)]
struct Table {
    next_slot: u64,
    next_conn: u64,
    slots: BTreeMap<String, Arc<Slot>>,
    conns: HashMap<String, Conn>,
}

/// What an engine tells its parent (SIDEBAR.md D7): whether something lives or is being done here.
#[derive(Default)]
struct Rest {
    working: AtomicUsize,
    changed: tokio::sync::Notify,
}

/// A request being answered ([`Slots::work`]), until it is dropped.
pub struct Work(Arc<Rest>);

impl Drop for Work {
    fn drop(&mut self) {
        self.0.working.fetch_sub(1, Ordering::AcqRel);
        self.0.changed.notify_one();
    }
}

/// The slot table of one host. Cheap to clone.
#[derive(Clone)]
pub struct Slots {
    host: Arc<Host>,
    config: SlotsConfig,
    table: Arc<Mutex<Table>>,
    /// Serialises `open`, so the limit and the "live elsewhere" checks hold.
    opening: Arc<tokio::sync::Mutex<()>>,
    trust_log: Arc<Mutex<Vec<TrustLogEntry>>>,
    rest: Arc<Rest>,
    /// The projects whose chats are this place's: its own; for the engine with no project under a
    /// parent, also the home, where `hae` in a terminal made some (SIDEBAR.md D11).
    own: Arc<[PathBuf]>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn error(code: i64, message: impl Into<String>, data: Option<serde_json::Value>) -> RpcError {
    RpcError {
        code,
        message: message.into(),
        data,
    }
}

/// What a tab shows of an attachment until the engine says what became of it (`Attached`): a kind
/// and a name. An address is its host alone (its query may hold a secret); an upload is what it was
/// judged to be, never its id. One that waits no longer has no name.
fn echo_of(r: &AttachRef, uploads: &hae_core::attach::Uploads) -> Attached {
    let upload;
    let (kind, name) = match r {
        AttachRef::Path { path } if path.ends_with('/') => (AttachKind::Folder, path.as_str()),
        AttachRef::Path { path } => (AttachKind::File, path.as_str()),
        // MP2: a server's resource, by the server alone; its address is the server's text.
        AttachRef::Url { url } if url.starts_with(hae_core::attach::RESOURCE) => {
            let rest = &url[hae_core::attach::RESOURCE.len()..];
            (AttachKind::File, rest.split(':').next().unwrap_or_default())
        }
        AttachRef::Url { url } => {
            let rest = url.split_once("://").map_or("", |(_, rest)| rest);
            let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
            (AttachKind::Url, host.rsplit('@').next().unwrap_or_default())
        }
        AttachRef::Upload { id } => match uploads.look(id) {
            Some(a) => {
                upload = a.name;
                (a.kind, upload.as_str())
            }
            None => (AttachKind::File, ""),
        },
    };
    Attached {
        kind,
        name: visible(name).chars().take(120).collect(),
        path: None,
        url: None,
        bytes: 0,
        picture: None,
        refused: None,
        note: None,
    }
}

fn unknown_slot(slot: &str) -> RpcError {
    error(
        codes::UNKNOWN_SLOT_OR_SESSION,
        "unknown slot",
        Some(json!({ "slot": visible(slot) })),
    )
}

pub(crate) fn unknown_session(id: &str) -> RpcError {
    error(
        codes::UNKNOWN_SLOT_OR_SESSION,
        "unknown session",
        Some(json!({ "session": visible(id) })),
    )
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl Slots {
    pub fn new(host: Arc<Host>, config: SlotsConfig) -> Self {
        let mut own = vec![host.project_root().to_path_buf()];
        if config.under_parent && host.is_home() {
            // Its working folder is the home, whose name may go through a link; one above it counts too.
            let homes = [Some(host.cwd().to_path_buf()), std::env::home_dir()];
            for home in homes.iter().flatten() {
                own.extend(home.ancestors().map(Path::to_path_buf));
            }
        }
        Self {
            own: own.into(),
            rest: Arc::default(),
            host,
            config,
            table: Arc::default(),
            opening: Arc::default(),
            trust_log: Arc::default(),
        }
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    pub fn config(&self) -> &SlotsConfig {
        &self.config
    }

    /// A request is being answered until the [`Work`] is dropped.
    pub fn work(&self) -> Work {
        self.rest.working.fetch_add(1, Ordering::AcqRel);
        self.rest.changed.notify_one();
        Work(self.rest.clone())
    }

    /// No chat is live and no request is being answered.
    pub fn at_rest(&self) -> bool {
        self.rest.working.load(Ordering::Acquire) == 0 && lock(&self.table).slots.is_empty()
    }

    /// Returns when [`Slots::at_rest`] may have changed since the last call. For one waiter.
    pub async fn rest_changed(&self) {
        self.rest.changed.notified().await;
    }

    fn is_own(&self, project: Option<&Path>) -> bool {
        project.is_some_and(|p| self.own.iter().any(|own| own == p))
    }

    /// R26, for a chat a page names by its id.
    fn own_chat(&self, project: Option<&Path>) -> Result<(), RpcError> {
        if self.config.under_parent && !self.is_own(project) {
            return Err(error(
                codes::OP_NOT_ALLOWED,
                "this chat is of another project",
                Some(json!({ "reason": PlacesRefusal::NotHere })),
            ));
        }
        Ok(())
    }

    /// A new connection (after the transport's `initialize` checks): its id and its control
    /// channel. `trust_screen` counts only on a paired connection (WIRE §3).
    pub fn connect(&self, mut info: ConnectionInfo) -> (String, mpsc::UnboundedReceiver<Control>) {
        info.trust_screen &= info.paired;
        let (control, rx) = mpsc::unbounded_channel();
        let mut table = lock(&self.table);
        table.next_conn += 1;
        let id = format!("c{}", table.next_conn);
        table.conns.insert(
            id.clone(),
            Conn {
                info,
                control,
                listings: HashMap::new(),
                catalog: HashMap::new(),
                uploads: VecDeque::new(),
            },
        );
        (id, rx)
    }

    /// The connection is gone: its subscriptions and listings go with it.
    pub fn disconnect(&self, conn: &str) {
        let slots: Vec<Arc<Slot>> = {
            let mut table = lock(&self.table);
            table.conns.remove(conn);
            table.slots.values().cloned().collect()
        };
        for slot in slots {
            let mut live = lock(&slot.live);
            let before = live.subs.len();
            live.subs.retain(|s| s.conn != conn);
            if live.subs.len() != before {
                live.touched = Instant::now();
                if live.subs.is_empty() {
                    self.left_later(slot.clone());
                }
            }
        }
    }

    /// A closed tab says nothing (no `session/detach`): when nobody came back within
    /// `left_after`, its chat has ended for the team as in [`Self::detach`] (T106-004).
    fn left_later(&self, slot: Arc<Slot>) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let after = self.config.left_after;
        runtime.spawn(async move {
            tokio::time::sleep(after).await;
            if lock(&slot.live).subs.is_empty() {
                let _ = slot.ops.try_send(Op::SessionLeft {});
            }
        });
    }

    pub(crate) fn conn_info(&self, conn: &str) -> Result<ConnectionInfo, RpcError> {
        lock(&self.table)
            .conns
            .get(conn)
            .map(|c| c.info.clone())
            .ok_or_else(|| error(codes::NOT_INITIALIZED, "unknown connection", None))
    }

    /// MC3, T54-007: takes what `catalog/get` served `conn` for this name and version: one add uses it, so
    /// adds sent together with one get do not all pass the gate on it.
    pub(crate) fn take_catalog(&self, conn: &str, name: &str, version: &str) -> Option<Served> {
        lock(&self.table)
            .conns
            .get_mut(conn)
            .and_then(|c| c.catalog.remove(&(name.to_owned(), version.to_owned())))
    }

    /// MC3, T54-007: puts back what an add took, when it was refused; a newer `catalog/get` wins.
    pub(crate) fn restore_catalog(&self, conn: &str, name: &str, version: &str, served: Served) {
        if let Some(c) = lock(&self.table).conns.get_mut(conn) {
            c.catalog
                .entry((name.to_owned(), version.to_owned()))
                .or_insert(served);
        }
    }

    /// MC3: remember what `catalog/get` served `conn`.
    pub(crate) fn remember_catalog(&self, conn: &str, name: &str, version: &str, served: Served) {
        let mut table = lock(&self.table);
        let Some(c) = table.conns.get_mut(conn) else {
            return;
        };
        let key = (name.to_owned(), version.to_owned());
        if !c.catalog.contains_key(&key) && c.catalog.len() >= CATALOG_MEMORY {
            let oldest = c
                .catalog
                .iter()
                .min_by_key(|(_, s)| s.at)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest {
                c.catalog.remove(&k);
            }
        }
        c.catalog.insert(key, served);
    }

    fn slot(&self, id: &str) -> Option<Arc<Slot>> {
        lock(&self.table).slots.get(id).cloned()
    }

    /// The slot as `conn` may see it: an `auto` slot exists only for its owner (audit A6).
    fn visible_slot(&self, conn: &str, id: &str) -> Result<Arc<Slot>, RpcError> {
        match self.slot(id) {
            Some(slot) if slot.auto_owner.as_deref().is_none_or(|o| o == conn) => Ok(slot),
            _ => Err(unknown_slot(id)),
        }
    }

    /// The slot `id`, for a connection attached to it only.
    pub fn subscribed(&self, conn: &str, id: &str) -> Result<Subscribed, RpcError> {
        let info = self.conn_info(conn)?;
        let slot = self.visible_slot(conn, id)?;
        let live = lock(&slot.live);
        if !live.subs.iter().any(|s| s.conn == conn) {
            return Err(unknown_slot(id));
        }
        Ok(Subscribed {
            conn: info,
            auto: slot.auto_owner.is_some(),
            session_id: live.state.session_id.clone(),
            uploads: slot.uploads.clone(),
        })
    }

    /// R13: counts one more upload of `conn` in this minute; `false`: it already sent `max`.
    pub(crate) fn count_upload(&self, conn: &str, max: usize) -> bool {
        let mut table = lock(&self.table);
        let Some(c) = table.conns.get_mut(conn) else {
            return false;
        };
        let now = Instant::now();
        let fits = gate::settings_rate(&mut c.uploads, max, now);
        if fits {
            c.uploads.push_back(now);
        }
        fits
    }

    /// The live slot showing `session_id`, if any.
    fn slot_of_session(&self, session_id: &str) -> Option<Arc<Slot>> {
        let slots: Vec<Arc<Slot>> = lock(&self.table).slots.values().cloned().collect();
        slots
            .into_iter()
            .find(|s| lock(&s.live).state.session_id == session_id)
    }

    /// 0.3.2 ST2: `settings/changed` to every paired connection but `from` (the one that wrote).
    pub(crate) fn settings_changed(
        &self,
        from: &str,
        params: hae_protocol::wire::SettingsChangedParams,
    ) {
        for (id, conn) in &lock(&self.table).conns {
            if id != from && conn.info.paired {
                let _ = conn.control.send(Control::SettingsChanged(params.clone()));
            }
        }
    }

    pub(crate) fn broadcast(&self, control: Control) {
        for conn in lock(&self.table).conns.values() {
            let _ = conn.control.send(control.clone());
        }
    }

    /// The trust decisions passed so far, oldest first.
    pub fn trust_log(&self) -> Vec<TrustLogEntry> {
        lock(&self.trust_log).clone()
    }

    /// Ids of the live slots `conn` may see.
    pub fn slot_ids(&self, conn: &str) -> Vec<String> {
        lock(&self.table)
            .slots
            .values()
            .filter(|s| s.auto_owner.as_deref().is_none_or(|o| o == conn))
            .map(|s| s.id.clone())
            .collect()
    }

    /// SIDEBAR.md R7: a chat with no folder takes only Manual and Plan.
    fn mode_allowed(&self, mode: PermissionMode) -> Result<(), RpcError> {
        if self.host.loaded().no_project && !hae_core::commands::with_no_folder(mode) {
            let why = hae_core::commands::NEEDS_A_PROJECT;
            return Err(error(codes::OP_NOT_ALLOWED, why, None));
        }
        Ok(())
    }

    /// `session/open` (WIRE §4.1). The opener is subscribed from the snapshot's `seq` on.
    pub async fn open(
        &self,
        conn: &str,
        params: SessionOpenParams,
    ) -> Result<(SessionOpenResult, mpsc::Receiver<Notice>), RpcError> {
        let info = self.conn_info(conn)?;
        let _opening = self.opening.lock().await;
        if let Some(mode) = params.mode {
            self.mode_allowed(mode)?;
        }
        if params.mode == Some(PermissionMode::Yolo) && !self.config.yolo_allowed {
            return Err(error(
                codes::YOLO_NOT_ALLOWED,
                "yolo needs hae serve --yolo",
                None,
            ));
        }
        let resume = if params.latest == Some(true) && params.resume.is_none() {
            Some(
                self.host
                    .resolve_resume(true, None)
                    .map_err(|_| {
                        error(
                            codes::UNKNOWN_SLOT_OR_SESSION,
                            "no session to continue",
                            Some(json!({ "session": null })),
                        )
                    })?
                    .unwrap_or_default(),
            )
        } else {
            params.resume.clone()
        };
        if let Some(id) = &resume
            && let Some(slot) = self.slot_of_session(id)
        {
            if slot.auto_owner.as_deref().is_some_and(|o| o != conn) {
                return Err(error(
                    codes::SESSION_LIVE_ELSEWHERE,
                    "the session is live in an auto-responding slot",
                    Some(json!({ "slot": slot.id, "auto": true })),
                ));
            }
            let (snapshot, rx) = self.subscribe(&slot, conn, None);
            let snapshot = match snapshot {
                AttachResult::Snapshot { snapshot } => *snapshot,
                AttachResult::Replay { .. } => unreachable!("no after_seq"),
            };
            return Ok((
                SessionOpenResult {
                    slot: slot.id.clone(),
                    attached: true,
                    snapshot,
                },
                rx,
            ));
        }
        let (history, moved) = match &resume {
            Some(id) => {
                let store = self.host.store();
                let mut chat = store.load(id).map_err(|_| unknown_session(id))?;
                self.own_chat(chat.project.as_deref())?;
                // As `Host::history`.
                store.move_pictures(id, &mut chat.messages);
                (chat.messages, chat.moved)
            }
            None if self.host.is_gone() => return Err(crate::places::gone()),
            None => (Vec::new(), None),
        };

        let live = lock(&self.table).slots.len();
        if live >= self.config.max_live {
            let idle = {
                let slots: Vec<Arc<Slot>> = lock(&self.table).slots.values().cloned().collect();
                slots
                    .into_iter()
                    .filter(|s| {
                        let l = lock(&s.live);
                        l.subs.is_empty() && !l.state.busy && l.closing.is_none()
                    })
                    .min_by_key(|s| lock(&s.live).touched)
            };
            match idle {
                Some(slot) => self.close_slot(&slot, CloseReason::Idle).await,
                None => {
                    return Err(error(
                        codes::SLOT_LIMIT,
                        "too many live sessions; close one first",
                        Some(json!({ "limit": self.config.max_live })),
                    ));
                }
            }
        }
        // S2: a new chat starts with the config as it is now (`/config set` may have saved).
        let loaded = self.host.current();
        let mode = (params.mode.or(self.config.start_mode))
            .or(loaded.config.tui.permission_mode)
            .filter(|_| !self.host.is_gone())
            .unwrap_or(PermissionMode::Manual);
        // SIDEBAR.md R7: a chat with no folder is in Manual then. The engine gets the mode as given,
        // and says so in the chat.
        let shown = match self.mode_allowed(mode) {
            Ok(()) => mode,
            Err(_) => PermissionMode::Manual,
        };
        let auto = info.auto_respond;
        // T64-001: a person only where the person gate (T54B) says so, never stdio or ACP.
        let person = gate::config_write(&info, auto);
        let uploads = hae_core::attach::Uploads::default();
        let handle = self.host.spawn_with(
            loaded,
            SpawnOptions {
                resume: resume.clone(),
                mode,
                yolo: self.config.yolo_allowed,
                // An auto slot approves nothing: no trust screen, the headless ledger mode.
                headless: auto,
                person,
                questions: !auto,
                // AT7w: the page draws the snippet whole (ui/src/dialogs/Cards.tsx `SnippetAsk`)
                snippet_ask: person,
                uploads: uploads.clone(),
            },
        );
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let mut state = State::new(resume.unwrap_or_default(), shown, history);
        state.moved = moved;
        let id = {
            let mut table = lock(&self.table);
            table.next_slot += 1;
            format!("s{}", table.next_slot)
        };
        let slot = Arc::new(Slot {
            id: id.clone(),
            ops: handle.ops,
            abort: handle.task.abort_handle(),
            reader: Mutex::new(None),
            auto_owner: auto.then(|| conn.to_owned()),
            person,
            uploads,
            live: Mutex::new(Live {
                state,
                ring: Ring::new(self.config.ring_bytes, self.config.ring_events),
                subs: Vec::new(),
                touched: Instant::now(),
                started: Some(started_tx),
                closing: None,
                numbered: Vec::new(),
                failed: false,
            }),
        });
        lock(&self.table).slots.insert(id.clone(), slot.clone());
        let reader = tokio::spawn(self.clone().read(slot.clone(), handle.events, handle.task));
        *lock(&slot.reader) = Some(reader);
        if let Err(why) = started_rx
            .await
            .unwrap_or_else(|_| Err("engine exit".into()))
        {
            lock(&self.table).slots.remove(&id);
            let why = visible(&why);
            return Err(error(
                codes::INTERNAL_ERROR,
                format!("the engine stopped before it started: {why}"),
                Some(json!({ "message": why })),
            ));
        }
        let (snapshot, rx) = self.subscribe(&slot, conn, None);
        let AttachResult::Snapshot { snapshot } = snapshot else {
            unreachable!("no after_seq")
        };
        self.broadcast(Control::SessionsChanged);
        Ok((
            SessionOpenResult {
                slot: id,
                attached: false,
                snapshot: *snapshot,
            },
            rx,
        ))
    }

    /// Subscribes `conn` (replacing an earlier subscription of it) and answers under the slot's
    /// lock, so every notice after the answer reaches the new receiver exactly once (WIRE §4.3).
    fn subscribe(
        &self,
        slot: &Slot,
        conn: &str,
        after_seq: Option<u64>,
    ) -> (AttachResult, mpsc::Receiver<Notice>) {
        let control = lock(&self.table).conns.get(conn).map(|c| c.control.clone());
        let mut live = lock(&slot.live);
        let last = live.state.seq;
        let replay = after_seq.map(|after| live.ring.after(after, last));
        let (answer, backlog) = match replay {
            Some(Replay::Entries(entries)) => (
                AttachResult::Replay {
                    from_seq: after_seq.unwrap_or(0) + 1,
                    to_seq: last,
                },
                entries,
            ),
            _ => (
                AttachResult::Snapshot {
                    snapshot: Box::new(live.state.snapshot(&slot.id, slot.auto_owner.is_some())),
                },
                Vec::new(),
            ),
        };
        let (tx, rx) = mpsc::channel(self.config.queue + backlog.len());
        for notice in backlog {
            let _ = tx.try_send(notice);
        }
        live.subs.retain(|s| s.conn != conn);
        if let Some(control) = control {
            live.subs.push(Sub {
                conn: conn.to_owned(),
                tx,
                control,
            });
        }
        live.touched = Instant::now();
        (answer, rx)
    }

    /// `session/attach`.
    pub fn attach(
        &self,
        conn: &str,
        slot: &str,
        after_seq: Option<u64>,
    ) -> Result<(AttachResult, mpsc::Receiver<Notice>), RpcError> {
        self.conn_info(conn)?;
        let slot = self.visible_slot(conn, slot)?;
        Ok(self.subscribe(&slot, conn, after_seq))
    }

    /// `session/detach`.
    pub fn detach(&self, conn: &str, slot: &str) -> Result<(), RpcError> {
        let slot = self.visible_slot(conn, slot)?;
        let left = {
            let mut live = lock(&slot.live);
            live.subs.retain(|s| s.conn != conn);
            live.touched = Instant::now();
            live.subs.is_empty()
        };
        // TK6 (§5.3): nobody shows this chat any more: its session ends for the team.
        if left {
            let _ = slot.ops.try_send(Op::SessionLeft {});
        }
        Ok(())
    }

    /// `session/close`: refused while a turn runs (-32005).
    pub async fn close(&self, conn: &str, slot: &str) -> Result<(), RpcError> {
        let slot = self.visible_slot(conn, slot)?;
        if lock(&slot.live).state.busy {
            return Err(error(
                codes::BUSY,
                "a turn is running; interrupt it first",
                None,
            ));
        }
        self.close_slot(&slot, CloseReason::Closed).await;
        Ok(())
    }

    /// Stops the engine (at most `close_wait`), removes the slot, says why to its subscribers.
    async fn close_slot(&self, slot: &Arc<Slot>, reason: CloseReason) {
        {
            let mut live = lock(&slot.live);
            if live.closing.is_some() {
                return;
            }
            live.closing = Some(reason);
        }
        let _ = slot.ops.send(Op::Shutdown).await;
        // The reader ends with the engine task and sends `session/closed`.
        let reader = lock(&slot.reader).take();
        if let Some(mut reader) = reader
            && tokio::time::timeout(self.config.close_wait, &mut reader)
                .await
                .is_err()
        {
            slot.abort.abort();
            let _ = reader.await;
        }
    }

    /// The slot's reader: numbers each engine event, keeps the ring and the state, offers it to
    /// every subscriber without waiting. Ends when the engine stops.
    async fn read(
        self,
        slot: Arc<Slot>,
        mut events: mpsc::Receiver<AgentEvent>,
        mut task: tokio::task::JoinHandle<()>,
    ) {
        // UI5: an auto slot's asks are answered here, with `hae run`'s policy (never approves).
        let auto = slot.auto_owner.is_some();
        let mut mode = lock(&slot.live).state.mode;
        let mut responder = auto.then(|| crate::auto_respond::responder(mode));
        // The engine's op router holds the event sender while `ops` lives, so the end of the
        // engine task, not of the channel, ends the slot; what it sent before still counts.
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => {
                        let Some(r) = responder.as_mut() else {
                            self.receive(&slot, event);
                            continue;
                        };
                        let reply = r.on_event(&event);
                        let notice = r.take_notice();
                        let turn_over = matches!(event, AgentEvent::TurnFinished { .. });
                        if let AgentEvent::ModeChanged { mode: now } = &event {
                            mode = *now;
                        }
                        let rebuild = turn_over || matches!(event, AgentEvent::ModeChanged { .. });
                        // Subscribers see the ask before its answer resolves it.
                        self.receive(&slot, event);
                        if let Some(line) = notice {
                            tracing::info!(slot = %slot.id, "{line}");
                        }
                        if let Some(op) = reply {
                            let _ = slot.ops.send(op).await;
                        }
                        if rebuild {
                            // Doom counts are per turn, as in `hae run`; plan follows the mode.
                            *r = crate::auto_respond::responder(mode);
                        }
                    }
                    None => break,
                },
                _ = &mut task => {
                    while let Ok(event) = events.try_recv() {
                        self.receive(&slot, event);
                    }
                    break;
                }
            }
        }
        let (session_id, reason) = {
            let mut live = lock(&slot.live);
            live.started.take();
            live.subs.clear();
            (
                live.state.session_id.clone(),
                live.closing.unwrap_or(CloseReason::EngineExit),
            )
        };
        // Every connection that may see the slot hears it is gone, attached or not (an idle
        // slot has no subscriber by definition).
        let closed = Control::Closed(ClosedParams {
            slot: slot.id.clone(),
            session_id,
            reason,
            message: None,
        });
        let mut table = lock(&self.table);
        table.slots.remove(&slot.id);
        self.rest.changed.notify_one();
        for (id, conn) in &table.conns {
            if slot.auto_owner.as_deref().is_none_or(|o| o == id) {
                let _ = conn.control.send(closed.clone());
            }
            let _ = conn.control.send(Control::SessionsChanged);
        }
    }

    fn receive(&self, slot: &Slot, event: AgentEvent) {
        let mut listed = matches!(event, AgentEvent::SessionLoaded { .. });
        // `/rename`, in any window: the engine sends itself the title after this answer.
        let renamed = match &event {
            AgentEvent::CommandReply {
                name,
                is_error: false,
                data,
                ..
            } if name == "rename" => data["title"].as_str().map(str::to_owned),
            _ => None,
        };
        let started = matches!(event, AgentEvent::SessionStarted { .. });
        // An error before `SessionStarted` is why the engine will not start (T94-001).
        let failed = match &event {
            AgentEvent::Error { message } => Some(message.clone()),
            _ => None,
        };
        {
            let mut live = lock(&slot.live);
            let before = live.chat_state();
            match &event {
                AgentEvent::TurnFinished { reason } => {
                    live.failed = matches!(reason, TurnEnd::Failed { .. });
                }
                AgentEvent::TurnStarted | AgentEvent::SessionLoaded { .. } => live.failed = false,
                _ => {}
            }
            let seq = live.state.seq + 1;
            let notice = match event {
                // A tab knows a prompt by its `seq`, never by the engine's number.
                AgentEvent::QueueChanged { nth, change, text } => {
                    let at = usize::try_from(nth).unwrap_or(0).checked_sub(1);
                    let Some(prompt) = at.and_then(|at| live.numbered.get(at)).copied() else {
                        return;
                    };
                    Notice::QueueChanged {
                        seq,
                        prompt,
                        change,
                        text,
                    }
                }
                event => Notice::Event { seq, event },
            };
            self.publish(slot, &mut live, notice);
            // An auto slot is in no list.
            listed |= slot.auto_owner.is_none() && live.chat_state() != before;
            if let Some(title) = renamed {
                live.state.rename(&title);
                listed = true;
            }
            if (started || failed.is_some())
                && let Some(tx) = live.started.take()
            {
                let _ = tx.send(failed.map_or(Ok(()), Err));
            }
        }
        if listed {
            self.broadcast(Control::SessionsChanged);
        }
    }

    /// Numbers nothing itself: `notice` carries the next `seq`. Ring, state, then a
    /// non-blocking offer to each subscriber; a full queue drops that subscription and queues
    /// one `session/resync`.
    fn publish(&self, slot: &Slot, live: &mut Live, notice: Notice) {
        live.ring.push(notice.clone());
        let store = self.host.store();
        let reload = |id: &str| store.load(id).ok();
        live.state.apply(&notice, &reload);
        live.subs
            .retain(|sub| match sub.tx.try_send(notice.clone()) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    let _ = sub.control.send(Control::Resync(ResyncParams {
                        slot: slot.id.clone(),
                        reason: ResyncReason::SlowClient,
                    }));
                    false
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            });
    }

    /// `session/op` with the host's gates (WIRE §4.2).
    pub async fn op(&self, conn: &str, slot_id: &str, op: Op) -> Result<(), RpcError> {
        let info = self.conn_info(conn)?;
        let slot = self.visible_slot(conn, slot_id)?;
        let subscribed = lock(&slot.live).subs.iter().any(|s| s.conn == conn);
        if !subscribed {
            return Err(error(
                codes::UNKNOWN_SLOT_OR_SESSION,
                "attach to the slot before sending it ops",
                Some(json!({ "slot": visible(slot_id) })),
            ));
        }
        // R17: the chats of a folder that is not there are read, and nothing is done in them.
        if self.host.is_gone() && !matches!(op, Op::LoadSession { .. }) {
            return Err(crate::places::gone());
        }
        let owner = slot.auto_owner.as_deref() == Some(conn);
        match &op {
            Op::Shutdown => {
                return Err(error(
                    codes::OP_NOT_ALLOWED,
                    "use session/close to stop a slot",
                    None,
                ));
            }
            // 0.3.2 B0: only the host knows which of the engine's prompts a row is, and it has its own
            // gate (`gate::queue_edit`).
            Op::ChangeQueued { .. } => {
                return Err(error(
                    codes::OP_NOT_ALLOWED,
                    "use session/queue_edit to change a waiting prompt",
                    None,
                ));
            }
            // R10: a steer is a person's act. The engine says no too (its router); refusing here
            // keeps a message nobody will take out of every tab's list.
            Op::Steer { .. }
                if !slot.person
                    || !gate::may_steer(&info, slot.auto_owner.is_some())
                    || std::env::var_os(hae_protocol::UNDER_SESSION).is_some() =>
            {
                return Err(error(
                    codes::OP_NOT_ALLOWED,
                    "steer is a person's act: not taken here",
                    None,
                ));
            }
            // S2, `[A12]`: writing your config file, a note, a card, a share or a forget is a
            // person's act on a paired page (`hae_core::commands::ACTS_FOR_PERSON`).
            Op::Command { name, args }
                if hae_core::commands::acts_for_person(name, args)
                    && !gate::config_write(&info, slot.auto_owner.is_some()) =>
            {
                return Err(error(
                    codes::OP_NOT_ALLOWED,
                    format!(
                        "/{} {} comes only from a paired browser a person uses, or the terminal",
                        visible(name),
                        visible(args.split_whitespace().next().unwrap_or_default())
                    ),
                    None,
                ));
            }
            Op::PermissionReply { request_id, reply } => {
                self.answer(&slot, &info, owner, request_id, |permission| {
                    gate::reply_allowed(&info, permission, reply)
                        .map_err(gate::trust_error)
                        .map(|()| Some(reply.clone()))
                })?;
            }
            // Refused before a plan it would approve is answered.
            Op::SetMode { mode, .. } if self.mode_allowed(*mode).is_err() => {
                self.mode_allowed(*mode)?;
            }
            Op::SetMode {
                approve: Some(request_id),
                mode,
            } => {
                if *mode == PermissionMode::Yolo && !self.config.yolo_allowed {
                    // The engine refuses it too; refusing here keeps the plan ask pending.
                    return Err(error(
                        codes::YOLO_NOT_ALLOWED,
                        "yolo needs hae serve --yolo",
                        None,
                    ));
                }
                self.answer(&slot, &info, owner, request_id, |permission| {
                    if permission == keys::EXIT_PLAN {
                        Ok(Some(hae_protocol::PermissionReply::Once))
                    } else {
                        Err(error(
                            codes::INVALID_PARAMS,
                            "approve names a request that is not a plan",
                            Some(json!({ "field": "approve" })),
                        ))
                    }
                })?;
            }
            Op::TrustDecide {
                kind,
                id,
                hash,
                decision,
            } => {
                let (listing, version) = {
                    let table = lock(&self.table);
                    let listing = table
                        .conns
                        .get(conn)
                        .and_then(|c| c.listings.get(slot_id).cloned());
                    (listing, lock(&slot.live).state.trust_version)
                };
                gate::trust_decide(
                    &info,
                    listing.as_ref(),
                    version,
                    *kind,
                    id,
                    hash,
                    Instant::now(),
                )
                .map_err(gate::trust_error)?;
                let entry = TrustLogEntry {
                    connection_id: conn.to_owned(),
                    kind: *kind,
                    id: id.clone(),
                    decision: *decision,
                };
                tracing::info!(
                    target: "hae::trust",
                    connection_id = %entry.connection_id,
                    kind = ?entry.kind,
                    id = %visible(&entry.id),
                    decision = ?entry.decision,
                    "trust_decide"
                );
                lock(&self.trust_log).push(entry);
                // This slot first. Remember and Forget change the project's store, so every other
                // live slot follows (each engine re-checks the hash); Session and Reject stay in
                // the chat they were taken in (T44-004, owner's decision 2026-12-19, UI-DECISIONS
                // D3). An auto slot approves nothing, so it gets no Remember, but a Forget removes
                // trust and reaches it too: it must stop running what the person forgot (T44-015).
                let reaches = |s: &Slot| match decision {
                    TrustDecision::Forget => true,
                    TrustDecision::Remember => s.auto_owner.is_none(),
                    TrustDecision::Session | TrustDecision::Reject => false,
                };
                if *decision == TrustDecision::Forget {
                    self.host.forget_stored(*kind, id);
                }
                let others: Vec<Arc<Slot>> = lock(&self.table)
                    .slots
                    .values()
                    .filter(|s| s.id != slot.id && reaches(s))
                    .cloned()
                    .collect();
                let _ = slot.ops.send(op.clone()).await;
                for other in others {
                    let _ = other.ops.send(op.clone()).await;
                }
                return Ok(());
            }
            Op::LoadSession { id } => {
                if let Some(other) = self.slot_of_session(id)
                    && other.id != slot.id
                {
                    let mut data = json!({ "slot": other.id });
                    if other.auto_owner.is_some() {
                        data["auto"] = true.into();
                    }
                    return Err(error(
                        codes::SESSION_LIVE_ELSEWHERE,
                        "the session is live in another slot",
                        Some(data),
                    ));
                }
                // One that cannot be read is the engine's to say.
                if self.config.under_parent
                    && let Ok(chat) = self.host.store().load(id)
                {
                    self.own_chat(chat.project.as_deref())?;
                }
            }
            Op::UserInput { text, attachments } | Op::Steer { text, attachments } => {
                // Every subscriber sees the prompt, numbered before the turn it starts. The place in the
                // engine's channel comes first: echo, count and send are then one step, so two tabs
                // that send at once are counted in the order the engine gets them, and a call that is
                // given up while it waits for a place counts nothing.
                let place = (slot.ops.reserve().await).map_err(|_| unknown_slot(slot_id))?;
                let mut live = lock(&slot.live);
                let seq = live.state.seq + 1;
                let steer = matches!(op, Op::Steer { .. });
                // A steer of a running turn waits for nothing.
                let queued = if steer && live.state.busy {
                    false
                } else {
                    live.state.busy || live.state.prompts.iter().any(|(_, s)| !*s)
                };
                self.publish(
                    &slot,
                    &mut live,
                    Notice::Prompt {
                        seq,
                        text: text.clone(),
                        queued,
                        steer,
                        attachments: (attachments.iter())
                            .map(|a| echo_of(a, &slot.uploads))
                            .collect(),
                    },
                );
                // A steer has no number, even when it becomes a message.
                if !steer {
                    live.numbered.push(seq);
                }
                place.send(op);
                return Ok(());
            }
            Op::SetTitle { title } => {
                if !self.set_title(&slot, title).await {
                    return Err(unknown_slot(slot_id));
                }
                return Ok(());
            }
            _ => {}
        }
        slot.ops.send(op).await.map_err(|_| unknown_slot(slot_id))
    }

    /// Gives the chat of `slot` a title through its engine, and tells every tab to read the list again.
    /// `false`: the engine is gone.
    async fn set_title(&self, slot: &Slot, title: &str) -> bool {
        let Ok(place) = slot.ops.reserve().await else {
            return false;
        };
        {
            let mut live = lock(&slot.live);
            live.state.rename(title);
            place.send(Op::SetTitle {
                title: title.to_owned(),
            });
        }
        self.broadcast(Control::SessionsChanged);
        true
    }

    /// SIDEBAR.md §4: `act` on the file of the saved chat `id`, which no engine here has then and none
    /// opens meanwhile. A chat at rest is closed first; `None`: a turn runs or waits in it, or an
    /// ask does, and nothing was done.
    pub(crate) async fn with_closed<T>(&self, id: &str, act: impl FnOnce() -> T) -> Option<T> {
        let _opening = self.opening.lock().await;
        while let Some(slot) = self.slot_of_session(id) {
            let (closing, works) = {
                let live = lock(&slot.live);
                let s = &live.state;
                let works = s.busy || !s.pending.is_empty() || !s.prompts.is_empty();
                (live.closing.is_some(), works)
            };
            if closing {
                tokio::time::sleep(Duration::from_millis(20)).await;
            } else if works {
                return None;
            } else {
                self.close_slot(&slot, CloseReason::Closed).await;
            }
        }
        Some(act())
    }

    /// `session/rename` (V0.3.2-PART-B.md §4.2): a person gives any chat of this project a title. A live one
    /// takes it through its engine; the file of a closed one is changed here ([`SessionStore::retitle`]).
    ///
    /// [`SessionStore::retitle`]: hae_core::SessionStore::retitle
    pub async fn rename(&self, conn: &str, p: SessionRenameParams) -> Result<(), RpcError> {
        let info = self.conn_info(conn)?;
        // A chat is not opened while its file is changed here.
        let _opening = self.opening.lock().await;
        // The engine of a closing slot takes nothing more and may still save: its end is awaited (at
        // most `close_wait`).
        let live = loop {
            match self.slot_of_session(&p.id) {
                Some(s) if lock(&s.live).closing.is_some() => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                live => break live,
            }
        };
        let auto = live.as_ref().is_some_and(|s| s.auto_owner.is_some());
        if !gate::session_rename(&info, auto)
            || std::env::var_os(hae_protocol::UNDER_SESSION).is_some()
        {
            return Err(error(
                codes::OP_NOT_ALLOWED,
                "renaming a chat is a person's act: not taken here",
                None,
            ));
        }
        let title = hae_core::commands::clean_title(&p.title);
        if let Some(slot) = live
            && self.set_title(&slot, &title).await
        {
            return Ok(());
        }
        let mut done = Err(CoreError::SessionNotFound(p.id.clone()));
        for own in self.own.iter() {
            done = self.host.store().retitle(own, &p.id, &title);
            if !matches!(done, Err(CoreError::SessionNotFound(_))) {
                break;
            }
        }
        done.map_err(|e| match e {
            CoreError::SessionNotFound(_) => unknown_session(&p.id),
            CoreError::SessionBusy => error(codes::BUSY, e.to_string(), None),
            e => error(
                codes::INTERNAL_ERROR,
                format!("the chat was not renamed: {}", visible(&e.to_string())),
                None,
            ),
        })?;
        self.broadcast(Control::SessionsChanged);
        Ok(())
    }

    /// `team/export` (V0.3.2-PART-B.md §2): the team's board as one page, for a tab a person drives. The
    /// browser saves it: no file is written here.
    pub async fn team_export(
        &self,
        conn: &str,
        p: TeamExportParams,
    ) -> Result<TeamExportResult, RpcError> {
        if !gate::team_export(&self.conn_info(conn)?)
            || std::env::var_os(hae_protocol::UNDER_SESSION).is_some()
        {
            return Err(error(
                codes::OP_NOT_ALLOWED,
                "saving the board is a person's act: not taken here",
                None,
            ));
        }
        let host = self.host.clone();
        let board = tokio::task::spawn_blocking(move || {
            hae_core::commands::export_board(
                &host.current().config.team,
                host.data_dir(),
                p.repository.as_deref(),
            )
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
        .map_err(|e| {
            error(
                codes::INTERNAL_ERROR,
                format!("the board was not saved: {e}"),
                None,
            )
        })?;
        Ok(TeamExportResult {
            name: board.name,
            html: board.html,
        })
    }

    /// `session/queue_edit`: a person changes the text of a waiting prompt, or withdraws it. The
    /// engine decides (it may have started by now) and every tab hears it as `session/queue_changed`.
    pub async fn queue_edit(&self, conn: &str, p: SessionQueueEditParams) -> Result<(), RpcError> {
        let info = self.subscribed(conn, &p.slot)?.conn;
        let slot = self.visible_slot(conn, &p.slot)?;
        if !slot.person
            || !gate::queue_edit(&info, slot.auto_owner.is_some())
            || std::env::var_os(hae_protocol::UNDER_SESSION).is_some()
        {
            return Err(error(
                codes::OP_NOT_ALLOWED,
                "changing a waiting prompt is a person's act: not taken here",
                None,
            ));
        }
        if p.text.as_ref().is_some_and(|t| t.trim().is_empty()) {
            return Err(error(
                codes::INVALID_PARAMS,
                "an empty text is refused: remove it instead",
                Some(json!({ "field": "text" })),
            ));
        }
        let nth = {
            let live = lock(&slot.live);
            let waits = (live.state.prompts.iter()).any(|(e, started)| e.seq == p.seq && !started);
            (live.numbered.binary_search(&p.seq).ok()).filter(|_| waits)
        };
        let Some(at) = nth else {
            return Err(error(
                codes::ALREADY_ANSWERED,
                "it had already started: Stop ends it",
                Some(json!({ "reason": "started" })),
            ));
        };
        let op = Op::ChangeQueued {
            nth: at as u64 + 1,
            text: p.text,
        };
        (slot.ops.send(op).await).map_err(|_| unknown_slot(&p.slot))
    }

    /// Accepts one answer to pending ask `request_id` from an entitled subscriber, once: the
    /// ask leaves the pending set before the op reaches the engine, so a second answer gets
    /// -32014 with the reply that won.
    fn answer(
        &self,
        slot: &Slot,
        info: &ConnectionInfo,
        owner: bool,
        request_id: &str,
        check: impl FnOnce(&str) -> Result<Option<hae_protocol::PermissionReply>, RpcError>,
    ) -> Result<(), RpcError> {
        if !gate::may_answer(info, owner, slot.auto_owner.is_some()) {
            return Err(error(
                codes::OP_NOT_ALLOWED,
                "this connection may not answer this slot's asks",
                Some(json!({ "reason": "not_entitled" })),
            ));
        }
        let mut live = lock(&slot.live);
        let Some(at) = live.state.pending.iter().position(|r| r.id == request_id) else {
            let won = live.state.resolved.get(request_id).cloned().flatten();
            return Err(error(
                codes::ALREADY_ANSWERED,
                "that ask is not pending (answered already, or its turn ended)",
                Some(json!({ "resolved_by": won })),
            ));
        };
        let reply = check(&live.state.pending[at].permission)?;
        let before = live.chat_state();
        let request = live.state.pending.remove(at);
        live.state.resolved.insert(request.id, reply);
        let listed = slot.auto_owner.is_none() && live.chat_state() != before;
        drop(live);
        if listed {
            self.broadcast(Control::SessionsChanged);
        }
        Ok(())
    }

    /// `trust/list`: the slot's last `TrustState`, remembered for this connection's decisions.
    pub fn trust_list(&self, conn: &str, slot_id: &str) -> Result<TrustListResult, RpcError> {
        self.conn_info(conn)?;
        let slot = self.visible_slot(conn, slot_id)?;
        let (items, version) = {
            let live = lock(&slot.live);
            (live.state.trust.clone(), live.state.trust_version)
        };
        let listing = Listing {
            at: Instant::now(),
            version,
            hashes: items
                .iter()
                .map(|e| ((e.item.kind(), e.item.id.clone()), e.hash.clone()))
                .collect(),
        };
        if let Some(c) = lock(&self.table).conns.get_mut(conn) {
            c.listings.insert(slot_id.to_owned(), listing);
        }
        Ok(TrustListResult {
            items,
            listed_at_ms: now_ms(),
        })
    }

    /// The current snapshot of a slot `conn` may see.
    pub fn snapshot(&self, conn: &str, slot_id: &str) -> Result<Snapshot, RpcError> {
        let slot = self.visible_slot(conn, slot_id)?;
        let live = lock(&slot.live);
        Ok(live.state.snapshot(&slot.id, slot.auto_owner.is_some()))
    }

    /// `session/list`: this project's sessions, newest first; `live_slot` never names an auto
    /// slot (audit A6).
    pub fn list(&self, params: &SessionListParams) -> Result<SessionListResult, RpcError> {
        let store = self.host.store();
        let summaries = self.host.chats.list(store).map_err(|e| {
            error(
                codes::INTERNAL_ERROR,
                "cannot list sessions",
                Some(json!({ "message": e.to_string() })),
            )
        })?;
        let live: HashMap<String, Arc<Slot>> = {
            let slots: Vec<Arc<Slot>> = lock(&self.table).slots.values().cloned().collect();
            (slots.into_iter())
                .filter(|s| s.auto_owner.is_none())
                .map(|s| (lock(&s.live).state.session_id.clone(), s.clone()))
                .collect()
        };
        let query = params.query.as_deref().map(str::to_lowercase);
        let config = &self.host.loaded().config;
        let rows: Vec<SessionSummary> = summaries
            .into_iter()
            .filter(|s| self.is_own(s.project.as_deref()))
            .filter_map(|s| store.load(&s.id).ok())
            .map(|session| {
                let first_prompt = session.messages.iter().find_map(|m| match m {
                    // T134-001: listed without an ask, so what the person typed only.
                    hae_protocol::Message::User { .. } => Some(
                        visible(hae_core::knowledge::said(m))
                            .chars()
                            .take(120)
                            .collect::<String>(),
                    ),
                    _ => None,
                });
                let slot = live.get(&session.id);
                SessionSummary {
                    live_slot: slot.map(|s| s.id.clone()),
                    title: match slot {
                        Some(s) => lock(&s.live).state.title_over(session.title.clone()),
                        None => session.title.clone(),
                    },
                    updated_ms: session.updated_at * 1000,
                    created_ms: session.created_at * 1000,
                    model: config.model_ref(&session.provider, &session.model),
                    first_prompt,
                    id: session.id,
                    state: slot.and_then(|s| lock(&s.live).chat_state()),
                }
            })
            .filter(|row| {
                query.as_ref().is_none_or(|q| {
                    [&row.title, &row.first_prompt]
                        .iter()
                        .any(|f| f.as_deref().is_some_and(|t| t.to_lowercase().contains(q)))
                })
            })
            .collect();
        let start: usize = params
            .cursor
            .as_deref()
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        let limit = params.limit.unwrap_or(50).clamp(1, 200) as usize;
        let end = (start + limit).min(rows.len());
        Ok(SessionListResult {
            next_cursor: (end < rows.len()).then(|| end.to_string()),
            sessions: rows.get(start..end).unwrap_or_default().to_vec(),
        })
    }

    /// Closes every slot with no subscriber and no turn that has been so for `idle_after`.
    pub async fn close_idle(&self) {
        let now = Instant::now();
        let idle: Vec<Arc<Slot>> = {
            let slots: Vec<Arc<Slot>> = lock(&self.table).slots.values().cloned().collect();
            slots
                .into_iter()
                .filter(|s| {
                    let l = lock(&s.live);
                    l.subs.is_empty()
                        && !l.state.busy
                        && now.saturating_duration_since(l.touched) >= self.config.idle_after
                })
                .collect()
        };
        for slot in idle {
            self.close_slot(&slot, CloseReason::Idle).await;
        }
    }

    /// A task that runs [`Slots::close_idle`] every `every`.
    pub fn spawn_idle_closer(&self, every: Duration) -> tokio::task::JoinHandle<()> {
        let slots = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            loop {
                tick.tick().await;
                slots.close_idle().await;
            }
        })
    }

    /// Server stop: every slot closes with `server_stopping`.
    pub async fn shutdown(&self) {
        let slots: Vec<Arc<Slot>> = lock(&self.table).slots.values().cloned().collect();
        for slot in slots {
            self.close_slot(&slot, CloseReason::ServerStopping).await;
        }
    }
}
