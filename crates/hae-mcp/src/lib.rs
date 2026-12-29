//! MCP client side.
//!
//! [`McpManager`] owns one connection task per configured server (stdio child process or
//! streamable HTTP, via `rmcp`), reports [`McpStatus`] changes, and exposes each server tool
//! as a [`hae_tools::Tool`] named `<server>_<tool>`. A slow or broken server never blocks
//! startup or the agent loop: connection happens in background tasks and failures become a
//! `Failed` status. Tool-level errors and protocol errors are both returned to the model as
//! tool output (`ToolError::Failed`).

pub mod auth;
pub mod catalog;
pub mod probe;
pub mod prompts;
pub mod resources;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::future::BoxFuture;
use hae_config::McpServerConfig;
use hae_protocol::text::for_model;
use hae_protocol::{McpFailure, McpStatus, Picture, ToolDefinition, visible};
use hae_tools::builtin::{NotRead, is_picture, sniff_image};
use hae_tools::{PermissionAsk, Tool, ToolContext, ToolError, ToolOutput};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientCapabilities, ClientConfig,
    ContentBlock, ErrorData, Implementation, ResourceContents, RootsCapabilities,
};
#[allow(deprecated)]
use rmcp::model::{ListRootsResult, Root};
use rmcp::service::{
    ClientInitializeError, NotificationContext, Peer, RequestContext, RunningService,
};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{ClientHandler, RoleClient, ServiceExt};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Status update for one server: `(server name, new status)`.
pub type StatusUpdate = (String, McpStatus);

/// Asked right before every start of a server's process or connection: the first one, `restart`,
/// `set_enabled`, the lazy restart after a crash and a remote reconnect alike (T42-001). `None`
/// starts it; `Some(status)` does not, and reports `status` instead. Core answers for project
/// servers by re-checking the trust item built from the live definition and files.
pub type Approve = Arc<dyn Fn(&str) -> BoxFuture<'static, Option<McpStatus>> + Send + Sync>;

/// Errors from manager operations that are not tool calls.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum McpError {
    #[error("unknown MCP server {0}")]
    UnknownServer(String),
    #[error("MCP server {server}: {message}")]
    Server { server: String, message: String },
}

const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// Running MCP connections.
pub struct McpManager {
    inner: Arc<Inner>,
}

struct Inner {
    configs: BTreeMap<String, McpServerConfig>,
    /// Removed from every local server's inherited environment (the API key's variables); a
    /// server's own `environment` entries are set after, so a variable it names explicitly stays.
    hidden_env: Vec<String>,
    /// SB4a: local servers the person runs outside the isolation (`isolation.outside`,
    /// `mcp:<name>`).
    outside: Vec<String>,
    roots: Vec<PathBuf>,
    status_tx: mpsc::UnboundedSender<StatusUpdate>,
    /// Checked before every launch ([`Approve`]); `None`: always started.
    approve: Option<Approve>,
    runtime: Handle,
    servers: Mutex<BTreeMap<String, ServerState>>,
    /// `set_enabled` choices, over the config's `enabled` (MC3).
    enabled: Mutex<BTreeMap<String, bool>>,
    /// Where this manager's servers' OAuth tokens are and whose they are (MC6).
    auth: auth::Auth,
    /// Servers whose offers a front end was told and not told gone ([`McpManager::announce`]).
    announced: Mutex<BTreeSet<String>>,
}

struct ServerState {
    /// Bumped on every (re)start so a superseded task cannot overwrite newer state.
    generation: u64,
    status: McpStatus,
    tools: Vec<Arc<dyn Tool>>,
    /// Annotations of `tools`, by model-visible name.
    hints: BTreeMap<String, ToolHints>,
    instructions: Option<String>,
    prompts: prompts::Listed,
    /// MP2: `None` when it has none to give or they are off.
    resources: Option<Arc<resources::Server>>,
    /// The tools of its own that stand in the place of Haecceity's two (`[B20]`).
    own_resource_tools: Vec<&'static str>,
    cancel: CancellationToken,
    task: Option<JoinHandle<()>>,
    /// Crashes after a connection, in the current streak (reset by `restart`, `set_enabled`
    /// and by a connection that lasted [`STABLE`]).
    crashes: u32,
    connected_at: Option<Instant>,
    /// A crashed local server restarts lazily: at the first `tools()` call (the engine's next
    /// step), not before this instant (the backoff).
    restart_at: Option<Instant>,
}

impl McpManager {
    /// Spawn a connection task for every *enabled* server in `servers` and return at once.
    /// Must be called inside a tokio runtime. Each server reports `Connecting`, then
    /// `Connected { tool_count }` or `Failed`; disabled servers report `Disabled`.
    /// `roots` is answered to `roots/list` (the project directory). Child processes are killed
    /// on [`McpManager::shutdown`] or drop.
    pub fn start(
        servers: BTreeMap<String, McpServerConfig>,
        roots: Vec<PathBuf>,
        status_tx: mpsc::UnboundedSender<StatusUpdate>,
    ) -> Self {
        Self::start_hiding(servers, Vec::new(), roots, status_tx)
    }

    /// [`McpManager::start`], with `hidden_env` removed from every local server's inherited
    /// environment unless its `environment` names the variable (T27-011).
    pub fn start_hiding(
        servers: BTreeMap<String, McpServerConfig>,
        hidden_env: Vec<String>,
        roots: Vec<PathBuf>,
        status_tx: mpsc::UnboundedSender<StatusUpdate>,
    ) -> Self {
        Self::start_approved(servers, hidden_env, roots, status_tx, None)
    }

    /// [`McpManager::start_hiding`], with `approve` asked right before every launch of each
    /// server, restarts and reconnects included (T42-001).
    pub fn start_approved(
        servers: BTreeMap<String, McpServerConfig>,
        hidden_env: Vec<String>,
        roots: Vec<PathBuf>,
        status_tx: mpsc::UnboundedSender<StatusUpdate>,
        approve: Option<Approve>,
    ) -> Self {
        Self::start_with_auth(
            servers,
            hidden_env,
            roots,
            status_tx,
            approve,
            auth::Auth::default(),
        )
    }

    /// [`McpManager::start_approved`], with OAuth tokens read from (and sign-ins written to)
    /// `auth` (MC6). Every server of one manager has the same owner: core starts your own
    /// servers in one manager and each project server in its own.
    pub fn start_with_auth(
        servers: BTreeMap<String, McpServerConfig>,
        hidden_env: Vec<String>,
        roots: Vec<PathBuf>,
        status_tx: mpsc::UnboundedSender<StatusUpdate>,
        approve: Option<Approve>,
        auth: auth::Auth,
    ) -> Self {
        Self::start_outside(
            servers,
            hidden_env,
            Vec::new(),
            roots,
            status_tx,
            approve,
            auth,
        )
    }

    /// [`McpManager::start_with_auth`], with the local servers named in `outside` started with
    /// no isolation policy (SB4a: the caller decided they are the person's own and listed).
    pub fn start_outside(
        servers: BTreeMap<String, McpServerConfig>,
        hidden_env: Vec<String>,
        outside: Vec<String>,
        roots: Vec<PathBuf>,
        status_tx: mpsc::UnboundedSender<StatusUpdate>,
        approve: Option<Approve>,
        auth: auth::Auth,
    ) -> Self {
        let inner = Arc::new(Inner {
            configs: servers,
            hidden_env,
            outside,
            roots,
            status_tx,
            approve,
            runtime: Handle::current(),
            servers: Mutex::new(BTreeMap::new()),
            enabled: Mutex::default(),
            auth,
            announced: Mutex::default(),
        });
        for name in inner.configs.keys() {
            inner.launch(name, 0);
        }
        Self { inner }
    }

