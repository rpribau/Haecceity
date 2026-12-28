//! LSP client side: diagnostics after an edit.
//!
//! [`LspManager`] owns at most one language server process per id (built-in table in
//! `servers.rs`, plus configured servers), started lazily on the first write of a matching
//! file. After a write, [`LspManager::diagnostics_after_write`] syncs the file to the server
//! and waits briefly for its `publishDiagnostics`, returning the errors as a text block for the
//! tool result. A server that is still starting, has failed, or does not answer in time gives
//! nothing; a server never blocks the agent loop longer than `wait_ms`.

mod rpc;
mod servers;
mod uri;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use serde_json::{Value, json};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

pub use hae_config::LspServerConfig;
use servers::ServerSpec;
pub use uri::{path_to_uri, uri_to_path};

/// Extra wait after the first matching `publishDiagnostics`, for an update (native
/// diagnostics first, check results after the save).
const DEBOUNCE: Duration = Duration::from_millis(150);
const SHUTDOWN_STEP: Duration = Duration::from_secs(1);
const MAX_REPORTED: usize = 20;

/// Manager settings (the `lsp` config section minus the master switch, which core checks).
#[derive(Debug, Clone)]
pub struct LspConfig {
    /// Longest wait for diagnostics after one write.
    pub wait_ms: u64,
    /// Overrides of built-ins and custom servers, by id.
    pub servers: BTreeMap<String, LspServerConfig>,
    /// Variables removed from every server's environment (`provider.api_key_env`).
    pub hidden_env: Vec<String>,
    /// SB4a: server ids the person runs outside the isolation (`isolation.outside`, `lsp:<id>`).
    pub outside: Vec<String>,
}

impl Default for LspConfig {
    fn default() -> Self {
        Self {
            wait_ms: 5_000,
            servers: BTreeMap::new(),
            hidden_env: Vec::new(),
            outside: Vec::new(),
        }
    }
}

/// State of one server id, for `hae extensions` and the failure notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LspStatus {
    /// `enabled: false`.
    Disabled,
    /// Not started yet; the program is on `PATH`.
    Available,
    /// Not started yet; the program is not on `PATH`.
    NotOnPath,
    /// Not started yet; the program is on `PATH` only as a rustup proxy, and no toolchain has the component.
    NotInstalled,
    Starting,
    Running,
    /// No diagnostics from this server for the rest of the session.
    Failed {
        error: String,
    },
}

/// Asked before the first start of a server the configuration sets anything for but `enabled`
/// (command, extensions, env, initialization options): `(id, command)` → approved. Core answers
/// through the trust manager, asking for project servers only.
pub type Approve = Arc<dyn Fn(&str, &[String]) -> BoxFuture<'static, bool> + Send + Sync>;

/// Language servers of one session.
pub struct LspManager {
    inner: Arc<Inner>,
}

struct Inner {
    specs: BTreeMap<String, ServerSpec>,
    wait: Duration,
    hidden_env: Vec<String>,
    outside: Vec<String>,
    /// The project as resolved, and as the engine spells it.
    root: PathBuf,
    written_root: PathBuf,
    approve: Approve,
    slots: Mutex<BTreeMap<String, Slot>>,
    closing: CancellationToken,
}

enum Slot {
    /// Cancelled by [`LspManager::stop`]: the start then keeps nothing (T35-006).
    Starting(CancellationToken),
    Running(Arc<Server>),
    Failed(String),
}

