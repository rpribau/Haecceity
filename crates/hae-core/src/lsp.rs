//! LSP diagnostics after `edit`/`write` (docs/design/V0.1-EXTENSIONS.md §B7): the engine's
//! side of `hae-lsp`. Off unless `lsp.enabled`; a server a project layer configures starts
//! only while the trust state approves its definition (TR2): nothing asks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use hae_config::{Config, LspServerConfig};
use hae_lsp::{Approve, LspConfig, LspManager, LspStatus};
use hae_protocol::keys;
use hae_tools::PermissionAsk;
use tokio_util::sync::CancellationToken;

use crate::trust_state::{Candidate, Status, TrustState};
use crate::trust_store::TrustContext;

/// `(id, availability)` of every LSP server id, built-in and configured, for `hae extensions`.
/// Nothing is started.
pub fn lsp_statuses(config: &Config, project_root: &Path) -> Vec<(String, String)> {
    let settings = LspConfig {
        wait_ms: config.lsp.wait_ms,
        servers: config.lsp.servers.clone(),
        hidden_env: Vec::new(),
        outside: Vec::new(),
    };
    let never: Approve = Arc::new(|_: &str, _: &[String]| Box::pin(async { false }));
    LspManager::new(settings, project_root, never)
        .statuses()
        .into_iter()
        .map(|(id, status)| {
            let status = match status {
                _ if !config.lsp.enabled => {
                    "off (the web page turns it on: Settings › Code helpers)".to_owned()
                }
                LspStatus::Disabled => "disabled".to_owned(),
                LspStatus::Available => "enabled (on PATH)".to_owned(),
                LspStatus::NotOnPath => "disabled (not on PATH)".to_owned(),
                LspStatus::NotInstalled => "disabled (not installed)".to_owned(),
                LspStatus::Failed { error } => format!("failed: {error}"),
                other => format!("{other:?}"),
            };
            (id, status)
        })
        .collect()
}

pub(crate) struct Lsp {
    manager: LspManager,
    /// The project servers' configs and the commands their starts asked for, to rebuild the
    /// trust item when the user decides on it.
    servers: BTreeMap<String, LspServerConfig>,
    project_servers: BTreeSet<String>,
    started: Arc<Mutex<BTreeMap<String, Vec<String>>>>,
    ctx: Arc<TrustContext>,
    /// Server ids whose failure was already reported.
    reported: Mutex<BTreeSet<String>>,
}

impl Lsp {
    /// `None` when `lsp.enabled` is off: no manager, no process, nothing added to results.
    pub(crate) fn new(
        config: &Config,
        project_root: &Path,
        project_servers: BTreeSet<String>,
        key_names: &BTreeSet<String>,
        trust: Arc<TrustState>,
        ctx: Arc<TrustContext>,
    ) -> Option<Self> {
        if !config.lsp.enabled {
            return None;
        }
        let settings = LspConfig {
            wait_ms: config.lsp.wait_ms,
            servers: config.lsp.servers.clone(),
            hidden_env: key_names.iter().cloned().collect(),
            outside: (config.isolation).outside_of(
                "lsp",
                config.lsp.servers.keys(),
                &project_servers,
            ),
        };
        let servers = config.lsp.servers.clone();
        let started: Arc<Mutex<BTreeMap<String, Vec<String>>>> = Arc::default();
        let approve: Approve = {
            let (servers, project, started, ctx) = (
                servers.clone(),
                project_servers.clone(),
                started.clone(),
                ctx.clone(),
            );
            Arc::new(move |id: &str, command: &[String]| {
                let candidate = project.contains(id).then(|| {
                    started
                        .lock()
                        .unwrap()
                        .insert(id.to_owned(), command.to_vec());
                    lsp_candidate(&ctx, &servers, id, command)
                });
                let trust = trust.clone();
                Box::pin(async move {
                    match candidate {
                        Some(candidate) => trust.check(&candidate).await == Status::Approved,
                        None => true,
                    }
                })
            })
        };
        Some(Self {
            manager: LspManager::new(settings, project_root, approve),
            servers,
            project_servers,
            started,
            ctx,
            reported: Mutex::default(),
        })
    }

    /// Project server `id` as a trust item, once a start of it was tried (for `Op::TrustDecide`).
    pub(crate) fn candidate(&self, id: &str) -> Option<Candidate> {
        if !self.project_servers.contains(id) {
            return None;
        }
        let command = self.started.lock().unwrap().get(id)?.clone();
        Some(lsp_candidate(&self.ctx, &self.servers, id, &command))
    }

    /// A start of `id` that was refused may be tried again (it was approved since).
    pub(crate) fn reset(&self, id: &str) {
        self.manager.reset(id);
        self.reported.lock().unwrap().remove(id);
    }

    /// After an applied `edit`/`write`: append the server's error block to `output`. Returns
    /// one message per server newly failed, for an `Error` event each.
    pub(crate) async fn after_write(
        &self,
        tool: &str,
        metadata: &serde_json::Value,
        output: &mut String,
        cancel: &CancellationToken,
    ) -> Vec<String> {
        let tool = tool.to_lowercase();
        let Some(path) = metadata["filepath"].as_str() else {
            return Vec::new();
        };
        if !matches!(tool.as_str(), "edit" | "write") {
            return Vec::new();
        }
        if let Some(block) = self
            .manager
            .diagnostics_after_write(Path::new(path), cancel)
            .await
        {
            output.push_str("\n\n");
            output.push_str(&block);
        }
        let mut reported = self.reported.lock().unwrap();
        self.manager
            .statuses()
            .into_iter()
            .filter_map(|(id, status)| match status {
                LspStatus::Failed { error } if reported.insert(id.clone()) => Some(format!(
                    "LSP {id} failed: {error}; no diagnostics from it this session"
                )),
                _ => None,
            })
            .collect()
    }

    /// Stop one running server; see [`LspManager::stop`].
    pub(crate) async fn stop(&self, id: &str) -> bool {
        self.manager.stop(id).await
    }

    pub(crate) async fn shutdown(&self) {
        self.manager.shutdown().await;
    }
}

/// Project LSP server `id`, started as `command`, as a trust item with its ask.
pub(crate) fn lsp_candidate(
    ctx: &TrustContext,
    servers: &BTreeMap<String, LspServerConfig>,
    id: &str,
    command: &[String],
) -> Candidate {
    let server = servers.get(id).cloned().unwrap_or_default();
    let mut ask = PermissionAsk {
        permission: keys::PROJECT_CODE.to_owned(),
        patterns: vec![command.join(" ")],
        always: vec![command.join(" ")],
        metadata: serde_json::json!({
            "kind": "lsp",
            "server": id,
            "command": command,
            "env": server.env,
            "extensions": server.extensions,
            "initialization": server.initialization,
        }),
    };
    let key = format!("lsp.servers.{id}");
    crate::run::add_origin(&mut ask.metadata, &key, &ctx.env_reads, &ctx.origins);
    Candidate::new(ctx.lsp(id, &server, command), ask)
}