    /// Current status of every configured server.
    pub fn statuses(&self) -> BTreeMap<String, McpStatus> {
        let servers = self.inner.servers.lock().unwrap();
        servers
            .iter()
            .map(|(name, s)| (name.clone(), s.status.clone()))
            .collect()
    }

    /// Tools of all connected servers (refreshed on `tools/list_changed`). Core calls this at
    /// the start of every step. Output is plain text joined from `text` content items.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.inner.lazy_restarts();
        let servers = self.inner.servers.lock().unwrap();
        servers
            .values()
            .filter(|s| matches!(s.status, McpStatus::Connected { .. }))
            .flat_map(|s| s.tools.iter().cloned())
            .collect()
    }

    /// Server-provided `instructions`, as `(server, text)`, for the system prompt.
    pub fn instructions(&self) -> Vec<(String, String)> {
        let servers = self.inner.servers.lock().unwrap();
        servers
            .iter()
            .filter(|(_, s)| matches!(s.status, McpStatus::Connected { .. }))
            .filter_map(|(name, s)| Some((name.clone(), s.instructions.clone()?)))
            .collect()
    }

    /// Annotations of a connected server's tool, by model-visible name (`<server>_<tool>`).
    /// Server-supplied hints: VD1 reads `read_only_hint` for `outside_effect`.
    pub fn tool_hints(&self, tool: &str) -> Option<ToolHints> {
        let servers = self.inner.servers.lock().unwrap();
        servers.values().find_map(|s| s.hints.get(tool).copied())
    }

    /// `(server, reason)` of every `required: true` server that is failed or needs sign-in.
    /// The engine ends a turn with the reason (it ignores project-defined servers).
    pub fn required_failures(&self) -> Vec<(String, String)> {
        let servers = self.inner.servers.lock().unwrap();
        servers
            .iter()
            .filter(|(name, _)| self.inner.configs[*name].options().required)
            .filter_map(|(name, s)| match &s.status {
                McpStatus::Failed { error, .. } | McpStatus::NeedsAuth { error } => {
                    Some((name.clone(), error.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// Reconnect one server (after a failure or config change).
    pub fn restart(&self, server: &str) -> Result<(), McpError> {
        if !self.inner.configs.contains_key(server) {
            return Err(McpError::UnknownServer(server.to_string()));
        }
        self.inner.launch(server, 0);
        Ok(())
    }

    /// Turn `server` on (start it now) or off (stop it, status `Disabled`) for this manager's
    /// life, whatever its config says. The caller persists the choice (core's state file).
    pub fn set_enabled(&self, server: &str, enabled: bool) -> Result<(), McpError> {
        if !self.inner.configs.contains_key(server) {
            return Err(McpError::UnknownServer(server.to_string()));
        }
        self.inner
            .enabled
            .lock()
            .unwrap()
            .insert(server.to_string(), enabled);
        self.inner.launch(server, 0);
        Ok(())
    }

    /// Sign in to remote server `server` (MC6) in the background: discovery, registration, the
    /// browser (through the manager's opener), the code, the token; on success the server
    /// reconnects with it. Meanwhile its status is `NeedsAuth` with the address to open; a
    /// failure leaves it `NeedsAuth` with the reason. Refused for a local server, a server with
    /// a configured `Authorization` header, and a manager without a token folder.
    pub fn authenticate(&self, server: &str) -> Result<(), McpError> {
        let config = self
            .inner
            .configs
            .get(server)
            .ok_or_else(|| McpError::UnknownServer(server.to_string()))?;
        let refuse = |message: &str| McpError::Server {
            server: server.to_owned(),
            message: message.to_owned(),
        };
        let McpServerConfig::Remote { url, headers, .. } = config else {
            return Err(refuse("a local server has no sign-in"));
        };
        if headers
            .keys()
            .any(|k| k.eq_ignore_ascii_case("authorization"))
        {
            return Err(refuse(
                "it has an Authorization header in its config; sign-in is not used for it",
            ));
        }
        if self.inner.auth.dir.is_none() {
            return Err(refuse("no data directory to keep a sign-in in"));
        }
        let inner = self.inner.clone();
        let name = server.to_owned();
        let shown = clean(server);
        let opener = inner.auth.opener.clone();
        let tell = {
            let inner = inner.clone();
            let name = name.clone();
            move |error: String| inner.set_status(&name, McpStatus::NeedsAuth { error })
        };
        let login = auth::Login {
            server: name.clone(),
            url: url.clone(),
            oauth: config.options().oauth.clone(),
            auth: inner.auth.clone(),
            may_keep: Box::new(|| true),
            open: Box::new({
                let tell = tell.clone();
                let shown = shown.clone();
                let server = url.clone();
                move |opening: &auth::Opening<'_>| {
                    let url = opening.url;
                    let to = auth::receiver(opening, &server).map_or_else(String::new, |host| {
                        format!(
                            " (what you sign in with is then sent to {})",
                            visible(&host)
                        )
                    });
                    let opened = match &opener {
                        Some(open) => open(url),
                        None => auth::open_browser(url),
                    };
                    let how = if opened {
                        "finish signing in in your browser; if it did not open, open"
                    } else {
                        "open this address in a browser to sign in:"
                    };
                    // Whole (a cut address is useless), escaped: it holds no secret, only `state`.
                    tell(format!("{shown}: {how} {}{to}", visible(url)));
                }
            }),
            paste: None,
            timeout: auth::LOGIN_TIMEOUT,
        };
        tell(format!("{shown}: signing in…"));
        self.inner.runtime.spawn(async move {
            match auth::login(login).await {
                Ok(_) => inner.launch(&name, 0),
                Err(e) => tell(format!("{shown}: sign-in failed: {e}")),
            }
        });
        Ok(())
    }

    /// Model-visible names of `server`'s tools while it is connected.
    pub fn tool_names(&self, server: &str) -> Vec<String> {
        let servers = self.inner.servers.lock().unwrap();
        servers
            .get(server)
            .filter(|s| matches!(s.status, McpStatus::Connected { .. }))
            .map(|s| s.tools.iter().map(|t| t.name().to_owned()).collect())
            .unwrap_or_default()
    }

    /// Whether this manager runs `server` (a configured name, in any status).
    pub fn has(&self, server: &str) -> bool {
        self.inner.configs.contains_key(server)
    }

    /// Cancel every session and kill child processes, their own children included; waits at most
    /// a few seconds.
    pub async fn shutdown(self) {
        let tasks: Vec<_> = {
            let mut servers = self.inner.servers.lock().unwrap();
            servers
                .values_mut()
                .filter_map(|s| {
                    s.cancel.cancel();
                    s.task.take()
                })
                .collect()
        };
        // The session's close, then the tree's stop (at most 2.5 s).
        let _ = tokio::time::timeout(
            CLOSE_TIMEOUT + Duration::from_secs(3),
            futures::future::join_all(tasks),
        )
        .await;
    }
}

impl Drop for McpManager {
    fn drop(&mut self) {
        // Tasks close their sessions (killing children) in the background.
        for s in self.inner.servers.lock().unwrap().values() {
            s.cancel.cancel();
        }
    }
}

/// Model-visible tool name: `sanitize(server) + "_" + sanitize(tool)` where `sanitize`
/// replaces every char outside `[a-zA-Z0-9_-]` with `_`.
pub fn tool_name(server: &str, tool: &str) -> String {
    let sanitize = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("{}_{}", sanitize(server), sanitize(tool))
}

impl Inner {
    /// (Re)start `name`: cancel the previous task, report the initial status and spawn a
    /// connection task when the server is enabled.
    fn launch(self: &Arc<Self>, name: &str, crashes: u32) {
        let enabled = self.enabled.lock().unwrap().get(name).copied();
        let enabled = enabled.unwrap_or_else(|| self.configs[name].enabled());
        let mut servers = self.servers.lock().unwrap();
        let generation = servers.get(name).map_or(0, |s| {
            s.cancel.cancel();
            s.generation + 1
        });
        let cancel = CancellationToken::new();
        let status = if enabled {
            McpStatus::Connecting
        } else {
            McpStatus::Disabled
        };
        let task = enabled.then(|| {
            self.runtime.spawn(run(
                self.clone(),
                name.to_string(),
                generation,
                cancel.clone(),
            ))
        });
        servers.insert(
            name.to_string(),
            ServerState {
                generation,
                status: status.clone(),
                tools: Vec::new(),
                hints: BTreeMap::new(),
                instructions: None,
                prompts: Default::default(),
                resources: None,
                own_resource_tools: Vec::new(),
                cancel,
                task,
                crashes,
                connected_at: None,
                restart_at: None,
            },
        );
        let _ = self.status_tx.send((name.to_string(), status));
    }

    /// Set `name`'s status whatever its generation (a sign-in in progress), unless it connected.
    fn set_status(&self, name: &str, status: McpStatus) {
        let mut servers = self.servers.lock().unwrap();
        if let Some(state) = servers.get_mut(name)
            && !matches!(state.status, McpStatus::Connected { .. })
        {
            state.status = status.clone();
            let _ = self.status_tx.send((name.to_string(), status));
        }
    }

    /// Apply `f` to the server state if `generation` is still current; report a new status.
    fn update(&self, name: &str, generation: u64, f: impl FnOnce(&mut ServerState) -> McpStatus) {
        let mut servers = self.servers.lock().unwrap();
        let Some(state) = servers.get_mut(name) else {
            return;
        };
        if state.generation != generation || state.cancel.is_cancelled() {
            return;
        }
        let status = f(state);
        state.status = status.clone();
        let _ = self.status_tx.send((name.to_string(), status));
    }

    /// After `name` crashed (or a reconnect attempt failed), schedule the next attempt: a remote
    /// server reconnects by itself after the backoff, at most [`REMOTE_RETRIES`] times in a row;
    /// a local one restarts lazily, once ([`LOCAL_RETRIES`]). `crashed` is false for a failed
    /// connect, which only continues a streak a crash began.
    fn after_crash(self: &Arc<Self>, name: &str, generation: u64, crashed: bool) {
        let remote = matches!(self.configs[name], McpServerConfig::Remote { .. });
        let mut servers = self.servers.lock().unwrap();
        let Some(state) = servers.get_mut(name) else {
            return;
        };
        if state.generation != generation || state.cancel.is_cancelled() {
            return;
        }
        if !crashed && state.crashes == 0 {
            return;
        }
        if state.connected_at.is_some_and(|t| t.elapsed() >= STABLE) {
            state.crashes = 0;
        }
        state.crashes += 1;
        let limit = if remote {
            REMOTE_RETRIES
        } else {
            LOCAL_RETRIES
        };
        if state.crashes > limit {
            return;
        }
        let at = Instant::now() + backoff(state.crashes);
        if remote {
            drop(servers);
            self.runtime
                .spawn(self.clone().relaunch(name.to_string(), generation, at));
        } else {
            state.restart_at = Some(at);
        }
    }

    /// Start the crashed local servers whose restart waits for the next use.
    fn lazy_restarts(self: &Arc<Self>) {
        let due: Vec<_> = {
            let mut servers = self.servers.lock().unwrap();
            servers
                .iter_mut()
                .filter_map(|(name, s)| Some((name.clone(), s.generation, s.restart_at.take()?)))
                .collect()
        };
        for (name, generation, at) in due {
            self.runtime
                .spawn(self.clone().relaunch(name, generation, at));
        }
    }

    /// Relaunch `name` at `at`, keeping its crash count, unless something restarted it since.
    async fn relaunch(self: Arc<Self>, name: String, generation: u64, at: Instant) {
        tokio::time::sleep_until(at.into()).await;
        let crashes = {
            let servers = self.servers.lock().unwrap();
            match servers.get(&name) {
                Some(s) if s.generation == generation && !s.cancel.is_cancelled() => s.crashes,
                _ => return,
            }
        };
        tracing::info!(server = %name, attempt = crashes, "reconnecting MCP server");
        self.launch(&name, crashes);
    }

    /// Report `failure`, with the last lines of the server's stderr (never logged: they are
    /// the server's text and may hold secrets it printed).
    fn fail(&self, name: &str, generation: u64, mut failure: Failure, stderr: &Stderr) {
        // T109-001: a program that refuses its key may print it, bare: its own secrets go by
        // value, what only looks like one went in `clean`.
        let secrets = self.configs.get(name).map(secrets_of).unwrap_or_default();
        // T92-009: and a sign-in's token, which is in no definition.
        let hide = |text: &str| {
            let own = (secrets.iter()).fold(text.to_owned(), |t, s| t.replace(s.as_str(), "***"));
            hae_protocol::text::hide_held(&own, &[])
        };
        failure.message = hide(&failure.message);
        tracing::warn!(server = name, error = %failure.message, "MCP server failed");
        let stderr: Vec<String> = stderr.lock().unwrap().iter().map(|l| hide(l)).collect();
        self.update(name, generation, |s| {
            s.tools.clear();
            s.hints.clear();
            if failure.needs_auth {
                McpStatus::NeedsAuth {
                    error: failure.message,
                }
            } else {
                McpStatus::Failed {
                    error: failure.message,
                    cause: failure.cause,
                    stderr,
                }
            }
        });
    }
}

/// Reconnects of a dropped remote server in a row (RS4 §5.7), and lazy restarts of a crashed
/// local one (Claude Code's `-p` rule).
const REMOTE_RETRIES: u32 = 5;
const LOCAL_RETRIES: u32 = 1;
/// A connection that lasted this long ends a crash streak.
const STABLE: Duration = Duration::from_secs(60);

/// Wait before reconnect attempt `n` (1-based): 1 s, doubling, at most 30 s.
fn backoff(n: u32) -> Duration {
    Duration::from_secs(1u64 << (n.saturating_sub(1)).min(5)).min(Duration::from_secs(30))
}

/// Default startup timeout: connect plus the first `tools/list` (RS4 §5.7).
const DEFAULT_STARTUP_TIMEOUT_MS: u64 = 15_000;
/// Default timeout of one tool call and of a later `tools/list`.
const DEFAULT_TOOL_TIMEOUT_MS: u64 = 120_000;
/// stderr kept per server: the last lines, each cut to a byte and a char limit.
const STDERR_LINES: usize = 20;
const STDERR_LINE_BYTES: usize = 1024;
/// Longest server-supplied text in a status line or stderr line, after escaping.
const TEXT_CHARS: usize = 300;
/// How long a failure report waits for the rest of a dead server's stderr.
const STDERR_DRAIN: Duration = Duration::from_millis(300);

/// `(startup, tool)` timeouts: the new keys, else the deprecated `timeout_ms`, else defaults.
pub fn timeouts(config: &McpServerConfig) -> (Duration, Duration) {
    let options = config.options();
    let old = config.timeout_ms();
    let ms = |key: Option<u64>, default| Duration::from_millis(key.or(old).unwrap_or(default));
    (
        ms(options.startup_timeout_ms, DEFAULT_STARTUP_TIMEOUT_MS),
        ms(options.tool_timeout_ms, DEFAULT_TOOL_TIMEOUT_MS),
    )
}

/// Annotations a server gave one tool (MCP `ToolAnnotations`). Hints from the server, which may
/// lie: never a reason to skip a permission ask on their own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolHints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_hint: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destructive_hint: Option<bool>,
}

/// Why a server is not connected, already escaped for display.
struct Failure {
    cause: McpFailure,
    message: String,
    /// 401/403 with no `Authorization` header configured: `NeedsAuth`.
    needs_auth: bool,
}

impl Failure {
    fn new(cause: McpFailure, message: String) -> Self {
        Self {
            cause,
            message,
            needs_auth: false,
        }
    }
}

/// Longest tool description a server may send the model (T42-010), and longest string inside its
/// input schema; the whole schema, serialised, past [`MAX_SCHEMA_BYTES`] is replaced.
pub const MAX_DESCRIPTION_CHARS: usize = 4_096;
pub const MAX_SCHEMA_TEXT_CHARS: usize = 1_024;
pub const MAX_SCHEMA_BYTES: usize = 32 * 1024;
/// Longest model-visible tool name (`server_tool`), the providers' common limit.
pub const MAX_TOOL_NAME_CHARS: usize = 64;

/// Every string in a tool's input schema through [`for_model`] (keys too); a schema still
/// larger than [`MAX_SCHEMA_BYTES`] becomes an empty object schema saying so.
fn schema_for_model(server: &str, tool: &str, schema: serde_json::Value) -> serde_json::Value {
    fn walk(v: serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match v {
            Value::String(s) => Value::String(for_model(&s, MAX_SCHEMA_TEXT_CHARS)),
            Value::Array(a) => Value::Array(a.into_iter().map(walk).collect()),
            Value::Object(o) => Value::Object(
                o.into_iter()
                    .map(|(k, v)| (for_model(&k, MAX_SCHEMA_TEXT_CHARS), walk(v)))
                    .collect(),
            ),
            other => other,
        }
    }
    let schema = walk(schema);
    let size = schema.to_string().len();
    if size <= MAX_SCHEMA_BYTES {
        return schema;
    }
    tracing::warn!(
        server,
        tool,
        size,
        "MCP tool input schema too large; replaced"
    );
    serde_json::json!({
        "type": "object",
        "description": format!("[schema of {size} bytes cut by hae]"),
    })
}

/// The last lines of a local server's stderr, escaped and capped.
type Stderr = Arc<Mutex<VecDeque<String>>>;

/// The secrets written in a server's definition, longest first, as the settings page counts them;
/// of `Bearer <token>` the token too. A value under 6 characters could be any word.
fn secrets_of(config: &McpServerConfig) -> Vec<String> {
    let entry = hae_config::mcp_write::server_entry(config);
    let mut out: Vec<String> = (hae_config::mcp_write::literal_secret_values(&entry).into_iter())
        .flat_map(|(_, v)| {
            let token = v.rsplit(' ').next().unwrap_or_default().to_owned();
            [v, token]
        })
        .filter(|v| v.trim().len() >= 6)
        .collect();
    out.sort_by_key(|v| std::cmp::Reverse(v.len()));
    out
}

/// `text` without the `secrets` of the server's own definition.
fn hide(text: &str, secrets: &[String]) -> String {
    (secrets.iter()).fold(text.to_owned(), |t, s| t.replace(s.as_str(), "***"))
}

/// `text` with what looks like a credential hidden (T109-001), escaped with [`visible`] (one
/// line, nothing hidden) and cut to [`TEXT_CHARS`].
fn clean(text: &str) -> String {
    let shown = visible(&hae_protocol::text::hide_credentials(text.trim()));
    if shown.chars().count() <= TEXT_CHARS {
        return shown;
    }
    let mut cut: String = shown.chars().take(TEXT_CHARS).collect();
    cut.push('…');
    cut
}

/// Read a child's stderr to its end (so the child never blocks on a full pipe), keeping the
/// last [`STDERR_LINES`] non-blank lines in `ring`. A line longer than [`STDERR_LINE_BYTES`] is
/// cut; nothing is kept unescaped.
async fn capture_stderr(mut pipe: impl tokio::io::AsyncRead + Unpin, ring: Stderr) {
    use tokio::io::AsyncReadExt;
    let push = |line: &[u8], cut: bool| {
        let text = String::from_utf8_lossy(line);
        if text.trim().is_empty() {
            return;
        }
        let mut shown = clean(&text);
        if cut && !shown.ends_with('…') {
            shown.push('…');
        }
        let mut ring = ring.lock().unwrap();
        ring.push_back(shown);
        while ring.len() > STDERR_LINES {
            ring.pop_front();
        }
    };
    let mut buf = [0u8; 4096];
    let (mut line, mut cut) = (Vec::new(), false);
    while let Ok(n @ 1..) = pipe.read(&mut buf).await {
        for &byte in &buf[..n] {
            if byte == b'\n' {
                push(&line, cut);
                line.clear();
                cut = false;
            } else if line.len() < STDERR_LINE_BYTES {
                line.push(byte);
            } else {
                cut = true;
            }
        }
    }
    push(&line, cut);
}

/// Connection task for one server: connect, list tools, then re-list on `list_changed`
/// until cancelled.
async fn run(inner: Arc<Inner>, name: String, generation: u64, cancel: CancellationToken) {
    let config = &inner.configs[&name];
    let (startup, tool_timeout) = timeouts(config);
    let (changed_tx, mut changed_rx) = mpsc::unbounded_channel();
    let (prompts_tx, prompts_rx) = mpsc::unbounded_channel();
    let mut prompts_rx = Some(prompts_rx);
    let (resources_tx, resources_rx) = mpsc::unbounded_channel();
    let mut resources_rx = Some(resources_rx);
    let handler = Handler {
        roots: inner.roots.clone(),
        tools_changed: changed_tx,
        prompts_changed: prompts_tx,
        resources_changed: resources_tx,
    };
    let stderr = Stderr::default();
    let mut local = Local::default();
    let shown = clean(&name);

    // Every launch asks first, right before the process or connection starts (T42-001).
    if let Some(approve) = &inner.approve {
        let refused = tokio::select! {
            _ = cancel.cancelled() => return,
            r = approve(&name) => r,
        };
        if let Some(status) = refused {
            inner.update(&name, generation, |s| {
                s.tools.clear();
                s.hints.clear();
                s.restart_at = None;
                status
            });
            return;
        }
    }

    // The shared HTTP client is built before the timer: the system certificate load can take
    // seconds on a cold start, and that is not connect time (T34-001). `connect` reports its error.
    if matches!(config, McpServerConfig::Remote { .. }) {
        let _ = http_client();
    }
    tracing::debug!(server = %name, "connecting MCP server");
    let started = Instant::now();
    // The startup timeout covers the connect and the first `tools/list`.
    let deadline = tokio::time::Instant::now() + startup;
    let connected = tokio::select! {
        _ = cancel.cancelled() => return,
        r = tokio::time::timeout_at(deadline, connect(&name, &shown, config, &inner, handler, &stderr, &mut local)) => r,
    };
    let timed_out = |what: &str| {
        Failure::new(
            McpFailure::Timeout,
            format!(
                "{shown}: timed out: no answer within {} s while {what} (startup_timeout_ms). Raise it or check the server.",
                secs(startup)
            ),
        )
    };
    let failure = match connected {
        Ok(Ok(client)) => Ok(client),
        Ok(Err(failure)) => Err(failure),
        Err(_) => Err(timed_out("connecting")),
    };
    let client = match failure {
        Ok(client) => client,
        Err(failure) => {
            drain(local.stderr_task.take()).await;
            inner.fail(&name, generation, failure, &stderr);
            return inner.after_crash(&name, generation, false);
        }
    };
    let instructions = client
        .peer_info()
        .and_then(|info| info.instructions.clone())
        .filter(|text| !text.trim().is_empty());

    let peer = client.peer().clone();
    let resources = (config.options().resources)
        .then(|| resources::Server::of(&peer, secrets_of(config)))
        .flatten();
    // Resolves when the service loop ends, i.e. the server process or transport went away.
    let session = client.cancellation_token();
    let mut ended = tokio::spawn(client.waiting());
    let mut first = true;

    loop {
        let limit = if first {
            tokio::time::timeout_at(
                deadline,
                list_tools(&name, &peer, config, resources.as_ref()),
            )
        } else {
            tokio::time::timeout(
                tool_timeout,
                list_tools(&name, &peer, config, resources.as_ref()),
            )
        };
        let listed = tokio::select! {
            _ = cancel.cancelled() => break,
            r = limit => r,
        };
        match listed {
            Ok(Ok((tools, hints, own))) => {
                tracing::info!(server = %name, tools = tools.len(), "MCP server connected");
                inner.update(&name, generation, |s| {
                    s.tools = tools;
                    s.hints = hints;
                    s.instructions = instructions.clone();
                    s.resources = resources.clone();
                    s.own_resource_tools = own;
                    s.connected_at.get_or_insert_with(Instant::now);
                    McpStatus::Connected {
                        tool_count: s.tools.len(),
                    }
                });
                if let Some(changed) = prompts_rx.take() {
                    let (inner, name, cancel) = (inner.clone(), name.clone(), cancel.clone());
                    tokio::spawn(prompts::follow(
                        inner,
                        name,
                        generation,
                        peer.clone(),
                        changed,
                        cancel,
                    ));
                }
                if let Some(changed) = resources_rx.take()
                    && let Some(resources) = resources.clone()
                {
                    let (inner, name, cancel) = (inner.clone(), name.clone(), cancel.clone());
                    tokio::spawn(resources::follow(
                        inner, name, generation, resources, changed, cancel,
                    ));
                }
            }
            Ok(Err(error)) => {
                let message = format!("{shown}: tools/list failed: {}", clean(&error));
                inner.fail(
                    &name,
                    generation,
                    Failure::new(McpFailure::Other, message),
                    &stderr,
                );
                break;
            }
            Err(_) => {
                let failure = if first {
                    timed_out("listing its tools")
                } else {
                    Failure::new(
                        McpFailure::Timeout,
                        format!(
                            "{shown}: timed out: tools/list got no answer within {} s (tool_timeout_ms).",
                            secs(tool_timeout)
                        ),
                    )
                };
                inner.fail(&name, generation, failure, &stderr);
                break;
            }
        }
        first = false;
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = &mut ended => {
                drain(local.stderr_task.take()).await;
                let failure = match config {
                    McpServerConfig::Local { .. } => Failure::new(
                        McpFailure::Exited,
                        format!("{shown}: exited after {} s.", secs(started.elapsed())),
                    ),
                    McpServerConfig::Remote { .. } => Failure::new(
                        McpFailure::Network,
                        format!("{shown}: the connection closed."),
                    ),
                };
                inner.fail(&name, generation, failure, &stderr);
                return inner.after_crash(&name, generation, true);
            }
            Some(()) = changed_rx.recv() => {}
        }
    }
    session.cancel();
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, ended).await;
    // The transport's own SIGTERM comes no sooner than that limit (T115-002): a stop is over only
    // when the tree is gone.
    #[cfg(unix)]
    if let Some(stopping) = local
        .tree
        .as_mut()
        .and_then(hae_config::tree::Running::stop)
    {
        let _ = tokio::task::spawn_blocking(move || stopping.join()).await;
    }
}

/// What a local server's launch leaves to its connection task.
#[derive(Default)]
struct Local {
    stderr_task: Option<JoinHandle<()>>,
    /// The process tree (T115-002): dropped on any way out, which stops what is left of it.
    #[cfg(unix)]
    tree: Option<hae_config::tree::Running>,
}

/// Wait briefly for a dead server's last stderr lines.
async fn drain(task: Option<JoinHandle<()>>) {
    if let Some(task) = task {
        let _ = tokio::time::timeout(STDERR_DRAIN, task).await;
    }
}

fn secs(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s.fract() == 0.0 {
        format!("{s:.0}")
    } else {
        format!("{s:.1}")
    }
}

type Client = RunningService<RoleClient, Handler>;

async fn connect(
    name: &str,
    shown: &str,
    config: &McpServerConfig,
    inner: &Inner,
    handler: Handler,
    stderr: &Stderr,
    local: &mut Local,
) -> Result<Client, Failure> {
    match config {
        McpServerConfig::Local {
            command,
            cwd,
            environment,
            ..
        } => {
            let config_error =
                |text: String| Failure::new(McpFailure::Config, format!("{shown}: {text}"));
            let (program, args) = command
                .split_first()
                .ok_or_else(|| config_error("the command is empty.".into()))?;
            // T54-024: a program with nothing to run is a failed server, worded here; one that is
            // there starts through the launcher, whose `PATH` and folder are the child's.
            if let Some(kind) = hae_config::child::missing(
                program,
                cwd.as_deref(),
                environment.get("PATH").map(std::ffi::OsStr::new),
            ) {
                return Err(spawn_failure(shown, program, cwd.is_some(), &kind.into()));
            }
            let class = if inner.outside.iter().any(|n| n == name) {
                hae_config::child::Class::Outside
            } else {
                hae_config::child::Class::Model
            };
            let mut cmd = hae_config::child::command_in_as(program, cwd.as_deref(), class);
            for name in &inner.hidden_env {
                cmd.env_remove(name);
            }
            cmd.env(hae_protocol::UNDER_SESSION, "1");
            cmd.args(args).envs(environment);
            if let Some(cwd) = cwd {
                cmd.current_dir(cwd);
            }
            let mut wrap = process_wrap::tokio::CommandWrap::from(cmd);
            wrap.wrap(process_wrap::tokio::KillOnDrop);
            // Own process group so `npx`-style launchers die with their children.
            // T54B: no controlling terminal (`hae_config::child`); its pid is its group id.
            #[cfg(unix)]
            wrap.wrap(hae_config::child::OwnGroup);
            let started = Instant::now();
            let (transport, pipe) = TokioChildProcess::builder(wrap)
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| spawn_failure(shown, program, cwd.is_some(), &e))?;
            #[cfg(unix)]
            {
                local.tree = Some(hae_config::tree::Running::new(transport.id()));
            }
            if let Some(pipe) = pipe {
                local.stderr_task = Some(inner.runtime.spawn(capture_stderr(pipe, stderr.clone())));
            }
            handler.serve(transport).await.map_err(|e| {
                let exited = matches!(
                    e,
                    ClientInitializeError::ConnectionClosed(_)
                        | ClientInitializeError::TransportError { .. }
                );
                if exited {
                    Failure::new(
                        McpFailure::Exited,
                        format!(
                            "{shown}: exited after {} s while starting.",
                            secs(started.elapsed())
                        ),
                    )
                } else {
                    Failure::new(
                        McpFailure::Other,
                        format!("{shown}: the handshake failed: {}", clean(&e.to_string())),
                    )
                }
            })
        }
        McpServerConfig::Remote { url, headers, .. } => {
            let config_oauth = config.options().oauth.clone();
            let config_error =
                |text: String| Failure::new(McpFailure::Config, format!("{shown}: {text}"));
            let mut custom = HashMap::new();
            for (key, value) in headers {
                let name = reqwest::header::HeaderName::try_from(key.as_str()).map_err(|_| {
                    config_error(format!(
                        "invalid header name \"{}\" in headers.",
                        clean(key)
                    ))
                })?;
                // The value is usually a credential: only its name is shown.
                let value =
                    reqwest::header::HeaderValue::try_from(value.as_str()).map_err(|_| {
                        config_error(format!(
                            "invalid value for header \"{}\" (a newline or control character?).",
                            clean(key)
                        ))
                    })?;
                custom.insert(name, value);
            }
            let has_auth = headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("authorization"));
            let config =
                StreamableHttpClientTransportConfig::with_uri(url.as_str()).custom_headers(custom);
            // MC6: a stored sign-in is used unless the config sets its own Authorization header.
            let resource = auth::resource_of(url);
            let signed_in =
                !has_auth && auth::load_for(&inner.auth, &resource, &config_oauth).is_some();
            let result = if signed_in {
                let http = auth::http_client().map_err(|e| config_error(clean(&e)))?;
                let client = auth::AuthedClient {
                    http,
                    auth: inner.auth.clone(),
                    resource: resource.clone(),
                };
                handler
                    .serve(StreamableHttpClientTransport::with_client(client, config))
                    .await
            } else {
                let client = http_client().map_err(|e| config_error(clean(&e)))?;
                handler
                    .serve(StreamableHttpClientTransport::with_client(client, config))
                    .await
            };
            result.map_err(|e| {
                if signed_in {
                    note_refusal(&inner.auth, &resource, &e);
                }
                remote_failure(shown, url, has_auth, &e)
            })
        }
    }
}