impl LspManager {
    /// No process is started here. `project_root` is the `rootUri` and the base of the paths
    /// shown to the model.
    pub fn new(config: LspConfig, project_root: &Path, approve: Approve) -> Self {
        let root = std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.into());
        Self {
            inner: Arc::new(Inner {
                specs: servers::resolve(&config.servers),
                wait: Duration::from_millis(config.wait_ms),
                hidden_env: config.hidden_env,
                outside: config.outside,
                written_root: project_root.to_owned(),
                root,
                approve,
                slots: Mutex::new(BTreeMap::new()),
                closing: CancellationToken::new(),
            }),
        }
    }

    /// Status of every known server id (built-in and configured).
    pub fn statuses(&self) -> BTreeMap<String, LspStatus> {
        let mut slots = self.inner.slots.lock().unwrap();
        self.inner
            .specs
            .iter()
            .map(|(id, spec)| {
                let status = match slots.get_mut(id) {
                    _ if !spec.enabled => LspStatus::Disabled,
                    Some(slot) => match mark_exited(id, slot) {
                        Slot::Starting(_) => LspStatus::Starting,
                        Slot::Running(_) => LspStatus::Running,
                        Slot::Failed(error) => LspStatus::Failed {
                            error: error.clone(),
                        },
                    },
                    None if spec.command.is_empty() => LspStatus::Failed {
                        error: "no command configured".into(),
                    },
                    None => match servers::find_program(&spec.command[0]) {
                        Some(path)
                            if servers::runnable(
                                &spec.command[0],
                                &path,
                                &servers::rustup_home(),
                            ) =>
                        {
                            LspStatus::Available
                        }
                        Some(_) => LspStatus::NotInstalled,
                        None => LspStatus::NotOnPath,
                    },
                };
                (id.clone(), status)
            })
            .collect()
    }

    /// Call after an applied `edit`/`write` of `path` (absolute, or relative to the project
    /// root). Returns the error block for the tool result, or `None` when no server handles
    /// the file, the server is starting or failed, it reports no errors, or `wait_ms` passes.
    /// The first write of a file type only starts its server.
    pub async fn diagnostics_after_write(
        &self,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Option<String> {
        // T91-010: the file the engine wrote, opened once below the project with no link at its
        // name followed (the folder as opened must be inside the project, never a no-read
        // place); its kernel path names it and its bytes are what the server gets.
        // The project as written (`/var/…`) is the project as resolved (`/private/var/…`).
        let path = (path.strip_prefix(&self.inner.written_root)).unwrap_or(path);
        let (root, joined) = (self.inner.root.clone(), self.inner.root.join(path));
        let (path, bytes) = tokio::task::spawn_blocking(move || {
            let (file, real) = hae_config::opened::open_judged(Some(&root), &joined, false)?;
            Ok::<_, std::io::Error>((real, hae_config::opened::read_at_most(&file, u64::MAX)?))
        })
        .await
        .ok()?
        .ok()?;
        let text = String::from_utf8(bytes).ok()?;
        let extension = path.extension()?.to_str()?;
        let (id, spec) = self
            .inner
            .specs
            .iter()
            .find(|(_, s)| s.enabled && s.extensions.iter().any(|e| e == extension))?;
        let server = self.inner.server(id, spec)?;
        let diagnostics = server
            .sync_and_wait(&path, text, extension, self.inner.wait, cancel)
            .await?;
        let shown = path.strip_prefix(&self.inner.root).unwrap_or(&path);
        format_block(id, &shown.to_string_lossy(), &diagnostics)
    }

    /// Forget a start that failed (for one not approved, now approved): the next write of its
    /// file type tries again. A running or starting server is left alone.
    pub fn reset(&self, id: &str) {
        let mut slots = self.inner.slots.lock().unwrap();
        if matches!(slots.get(id), Some(Slot::Failed(_))) {
            slots.remove(id);
        }
    }

    /// Stop one running or starting server (its approval was dropped) the way
    /// [`Self::shutdown`] does; a start in progress is cancelled, so a server it brings up is
    /// shut down at once (T35-006). The next write of its file type starts it again, asking
    /// `approve` first. False when it was neither running nor starting.
    pub async fn stop(&self, id: &str) -> bool {
        let server = {
            let mut slots = self.inner.slots.lock().unwrap();
            match slots.remove(id) {
                Some(Slot::Running(server)) => server,
                // cancelled under the lock, so the start cannot keep its server after this
                Some(Slot::Starting(cancel)) => {
                    cancel.cancel();
                    return true;
                }
                Some(other) => {
                    slots.insert(id.into(), other);
                    return false;
                }
                None => return false,
            }
        };
        server.shutdown().await;
        true
    }

    /// Stop every server: `shutdown`, `exit`, kill after 1 s. Servers still starting are
    /// stopped when their start finishes.
    pub async fn shutdown(&self) {
        self.inner.closing.cancel();
        let running: Vec<_> = {
            let slots = self.inner.slots.lock().unwrap();
            slots
                .values()
                .filter_map(|s| match s {
                    Slot::Running(server) => Some(server.clone()),
                    _ => None,
                })
                .collect()
        };
        futures::future::join_all(running.iter().map(|s| s.shutdown())).await;
    }
}

impl Drop for LspManager {
    fn drop(&mut self) {
        // Children are killed when their `Server` drops (`KillOnDrop`); stop pending starts.
        self.inner.closing.cancel();
    }
}

/// A running server whose process has exited becomes failed.
fn mark_exited<'a>(id: &str, slot: &'a mut Slot) -> &'a Slot {
    if let Slot::Running(server) = slot
        && server.exited.is_cancelled()
    {
        tracing::warn!(server = id, "language server exited");
        *slot = Slot::Failed("server exited".into());
    }
    slot
}

