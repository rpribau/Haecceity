//! Terminals in the page (`docs/design/TERMINAL-PANE.md`, TM2): real shells of the person's
//! account, for the paired pages of one `hae serve`. Nothing of the engine can name this module
//! (R2): only the binary links `hae-serve`, and there is no op, event, tool or command. A
//! terminal's bytes are in memory only: never logged, never written (R10).
//!
//! Each terminal has two threads for its pseudo-terminal ([`pty`]) and one task ([`Terminals::run`])
//! that keeps the last megabyte and sends the page what it has room for. With no page showing it
//! nothing waits; with one, the program waits while [`WINDOW_BYTES`] are not acknowledged.

mod env;
mod pty;
mod ring;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hae_config::child::{Mode, SERVE_PORTS};
use hae_host::{Host, Slots, gate};
use hae_protocol::visible;
use hae_protocol::wire::{
    Empty, RequestId, RpcError, TerminalAckParams, TerminalAttachParams, TerminalAttachResult,
    TerminalEnd, TerminalExit, TerminalExitParams, TerminalFolder, TerminalIdParams, TerminalInfo,
    TerminalListResult, TerminalOpenParams, TerminalOutputParams, TerminalRefusal,
    TerminalRenameParams, TerminalResizeParams, TerminalResult, TerminalRow, TerminalScope,
    TerminalWriteParams, codes,
};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;

use crate::lock;
use crate::methods::{invalid, notification, parse, send, to_json, to_value};
use crate::rpc::{Shared, error, response};
use env::Env;
use pty::{CHUNK, FromPty, Pty};
use ring::Ring;

/// Terminals open at once in one server.
pub const MAX_TERMINALS: usize = 8;
/// The longest `terminal/write`.
pub const MAX_WRITE_BYTES: usize = 65_536;
/// Output sent and not yet acknowledged before the program waits.
pub const WINDOW_BYTES: u64 = 1_048_576;
/// How long a terminal lives with no page showing it, and an ended one is remembered.
pub const KEEP: Duration = Duration::from_secs(15 * 60);
/// The longest name, in characters.
const MAX_NAME: usize = 40;
/// A busy program's output goes out this far apart.
const GATHER: Duration = Duration::from_millis(8);
/// The names of git settings shown at most.
const MAX_GIT_NAMES: usize = 8;

/// D2: whether the agent's commands are kept from a terminal, on a server that listens on `port`:
/// the isolation is on, with both its rules; or it is off, and a command is the person already. The
/// desktop app listens on no port (`None`), so rule N has nothing to deny there.
pub(crate) fn kept_from_the_agent(mode: Option<&Mode>, port: Option<u16>) -> bool {
    cfg!(unix)
        && match mode {
            // Rule T (another process's terminal) holds exactly when the mode is full.
            Some(Mode::Full) => port.is_none_or(port_is_closed_to_children),
            Some(Mode::Off(_)) => true,
            Some(Mode::ProcessOnly(_)) | None => false,
        }
}

/// Rule N: `port` is one of those no child of any `hae` may connect to.
fn port_is_closed_to_children(port: u16) -> bool {
    SERVE_PORTS.contains(&port)
}

/// What every terminal of a server starts with.
pub struct Settings {
    /// The project's folder; the home in a chat with no folder (SIDEBAR.md [S103]).
    pub folder: PathBuf,
    pub home: PathBuf,
    /// Every terminal opens in `folder` then, whatever the page or a git setting names.
    pub no_project: bool,
    pub keep: Duration,
    env: Env,
    shell: Option<PathBuf>,
}

impl Settings {
    /// For `host`'s project, from an environment. The key names its config reads are hidden from
    /// here on, before any engine starts (T124-002); [`Settings::env`] takes out the rest.
    pub fn new(
        host: &Host,
        env: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    ) -> Self {
        let loaded = host.loaded();
        hae_tools::hide_from_children(
            (loaded.key_names.iter().cloned()).chain(loaded.config.provider_key_names()),
        );
        let env = env::terminal_env(env, &hae_tools::hidden_from_children());
        let var = |name: &str| env.get(std::ffi::OsStr::new(name));
        let home = var("HOME").map_or_else(|| "/".into(), PathBuf::from);
        Self {
            folder: match loaded.no_project {
                true => home.clone(),
                false => host.project_root().to_path_buf(),
            },
            home,
            no_project: loaded.no_project,
            keep: KEEP,
            shell: env::login_shell(var("SHELL").map(|s| s.as_os_str()), &env::listed_shells()),
            env,
        }
    }