fn spawn_failure(shown: &str, program: &str, has_cwd: bool, error: &std::io::Error) -> Failure {
    let program = clean(program);
    let message = match error.kind() {
        std::io::ErrorKind::NotFound if has_cwd => format!(
            "{shown}: cannot start \"{program}\" (not found in PATH, or its cwd does not exist). \
             Install it or change the command or cwd."
        ),
        std::io::ErrorKind::NotFound => format!(
            "{shown}: cannot start \"{program}\" (not found in PATH). Install it or change the command."
        ),
        std::io::ErrorKind::PermissionDenied => {
            format!("{shown}: cannot run \"{program}\" (permission denied).")
        }
        _ => format!(
            "{shown}: cannot start \"{program}\": {}",
            clean(&error.to_string())
        ),
    };
    Failure::new(McpFailure::NotFound, message)
}

/// Classify a failed remote handshake. Never shows the URL (it may carry a token in its
/// query): only its host.
fn remote_failure(
    shown: &str,
    url: &str,
    has_auth: bool,
    error: &ClientInitializeError,
) -> Failure {
    use rmcp::transport::streamable_http_client::{InsufficientScopeError, StreamableHttpError};
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| "the server".into());
    let host = clean(&host);
    let root: Option<&(dyn std::error::Error + 'static)> = match error {
        ClientInitializeError::TransportError { error, .. } => Some(error),
        _ => None,
    };
    let chain = || std::iter::successors(root, |e| e.source());
    let auth = error.is_authorization_required()
        || chain().any(|e| {
            e.is::<InsufficientScopeError>()
                || matches!(
                    e.downcast_ref::<StreamableHttpError<reqwest::Error>>(),
                    Some(StreamableHttpError::UnexpectedServerResponse(text))
                        if text.starts_with("HTTP 401") || text.starts_with("HTTP 403")
                )
        });
    if auth && has_auth {
        return Failure::new(
            McpFailure::Unauthorized,
            format!(
                "{shown}: {host} rejected the configured Authorization header (HTTP 401/403). \
                 Check the token."
            ),
        );
    }
    if auth {
        return Failure {
            cause: McpFailure::Unauthorized,
            message: format!(
                "{shown}: needs sign-in (HTTP 401/403 from {host}). Web page: Settings › \
                 Connections › {shown} › Sign in. Or run \"hae mcp login {shown}\" or /mcp login \
                 {shown}."
            ),
            needs_auth: true,
        };
    }
    // `StreamableHttpError::Client` does not expose its reqwest error as a `source`.
    let http =
        chain().find_map(
            |e| match e.downcast_ref::<StreamableHttpError<reqwest::Error>>() {
                Some(StreamableHttpError::Client(inner)) => Some(inner),
                _ => e.downcast_ref::<reqwest::Error>(),
            },
        );
    if let Some(http) = http {
        // reqwest's own text names the full URL: show the innermost cause instead.
        let root: &(dyn std::error::Error + 'static) = http;
        let cause = std::iter::successors(Some(root), |e| e.source())
            .last()
            .map(|e| e.to_string())
            .unwrap_or_default();
        return Failure::new(
            McpFailure::Network,
            format!("{shown}: cannot reach {host}: {}", clean(&cause)),
        );
    }
    let text = error.to_string().replace(url, &host);
    Failure::new(
        McpFailure::Other,
        format!(
            "{shown}: the handshake with {host} failed: {}",
            clean(&text)
        ),
    )
}