impl Inner {
    /// The running server for `id`; starts it in the background when not started yet.
    fn server(self: &Arc<Self>, id: &str, spec: &ServerSpec) -> Option<Arc<Server>> {
        let mut slots = self.slots.lock().unwrap();
        match slots.get_mut(id) {
            Some(slot) => match mark_exited(id, slot) {
                Slot::Running(server) => Some(server.clone()),
                _ => None,
            },
            None => {
                if self.closing.is_cancelled() {
                    return None;
                }
                if spec.command.is_empty() {
                    slots.insert(id.into(), Slot::Failed("no command configured".into()));
                } else if spec.configured_command
                    || servers::find_program(&spec.command[0]).is_some()
                {
                    let cancel = CancellationToken::new();
                    slots.insert(id.into(), Slot::Starting(cancel.clone()));
                    tokio::spawn(start(self.clone(), id.to_string(), cancel));
                }
                None
            }
        }
    }

    fn set(&self, id: &str, slot: Slot) {
        self.slots.lock().unwrap().insert(id.into(), slot);
    }
}

/// `cancel`: stopped meanwhile ([`LspManager::stop`] removed the slot); nothing is kept.
async fn start(inner: Arc<Inner>, id: String, cancel: CancellationToken) {
    let spec = &inner.specs[&id];
    // `env` can change what runs (`PATH`, `LD_PRELOAD`), initialization options what the server
    // runs (gopls `buildFlags`), so any configured setting is asked (T27-001).
    if spec.configured && !(inner.approve)(&id, &spec.command).await {
        if !cancel.is_cancelled() {
            inner.set(&id, Slot::Failed("start not approved".into()));
        }
        return;
    }
    if cancel.is_cancelled() {
        return;
    }
    let class = if inner.outside.contains(&id) {
        hae_config::child::Class::Outside
    } else {
        hae_config::child::Class::Model
    };
    match Server::start(spec, &inner.root, &inner.hidden_env, class).await {
        Ok(server) => {
            let server = Arc::new(server);
            {
                let mut slots = inner.slots.lock().unwrap();
                if !inner.closing.is_cancelled() && !cancel.is_cancelled() {
                    tracing::info!(server = %id, "language server started");
                    slots.insert(id, Slot::Running(server));
                    return;
                }
            }
            server.shutdown().await;
        }
        Err(error) => {
            tracing::warn!(server = %id, %error, "language server failed to start");
            if !cancel.is_cancelled() {
                inner.set(&id, Slot::Failed(error));
            }
        }
    }
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

struct Server {
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    child: tokio::sync::Mutex<Box<dyn ChildWrapper>>,
    next_id: AtomicU64,
    pending: Pending,
    /// `publishDiagnostics` params, as received.
    published: broadcast::Sender<Value>,
    /// Cancelled when the server's stdout closes.
    exited: CancellationToken,
    /// Last version sent per open document; the lock also serialises writes to one server.
    documents: tokio::sync::Mutex<HashMap<PathBuf, i64>>,
}

impl Server {
    /// Spawn, `initialize`, `initialized`.
    async fn start(
        spec: &ServerSpec,
        root: &Path,
        hidden_env: &[String],
        class: hae_config::child::Class,
    ) -> Result<Self, String> {
        let (program, args) = spec.command.split_first().ok_or("empty command")?;
        let root_uri = path_to_uri(root).ok_or("project root is not an absolute UTF-8 path")?;
        if let Some(kind) = hae_config::child::missing(
            program,
            Some(root),
            spec.env.get("PATH").map(std::ffi::OsStr::new),
        ) {
            return Err(format!(
                "failed to start {program}: {}",
                std::io::Error::from(kind)
            ));
        }
        let mut cmd = hae_config::child::command_in_as(program, Some(root), class);
        cmd.args(args)
            .current_dir(root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        for name in hidden_env {
            cmd.env_remove(name);
        }
        cmd.env(hae_config::UNDER_SESSION, "1");
        cmd.envs(&spec.env);
        let mut wrap = CommandWrap::from(cmd);
        wrap.wrap(KillOnDrop);
        // Own process group so wrapper scripts die with their children.
        // T54B: no controlling terminal (`hae_config::child`); its pid is its group id.
        #[cfg(unix)]
        wrap.wrap(hae_config::child::OwnGroup);
        let mut child = wrap
            .spawn()
            .map_err(|e| format!("failed to start {program}: {e}"))?;
        let stdin = child.stdin().take().ok_or("no stdin")?;
        let stdout = child.stdout().take().ok_or("no stdout")?;

        let server = Self {
            stdin: Arc::new(tokio::sync::Mutex::new(stdin)),
            child: tokio::sync::Mutex::new(child),
            next_id: AtomicU64::new(1),
            pending: Pending::default(),
            published: broadcast::channel(1024).0,
            exited: CancellationToken::new(),
            documents: tokio::sync::Mutex::new(HashMap::new()),
        };
        tokio::spawn(read_loop(
            stdout,
            server.stdin.clone(),
            server.pending.clone(),
            server.published.clone(),
            server.exited.clone(),
        ));

        let name = root
            .file_name()
            .map_or("root".into(), |n| n.to_string_lossy());
        let params = json!({
            "processId": std::process::id(),
            "rootUri": root_uri,
            "workspaceFolders": [{"uri": root_uri, "name": name}],
            "capabilities": {
                "textDocument": {
                    "publishDiagnostics": {},
                    "synchronization": {"didSave": true},
                },
            },
            "initializationOptions": spec.initialization,
        });
        server
            .request("initialize", params)
            .await
            .map_err(|e| format!("initialize failed: {e}"))?;
        server.notify("initialized", json!({})).await?;
        Ok(server)
    }

    async fn send(&self, msg: &Value) -> Result<(), String> {
        let mut stdin = self.stdin.lock().await;
        rpc::write_message(&mut *stdin, msg)
            .await
            .map_err(|e| e.to_string())
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        self.send(&rpc::notification(method, params)).await
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(&rpc::request(id, method, params)).await?;
        tokio::select! {
            biased;
            r = rx => r.unwrap_or_else(|_| Err("server exited".into())),
            _ = self.exited.cancelled() => Err("server exited".into()),
        }
    }

    /// Send the file's current text (`didOpen` or `didChange`, then `didSave`) and collect the
    /// diagnostics published for it afterwards. `None` when nothing came in time.
    async fn sync_and_wait(
        &self,
        path: &Path,
        text: String,
        extension: &str,
        wait: Duration,
        cancel: &CancellationToken,
    ) -> Option<Vec<Value>> {
        let uri = path_to_uri(path)?;
        let mut documents = self.documents.lock().await;
        let mut published = self.published.subscribe();
        let deadline = tokio::time::Instant::now() + wait;
        let version = match documents.get_mut(path) {
            Some(version) => {
                *version += 1;
                let params = json!({
                    "textDocument": {"uri": uri, "version": *version},
                    "contentChanges": [{"text": text}],
                });
                self.notify("textDocument/didChange", params).await.ok()?;
                *version
            }
            None => {
                let params = json!({"textDocument": {
                    "uri": uri,
                    "languageId": servers::language_id(extension),
                    "version": 1,
                    "text": text,
                }});
                self.notify("textDocument/didOpen", params).await.ok()?;
                documents.insert(path.into(), 1);
                1
            }
        };
        let params = json!({"textDocument": {"uri": uri}});
        self.notify("textDocument/didSave", params).await.ok()?;

        let mut latest = None;
        let mut until = deadline;
        loop {
            let received = tokio::select! {
                _ = cancel.cancelled() => break,
                _ = self.exited.cancelled() => break,
                r = tokio::time::timeout_at(until, published.recv()) => r,
            };
            let params = match received {
                Err(_) | Ok(Err(broadcast::error::RecvError::Closed)) => break,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Ok(params)) => params,
            };
            let for_file = params["uri"]
                .as_str()
                .and_then(uri_to_path)
                .is_some_and(|p| p == path);
            let stale = params["version"].as_i64().is_some_and(|v| v != version);
            if !for_file || stale {
                continue;
            }
            if latest.is_none() {
                until = deadline.min(tokio::time::Instant::now() + DEBOUNCE);
            }
            latest = Some(
                params["diagnostics"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        latest
    }

    async fn shutdown(&self) {
        let _ = tokio::time::timeout(SHUTDOWN_STEP, self.request("shutdown", Value::Null)).await;
        let _ = self.notify("exit", Value::Null).await;
        let mut child = self.child.lock().await;
        if tokio::time::timeout(SHUTDOWN_STEP, child.wait())
            .await
            .is_err()
        {
            let _ = Box::into_pin(child.kill()).await;
        }
    }
}

/// Route server messages: answer its requests, resolve our pending requests, forward
/// `publishDiagnostics`, ignore other notifications. Ends when stdout closes or misframes.
async fn read_loop(
    stdout: ChildStdout,
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    pending: Pending,
    published: broadcast::Sender<Value>,
    exited: CancellationToken,
) {
    let mut reader = tokio::io::BufReader::new(stdout);
    loop {
        let msg = match rpc::read_message(&mut reader).await {
            Ok(Some(msg)) => msg,
            Ok(None) => break,
            Err(error) => {
                tracing::warn!(%error, "language server sent a bad message");
                break;
            }
        };
        match (msg.get("id"), msg["method"].as_str()) {
            (Some(id), Some(method)) => {
                let answer = rpc::answer(id, method, &msg["params"]);
                let _ = rpc::write_message(&mut *stdin.lock().await, &answer).await;
            }
            (None, Some("textDocument/publishDiagnostics")) => {
                let _ = published.send(msg["params"].clone());
            }
            (Some(id), None) => {
                let Some(tx) = id
                    .as_u64()
                    .and_then(|id| pending.lock().unwrap().remove(&id))
                else {
                    continue;
                };
                let result = match msg.get("error") {
                    Some(error) => Err(error["message"].as_str().unwrap_or("error").to_string()),
                    None => Ok(msg["result"].clone()),
                };
                let _ = tx.send(result);
            }
            _ => {}
        }
    }
    exited.cancel();
}

/// The block appended to the tool result: errors only (`severity == 1`), sorted by position,
/// at most 20, positions 1-based. `None` when there are no errors.
fn format_block(server: &str, file: &str, diagnostics: &[Value]) -> Option<String> {
    let mut errors: Vec<(u64, u64, &str)> = diagnostics
        .iter()
        .filter(|d| d["severity"].as_u64() == Some(1))
        .map(|d| {
            let start = &d["range"]["start"];
            (
                start["line"].as_u64().unwrap_or(0) + 1,
                start["character"].as_u64().unwrap_or(0) + 1,
                d["message"].as_str().unwrap_or(""),
            )
        })
        .collect();
    if errors.is_empty() {
        return None;
    }
    errors.sort_by_key(|&(line, col, _)| (line, col));
    let mut out = format!(
        "Errors reported by {server} for this file after the edit (fix the ones your change caused):\n<diagnostics file=\"{file}\">\n"
    );
    for (line, col, message) in errors.iter().take(MAX_REPORTED) {
        out.push_str(&format!("ERROR [{line}:{col}] {message}\n"));
    }
    if errors.len() > MAX_REPORTED {
        out.push_str(&format!("… and {} more\n", errors.len() - MAX_REPORTED));
    }
    out.push_str("</diagnostics>");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diag(line: u64, character: u64, severity: Option<u64>, message: &str) -> Value {
        let mut d = json!({
            "range": {"start": {"line": line, "character": character}, "end": {"line": line, "character": character}},
            "message": message,
        });
        if let Some(s) = severity {
            d["severity"] = s.into();
        }
        d
    }

    #[test]
    fn only_errors_sorted_and_one_based() {
        let block = format_block(
            "rust-analyzer",
            "src/units.rs",
            &[
                diag(300, 8, Some(1), "non-exhaustive patterns"),
                diag(5, 0, Some(2), "a warning"),
                diag(6, 0, None, "no severity"),
                diag(211, 17, Some(1), "mismatched types"),
            ],
        )
        .unwrap();
        assert_eq!(
            block,
            "Errors reported by rust-analyzer for this file after the edit (fix the ones your change caused):\n\
             <diagnostics file=\"src/units.rs\">\n\
             ERROR [212:18] mismatched types\n\
             ERROR [301:9] non-exhaustive patterns\n\
             </diagnostics>"
        );
    }

    #[test]
    fn no_errors_no_block() {
        assert_eq!(format_block("x", "a.rs", &[]), None);
        assert_eq!(format_block("x", "a.rs", &[diag(1, 1, Some(2), "w")]), None);
    }

    #[test]
    fn capped_at_twenty() {
        let all: Vec<_> = (0..25).rev().map(|i| diag(i, 0, Some(1), "e")).collect();
        let block = format_block("x", "a.rs", &all).unwrap();
        assert_eq!(block.matches("ERROR [").count(), 20);
        assert!(block.contains("ERROR [1:1] e\n"));
        assert!(block.contains("ERROR [20:1] e\n"));
        assert!(!block.contains("ERROR [21:1]"));
        assert!(block.ends_with("… and 5 more\n</diagnostics>"));
    }
}