    /// The environment of a terminal that starts now: an engine started since the server did
    /// may have hidden more names.
    fn env(&self) -> Env {
        let hidden = hae_tools::hidden_from_children();
        let mut env = self.env.clone();
        env.retain(|name, _| !hidden.iter().any(|h| name.to_str() == Some(h)));
        env
    }
}

/// The terminals of one server. Made by `run.rs` for the server of the page and by nothing else.
pub struct Terminals {
    settings: Settings,
    all: Mutex<Registry>,
}

#[derive(Default)]
struct Registry {
    by_id: BTreeMap<String, Arc<Terminal>>,
    /// Being started: they count for the limit.
    starting: usize,
    /// The server is stopping: no more of them.
    stopping: bool,
    /// Pairings whose first terminal was said on the server's own terminal.
    said: BTreeSet<usize>,
}

struct Terminal {
    id: String,
    /// The pairing it belongs to, by its place in the list, not its token.
    owner: usize,
    number: u32,
    shell: String,
    created: (u64, Instant),
    pid: i32,
    input: std::sync::mpsc::SyncSender<String>,
    /// The task looks again: what it may send, or that it is ending, changed.
    wake: Notify,
    state: Mutex<State>,
}

struct State {
    name: String,
    size: (u16, u16),
    ring: Ring,
    shown: Option<Shown>,
    /// Since when no page shows it.
    left: Instant,
    /// Attachments so far: one page's output never goes to the next one's.
    attached: u64,
    ending: Option<TerminalEnd>,
    exit: Option<(TerminalExit, Instant)>,
    /// Gone with the shell.
    pty: Option<Pty>,
}

/// The one connection that shows a terminal.
struct Shown {
    conn: String,
    out: mpsc::Sender<String>,
    turn: u64,
    /// The answer that attached it is queued: output may follow.
    ready: bool,
    sent: u64,
    acked: u64,
}

impl State {
    fn show(&mut self, shared: &Shared, conn: &str) -> (u64, Option<Shown>) {
        self.attached += 1;
        let before = self.shown.replace(Shown {
            conn: conn.to_owned(),
            out: shared.out.clone(),
            turn: self.attached,
            ready: false,
            sent: 0,
            acked: 0,
        });
        (self.attached, before.filter(|s| s.conn != conn))
    }

    fn leave(&mut self) {
        self.shown = None;
        self.left = Instant::now();
    }
}

impl Terminal {
    /// Closed by the person: gone for every call, though its programs may still be ending.
    fn closed(&self) -> bool {
        let state = lock(&self.state);
        state.ending == Some(TerminalEnd::Closed)
    }

    fn row(&self, conn: &str) -> TerminalRow {
        let state = lock(&self.state);
        let foreground = state.pty.as_ref().and_then(Pty::foreground);
        TerminalRow {
            id: self.id.clone(),
            name: state.name.clone(),
            shell: self.shell.clone(),
            cols: state.size.0,
            rows: state.size.1,
            created_ms: self.created.0,
            elsewhere: state.shown.as_ref().is_some_and(|s| s.conn != conn),
            busy: foreground.is_some_and(|group| group != self.pid),
            exit: state.exit.as_ref().map(|(exit, _)| exit.clone()),
        }
    }

    /// The answer that attached `turn` is queued.
    fn begin(&self, turn: u64) {
        if let Some(shown) = lock(&self.state).shown.as_mut().filter(|s| s.turn == turn) {
            shown.ready = true;
        }
        self.wake.notify_one();
    }