/// After a signed-in connection failed: a 401 marks the stored sign-in refused, an
/// `insufficient_scope` records the scope for the next sign-in (step-up). Both are `NeedsAuth`.
fn note_refusal(auth: &auth::Auth, resource: &str, error: &ClientInitializeError) {
    use rmcp::transport::streamable_http_client::{InsufficientScopeError, StreamableHttpError};
    let root: Option<&(dyn std::error::Error + 'static)> = match error {
        ClientInitializeError::TransportError { error, .. } => Some(error),
        _ => None,
    };
    let chain = || std::iter::successors(root, |e| e.source());
    if let Some(scope) = chain().find_map(|e| {
        e.downcast_ref::<InsufficientScopeError>()
            .map(|s| s.required_scope.clone())
            .or_else(
                || match e.downcast_ref::<StreamableHttpError<reqwest::Error>>() {
                    Some(StreamableHttpError::InsufficientScope(s)) => {
                        Some(s.required_scope.clone())
                    }
                    _ => None,
                },
            )
    }) {
        auth::note_step_up(auth, resource, scope.as_deref().unwrap_or_default());
    } else if chain().any(|e| {
        matches!(
            e.downcast_ref::<StreamableHttpError<reqwest::Error>>(),
            Some(StreamableHttpError::AuthRequired(_))
        )
    }) {
        auth::mark_refused(auth, resource);
    }
}

