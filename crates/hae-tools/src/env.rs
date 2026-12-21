//! Environment variables no process hae starts may inherit (T30-004).

use std::collections::BTreeSet;
use std::sync::Mutex;

/// Always hidden: `HAE_CONFIG_CONTENT` holds the whole config, which may contain a literal
/// API key; the team clone's askpass host and one-time ticket are git's alone (T48-016,
/// `hae_team::repo::ASKPASS_ENV` and `ASKPASS_TICKET_ENV`).
const ALWAYS: [&str; 4] = [
    "HAE_CONFIG_CONTENT",
    // the old name, still read for one release (hae_config::legacy)
    "SENTINEL_CONFIG_CONTENT",
    "HAE_GIT_ASKPASS",
    "HAE_GIT_ASKPASS_TICKET",
];

static HIDDEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Adds variable names (the key's: `LoadedConfig::key_names` and `api_key_env`) to the set every
/// child process loses. Process-wide and only growing: a name hidden for one session stays hidden.
pub fn hide_from_children(names: impl IntoIterator<Item = String>) {
    HIDDEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend(names);
}

/// The names to remove from a child's environment: those added with [`hide_from_children`]
/// and the [`ALWAYS`] ones. Every spawn site (bash and its background jobs, command
/// substitutions, hooks, MCP and LSP servers) removes them.
pub fn hidden_from_children() -> Vec<String> {
    let mut names = HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    names.extend(ALWAYS.map(str::to_owned));
    names.into_iter().collect()
}