    /// The task of one terminal, to the end of its shell.
    async fn run(self: Arc<Self>, mut from_pty: mpsc::Receiver<FromPty>) {
        let mut held: Vec<u8> = Vec::new();
        let mut exit = None;
        let mut last_sent = Instant::now();
        loop {
            // Who gets the next piece, and whether there is room for it.
            let page = {
                let state = lock(&self.state);
                let shown = state.shown.as_ref().filter(|_| state.ending.is_none());
                shown.map(|s| {
                    let room = s.ready && s.sent - s.acked <= WINDOW_BYTES;
                    (s.turn, s.out.clone(), room)
                })
            };
            let place = match page {
                None => None,
                Some((_, _, false)) => {
                    self.wake.notified().await;
                    continue;
                }
                Some((turn, out, true)) => tokio::select! {
                    place = out.reserve_owned() => match place {
                        Ok(place) => Some((turn, place)),
                        // The connection is gone.
                        Err(_) => {
                            let mut state = lock(&self.state);
                            if state.shown.as_ref().is_some_and(|s| s.turn == turn) {
                                state.leave();
                            }
                            continue;
                        }
                    },
                    () = self.wake.notified() => continue,
                },
            };
            if held.is_empty() && exit.is_none() {
                tokio::select! {
                    got = from_pty.recv() => match got {
                        Some(FromPty::Output(bytes)) => held = bytes,
                        Some(FromPty::Exit(code, signal)) => exit = Some((code, signal)),
                        None => exit = Some((None, None)),
                    },
                    () = self.wake.notified() => continue,
                }
                let until = last_sent + GATHER;
                while place.is_some() && exit.is_none() && held.len() < CHUNK {
                    match tokio::time::timeout_at(until, from_pty.recv()).await {
                        Ok(Some(FromPty::Output(bytes))) => held.extend(bytes),
                        Ok(Some(FromPty::Exit(code, signal))) => exit = Some((code, signal)),
                        Ok(None) | Err(_) => break,
                    }
                }
            }
            if !held.is_empty() {
                let mut guard = lock(&self.state);
                let state = &mut *guard;
                match (place, state.shown.as_mut()) {
                    _ if state.ending.is_some() => state.ring.push(&std::mem::take(&mut held)),
                    (None, None) => state.ring.push(&std::mem::take(&mut held)),
                    (Some((turn, place)), Some(shown)) if shown.turn == turn => {
                        let piece: Vec<u8> = held.drain(..held.len().min(CHUNK)).collect();
                        state.ring.push(&piece);
                        shown.sent += piece.len() as u64;
                        let params = TerminalOutputParams {
                            id: self.id.clone(),
                            data: STANDARD.encode(&piece),
                        };
                        place.send(notification("terminal/output", to_json(&params)));
                        last_sent = Instant::now();
                    }
                    // It changed hands meanwhile: the new page's replay does not have this piece.
                    _ => {}
                }
            }
            if held.is_empty()
                && let Some((code, signal)) = exit.take()
            {
                self.ended(code, signal).await;
                return;
            }
        }
    }

    /// The shell is gone (or could not be ended): said once, to the page that shows it.
    async fn ended(&self, code: Option<i32>, signal: Option<String>) {
        let page = {
            let mut state = lock(&self.state);
            if state.exit.is_some() {
                return;
            }
            let reason = state.ending.unwrap_or(TerminalEnd::Exited);
            let own = reason == TerminalEnd::Exited;
            let exit = TerminalExit {
                reason,
                code: code.filter(|_| own),
                signal: signal.filter(|_| own),
            };
            state.exit = Some((exit.clone(), Instant::now()));
            state.pty = None;
            state.shown.as_ref().map(|s| (s.out.clone(), exit))
        };
        if let Some((out, exit)) = page {
            let id = self.id.clone();
            let line = notification("terminal/exit", to_json(&TerminalExitParams { id, exit }));
            let _ = out.send(line).await;
        }
    }

    /// Ends it, in a task of its own: no request's end stops this (§11.4).
    fn end(self: &Arc<Self>, reason: TerminalEnd) {
        let foreground = {
            let mut state = lock(&self.state);
            if state.ending.is_some() {
                return;
            }
            state.ending = Some(reason);
            if state.exit.is_some() {
                return;
            }
            state.pty.as_ref().and_then(Pty::foreground)
        };
        self.wake.notify_one();
        let terminal = self.clone();
        tokio::spawn(async move {
            let shell = terminal.pid;
            let _ = tokio::task::spawn_blocking(move || pty::end(shell, foreground)).await;
            // The reader says the rest within moments; a shell nothing could end is given up.
            tokio::time::sleep(Duration::from_secs(1)).await;
            terminal.ended(None, None).await;
        });
    }
}