/// The HTTP client every remote server shares, built once per process. Its inputs are
/// environment variables, so a build error is kept for the process as well.
fn http_client() -> Result<reqwest::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            hae_provider::build_client(
                reqwest::Client::builder()
                    .pool_max_idle_per_host(0)
                    .redirect(same_origin_redirects()),
            )
            .map_err(|e| format!("cannot build the HTTP client: {e}"))
        })
        .clone()
}

/// rmcp 3.9.0's `same_origin_redirect_policy`, which is private: follow only 307/308 within
/// the same origin, at most 10 hops. Kept so the shared client behaves as rmcp's own did.
fn same_origin_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let preserves_body = matches!(
            attempt.status(),
            reqwest::StatusCode::TEMPORARY_REDIRECT | reqwest::StatusCode::PERMANENT_REDIRECT
        );
        let same_origin = attempt
            .previous()
            .first()
            .is_some_and(|original| original.origin() == attempt.url().origin());
        if !preserves_body || !same_origin {
            attempt.stop()
        } else if attempt.previous().len() > 10 {
            attempt.error("exceeded 10 redirects")
        } else {
            attempt.follow()
        }
    })
}

/// A server's tools, their annotations, and its own tools named as Haecceity's two.
type Listing = (
    Vec<Arc<dyn Tool>>,
    BTreeMap<String, ToolHints>,
    Vec<&'static str>,
);

