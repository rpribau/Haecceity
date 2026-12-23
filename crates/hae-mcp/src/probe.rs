//! `hae mcp get --probe` and `hae mcp test` (MC4): start one server, wait for its
//! first status, read its tools and instructions, stop it. Built on [`McpManager`] only, so a
//! probe connects, classifies failures and captures stderr exactly as a session does.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use hae_config::McpServerConfig;
use hae_protocol::McpStatus;
use tokio::sync::mpsc;

use crate::{McpManager, timeouts};

/// What one probe found. Text from the server (`tools`, `instructions`) is as the server sent
/// it: escape it before showing it.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    /// `Connected`, `Failed` (with its cause and escaped stderr) or `NeedsAuth`.
    pub status: McpStatus,
    /// `(model-visible name, description)` of each tool, sorted by name.
    pub tools: Vec<(String, String)>,
    pub instructions: Option<String>,
}

/// Start `server` (enabled, whatever its config says: the user named it), wait for its first
/// final status within its startup timeout, then shut it down. `hidden_env` is removed from a
/// local server's environment as in a session (the API keys). `outside`: the names the person
/// listed in `isolation.outside`, started as the session would (T60-008).
pub async fn probe(
    name: &str,
    mut server: McpServerConfig,
    hidden_env: Vec<String>,
    outside: Vec<String>,
    root: PathBuf,
) -> Probe {
    server.set_enabled(true);
    let (startup, _) = timeouts(&server);
    let (tx, mut rx) = mpsc::unbounded_channel();
    // Your own sign-in is used (a project server is never probed).
    let manager = McpManager::start_outside(
        BTreeMap::from([(name.to_owned(), server)]),
        hidden_env,
        outside,
        vec![root],
        tx,
        None,
        crate::auth::Auth::user(hae_config::data_dir().as_deref()),
    );
    // The manager reports `Failed` itself at the startup deadline; the margin covers the
    // stderr drain after a failure.
    let settled = tokio::time::timeout(startup + Duration::from_secs(2), async {
        while let Some((_, status)) = rx.recv().await {
            if status != McpStatus::Connecting {
                return;
            }
        }
    })
    .await;
    let status = manager
        .statuses()
        .remove(name)
        .filter(|_| settled.is_ok())
        .unwrap_or(McpStatus::Connecting);
    let mut tools: Vec<(String, String)> = manager
        .tools()
        .iter()
        .map(|t| (t.name().to_owned(), t.definition().description))
        .collect();
    tools.sort();
    let instructions = manager.instructions().into_iter().next().map(|(_, t)| t);
    manager.shutdown().await;
    Probe {
        status,
        tools,
        instructions,
    }
}