impl Terminals {
    /// Inside a runtime: the sweeper starts here and ends with the registry.
    pub fn new(settings: Settings) -> Arc<Self> {
        let every = (settings.keep / 4).min(Duration::from_secs(1));
        let terminals = Arc::new(Self {
            settings,
            all: Mutex::default(),
        });
        let weak: Weak<Self> = Arc::downgrade(&terminals);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                let Some(terminals) = weak.upgrade() else {
                    return;
                };
                terminals.sweep();
            }
        });
        terminals
    }

    fn sweep(&self) {
        let keep = self.settings.keep;
        let mut all = lock(&self.all);
        all.by_id.retain(|_, terminal| {
            let state = lock(&terminal.state);
            let expired = state.shown.is_none() && state.left.elapsed() >= keep;
            match &state.exit {
                Some((_, at)) => state.ending != Some(TerminalEnd::Closed) && at.elapsed() < keep,
                None => {
                    drop(state);
                    if expired {
                        terminal.end(TerminalEnd::Expired);
                    }
                    true
                }
            }
        });
    }

    /// What `initialize` offers a page (§10.1).
    pub(crate) fn info(&self) -> TerminalInfo {
        TerminalInfo {
            scope: TerminalScope::Host,
            max: MAX_TERMINALS as u32,
            max_write_bytes: MAX_WRITE_BYTES as u32,
            window_bytes: WINDOW_BYTES as u32,
            keep_secs: self.settings.keep.as_secs() as u32,
            folder: visible(&self.settings.folder.display().to_string()),
        }
    }

    /// The terminals of a pairing the person has not closed, oldest first.
    fn of(&self, owner: usize) -> Vec<Arc<Terminal>> {
        let all = lock(&self.all);
        let mut own: Vec<_> = (all.by_id.values())
            .filter(|t| t.owner == owner && !t.closed())
            .cloned()
            .collect();
        own.sort_by_key(|t| t.created.1);
        own
    }

    fn find(&self, owner: usize, id: &str) -> Result<Arc<Terminal>, RpcError> {
        (lock(&self.all).by_id.get(id))
            .filter(|t| t.owner == owner && !t.closed())
            .cloned()
            .ok_or_else(|| refused(TerminalRefusal::Gone, "no such terminal"))
    }

    /// The connection ended: its terminals are shown by no page now.
    pub(crate) fn disconnect(&self, conn: &str) {
        for terminal in lock(&self.all).by_id.values() {
            let mut state = lock(&terminal.state);
            if state.shown.as_ref().is_some_and(|s| s.conn == conn) {
                state.leave();
                drop(state);
                terminal.wake.notify_one();
            }
        }
    }

    /// A shell runs or starts: its engine is not ended for being idle (SIDEBAR.md D7).
    pub(crate) fn any_live(&self) -> bool {
        let all = lock(&self.all);
        all.starting > 0 || (all.by_id.values()).any(|t| lock(&t.state).exit.is_none())
    }

    /// Ends every terminal, together, and waits for it: two seconds at most.
    pub async fn shutdown(&self) {
        let all: Vec<_> = {
            let mut all = lock(&self.all);
            all.stopping = true;
            all.by_id.values().cloned().collect()
        };
        for terminal in &all {
            terminal.end(TerminalEnd::Stopping);
        }
        let by = Instant::now() + Duration::from_secs(2);
        let running = |t: &Arc<Terminal>| lock(&t.state).exit.is_none();
        while all.iter().any(running) && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// `terminal/open`, after the gate: blocks for the start of two programs (git, the shell).
    fn open(
        &self,
        shared: &Shared,
        conn: &str,
        owner: usize,
        p: &TerminalOpenParams,
    ) -> Result<(Arc<Terminal>, u64, mpsc::Receiver<FromPty>, bool), RpcError> {
        let folder = match p.folder {
            _ if self.settings.no_project => &self.settings.folder,
            Some(TerminalFolder::Home) => &self.settings.home,
            Some(TerminalFolder::Project) => &self.settings.folder,
            None => {
                let names = git_programs(&self.settings.folder);
                if !names.is_empty() {
                    let mut ask = refused(
                        TerminalRefusal::AskFolder,
                        "the project's git settings or hooks start a program",
                    );
                    ask.data = Some(json!({"reason": TerminalRefusal::AskFolder, "names": names}));
                    return Err(ask);
                }
                &self.settings.folder
            }
        };
        {
            let mut all = lock(&self.all);
            if all.stopping {
                return Err(off());
            }
            let open = all.by_id.values().filter(|t| !t.closed()).count();
            if open + all.starting >= MAX_TERMINALS {
                let what = format!("{MAX_TERMINALS} terminals are open");
                return Err(refused(TerminalRefusal::Limit, &what));
            }
            all.starting += 1;
        }
        let size = clamp(p.cols, p.rows);
        let shell = self.settings.shell.as_deref();
        let started = shell
            .ok_or(pty::NO_SHELL)
            .and_then(|shell| pty::start(shell, folder, &self.settings.env(), size));
        let mut all = lock(&self.all);
        all.starting -= 1;
        let (pty, from_pty) = started.map_err(|why| refused(TerminalRefusal::NotStarted, why))?;
        let taken: BTreeSet<u32> = (all.by_id.values())
            .filter(|t| t.owner == owner && !t.closed())
            .map(|t| t.number)
            .collect();
        let number = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
        let mut state = State {
            name: format!("Terminal {number}"),
            size,
            ring: Ring::default(),
            shown: None,
            left: Instant::now(),
            attached: 0,
            ending: None,
            exit: None,
            pty: None,
        };
        let (turn, _) = state.show(shared, conn);
        let terminal = Arc::new(Terminal {
            id: id(),
            owner,
            number,
            shell: visible(&file_name(shell.unwrap_or(Path::new("")))),
            created: (now_ms(), Instant::now()),
            pid: pty.shell,
            input: pty.input.clone(),
            wake: Notify::new(),
            state: Mutex::new(State {
                pty: Some(pty),
                ..state
            }),
        });
        all.by_id.insert(terminal.id.clone(), terminal.clone());
        if all.stopping {
            // The server began to stop while the shell started.
            drop(all);
            terminal.end(TerminalEnd::Stopping);
            return Ok((terminal, turn, from_pty, false));
        }
        let first = all.said.insert(owner);
        Ok((terminal, turn, from_pty, first))
    }
}