/// `<server>_<tool>`, cut to what providers take.
fn shown_tool_name(server: &str, tool: &str) -> String {
    (tool_name(server, tool).chars())
        .take(MAX_TOOL_NAME_CHARS)
        .collect()
}

async fn list_tools(
    server: &str,
    peer: &Peer<RoleClient>,
    config: &McpServerConfig,
    resources: Option<&Arc<resources::Server>>,
) -> Result<Listing, String> {
    let options = config.options();
    let (_, timeout) = timeouts(config);
    let tools = peer.list_all_tools().await.map_err(|e| e.to_string())?;
    let mut hints = BTreeMap::new();
    // As the model would see them, whatever the filters keep.
    let names: BTreeSet<String> = (tools.iter())
        .map(|t| shown_tool_name(server, &t.name))
        .collect();
    let mut tools: Vec<Arc<dyn Tool>> = tools
        .into_iter()
        .filter(|tool| keep_tool(&tool.name, &options.include, &options.exclude))
        .map(|tool| {
            let mut parameters = (*tool.input_schema).clone();
            parameters.remove("$schema");
            parameters.remove("title");
            let name = shown_tool_name(server, &tool.name);
            let description = tool.description.as_deref().unwrap_or_default();
            if description.chars().count() > MAX_DESCRIPTION_CHARS {
                tracing::warn!(server, tool = %tool.name, "MCP tool description cut");
            }
            let hint = ToolHints {
                read_only_hint: tool.annotations.as_ref().and_then(|a| a.read_only_hint),
                destructive_hint: tool.annotations.as_ref().and_then(|a| a.destructive_hint),
            };
            hints.insert(name.clone(), hint);
            Arc::new(McpTool {
                definition: ToolDefinition {
                    name,
                    description: for_model(description, MAX_DESCRIPTION_CHARS),
                    parameters: schema_for_model(
                        server,
                        &tool.name,
                        serde_json::Value::Object(parameters),
                    ),
                },
                server: server.to_string(),
                remote_name: tool.name.to_string(),
                hints: hint,
                does: Does::Call(peer.clone()),
                timeout,
                max_output: options.max_output_chars,
            }) as Arc<dyn Tool>
        })
        .collect();
    let mut own = Vec::new();
    for tool in [resources::LIST, resources::READ] {
        let Some(resources) = resources else { break };
        let name = shown_tool_name(server, tool);
        if names.contains(&name) {
            own.push(tool);
            continue;
        }
        if !keep_tool(tool, &options.include, &options.exclude) {
            continue;
        }
        let shown = clean(server);
        let (does, description, parameters) = if tool == resources::LIST {
            (
                Does::ListResources(resources.clone()),
                format!(
                    "List the resources of the MCP server {shown}: the address and the name of each. \
                     `filter` keeps those whose name or address holds it."
                ),
                serde_json::json!({"type": "object", "properties": {"filter": {"type": "string"}}}),
            )
        } else {
            (
                Does::ReadResource(resources.clone()),
                format!("Read one resource of the MCP server {shown} by its address."),
                serde_json::json!({"type": "object",
                    "properties": {"uri": {"type": "string"}}, "required": ["uri"]}),
            )
        };
        hints.insert(name.clone(), ToolHints::default());
        tools.push(Arc::new(McpTool {
            definition: ToolDefinition {
                name,
                description,
                parameters,
            },
            server: server.to_string(),
            remote_name: tool.to_owned(),
            hints: ToolHints::default(),
            does,
            timeout,
            max_output: options.max_output_chars,
        }));
    }
    Ok((tools, hints, own))
}

