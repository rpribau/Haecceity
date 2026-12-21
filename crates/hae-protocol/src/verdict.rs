//! The evidence verdict of a turn (`AgentEvent::TurnVerdict`, protocol 4) and the enums the
//! evidence trace shares with it (`docs/design/V0.2-ROADMAP.md` §B1, §B3, §B5).
//!
//! Serde: plain enums are snake_case strings; [`ExitStatus`] is a snake_case string for its unit
//! variants and `{"code": n}` / `{"signal": n}` for the others.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a tool call did to the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CallClass {
    /// An applied `write`/`edit`, or a `bash` call that changed the working tree.
    Change,
    /// A `bash` call that ran a program not on the look-only list.
    Run,
    /// A `bash` call of look-only programs, `glob`, `grep`, `list`.
    Look,
    /// `read`.
    Read,
    /// Every other tool.
    Other,
}

/// How a tool call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ExitStatus {
    /// The process exit code.
    Code(i32),
    /// Killed by this signal.
    Signal(i32),
    Timeout,
    /// The tool returned an error instead of an output.
    ToolError,
    /// No exit status could be read, or a filter at the end of a pipeline hid it.
    Unknown,
    /// The tool runs no process.
    NotApplicable,
}

/// The evidence class of a turn, ordered from no change to the user's own check passing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// No file was changed this turn.
    NoChange,
    /// Nothing ran after the last change.
    Unchecked,
    /// The last run after the last change failed, or the declared check failed.
    Failing,
    /// The last run after the last change passed.
    Checked,
    /// The declared check (`verify.command` or a `turn_end` hook) passed.
    Verified,
}

/// Something the turn did that the user asked to know about, independent of the class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    /// A change matched a `verify.protected` glob or a file the declared check's command names.
    ProtectedWritten,
    /// A `verify.deliverables` path does not exist at turn end.
    DeliverableMissing,
    /// `git checkout`, `restore`, `stash` or `reset` ran this turn.
    VcsRestore,
    /// The last change left language-server errors and nothing ran after it.
    LspErrorsUnresolved,
    /// An MCP tool (not marked `readOnlyHint`) or `task` ran: an effect Haecceity cannot see
    /// (VD1). It never changes the class; `Verdict::outside_calls` names the tools.
    OutsideEffect,
}

/// Why the verdict may rest on less than it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    /// Compaction dropped the calls the verdict rests on from the model's context.
    Compacted,
    /// The last run's output was truncated.
    Truncated,
    /// The working-tree scan hit its entry cap.
    TreeScanCapped,
    /// The last run's exit status was hidden by a pipeline filter.
    ExitMasked,
    /// A subagent did not complete, or its evidence was not `checked`/`verified`.
    SubagentUnknown,
    /// The trace file hit its size cap.
    TraceCapped,
    /// No working-tree observation (replay from an event stream).
    TreeUnobserved,
}

/// A tool call the verdict points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CallRef {
    pub seq: u32,
    pub step: u32,
    pub path: Option<String>,
    pub program: Option<String>,
    pub exit: Option<ExitStatus>,
}

/// The declared check that ran at turn end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CheckRef {
    /// `hook:<id>` or `verify.command`.
    pub source: String,
    pub exit: ExitStatus,
    pub duration_ms: u64,
}

/// What the harness can say about a turn from what it saw, never from what the model said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Verdict {
    pub evidence: Evidence,
    pub flags: Vec<Flag>,
    pub gaps: Vec<Gap>,
    pub last_change: Option<CallRef>,
    pub last_run: Option<CallRef>,
    pub check: Option<CheckRef>,
    /// Distinct project-relative paths changed this turn.
    pub changed_files: u32,
    /// At most 8 project-relative paths, for `ProtectedWritten` / `DeliverableMissing`.
    pub flagged_paths: Vec<String>,
    pub backoff_ms: u64,
    pub tool_timeout_ms: u64,
    pub wall_ms: u64,
    /// One line of at most 120 characters.
    pub summary: String,
    /// VD1: at most 8 paths read or looked at and programs run, in first-use order, so a
    /// `no_change` summary names what the turn looked at. Absent in protocol-4 verdicts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looked_at: Vec<String>,
    /// VD1: at most 8 tool names behind `Flag::OutsideEffect`, in first-call order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside_calls: Vec<String>,
}