/// The git settings and hooks of the project that would start a program at the person's prompt (`[T5]`).
fn git_programs(folder: &Path) -> Vec<String> {
    let names = hae_knowledge::safe_git::programs_named(folder);
    // A repository names its own drivers and filters: hostile text, for a page.
    (names.iter().take(MAX_GIT_NAMES))
        .map(|n| visible(n).chars().take(80).collect())
        .collect()
}

fn clamp(cols: u16, rows: u16) -> (u16, u16) {
    (cols.clamp(2, 500), rows.clamp(2, 300))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn now_ms() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_millis() as u64)
}

/// 22 characters: a name for the wire, not a credential.
fn id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the OS random source failed");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn refused(reason: TerminalRefusal, message: &str) -> RpcError {
    RpcError {
        code: codes::OP_NOT_ALLOWED,
        message: message.to_owned(),
        data: Some(json!({ "reason": reason })),
    }
}

fn off() -> RpcError {
    refused(TerminalRefusal::Off, "terminals are off")
}

/// R1, then D2: who may, and whether this server has terminals. The person's own key is read where
/// a terminal is opened or shown.
fn terminals(shared: &Shared) -> Result<&Arc<Terminals>, RpcError> {
    gate::terminal(&lock(&shared.person).info)
        .map_err(|why| refused(why, "terminals are for a page a person drives"))?;
    shared.server.terminals.as_ref().ok_or_else(off)
}

/// `terminal.enabled`, read again (D14).
pub(crate) fn enabled(slots: &Slots) -> bool {
    slots.host().current().config.terminal.enabled
}

/// What `initialize` says of terminals to this connection.
pub(crate) fn offer(shared: &Shared) -> Option<TerminalInfo> {
    let terminals = terminals(shared).ok()?;
    (shared.server.slots.as_ref())
        .is_some_and(enabled)
        .then(|| terminals.info())
}