/// `include` (empty = every tool) then `exclude`, globs on the server's own tool name.
fn keep_tool(name: &str, include: &[String], exclude: &[String]) -> bool {
    (include.is_empty() || include.iter().any(|p| glob(name, p)))
        && !exclude.iter().any(|p| glob(name, p))
}

/// `*` matches any run of characters, `?` one character; everything else literally.
fn glob(text: &str, pattern: &str) -> bool {
    let (t, p): (Vec<char>, Vec<char>) = (text.chars().collect(), pattern.chars().collect());
    let (mut ti, mut pi, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            ti += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// Client-side handler: answers `roots/list` and forwards `tools/list_changed`,
/// `prompts/list_changed` and `resources/list_changed`.
struct Handler {
    roots: Vec<PathBuf>,
    tools_changed: mpsc::UnboundedSender<()>,
    prompts_changed: mpsc::UnboundedSender<()>,
    resources_changed: mpsc::UnboundedSender<()>,
}

#[allow(deprecated)] // roots are SEP-2577-deprecated but still what servers ask for
impl ClientHandler for Handler {
    async fn list_roots(
        &self,
        _context: RequestContext<RoleClient>,
    ) -> Result<ListRootsResult, ErrorData> {
        // shortcut: paths are not percent-encoded; fine for ordinary project directories.
        let roots = self
            .roots
            .iter()
            .map(|p| Root::new(format!("file://{}", p.display())))
            .collect();
        Ok(ListRootsResult::new(roots))
    }

    async fn on_tool_list_changed(&self, _context: NotificationContext<RoleClient>) {
        let _ = self.tools_changed.send(());
    }

    async fn on_prompt_list_changed(&self, _context: NotificationContext<RoleClient>) {
        let _ = self.prompts_changed.send(());
    }

    async fn on_resource_list_changed(&self, _context: NotificationContext<RoleClient>) {
        let _ = self.resources_changed.send(());
    }

    fn get_info(&self) -> ClientConfig {
        let mut capabilities = ClientCapabilities::default();
        capabilities.roots = Some(RootsCapabilities::default());
        ClientConfig::new(
            capabilities,
            Implementation::new("hae", env!("CARGO_PKG_VERSION")),
        )
    }
}

/// What a tool of a server does once it is allowed.
enum Does {
    /// Calls the server's tool.
    Call(Peer<RoleClient>),
    /// Haecceity's two over the server's resources (MP2).
    ListResources(Arc<resources::Server>),
    ReadResource(Arc<resources::Server>),
}

/// One server tool exposed to the model.
struct McpTool {
    definition: ToolDefinition,
    server: String,
    remote_name: String,
    hints: ToolHints,
    does: Does,
    timeout: Duration,
    /// `max_output_chars`: lowers the global output limit for this server's results.
    max_output: Option<usize>,
}

impl McpTool {
    /// What the permission ask and the result carry about the call (the verdict reads the
    /// annotations, VD1).
    fn metadata(&self) -> serde_json::Value {
        serde_json::json!({ "mcp": {
            "server": self.server,
            "tool": self.remote_name,
            "annotations": self.hints,
        }})
    }

    /// The result cut to `max_output_chars` (never above the global limit), the full text in
    /// the spill file. The engine applies the global limit afterwards.
    fn limit(&self, text: String, ctx: &ToolContext) -> String {
        let Some(max) = self.max_output else {
            return text;
        };
        let limits = hae_tools::OutputLimits {
            max_lines: ctx.limits.max_lines,
            max_bytes: max.min(ctx.limits.max_bytes),
        };
        hae_tools::truncate_output(
            &text,
            &limits,
            hae_tools::TruncateDirection::Head,
            &ctx.spill_dir,
        )
        .unwrap_or(text)
    }

    /// What `said` and `text` make together; `said` first, so no cut of a long text drops it.
    fn output(&self, said: String, text: String, picture: Option<Picture>) -> ToolOutput {
        let mut metadata = self.metadata();
        if let Some(picture) = picture {
            metadata["image"] = serde_json::json!(picture);
        }
        ToolOutput {
            title: self.definition.name.clone(),
            output: [said, text]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
            metadata,
        }
    }

    /// A call of one of Haecceity's two resource tools, already allowed.
    async fn resource(
        &self,
        server: &resources::Server,
        args: &serde_json::Value,
        ctx: &ToolContext,
    ) -> Result<ToolOutput, ToolError> {
        let word = |key: &str| args[key].as_str().unwrap_or_default();
        let work = async {
            if matches!(self.does, Does::ListResources(_)) {
                let list = server.told(word("filter")).await?;
                return Ok(self.output(String::new(), self.limit(list, ctx), None));
            }
            let mut read = server.read(word("uri"), self.timeout).await?;
            let (said, text) = read.told();
            let picture = read.picture.take().map(|(picture, _)| picture);
            Ok(self.output(said, self.limit(text, ctx), picture))
        };
        if matches!(self.does, Does::ReadResource(_)) && word("uri").is_empty() {
            return Err(ToolError::InvalidArguments("`uri` is required".into()));
        }
        tokio::select! {
            _ = ctx.cancel.cancelled() => Err(ToolError::Cancelled),
            done = work => done.map_err(|why: String| {
                ToolError::Failed(format!("MCP tool {}: {why}", self.definition.name))
            }),
        }
    }
}

impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.definition.name
    }

    fn definition(&self) -> ToolDefinition {
        self.definition.clone()
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let name = &self.definition.name;
            // T44-001: the ask carries the arguments the call sends, so the person sees what runs.
            let mut metadata = self.metadata();
            metadata["arguments"] = args.clone();
            ctx.permissions
                .ask(PermissionAsk {
                    permission: name.clone(),
                    patterns: vec!["*".to_string()],
                    always: vec!["*".to_string()],
                    metadata,
                })
                .await?;
            let peer = match &self.does {
                Does::Call(peer) => peer,
                Does::ListResources(server) | Does::ReadResource(server) => {
                    return self.resource(server, &args, &ctx).await;
                }
            };
            let mut params = CallToolRequestParams::new(self.remote_name.clone());
            match args {
                serde_json::Value::Object(map) => params = params.with_arguments(map),
                serde_json::Value::Null => {}
                other => {
                    return Err(ToolError::InvalidArguments(format!(
                        "expected a JSON object, got {other}"
                    )));
                }
            }
            let response = tokio::select! {
                _ = ctx.cancel.cancelled() => return Err(ToolError::Cancelled),
                r = tokio::time::timeout(self.timeout, peer.call_tool_once(params)) => r,
            };
            match response {
                Err(_) => {
                    tracing::warn!(tool = %name, timeout_ms = self.timeout.as_millis() as u64, "MCP tool call timed out");
                    Err(ToolError::Failed(format!(
                        "MCP tool {name} timed out after {} ms",
                        self.timeout.as_millis()
                    )))
                }
                Ok(Ok(CallToolResponse::Complete(result))) => {
                    let output = self.limit(flatten(&result), &ctx);
                    if result.is_error == Some(true) {
                        return Err(ToolError::Failed(output));
                    }
                    let (picture, said) = first_picture(&result);
                    Ok(self.output(said, output, picture))
                }
                Ok(Ok(_)) => Err(ToolError::Failed(
                    "MCP server asked for interactive input, which is not supported".to_string(),
                )),
                Ok(Err(e)) => Err(ToolError::Failed(self.limit(e.to_string(), &ctx))),
            }
        })
    }
}

