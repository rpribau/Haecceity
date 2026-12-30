use std::path::PathBuf;

/// Engine-level failure (surfaced as `TurnEnd::Failed` or at startup).
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Config(#[from] hae_config::ConfigError),
    #[error(transparent)]
    Provider(#[from] hae_provider::ProviderError),
    /// T141-003: a template that writes `` !$1`…` `` would let an argument make a shell part.
    #[error(
        "not run: its template builds a !`…` shell part out of an argument (such as !$1`…`); \
         write the shell part as !`…`"
    )]
    ArgumentShell,
    #[error("unknown agent {0}")]
    UnknownAgent(String),
    /// The agent exists but cannot be the main agent (a subagent, or hidden).
    #[error("agent {name} is {kind} and cannot be the primary agent; primary agents: {primary}")]
    NotPrimary {
        name: String,
        kind: &'static str,
        primary: String,
    },
    #[error("session {0} not found")]
    SessionNotFound(String),
    /// Its file changed each time it was read ([`crate::SessionStore::retitle`]).
    #[error("the chat is being written by another program: rename it there")]
    SessionBusy,
    /// The file was written by a newer `hae`; it is refused rather than half-read.
    #[error(
        "{path}: session format version {found} is newer than this hae reads ({known}); \
         upgrade hae to resume it"
    )]
    SessionFormat {
        path: PathBuf,
        found: u64,
        known: u32,
    },
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}