/// The three input methods, answered in the connection's read loop so that they are applied in the
/// order they came (§10.3); `None`: not one of them. Nothing here waits.
pub(crate) fn inline(
    shared: &Shared,
    id: &RequestId,
    method: &str,
    params: &Value,
) -> Option<String> {
    let params = || params.clone();
    let answer = match method {
        "terminal/write" => write(shared, params()),
        "terminal/resize" => resize(shared, params()),
        "terminal/ack" => ack(shared, params()),
        _ => return None,
    };
    Some(match answer {
        Ok(()) => response(id.clone(), to_json(&Empty {})),
        Err(e) => error(Some(id.clone()), e.code, &e.message, e.data),
    })
}

/// The terminal `id`, when it shows on this connection: one page types and sizes at a time (D6).
fn shown_here(shared: &Shared, own: &Terminals, id: &str) -> Result<Arc<Terminal>, RpcError> {
    let terminal = own.find(shared.owner(), id)?;
    let here = {
        let state = lock(&terminal.state);
        let conn = shared.connection_id();
        state.exit.is_none() && state.shown.as_ref().is_some_and(|s| s.conn == conn)
    };
    if here {
        Ok(terminal)
    } else {
        Err(refused(
            TerminalRefusal::Gone,
            "this terminal is not showing here",
        ))
    }
}

fn write(shared: &Shared, params: Value) -> Result<(), RpcError> {
    use std::sync::mpsc::TrySendError;
    let own = terminals(shared)?;
    let p: TerminalWriteParams = parse(params)?;
    let terminal = shown_here(shared, own, &p.id)?;
    if p.data.len() > MAX_WRITE_BYTES {
        return Err(refused(TerminalRefusal::TooBig, "too much text at once"));
    }
    terminal.input.try_send(p.data).map_err(|e| match e {
        TrySendError::Full(_) => refused(
            TerminalRefusal::Busy,
            "the terminal has not read what was typed before",
        ),
        TrySendError::Disconnected(_) => refused(TerminalRefusal::Gone, "the terminal ended"),
    })
}

fn resize(shared: &Shared, params: Value) -> Result<(), RpcError> {
    let own = terminals(shared)?;
    let p: TerminalResizeParams = parse(params)?;
    let terminal = shown_here(shared, own, &p.id)?;
    let mut state = lock(&terminal.state);
    state.size = clamp(p.cols, p.rows);
    if let Some(pty) = &state.pty {
        pty.resize(state.size.0, state.size.1);
    }
    Ok(())
}

fn ack(shared: &Shared, params: Value) -> Result<(), RpcError> {
    let own = terminals(shared)?;
    let p: TerminalAckParams = parse(params)?;
    let terminal = own.find(shared.owner(), &p.id)?;
    let conn = shared.connection_id();
    // One that crossed with a `terminal/detached` counts for nobody.
    if let Some(s) = (lock(&terminal.state).shown.as_mut()).filter(|s| s.conn == conn) {
        s.acked = s.acked.saturating_add(p.bytes).min(s.sent);
    }
    terminal.wake.notify_one();
    Ok(())
}