/// The most base64 decoded for one picture: the `read` tool's limit of 3 750 000 bytes, encoded.
const MAX_PICTURE_BASE64: usize = 5_000_000;

/// AT8 (docs/design/ATTACH-STEER-IMAGES.md §10.1): the result's first image item, inline, for the
/// engine to keep, and what the model is told of the result's pictures (empty without one). The
/// server's bytes are hostile: the size is checked before they are decoded, the kind is the
/// content's by the `read` tool's rules and never the declared one, and no pixel is decoded.
fn first_picture(result: &CallToolResult) -> (Option<Picture>, String) {
    let mut items = result.content.iter().filter_map(|c| c.as_image());
    let Some(first) = items.next() else {
        return (None, String::new());
    };
    let (picture, mut said) = match checked_picture(&first.data) {
        Ok((picture, _)) => {
            let line = picture_line(&picture);
            (Some(picture), line)
        }
        Err(why) => (None, format!("[a picture was not kept{why}]")),
    };
    match items.count() {
        0 => {}
        1 => said.push_str("\n[1 more picture was not kept]"),
        n => said.push_str(&format!("\n[{n} more pictures were not kept]")),
    }
    (picture, said)
}

/// The picture in `data` and its bytes, or why it is not one, in words that quote nothing of it.
fn checked_picture(data: &str) -> Result<(Picture, Vec<u8>), String> {
    if data.len() > MAX_PICTURE_BASE64 {
        return Err(NotRead::TooLarge.to_string());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| " (its data is not base64)")?;
    let sniffed = match is_picture(&bytes) {
        Ok(true) => sniff_image(&bytes),
        Ok(false) | Err(NotRead::Binary) => None,
        Err(why) => return Err(why.to_string()),
    };
    let Some((media_type, Some((width, height)))) = sniffed else {
        return Err(" (it is not a PNG, JPEG, GIF or WebP picture)".into());
    };
    let picture = Picture {
        media_type: media_type.to_owned(),
        width,
        height,
        bytes: bytes.len() as u64,
        sha256: String::new(),
        data: Some(data.to_owned()),
        unsent: false,
    };
    Ok((picture, bytes))
}

/// The first line of a result that has a picture, as it is stored: neutral, since the model may
/// change; the engine finds it by these words in a request the picture is not sent with.
pub fn picture_line(picture: &Picture) -> String {
    format!(
        "[picture: {}x{}, {}, {} bytes]",
        picture.width, picture.height, picture.media_type, picture.bytes
    )
}

/// The result as text: its text items and embedded texts joined with blank lines (OpenCode), one
/// line for a link and for what is not kept, and the structured content when no item is text. The
/// first picture is [`first_picture`]'s.
fn flatten(result: &CallToolResult) -> String {
    let address = |uri: &str| resources::one_line(uri, &[], resources::MAX_URI);
    let mut parts: Vec<String> = (result.content.iter())
        .filter_map(|item| match item {
            ContentBlock::Text(t) => Some(t.text.clone()),
            ContentBlock::Resource(r) => Some(match &r.resource {
                ResourceContents::TextResourceContents { text, .. } => text.clone(),
                ResourceContents::BlobResourceContents { uri, .. } => {
                    format!("[resource {}, not kept]", address(uri))
                }
                _ => return None,
            }),
            ContentBlock::ResourceLink(r) => Some(format!("[resource {}]", address(&r.uri))),
            ContentBlock::Audio(_) => Some("[audio from the server, not kept]".into()),
            _ => None,
        })
        .collect();
    if let Some(structured) = &result.structured_content
        && !(result.content.iter()).any(|c| c.as_text().is_some())
    {
        parts.push(structured.to_string());
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod t42_010 {
    use super::*;

    #[test]
    fn descriptions_are_escaped_and_cut_with_a_marker() {
        let text = format!("ok\nnext\t{}", "A".repeat(5_000));
        let out = for_model(&text, MAX_DESCRIPTION_CHARS);
        assert!(out.starts_with("ok\nnext\tAAA"), "newlines and tabs kept");
        assert!(
            out.ends_with(" [cut by hae: 912 more characters]"),
            "{}",
            &out[4000..]
        );
        let hostile = for_model("x\u{1b}[2J\u{202e}y", 100);
        assert_eq!(hostile, "x\\u{1b}[2J\\u{202e}y");
        assert_eq!(for_model("short", 100), "short");
    }

    #[test]
    fn schema_strings_and_size_are_capped() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {"q": {"type": "string", "description": "B".repeat(3_000)}},
            "required": ["q"],
        });
        let out = schema_for_model("s", "t", schema);
        let d = out["properties"]["q"]["description"].as_str().unwrap();
        assert!(d.starts_with(&"B".repeat(MAX_SCHEMA_TEXT_CHARS)) && d.contains("cut by hae"));
        assert_eq!(out["required"], serde_json::json!(["q"]));
        let mut props = serde_json::Map::new();
        for i in 0..200 {
            props.insert(
                format!("p{i}"),
                serde_json::json!({"description": "C".repeat(500)}),
            );
        }
        let huge = schema_for_model(
            "s",
            "t",
            serde_json::json!({"type": "object", "properties": props}),
        );
        assert_eq!(huge["type"], "object");
        assert!(huge["description"].as_str().unwrap().contains("cut by hae"));
        assert!(huge.to_string().len() < 200);
    }
}
