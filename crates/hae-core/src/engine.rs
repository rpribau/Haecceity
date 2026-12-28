//! Engine task wiring.

use std::path::PathBuf;
use std::sync::Arc;

use hae_config::LoadedConfig;
use hae_protocol::{AgentEvent, Op, PermissionMode};
use hae_provider::Provider;
use hae_tools::ToolRegistry;
use tokio::sync::mpsc;

use crate::{Ledger, SessionStore};

/// Everything the engine needs; built by the `hae` binary.
pub struct EngineDeps {
    pub config: LoadedConfig,
    pub provider: Arc<dyn Provider>,
    /// Built-in tools; MCP tools are added per step from the engine's own `McpManager`.
    pub tools: ToolRegistry,
    /// Start MCP servers from `config.mcp` (false for tests / `--no-mcp`).
    pub start_mcp: bool,
    pub store: SessionStore,
    /// Resume this session id instead of creating a new one.
    pub resume: Option<String>,
    pub cwd: PathBuf,
    /// Tool-output spill directory; each session writes in `<spill_dir>/<session id>/`.
    pub spill_dir: PathBuf,
    /// Failure ledger to append one line per turn to; `None` = off.
    pub ledger: Option<Ledger>,
    /// A person can answer `ask_user`: the TUI sets it, `hae run` does not. Offers the tool in
    /// every mode (in plan mode it is offered anyway) and its system-prompt line.
    pub questions: bool,
    /// The state directory whose `trust/` holds remembered trust approvals (`hae_config::
    /// state_dir()` in the binary), read once at start; `None`: nothing is remembered.
    pub trust_state_dir: Option<PathBuf>,
    /// The front end's own built-in commands (`hae_tui::builtin_commands`), listed by
    /// `/help` with core's and kept from project command files like them.
    pub commands: Vec<hae_protocol::commands::CommandDef>,
    /// The front end shows the trust screen (the TUI): only then is `Op::TrustDecide` taken.
    /// `hae run` and any other client leave it false and every decision is refused with an
    /// `Error` (design §8, T42-007): items stay pending unless remembered or allowed by a rule.
    pub trust_screen: bool,
    /// A person at a surface the front end's gate vouches for (`CommandCtx::config_write`: the
    /// writing commands and a past chat's long form, `[A19]`). Not the same as `trust_screen`: a
    /// `serve --stdio` client may answer asks and still is not one (T64-001).
    pub config_write: bool,
    /// 0.3.2 (`[A8]` of ATTACH-STEER-IMAGES.md): the front end draws the ask of the `snippet` tool
    /// whole; until it says so the tool is not offered.
    pub snippet_ask: bool,
    /// 0.3.2: what the person uploaded to this chat and has not sent; the host fills it.
    pub uploads: crate::attach::Uploads,
    /// The knowledge store to use instead of the project's own (KNOWLEDGE-CORE.md §13 KC4): tests
    /// hand in a `MemStore`; `None` (every front end) lets the engine open the project's store.
    pub knowledge: Option<Arc<dyn hae_knowledge::Store>>,
    /// The team store to use (docs/design/KNOWLEDGE-CORE-2.md §13.2 TK0): tests hand in a double;
    /// `None` (every literal today) lets the engine open the configured team, if any (TK4/TK6).
    pub team: Option<Arc<dyn crate::team::TeamStore>>,
    /// How the front end loaded the config (`hae serve`: `Host::with_reload`), so `/config`
    /// can read the files again; `None`: it shows this engine's copy only.
    pub config_reload: Option<hae_config::LoadOptions>,
    /// The process's web engine (WEB-ENGINE.md §2.3; built once by the host, `crate::web::build`):
    /// `web_search` and `webfetch` are offered while it says the session has the web on. `None`:
    /// neither tool exists (tests that do not use the web, embedders without one).
    pub web: Option<Arc<crate::web::WebStack>>,
}

/// Front-end side of a running engine.
pub struct EngineHandle {
    pub ops: mpsc::Sender<Op>,
    pub events: mpsc::Receiver<AgentEvent>,
    /// Completes after `Op::Shutdown` (or when `ops` is dropped).
    pub task: tokio::task::JoinHandle<()>,
}

/// Spawn the engine task (inside a tokio runtime). It emits `SessionStarted` first, then
/// processes ops one turn at a time; `Interrupt`, `PermissionReply` and `Shutdown` are
/// handled while a turn runs.
/// The engine starts in permission mode `auto` (today's behaviour, `hae run`'s default).
pub fn spawn(deps: EngineDeps) -> EngineHandle {
    spawn_with_mode(deps, PermissionMode::Auto, false)
}

/// [`spawn`] in the start permission `mode` (v0.2.1 §B4); the front end changes it with
/// `Op::SetMode`. `yolo` (`hae --yolo`) lets yolo be entered: without it `mode: Yolo` starts in
/// manual with a warning and `Op::SetMode { mode: Yolo }` is refused.
pub fn spawn_with_mode(deps: EngineDeps, mode: PermissionMode, yolo: bool) -> EngineHandle {
    crate::run::install_door();
    let (ops, ops_rx) = mpsc::channel(64);
    let (events_tx, events) = mpsc::channel(1024);
    let task = tokio::spawn(crate::run::run(deps, mode, yolo, ops_rx, events_tx));
    EngineHandle { ops, events, task }
}