/// The other five methods, each in its own task; the answer is queued here.
pub(crate) async fn call(
    shared: &Arc<Shared>,
    slots: &Slots,
    id: RequestId,
    method: &str,
    params: Value,
) {
    let conn = shared.connection_id();
    let owner = shared.owner();
    let answer = async {
        let terminals = terminals(shared)?;
        match method {
            "terminal/list" => to_value(TerminalListResult {
                terminals: (terminals.of(owner).iter()).map(|t| t.row(&conn)).collect(),
            }),
            "terminal/open" => {
                let p: TerminalOpenParams = parse(params)?;
                if !enabled(slots) {
                    return Err(off());
                }
                let opened = {
                    let (terminals, shared, conn) =
                        (terminals.clone(), shared.clone(), conn.clone());
                    tokio::task::spawn_blocking(move || terminals.open(&shared, &conn, owner, &p))
                        .await
                        .map_err(|_| refused(TerminalRefusal::NotStarted, pty::NO_TERMINAL))??
                };
                let (terminal, turn, from_pty, first) = opened;
                tokio::spawn(terminal.clone().run(from_pty));
                // The desktop app has no port: nobody else opens one there, and its standard error
                // is for what goes wrong.
                if first && shared.server.options.port != 0 {
                    shared.server.notice(
                        "a paired browser opened a terminal, a shell of your account. If that was \
                         not you, stop the server."
                            .into(),
                    );
                }
                let result = TerminalResult {
                    terminal: terminal.row(&conn),
                };
                send(shared, response(id.clone(), to_json(&result))).await;
                terminal.begin(turn);
                Ok(Value::Null)
            }
            "terminal/attach" => {
                let p: TerminalAttachParams = parse(params)?;
                if !enabled(slots) {
                    return Err(off());
                }
                let terminal = terminals.find(owner, &p.id)?;
                attach(shared, &conn, &terminal, id.clone(), &p).await;
                Ok(Value::Null)
            }
            "terminal/rename" => {
                let p: TerminalRenameParams = parse(params)?;
                let terminal = terminals.find(owner, &p.id)?;
                let name: String = visible(p.name.trim()).chars().take(MAX_NAME).collect();
                if name.is_empty() {
                    return Err(invalid("name"));
                }
                lock(&terminal.state).name = name;
                to_value(TerminalResult {
                    terminal: terminal.row(&conn),
                })
            }
            "terminal/close" => {
                let p: TerminalIdParams = parse(params)?;
                // One that is gone is closed.
                if let Ok(terminal) = terminals.find(owner, &p.id) {
                    terminal.close();
                }
                to_value(Empty {})
            }
            _ => Err(RpcError {
                code: codes::METHOD_NOT_FOUND,
                message: "unknown method".into(),
                data: None,
            }),
        }
    }
    .await;
    match answer {
        // Answered already, before the first output.
        Ok(Value::Null) => {}
        Ok(result) => send(shared, response(id, result)).await,
        Err(e) => send(shared, error(Some(id), e.code, &e.message, e.data)).await,
    }
}

async fn attach(
    shared: &Arc<Shared>,
    conn: &str,
    terminal: &Arc<Terminal>,
    id: RequestId,
    p: &TerminalAttachParams,
) {
    let size = clamp(p.cols, p.rows);
    let (turn, before, (replay, cut)) = {
        let mut state = lock(&terminal.state);
        state.size = size;
        // One moment for both: what is not in this replay is sent after it.
        let replay = state.ring.replay();
        let (turn, before) = state.show(shared, conn);
        (turn, before, replay)
    };
    terminal.wake.notify_one();
    if let Some(before) = before {
        let id = terminal.id.clone();
        let line = notification("terminal/detached", to_json(&TerminalIdParams { id }));
        // Its connection may be stuck: this one does not wait for it.
        tokio::spawn(async move { before.out.send(line).await });
    }
    let result = TerminalAttachResult {
        terminal: terminal.row(conn),
        replay: STANDARD.encode(replay),
        cut,
    };
    send(shared, response(id, to_json(&result))).await;
    terminal.begin(turn);
    // A full-screen program draws itself again when its size changes, so it is made to.
    let resize = |narrower: u16| {
        let state = lock(&terminal.state);
        if let Some(pty) = &state.pty {
            pty.resize(state.size.0 - narrower, state.size.1);
        }
    };
    resize(1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    resize(0);
}

impl Terminal {
    /// The person closes it: gone at once for every page, its programs a moment later.
    fn close(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            if state.exit.is_some() {
                // It ended before: only the row is left.
                state.ending = Some(TerminalEnd::Closed);
                return;
            }
        }
        self.end(TerminalEnd::Closed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_config::child::Reason;

    #[test]
    fn a_terminal_needs_both_rules_or_no_isolation_at_all() {
        let kept = |mode: Option<Mode>, port| kept_from_the_agent(mode.as_ref(), port);
        for port in [Some(47000), None] {
            assert!(kept(Some(Mode::Off(Reason::Disabled)), port));
            assert!(!kept(None, port), "not decided yet");
            assert!(!kept(Some(Mode::ProcessOnly(Reason::Disabled)), port));
        }
        // True for a port of rule N, and only for those.
        for (port, closed) in [
            (47000, false),
            (SERVE_PORTS.start() - 1, false),
            (*SERVE_PORTS.start(), true),
            (*SERVE_PORTS.end(), true),
            (SERVE_PORTS.end() + 1, false),
        ] {
            assert_eq!(kept(Some(Mode::Full), Some(port)), closed, "{port}");
        }
        assert!(kept(Some(Mode::Full), None), "the desktop app has no port");
    }
}
