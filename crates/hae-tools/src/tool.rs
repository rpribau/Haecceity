//! The `Tool` trait and its execution context.
//!
//! Contract (frozen at 0.1; the extension point for MCP tools, plugins, skills and subagents):
//! the three methods of [`Tool`], [`ToolOutput`], the variants of [`ToolError`] and their
//! `Display` text (it is what the model reads), [`PermissionAsk`] and [`PermissionGate`]. The
//! built-in tools' names and argument names (`filePath`, `oldString`, `newString`, ...) are
//! what Nemotron was tuned on; `tests/snapshots/registry__builtin_definitions.snap` pins them,
//! so renaming one is a deliberate change.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use hae_protocol::{Todo, ToolDefinition};
use tokio_util::sync::CancellationToken;

use crate::OutputLimits;

/// A callable tool. Implementations must be cheap to clone behind `Arc` and safe to run
/// concurrently (the model may issue parallel calls).
pub trait Tool: Send + Sync {
    /// Registered name (`read`, `bash`, `<server>_<tool>`...). Equal to `definition().name`.
    fn name(&self) -> &str;

    /// Name, model-facing description and JSON Schema of the arguments.
    fn definition(&self) -> ToolDefinition;

    /// Run with already schema-validated `args`. Must observe `ctx.cancel` and return
    /// [`ToolError::Cancelled`] promptly (killing child processes) when it fires.
    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>>;
}

/// Successful tool result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolOutput {
    /// Short label for the TUI row, e.g. `src/main.rs` or `cargo test`.
    pub title: String,
    /// Text returned to the model. Built-in tools apply [`crate::truncate_output`] themselves;
    /// core applies it to MCP output.
    pub output: String,
    /// Structured data for the UI (e.g. `{"diff": ...}`), never sent to the model.
    pub metadata: serde_json::Value,
}

/// Failed tool call. `Display` is the text the model receives.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ToolError {
    /// Unknown tool, invalid JSON or schema mismatch; the model is expected to retry.
    #[error("The arguments provided to the tool are invalid: {0}")]
    InvalidArguments(String),
    /// A `deny` rule matched.
    #[error("Permission denied: {permission} {pattern}")]
    PermissionDenied { permission: String, pattern: String },
    /// The request was rejected, by the person or because nobody is there to approve it: the words
    /// say neither (T103-008). Without feedback the turn stops.
    #[error("{}", feedback.as_deref().unwrap_or("This tool call was rejected, which ended the turn."))]
    Rejected { feedback: Option<String> },
    #[error("[Tool execution was interrupted]")]
    Cancelled,
    /// Anything else (file not found, non-unique edit match, HTTP error...).
    #[error("{0}")]
    Failed(String),
}

/// What a tool wants to do, sent to [`PermissionGate::ask`] (core adds ids and session).
#[derive(Debug, Clone, PartialEq)]
pub struct PermissionAsk {
    /// A `hae_protocol::keys` constant or an MCP tool name.
    pub permission: String,
    pub patterns: Vec<String>,
    pub always: Vec<String>,
    pub metadata: serde_json::Value,
}

/// The file `write` or `edit` is about to replace, as it opened it (docs/design/REWIND.md §11.4).
pub struct Replaced<'a> {
    /// The real path of what was opened.
    pub real: &'a Path,
    pub existed: bool,
    /// The file has more than one name (a hard link).
    pub linked: bool,
    /// Unix permission bits of the opened file.
    pub mode: Option<u32>,
    /// Its bytes, empty when it did not exist; `None`: it could not be read.
    pub bytes: Option<&'a [u8]>,
}

/// Permission decision point, implemented by core.
pub trait PermissionGate: Send + Sync {
    /// Resolve against the rules; may wait for the user. `Ok(())` = proceed; otherwise
    /// [`ToolError::PermissionDenied`] or [`ToolError::Rejected`].
    fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>>;

    /// The session's model reads images, so `read` may attach one to its result (T76-001).
    fn reads_images(&self) -> bool {
        false
    }

    /// Environment changes for a process the call starts in `dir` once its asks are through
    /// (`None`: removed): plan mode's git hardening, which pins git to the repository of that
    /// folder (T49-009, T108-001), and the session mark (T49-014).
    fn child_env(&self, _dir: &Path) -> Vec<(std::ffi::OsString, Option<std::ffi::OsString>)> {
        Vec::new()
    }

    /// The `.env` files the command this call starts may read once its asks are through (T95-001);
    /// with the isolation on, the kernel keeps every other one from it.
    fn env_reads(&self) -> hae_config::child::EnvReads {
        hae_config::child::EnvReads::Allowed(Vec::new())
    }

    /// Whether [`Self::ask`] would put this request to the person as the rules are now; `Err` where
    /// they deny it. Nothing is asked. A gate without rules says no, so nothing is left unasked for
    /// its sake.
    fn would_ask(&self, _request: &PermissionAsk) -> Result<bool, ToolError> {
        Ok(false)
    }

    /// Asked with [`Self::ask`]'s `read` request before an error quotes a file the call opened
    /// for something else (T95-001); an ordinary file raises no question. The engine's gate judges
    /// it; a gate without rules has nothing to say.
    fn ask_quote(&self, _read: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        Box::pin(async { Ok(()) })
    }

    /// `write` and `edit` call this after their asks passed and before they write, with the file
    /// as they opened it (REWIND.md D6). A gate that keeps nothing does nothing.
    fn before_write<'a>(&'a self, _file: Replaced<'a>) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// After the write: what was written. Not called when the write failed or was cut.
    fn after_write<'a>(&'a self, _real: &'a Path, _bytes: &'a [u8]) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// Everything a tool may use besides its arguments. Cloned per call.
#[derive(Clone)]
pub struct ToolContext {
    pub session_id: String,
    pub call_id: String,
    /// Paths outside this need the `external_directory` permission.
    pub project_root: PathBuf,
    /// Base for relative paths and the default `bash` workdir.
    pub cwd: PathBuf,
    /// A chat with no folder (SIDEBAR.md §3): `project_root` is Haecceity's own empty folder, `cwd`
    /// the home. Every folder is outside, and nothing walks the whole home.
    pub no_project: bool,
    pub cancel: CancellationToken,
    pub permissions: Arc<dyn PermissionGate>,
    /// The session todo list (`todowrite` replaces it; core emits `TodosUpdated`).
    pub todos: Arc<Mutex<Vec<Todo>>>,
    pub limits: OutputLimits,
    /// Where truncated outputs are written in full.
    pub spill_dir: PathBuf,
}
