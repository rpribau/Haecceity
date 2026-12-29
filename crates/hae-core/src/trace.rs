//! Evidence trace (docs/design/V0.2-ROADMAP.md §B1, §B2): the harness's own typed record of a
//! session, one JSON line per record in `<data_dir>/traces/<session>.jsonl`, appended as it
//! happens. Classes, paths, programs, exit statuses and a redacted command: no tool output, model
//! text, prompt or diff. A subagent's records go into its parent's file with `child` set.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use hae_protocol::{AgentEvent, Evidence, PermissionReply, RewindWhat, Verdict};

use crate::checkpoints::Checkpoints;
use crate::permission::wildcard_match;
use serde::{Deserialize, Serialize};

/// `v` of the header line; bump when a record changes shape.
pub const TRACE_FORMAT_VERSION: u32 = 1;
/// Past this size `Call`, `Hook` and `Reminder` records are no longer appended.
pub const MAX_TRACE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_PATHS: usize = 32;
const MAX_PROGRAMS: usize = 16;
const MAX_COMMAND: usize = 256;
/// Records kept for the compaction digest (the session's changes, runs and checks), per writer:
/// the parent is one, each subagent another, so none pushes another's out (SUBAGENTS §6.4).
const MAX_DIGEST_RECORDS: usize = 256;
/// Working-tree scan budget per `bash` call (§B2).
pub const SCAN_MAX_ENTRIES: usize = 20_000;
pub const SCAN_MAX_TIME: Duration = Duration::from_millis(250);
/// The budget of the search for `protected` files, wider: a miss there loses a flag.
const PROTECTED_MAX_TIME: Duration = Duration::from_secs(2);
/// Directories the scan never enters (plus `verify.ignore` and `build/CMakeFiles`).
const SKIPPED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
    ".cache",
    "dist",
    // Each writes itself a `.gitignore` of `*`, which would turn the ignore rules off (T75-004).
    ".pytest_cache",
    ".ruff_cache",
    ".mypy_cache",
];
/// Programs that look at or move files but check nothing: a `bash` call of only these is `Look`.
pub const LOOK_ONLY: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "stat",
    "file",
    "which",
    "md5sum",
    "sha256sum",
    "echo",
    "printf",
    "rm",
    "cp",
    "mv",
    "mkdir",
    "touch",
    "chmod",
    "pwd",
    "find",
    "grep",
    "rg",
    "diff",
    "cmp",
    "xxd",
    "od",
    "strings",
    "du",
    "df",
    "ps",
    "sleep",
    "true",
    "false",
    "test",
    "[",
    "realpath",
    "readlink",
    "cd",
    "export",
    "env",
    "date",
    "tee",
    "sed",
    "awk",
    "cut",
    "sort",
    "uniq",
    "tr",
    "ln",
    "basename",
    "dirname",
];
/// A pipeline ending in one of these reports the filter's status, not the program's.
const MASKING: &[&str] = &[
    "head", "tail", "grep", "rg", "sed", "awk", "cut", "sort", "uniq", "wc", "tee",
];
/// `programs` of a command the bash analysis could not read.
pub const UNPARSED_PROGRAM: &str = "<unparsed>";
/// A path outside the project root.
pub const OUTSIDE: &str = hae_knowledge::OUTSIDE;
const REDACTED: &str = "<redacted>";

pub use hae_protocol::{CallClass, ExitStatus};

/// First line of a trace file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceHeader {
    pub v: u32,
    pub session: String,
    pub model: String,
    pub agent: String,
    pub protocol_version: u32,
    pub started_at: u64,
}

/// Files whose modification time moved during a `bash` call.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TreeDelta {
    /// Project-relative, sorted, at most 32.
    pub changed: Vec<String>,
    /// How many changed, exact up to the scan budget.
    pub count: u32,
    /// The scan stopped at its budget: `count` is a lower bound.
    pub capped: bool,
}

/// The records of the turns that are still in the chat (docs/design/REWIND.md §6.2), its `rewind`
/// and `redo` records too. Every reader but `/knowledge forget` and `hae trace show` takes these.
pub fn standing(records: Vec<TraceRecord>) -> Vec<TraceRecord> {
    let left = left(&records);
    (records.into_iter().zip(left))
        .filter_map(|(record, left)| (!left).then_some(record))
        .collect()
}

/// Of each record whether its turn left the chat: a fold in order. A `rewind` takes the standing
/// records of the turns from its number on and remembers them as one set; a `redo` gives the
/// newest set back; a turn with a message ends Redo. A turn without one is a refused command,
/// which leaves the chat, and so Redo, as it was.
pub fn left(records: &[TraceRecord]) -> Vec<bool> {
    let mut left = vec![false; records.len()];
    let mut taken: Vec<Vec<usize>> = Vec::new();
    for (i, record) in records.iter().enumerate() {
        match record {
            TraceRecord::Rewind { from, what, .. } => {
                let set: Vec<usize> = match what {
                    RewindWhat::Files => Vec::new(),
                    _ => (0..i)
                        .filter(|&r| !left[r] && !records[r].marks() && records[r].turn() >= *from)
                        .collect(),
                };
                set.iter().for_each(|&r| left[r] = true);
                taken.push(set);
            }
            TraceRecord::Redo { .. } => {
                (taken.pop().into_iter().flatten()).for_each(|r| left[r] = false);
            }
            TraceRecord::Turn {
                child: None,
                message: Some(_),
                ..
            } => taken.clear(),
            _ => {}
        }
    }
    left
}

impl TraceRecord {
    /// The top-level turn the record is of.
    pub fn turn(&self) -> u32 {
        match self {
            Self::Turn { turn, .. }
            | Self::Call { turn, .. }
            | Self::Hook { turn, .. }
            | Self::Reminder { turn, .. }
            | Self::Compaction { turn, .. }
            | Self::Subagent { turn, .. }
            | Self::Check { turn, .. }
            | Self::Verdict { turn, .. }
            | Self::Note { turn, .. }
            | Self::Rewind { turn, .. }
            | Self::Redo { turn, .. } => *turn,
        }
    }

    /// A going-back or a redo: of the chat, not of a turn.
    fn marks(&self) -> bool {
        matches!(self, Self::Rewind { .. } | Self::Redo { .. })
    }
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// One line after the header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TraceRecord {
    Turn {
        turn: u32,
        ts: u64,
        child: Option<String>,
        /// The index in the session's messages of the turn's first message (0.3.2). Absent for a
        /// refused command, which has none, and for a subagent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<u32>,
    },
    Call {
        turn: u32,
        step: u32,
        seq: u32,
        call_id: String,
        tool: String,
        class: CallClass,
        /// Project-relative written, edited or read paths, at most 32.
        paths: Vec<String>,
        /// bash only: program of each simple command, at most 16.
        programs: Vec<String>,
        /// bash only: the command, redacted, at most 256 characters.
        command: Option<String>,
        exit: ExitStatus,
        error_text: bool,
        truncated: bool,
        duration_ms: u64,
        /// bash only.
        tree: Option<TreeDelta>,
        /// Errors in the LSP block appended to this result.
        lsp_errors: u32,
        child: Option<String>,
        /// VD1: an MCP tool not marked `readOnlyHint`, or `task`, that ran ([`outside_effect`]).
        /// Absent (false) in traces written before it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        outside: bool,
    },
    Hook {
        turn: u32,
        step: u32,
        id: String,
        event: String,
        exit_code: Option<i32>,
        outcome: String,
        duration_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child: Option<String>,
    },
    Reminder {
        turn: u32,
        step: u32,
        /// The `ReminderKind` (§B1 names it `kind`, which is the record tag).
        reminder: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child: Option<String>,
    },
    Compaction {
        turn: u32,
        step: u32,
        auto: bool,
        /// Call records up to this `seq` left the model's context.
        dropped_through_seq: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child: Option<String>,
    },
    Subagent {
        turn: u32,
        step: u32,
        call_id: String,
        session: String,
        /// The child's `TurnEnd` tag.
        end: String,
        /// The child's verdict class; `None` when its turn got none (it did not complete).
        evidence: Option<Evidence>,
        /// SUBAGENTS SA0 (§9.3, additive under trace 1): filled by SA2 to SA4; absent when unset.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        read_only: bool,
        /// `"person"` for `/task`; absent for the model.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        steps: u32,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        prompt_tokens: u64,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        completion_tokens: u64,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        seconds: u64,
        /// `"timeout"` or `"budget"`: a cap stopped the child.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut: Option<String>,
    },
    /// The declared check that ran at turn end (`hook:<id>` or `verify.command`).
    Check {
        turn: u32,
        source: String,
        exit: ExitStatus,
        duration_ms: u64,
    },
    /// The turn's verdict (§B3), a subagent's with `child` set.
    Verdict {
        turn: u32,
        /// The `TurnEnd` tag.
        end: String,
        verdict: Verdict,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child: Option<String>,
    },
    Note {
        turn: u32,
        text: String,
    },
    /// The person went back (0.3.2, REWIND.md §6.2): unless `what` is `files`, every earlier
    /// top-level turn numbered `from` or higher has left the chat ([`standing`]). `turn` is
    /// `from - 1`; `cut` the index of the first message that left.
    Rewind {
        turn: u32,
        from: u32,
        cut: u32,
        what: RewindWhat,
        turns: u32,
        back: u32,
        left: u32,
        ts: u64,
    },
    /// `/redo`: what the newest `rewind` took stands again.
    Redo {
        turn: u32,
        from: u32,
        ts: u64,
    },
}

/// The open trace of a top-level session, shared with its subagents.
pub struct Trace {
    path: PathBuf,
    header: TraceHeader,
    state: Mutex<State>,
    /// Says when the chat was taken back in another window (D22).
    guard: OnceLock<Arc<Checkpoints>>,
}

#[derive(Default)]
struct State {
    file: Option<File>,
    bytes: u64,
    /// Turn number of the latest top-level turn.
    turn: u32,
    /// `seq` of the latest `Call` record.
    seq: u32,
    capped: bool,
    /// A write failed, or there is no file (`verify.trace` off): nothing is written.
    dead: bool,
    /// Every record of the running top-level turn, the verdict's input; kept past the cap.
    records: Vec<TraceRecord>,
    /// The session's last change, run and check records, the compaction digest's input.
    digest: VecDeque<TraceRecord>,
    /// The model the header names when it is written ([`Trace::set_model`]).
    model: Option<String>,
}

impl State {
    fn remember(&mut self, record: &TraceRecord) {
        if crate::compaction::in_digest(record) {
            let writer = crate::run::record_child(record);
            let own = |r: &TraceRecord| crate::run::record_child(r) == writer;
            if self.digest.iter().filter(|r| own(r)).count() == MAX_DIGEST_RECORDS
                && let Some(oldest) = self.digest.iter().position(own)
            {
                self.digest.remove(oldest);
            }
            self.digest.push_back(record.clone());
        }
    }
}

impl Trace {
    /// The trace at `path`, created with `header` at the first record. A resumed session's file
    /// is appended to, its turn and call numbering continued.
    pub fn new(path: PathBuf, header: TraceHeader) -> Self {
        let mut state = State::default();
        let mut records = Vec::new();
        if let Ok(file) = File::open(&path) {
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                state.bytes += line.len() as u64 + 1;
                let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
                    continue;
                };
                let number = |key| value[key].as_u64().unwrap_or(0) as u32;
                let turn = number("turn");
                state.seq = state.seq.max(number("seq"));
                match serde_json::from_value(value) {
                    Ok(record) => records.push(record),
                    // A newer version's record still counts its turn.
                    Err(_) => state.turn = state.turn.max(turn),
                }
            }
            // A number that left is the next turn's (REWIND.md D5).
            for record in standing(records) {
                state.turn = state.turn.max(record.turn());
                state.remember(&record);
            }
            state.capped = state.bytes >= MAX_TRACE_BYTES;
        }
        Self {
            path,
            header,
            state: Mutex::new(state),
            guard: OnceLock::new(),
        }
    }

    /// A trace kept only in memory for the verdict: `verify.trace` off, `verify.report` on.
    pub(crate) fn in_memory(header: TraceHeader) -> Self {
        let trace = Self::new(PathBuf::new(), header);
        crate::run::lock(&trace.state).dead = true;
        trace
    }

    /// Nothing more is written once another window went back in the chat.
    pub(crate) fn guard(&self, checkpoints: Arc<Checkpoints>) {
        let _ = self.guard.set(checkpoints);
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Number of the running top-level turn (0 before the first).
    pub fn turn(&self) -> u32 {
        crate::run::lock(&self.state).turn
    }

    /// The model the header names: the engine calls it as each top-level turn starts, so a model
    /// picked after the engine started (`Op::SetModel`, the TUI's picker) is the one the header
    /// says, not the configured default the session was opened with. Only the first turn's call
    /// counts: the header is written once, with the first record.
    pub(crate) fn set_model(&self, model: &str) {
        crate::run::lock(&self.state).model = Some(model.to_owned());
    }

    /// Start a top-level turn; returns its number.
    pub(crate) fn begin_turn(&self) -> u32 {
        let mut state = crate::run::lock(&self.state);
        state.turn += 1;
        state.records.clear();
        state.turn
    }

    /// No file holds this trace, so the engine cannot open it again.
    pub(crate) fn only_in_memory(&self) -> bool {
        self.path.as_os_str().is_empty()
    }

    /// The chat of a trace [`Trace::only_in_memory`] now ends with the turn `last`; after a
    /// going-back the digest loses the turns after it. A redo does not give them to the digest again.
    pub(crate) fn ends_at(&self, last: u32) {
        let mut state = crate::run::lock(&self.state);
        state.turn = last;
        state.digest.retain(|r| r.turn() <= last);
    }

    /// The records of the running top-level turn so far, its subagents' included.
    pub(crate) fn turn_records(&self) -> Vec<TraceRecord> {
        crate::run::lock(&self.state).records.clone()
    }

    /// The session's last change, run and check records (its subagents' included), oldest first.
    pub(crate) fn digest_records(&self) -> Vec<TraceRecord> {
        crate::run::lock(&self.state)
            .digest
            .iter()
            .cloned()
            .collect()
    }

    /// `seq` for the next `Call` record.
    pub(crate) fn next_seq(&self) -> u32 {
        let mut state = crate::run::lock(&self.state);
        state.seq += 1;
        state.seq
    }

    /// `seq` of the latest `Call` record.
    pub(crate) fn last_seq(&self) -> u32 {
        crate::run::lock(&self.state).seq
    }

    /// Whether the file reached [`MAX_TRACE_BYTES`] (verdicts carry a gap from then on).
    pub fn capped(&self) -> bool {
        crate::run::lock(&self.state).capped
    }

    /// Append `record` as one line. Never fails the turn: a write error is logged once and ends
    /// tracing for the session.
    pub(crate) fn append(&self, record: &TraceRecord) {
        let mut state = crate::run::lock(&self.state);
        state.records.push(record.clone());
        state.remember(record);
        let stale = |c: &Arc<Checkpoints>| c.stale(&self.header.session);
        if state.dead || self.guard.get().is_some_and(stale) {
            return;
        }
        let droppable = matches!(
            record,
            TraceRecord::Call { .. } | TraceRecord::Hook { .. } | TraceRecord::Reminder { .. }
        );
        if droppable && state.bytes >= MAX_TRACE_BYTES {
            if !state.capped {
                state.capped = true;
                let turn = state.turn;
                let note = TraceRecord::Note {
                    turn,
                    text: format!(
                        "trace capped at {} MiB: call, hook and reminder records are no longer written",
                        MAX_TRACE_BYTES / 1024 / 1024
                    ),
                };
                self.write(&mut state, &note);
            }
            return;
        }
        self.write(&mut state, record);
    }

    fn write(&self, state: &mut State, record: &TraceRecord) {
        let result = (|| {
            if state.file.is_none() {
                if let Some(dir) = self.path.parent() {
                    std::fs::create_dir_all(dir)?;
                    // T61-008: the traces are the person's own: `0700`, files `0600`.
                    crate::session::private(dir, 0o700);
                }
                let mut options = std::fs::OpenOptions::new();
                options.create(true).append(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                let file = options.open(&self.path)?;
                crate::session::private(&self.path, 0o600);
                state.file = Some(file);
                if state.bytes == 0 {
                    let header = TraceHeader {
                        model: (state.model.clone()).unwrap_or_else(|| self.header.model.clone()),
                        ..self.header.clone()
                    };
                    let mut line = serde_json::to_string(&header)?;
                    line.push('\n');
                    state.file.as_mut().unwrap().write_all(line.as_bytes())?;
                    state.bytes += line.len() as u64;
                }
            }
            let mut line = serde_json::to_string(record)?;
            line.push('\n');
            state.file.as_mut().unwrap().write_all(line.as_bytes())?;
            state.bytes += line.len() as u64;
            Ok::<_, std::io::Error>(())
        })();
        if let Err(e) = result {
            tracing::warn!(path = %self.path.display(), error = %e, "cannot write the trace; tracing stops for this session");
            state.dead = true;
        }
    }
}

/// What [`Trace::from_events`] keeps between events.
#[derive(Default)]
struct Replay {
    turns: Vec<Vec<TraceRecord>>,
    seq: u32,
    /// Step of the top-level turn, and of each child session.
    steps: HashMap<Option<String>, u32>,
    started: HashMap<String, (String, serde_json::Value)>,
    /// Permission request id → its tool call.
    requests: HashMap<String, String>,
    /// Calls that never ran: rejected, or blocked by a `pre_tool` hook.
    declined: HashSet<String>,
    compaction_auto: bool,
    /// Child session → its verdict class, from its `turn_verdict`.
    child_evidence: HashMap<String, Evidence>,
}

impl Trace {
    /// The records of each top-level turn of a `--format json` event stream (protocol ≥ 1), as
    /// the engine would have written them (§B1 "Replay"), for [`crate::judge`]. A stream has no
    /// working-tree delta: a `bash` call is a change only when its command writes a file by shell
    /// syntax ([`shell_writes`]), and every verdict from it lacks `Gap::TreeUnobserved` until the
    /// caller adds it. Paths are made relative to `root` when given (a shell write outside it is
    /// not a change, as the tree scan would not see it), else kept as written. Times are 0. A
    /// `turn_verdict` already in the stream is not read, except a child's evidence.
    pub fn from_events(events: &[AgentEvent], root: Option<&Path>) -> Vec<Vec<TraceRecord>> {
        let mut replay = Replay::default();
        for event in events {
            replay.event(event, None, root);
        }
        replay.turns
    }

    /// A trace file's records split into top-level turns (each starts at a `turn` record without
    /// `child`); records before the first turn, and those of turns that left the chat, are dropped.
    pub fn turns(records: Vec<TraceRecord>) -> Vec<Vec<TraceRecord>> {
        let mut turns: Vec<Vec<TraceRecord>> = Vec::new();
        for record in standing(records) {
            match (&record, turns.last_mut()) {
                (TraceRecord::Turn { child: None, .. }, _) => turns.push(vec![record]),
                (_, Some(turn)) => turn.push(record),
                (_, None) => {}
            }
        }
        turns
    }
}

impl Replay {
    fn push(&mut self, record: TraceRecord) {
        match self.turns.last_mut() {
            Some(turn) => turn.push(record),
            None => self.turns.push(vec![record]),
        }
    }

    fn turn(&self) -> u32 {
        self.turns.len().max(1) as u32
    }

    /// `child`: the parent's call id and the child's session, for an event a subagent emitted.
    fn event(&mut self, event: &AgentEvent, child: Option<(&str, &str)>, root: Option<&Path>) {
        let session = child.map(|(_, s)| s.to_owned());
        let step = self.steps.get(&session).copied().unwrap_or(0);
        let turn = self.turn();
        match event {
            AgentEvent::TurnStarted => {
                if child.is_none() {
                    self.turns.push(Vec::new());
                }
                self.steps.insert(session.clone(), 0);
                self.push(TraceRecord::Turn {
                    turn: self.turn(),
                    ts: 0,
                    child: session,
                    message: None,
                });
            }
            AgentEvent::StepStarted { step } => {
                self.steps.insert(session, *step);
            }
            AgentEvent::ToolCallStarted { call } => {
                let args = serde_json::from_str(&call.arguments).unwrap_or_default();
                self.started
                    .insert(call.id.clone(), (call.name.clone(), args));
            }
            AgentEvent::PermissionRequested { request } => {
                if let Some(call) = &request.tool_call_id {
                    self.requests.insert(request.id.clone(), call.clone());
                }
            }
            AgentEvent::PermissionResolved {
                request_id,
                reply: PermissionReply::Reject { .. },
            } => {
                if let Some(call) = self.requests.get(request_id) {
                    self.declined.insert(call.clone());
                }
            }
            AgentEvent::ToolCallFinished {
                call_id,
                output,
                is_error,
                metadata,
                ..
            } => {
                let (tool, args) = self.started.remove(call_id).unwrap_or_default();
                self.seq += 1;
                // The child's record came first (its `TurnFinished`); `read_only` is in the call's.
                for child in metadata["children"].as_array().into_iter().flatten() {
                    for r in self.turns.iter_mut().flatten() {
                        if let TraceRecord::Subagent {
                            call_id: id,
                            session,
                            read_only,
                            ..
                        } = r
                            && id == call_id
                            && child["session"] == session.as_str()
                        {
                            *read_only = child["read_only"] == true;
                        }
                    }
                }
                let record = replay_call(ReplayCall {
                    turn,
                    step,
                    seq: self.seq,
                    call_id,
                    tool,
                    args: &args,
                    output,
                    is_error: *is_error,
                    declined: self.declined.contains(call_id),
                    metadata,
                    root,
                    child: session,
                });
                self.push(record);
            }
            AgentEvent::HookFinished {
                id,
                event,
                tool_call_id,
                exit_code,
                duration_ms,
                outcome,
            } => {
                if let Some(call) = tool_call_id
                    && event == "pre_tool"
                    && outcome == "block"
                {
                    self.declined.insert(call.clone());
                }
                self.push(TraceRecord::Hook {
                    turn,
                    step,
                    id: id.clone(),
                    event: event.clone(),
                    exit_code: *exit_code,
                    outcome: outcome.clone(),
                    duration_ms: *duration_ms,
                    child: session,
                });
            }
            AgentEvent::Reminder { kind } => self.push(TraceRecord::Reminder {
                turn,
                step,
                reminder: serde_json::to_value(kind)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                child: session,
            }),
            AgentEvent::CompactionStarted { auto } => self.compaction_auto = *auto,
            AgentEvent::CompactionFinished => self.push(TraceRecord::Compaction {
                turn,
                step,
                auto: self.compaction_auto,
                dropped_through_seq: self.seq,
                child: session,
            }),
            AgentEvent::TurnVerdict { verdict } => {
                if let Some(session) = session {
                    self.child_evidence.insert(session, verdict.evidence);
                }
            }
            AgentEvent::TurnFinished { reason } => {
                if let Some((call_id, session)) = child {
                    let parent_step = self.steps.get(&None).copied().unwrap_or(0);
                    let evidence = self.child_evidence.remove(session);
                    self.push(TraceRecord::Subagent {
                        turn,
                        step: parent_step,
                        call_id: call_id.to_owned(),
                        session: session.to_owned(),
                        end: crate::run::end_tag(reason),
                        evidence,
                        agent: None,
                        read_only: false,
                        by: None,
                        steps: 0,
                        prompt_tokens: 0,
                        completion_tokens: 0,
                        seconds: 0,
                        cut: None,
                    });
                }
            }
            AgentEvent::Subagent {
                parent_call_id,
                session_id,
                event,
                ..
            } => self.event(event, Some((parent_call_id, session_id)), root),
            _ => {}
        }
    }
}

struct ReplayCall<'a> {
    turn: u32,
    step: u32,
    seq: u32,
    call_id: &'a str,
    tool: String,
    args: &'a serde_json::Value,
    output: &'a str,
    is_error: bool,
    declined: bool,
    metadata: &'a serde_json::Value,
    root: Option<&'a Path>,
    child: Option<String>,
}

/// The `Call` record of a stored tool call, filled as `run.rs::call_record` fills a live one.
fn replay_call(c: ReplayCall<'_>) -> TraceRecord {
    let name = c.tool.to_lowercase();
    let path = |p: &str| match c.root {
        Some(root) => relative(&root.join(p), root),
        None => p.strip_prefix("./").unwrap_or(p).to_owned(),
    };
    let filepath = || c.metadata["filepath"].as_str().map(path);
    let command = (name == "bash")
        .then(|| c.args["command"].as_str())
        .flatten();
    let programs = command
        .map(|cmd| programs(&hae_tools::builtin::bash_command_patterns(cmd)))
        .unwrap_or_default();
    let (class, paths) = match name.as_str() {
        _ if c.declined => (CallClass::Other, Vec::new()),
        "write" | "edit" if !c.is_error => (CallClass::Change, filepath().into_iter().collect()),
        "read" => (CallClass::Read, filepath().into_iter().collect()),
        "glob" | "grep" | "list" => (
            CallClass::Look,
            vec![path(c.args["path"].as_str().unwrap_or("."))],
        ),
        "bash" => {
            // The tree scan sees only the project root: so does replay when it knows the root.
            let writes: Vec<String> = match c.is_error {
                true => Vec::new(),
                false => (shell_writes(command.unwrap_or("")).iter())
                    .map(|w| path(w))
                    .filter(|w| w != OUTSIDE)
                    .collect(),
            };
            if writes.is_empty() {
                (bash_class(&programs, None), Vec::new())
            } else {
                (CallClass::Change, writes)
            }
        }
        _ => (CallClass::Other, Vec::new()),
    };
    let exit = match name.as_str() {
        _ if c.is_error => ExitStatus::ToolError,
        "bash" => {
            // Streams older than `metadata.exit` carry only the `<exit code N>` line.
            let mut metadata = c.metadata.clone();
            if metadata["exit"].is_null()
                && let Some(code) = c.output.lines().rev().find_map(|l| {
                    l.trim()
                        .strip_prefix("<exit code ")?
                        .strip_suffix('>')?
                        .parse::<i64>()
                        .ok()
                })
            {
                metadata["exit"] = code.into();
            }
            bash_exit(command.unwrap_or(""), &metadata, c.output)
        }
        _ => ExitStatus::NotApplicable,
    };
    TraceRecord::Call {
        turn: c.turn,
        step: c.step,
        seq: c.seq,
        call_id: c.call_id.to_owned(),
        tool: c.tool.clone(),
        class,
        paths: cap_paths(paths),
        programs,
        command: command.map(|cmd| redact_command(cmd, &[])),
        exit,
        error_text: c.is_error || (name == "bash" && !crate::run::error_key(c.output).is_empty()),
        truncated: c.metadata["truncated"].as_bool().unwrap_or(false),
        duration_ms: 0,
        tree: None,
        lsp_errors: match name.as_str() {
            "write" | "edit" => lsp_errors(c.output),
            _ => 0,
        },
        child: c.child,
        outside: outside_effect(
            &name,
            c.metadata,
            c.declined,
            // A failed call has no metadata: a tool that is not Haecceity's own may have reached
            // a server (T43-007); the engine's "unknown tool" answer never left Haecceity.
            c.is_error.then(|| {
                !hae_tool(&name) && !c.output.contains(&format!("unknown tool {}", c.tool))
            }),
        ),
    }
}

/// A call whose effect Haecceity cannot see (VD1, T43-007). Never for a declined call (it never
/// ran). For `task` unless every child was read-only (SUBAGENTS §4.5). For a call that failed (`failed_mcp: Some(_)`): whether it went to an
/// MCP tool, as the caller knows it (an MCP tool may act and then report an error or time out);
/// the `mcp` metadata, when a result carries it, also says so. For a call that returned: an MCP
/// result (metadata `mcp`, as `hae-mcp` sets it) unless [`believably_read_only`]. `name` is
/// lower case.
pub(crate) fn outside_effect(
    name: &str,
    metadata: &serde_json::Value,
    declined: bool,
    failed_mcp: Option<bool>,
) -> bool {
    if declined {
        return false;
    }
    // SUBAGENTS SA2 (§4.5, N3): not when every child was read-only, as the harness recorded it.
    if name == "task" {
        let children = metadata["children"].as_array();
        return !children
            .is_some_and(|c| !c.is_empty() && c.iter().all(|c| c["read_only"] == true));
    }
    let mcp = &metadata["mcp"];
    match failed_mcp {
        Some(failed_mcp) => failed_mcp || mcp.is_object(),
        None => mcp.is_object() && !believably_read_only(&mcp["annotations"]),
    }
}

/// The server's annotations are hints, not proof (MCP: untrusted unless the server is): a call
/// is read-only only when `readOnlyHint` is the boolean `true` and `destructiveHint` is absent or
/// the boolean `false`. A contradiction (`destructiveHint: true`), a non-bool value or a missing
/// hint is "not read-only".
fn believably_read_only(annotations: &serde_json::Value) -> bool {
    annotations["readOnlyHint"].as_bool() == Some(true)
        && matches!(
            annotations.get("destructiveHint"),
            None | Some(serde_json::Value::Bool(false))
        )
}

/// A tool of Haecceity itself (`hae-tools` built-ins, `task`, `exit_plan`, `ask_user`,
/// `skill`, `memory`, `snippet`, `web_search`, `webfetch`): its effect is in the trace or nowhere. Replay uses it to tell a failed MCP call,
/// which carries no metadata, from a failed built-in.
pub(crate) fn hae_tool(name: &str) -> bool {
    static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let core = [
            hae_protocol::keys::TASK,
            hae_protocol::keys::EXIT_PLAN,
            hae_protocol::keys::ASK_USER,
            hae_protocol::keys::SKILL,
            crate::memory::TOOL,
            hae_protocol::keys::SNIPPET,
            crate::session_search::NAME,
            crate::knowledge::NAME,
            // WE9: no longer in `builtin::all()` (they need the engine); still Haecceity's own.
            hae_protocol::keys::WEB_SEARCH,
            hae_protocol::keys::WEBFETCH,
        ];
        (hae_tools::builtin::all().iter())
            .map(|t| t.name().to_lowercase())
            .chain(core.iter().map(|k| k.to_lowercase()))
            .collect()
    });
    names.iter().any(|n| n == name)
}

/// Files a `bash` command writes by shell syntax, for replay, where there is no tree delta:
/// targets of `>`, `>>`, `&>` redirections, `tee` operands, the files of `sed -i`, the last
/// operand of `cp` and `mv`. Heredoc bodies are skipped; `/dev/…` is not a file.
// shortcut: a quote-aware tokenizer, not the tree-sitter parse; it does not look into `sh -c`
// strings or interpreter code (`python3 << EOF … open(…).write(…)`), which only the tree scan
// sees. Upgrade if replay must match trace files on such calls.
pub(crate) fn shell_writes(command: &str) -> Vec<String> {
    let mut writes: Vec<String> = Vec::new();
    for (words, mut targets) in simple_commands(&strip_heredocs(command, false)) {
        let words: Vec<&str> = (words.iter().map(String::as_str))
            .skip_while(|w| is_assignment(w))
            .collect();
        if let Some((program, args)) = words.split_first() {
            let operands = || args.iter().filter(|a| !a.starts_with('-'));
            match program.rsplit('/').next().unwrap_or(program) {
                "tee" => targets.extend(operands().map(|a| a.to_string())),
                "cp" | "mv" if operands().count() >= 2 => {
                    targets.extend(operands().next_back().map(|a| a.to_string()));
                }
                "sed"
                    if args
                        .iter()
                        .any(|a| a.starts_with("-i") || *a == "--in-place") =>
                {
                    let (mut files, mut script_given, mut rest) = (Vec::new(), false, args.iter());
                    while let Some(a) = rest.next() {
                        if matches!(*a, "-e" | "-f" | "--expression" | "--file") {
                            script_given = true;
                            rest.next();
                        } else if !a.starts_with('-') {
                            files.push(a.to_string());
                        }
                    }
                    targets.extend(files.into_iter().skip(usize::from(!script_given)));
                }
                _ => {}
            }
        }
        for target in targets {
            if !target.starts_with("/dev/") && !writes.contains(&target) {
                writes.push(target);
            }
        }
    }
    writes
}

/// The simple commands of a shell text: their words and their output redirection targets.
pub(crate) fn simple_commands(text: &str) -> Vec<(Vec<String>, Vec<String>)> {
    #[derive(PartialEq)]
    enum Next {
        Word,
        Target,
        Skip,
    }
    let mut commands = vec![(Vec::new(), Vec::new())];
    let (mut word, mut started, mut next) = (String::new(), false, Next::Word);
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    let finish = |word: &mut String,
                  started: &mut bool,
                  next: &mut Next,
                  commands: &mut Vec<(Vec<String>, Vec<String>)>| {
        if *started {
            let (words, targets) = commands.last_mut().unwrap();
            match next {
                Next::Word => words.push(std::mem::take(word)),
                Next::Target => targets.push(std::mem::take(word)),
                Next::Skip => word.clear(),
            }
            *next = Next::Word;
        }
        *started = false;
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => word.extend(chars.next()),
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                word.extend(chars.next().filter(|c| *c != '\n'));
                started = true;
            }
            (None, '#') if !started => while chars.next_if(|c| *c != '\n').is_some() {},
            (None, ' ' | '\t') => finish(&mut word, &mut started, &mut next, &mut commands),
            (None, '>') | (None, '&') if c == '>' || chars.peek() == Some(&'>') => {
                // `2>`: the digits are the descriptor, not a word.
                if c == '>' && started && word.chars().all(|d| d.is_ascii_digit()) {
                    word.clear();
                    started = false;
                }
                finish(&mut word, &mut started, &mut next, &mut commands);
                if c == '&' {
                    chars.next();
                }
                chars.next_if(|c| matches!(c, '>' | '|'));
                next = if chars.next_if_eq(&'&').is_some() {
                    Next::Skip
                } else {
                    Next::Target
                };
            }
            (None, '<') => {
                finish(&mut word, &mut started, &mut next, &mut commands);
                while chars.next_if(|c| matches!(c, '<' | '&' | '-')).is_some() {}
                next = Next::Skip;
            }
            (None, ';' | '&' | '|' | '\n' | '(' | ')') => {
                finish(&mut word, &mut started, &mut next, &mut commands);
                next = Next::Word;
                commands.push((Vec::new(), Vec::new()));
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    finish(&mut word, &mut started, &mut next, &mut commands);
    commands
}

/// `path` relative to `root` (or to its real path), or [`OUTSIDE`]. A path that names the project
/// through a link (`/var/…` for `/private/var/…`) is inside, as for the permission (T106-008).
pub(crate) fn relative(path: &Path, root: &Path) -> String {
    let real = std::fs::canonicalize(root).ok();
    let inside = |path: &Path| {
        std::iter::once(root)
            .chain(real.as_deref())
            .find_map(|r| path.strip_prefix(r).ok())
            .filter(|p| !p.components().any(|c| c == std::path::Component::ParentDir))
            .map(|p| match p.to_string_lossy() {
                s if s.is_empty() => ".".to_owned(),
                s => s.into_owned(),
            })
    };
    inside(path)
        .or_else(|| {
            let named = [path.to_string_lossy().into_owned()];
            inside(Path::new(
                crate::trust_state::real_paths(&named, root).first()?,
            ))
        })
        .unwrap_or_else(|| OUTSIDE.to_owned())
}

/// Paths of a record, capped.
pub(crate) fn cap_paths(mut paths: Vec<String>) -> Vec<String> {
    paths.truncate(MAX_PATHS);
    paths
}

/// Programs of a `bash` call from its permission patterns (one per simple command): the first
/// word after `NAME=value` assignments, basename only, deduplicated. A pattern the analysis could
/// not read makes the list `["<unparsed>"]`.
pub(crate) fn programs(patterns: &[String]) -> Vec<String> {
    let unreadable = [
        hae_tools::builtin::BASH_UNPARSED,
        hae_tools::builtin::BASH_INTERPRETER_INPUT,
    ];
    if patterns.iter().any(|p| unreadable.contains(&p.as_str())) {
        return vec![UNPARSED_PROGRAM.to_owned()];
    }
    let mut programs: Vec<String> = Vec::new();
    for pattern in patterns {
        let Some(word) = pattern.split_whitespace().find(|w| !is_assignment(w)) else {
            continue;
        };
        let program = word.rsplit('/').next().unwrap_or(word).to_owned();
        if !programs.contains(&program) {
            programs.push(program);
        }
    }
    programs.truncate(MAX_PROGRAMS);
    programs
}

pub(crate) fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Class of a `bash` call (§B1): `Change` when the tree moved, else `Run` when a program is not
/// look-only, else `Look`.
pub(crate) fn bash_class(programs: &[String], tree: Option<&TreeDelta>) -> CallClass {
    if tree.is_some_and(|t| t.count > 0) {
        CallClass::Change
    } else if programs.iter().any(|p| !LOOK_ONLY.contains(&p.as_str())) {
        CallClass::Run
    } else {
        CallClass::Look
    }
}

/// Programs beyond [`LOOK_ONLY`] that write, fetch or restore files, or edit them: a call ending
/// in one is not its own run (T41-001).
const NOT_A_CHECK: &[&str] = &[
    "rmdir", "chown", "install", "dd", "truncate", "patch", "git", "tar", "unzip", "gzip",
    "gunzip", "zip", "curl", "wget", "vi", "vim", "nvim", "nano", "emacs", "ed", "ex",
];
/// Shell builtins that run nothing a check could be (T40-007); `exec`, `eval`, `builtin` and
/// `xargs` run an operand the scan does not judge, so they count as no run either.
const NO_RUN: &[&str] = &[
    ":", "exit", "return", "wait", "set", "unset", "shift", "exec", "eval", "builtin", "xargs",
    "trap", "shopt", "alias", "unalias", "type", "hash", "help", "read", "let", "declare", "local",
    "readonly", "typeset", "umask", "ulimit", "pushd", "popd", "dirs", "jobs", "fg", "bg",
    "disown", "kill", "break", "continue", "history",
];
/// Wrappers read through to the program they run (T40-007), with their options that take a
/// separate value; `timeout` also takes a duration.
const RUN_WRAPPERS: &[(&str, &[&str])] = &[
    ("command", &[]),
    ("nice", &["-n"]),
    ("nohup", &[]),
    ("time", &["-f", "-o"]),
    ("timeout", &["-s", "-k"]),
    ("env", &["-u", "-C"]),
    ("stdbuf", &["-i", "-o", "-e"]),
];

/// The program word `words` run once [`RUN_WRAPPERS`] are read through, `None` when there is
/// none or a wrapper's option changes what it does (`command -v`, `env -S`).
fn wrapped_program(words: &[String]) -> Option<&str> {
    let mut words = words.iter().skip_while(|w| is_assignment(w));
    let mut word = words.next()?;
    while let Some((wrapper, valued)) = RUN_WRAPPERS
        .iter()
        .find(|(w, _)| *w == word.rsplit('/').next().unwrap_or(word))
    {
        word = loop {
            let w = words.next()?;
            if valued.contains(&w.as_str()) {
                words.next()?;
            } else if (*wrapper == "command" && w != "-p" && w.starts_with('-'))
                || (*wrapper == "env" && (w.starts_with("-S") || w.starts_with("--split")))
            {
                return None;
            } else if !(w.starts_with('-') || (*wrapper == "env" && is_assignment(w))) {
                break w;
            }
        };
        if *wrapper == "timeout" {
            word = words.next()?;
        }
    }
    Some(word)
}

/// The program of a `bash` call's last simple command when the call's exit status is that
/// command's own and the command writes nothing by shell syntax (T41-001), from the stored
/// command (heredoc bodies already dropped): the command is shorter than the 256-character cut,
/// has no `||` and no background `&`; its last list element (after the last `;`, `&&` or
/// newline) is one simple command, not a pipeline or subshell, with no output redirection other
/// than to `/dev/…`; its program, read through [`RUN_WRAPPERS`], is one of `programs` (or its
/// wrapper is), not look-only, not in [`NOT_A_CHECK`] and not a builtin of [`NO_RUN`].
// shortcut: a quote-aware scan, not the tree-sitter parse; `if`/`for` bodies, `$(…)` and
// `sh -c` strings end in a word that is not one of `programs` and yield `None`.
pub(crate) fn final_run(command: &str, programs: &[String]) -> Option<String> {
    if command.chars().count() >= MAX_COMMAND {
        return None;
    }
    let (mut quote, mut chars) = (None, command.chars().peekable());
    let (mut tail, mut last) = (String::new(), String::new());
    let cut = |tail: &mut String, last: &mut String| {
        if !tail.trim().is_empty() {
            *last = std::mem::take(tail);
        }
        tail.clear();
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                tail.push(c);
                tail.extend(chars.next());
                continue;
            }
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '|') if chars.peek() == Some(&'|') => return None,
            (None, '&') if chars.next_if_eq(&'&').is_some() => {
                cut(&mut tail, &mut last);
                continue;
            }
            // `&>`, `>&` and `2>&1` redirect; any other `&` sends a job to the background.
            (None, '&') if chars.peek() != Some(&'>') && !tail.ends_with('>') => return None,
            (None, ';' | '\n') => {
                cut(&mut tail, &mut last);
                continue;
            }
            _ => {}
        }
        tail.push(c);
    }
    cut(&mut tail, &mut last);
    let commands: Vec<(Vec<String>, Vec<String>)> = (simple_commands(&last).into_iter())
        .filter(|(words, targets)| !words.is_empty() || !targets.is_empty())
        .collect();
    let [(words, targets)] = commands.as_slice() else {
        return None;
    };
    if targets.iter().any(|t| !t.starts_with("/dev/")) {
        return None;
    }
    let base = |w: &'_ str| w.rsplit('/').next().unwrap_or(w).to_owned();
    let first = base(words.iter().find(|w| !is_assignment(w))?);
    let program = base(wrapped_program(words)?);
    (programs.iter().any(|p| *p == program || *p == first)
        && !LOOK_ONLY.contains(&program.as_str())
        && !NOT_A_CHECK.contains(&program.as_str())
        && !NO_RUN.contains(&program.as_str()))
    .then_some(program)
}

/// Whether the command's last list element is a pipeline ending in a filter, whose status the
/// shell reports instead of the program's.
// shortcut: a quote-aware split on `;`, `&`, newlines and `|`, not the tree-sitter parse; it
// does not see into `$(…)` or `if`/`for` bodies. Upgrade if replay shows masked exits it misses.
pub(crate) fn exit_masked(command: &str) -> bool {
    let mut lists = vec![vec![String::new()]];
    let (mut quote, mut chars) = (None, command.chars().peekable());
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '|') if chars.peek() == Some(&'|') => {
                chars.next();
                lists.push(vec![String::new()]);
            }
            (None, '|') => lists.last_mut().unwrap().push(String::new()),
            (None, ';' | '&' | '\n') => lists.push(vec![String::new()]),
            (None, c) => lists.last_mut().unwrap().last_mut().unwrap().push(c),
        }
    }
    let Some(last) = lists
        .iter()
        .rev()
        .find(|l| l.iter().any(|s| !s.trim().is_empty()))
    else {
        return false;
    };
    last.len() > 1
        && last
            .last()
            .and_then(|stage| stage.split_whitespace().find(|w| !is_assignment(w)))
            .is_some_and(|w| MASKING.contains(&w.rsplit('/').next().unwrap_or(w)))
}

/// Exit status of a finished `bash` call from its metadata and output.
pub(crate) fn bash_exit(command: &str, metadata: &serde_json::Value, output: &str) -> ExitStatus {
    if metadata["timedOut"].as_bool() == Some(true) {
        return ExitStatus::Timeout;
    }
    if let Some(code) = metadata["exit"].as_i64() {
        return if exit_masked(command) {
            ExitStatus::Unknown
        } else {
            ExitStatus::Code(code as i32)
        };
    }
    output
        .lines()
        .rev()
        .find_map(|l| {
            l.trim()
                .strip_prefix("<killed by signal ")?
                .strip_suffix('>')?
                .parse()
                .ok()
        })
        .map_or(ExitStatus::Unknown, ExitStatus::Signal)
}

/// Errors in an LSP diagnostics block (`ERROR [l:c] …` lines and `… and N more`).
pub(crate) fn lsp_errors(block: &str) -> u32 {
    block
        .lines()
        .map(|l| {
            if l.starts_with("ERROR [") {
                1
            } else {
                l.strip_prefix("… and ")
                    .and_then(|r| r.strip_suffix(" more"))
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0)
            }
        })
        .sum()
}

/// `command` as stored (§B1 "Redaction"): heredoc bodies dropped (`<<EOF …>`), the value of a
/// `NAME=value` word whose name is in `secret_names` or ends in `KEY`, `TOKEN`, `SECRET`,
/// `PASSWORD` (also `--api-key=…`), the word after `Bearer` and any `nvapi-` token replaced by
/// `<redacted>`; then cut to 256 characters.
pub fn redact_command(command: &str, secret_names: &[String]) -> String {
    let out: String = strip_heredocs(command, true)
        .split_inclusive('\n')
        .map(|line| redact_words(line, secret_names))
        .collect();
    out.chars().take(MAX_COMMAND).collect()
}

/// `command` without heredoc bodies and their delimiter lines; with `mark`, ` …>` follows each
/// heredoc operator's word.
fn strip_heredocs(command: &str, mark: bool) -> String {
    let mut out = String::with_capacity(command.len().min(4 * MAX_COMMAND));
    let mut pending: Vec<(String, bool)> = Vec::new();
    for line in command.split_inclusive('\n') {
        if let Some((delimiter, tabs)) = pending.first() {
            let body = line.trim_end_matches(['\n', '\r']);
            let body = if *tabs {
                body.trim_start_matches('\t')
            } else {
                body
            };
            if body == delimiter {
                pending.remove(0);
            }
            continue;
        }
        let (line, found) = mark_heredocs(line, mark);
        pending = found;
        out.push_str(&line);
    }
    out
}

/// `line` with ` …>` after each heredoc operator's word, and the delimiters (and whether `<<-`
/// strips tabs) in order.
fn mark_heredocs(line: &str, mark: bool) -> (String, Vec<(String, bool)>) {
    let mut out = String::with_capacity(line.len());
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(i) = rest.find("<<") {
        out.push_str(&rest[..i + 2]);
        rest = &rest[i + 2..];
        if rest.starts_with('<') {
            // A here-string `<<<`: no body.
            out.push('<');
            rest = &rest[1..];
            continue;
        }
        let tabs = rest.starts_with('-');
        if tabs {
            out.push('-');
            rest = &rest[1..];
        }
        let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        out.push_str(&rest[..spaces]);
        rest = &rest[spaces..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '<' | '>' | ')'))
            .unwrap_or(rest.len());
        let word = &rest[..end];
        let delimiter: String = word
            .chars()
            .filter(|c| !matches!(c, '\'' | '"' | '\\'))
            .collect();
        if delimiter.is_empty() {
            continue;
        }
        out.push_str(word);
        if mark {
            out.push_str(" …>");
        }
        rest = &rest[end..];
        found.push((delimiter, tabs));
    }
    out.push_str(rest);
    (out, found)
}

fn redact_words(line: &str, secret_names: &[String]) -> String {
    let mut out = String::with_capacity(line.len());
    let mut after_bearer = false;
    let mut rest = line;
    while !rest.is_empty() {
        let space = rest.len() - rest.trim_start().len();
        out.push_str(&rest[..space]);
        rest = &rest[space..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        rest = &rest[end..];
        if word.is_empty() {
            continue;
        }
        let word = if after_bearer {
            // Keep a closing quote: `"Authorization: Bearer abc"`.
            let secret = word.trim_end_matches(['"', '\'']);
            format!("{REDACTED}{}", &word[secret.len()..])
        } else {
            let (word, open) = redact_assignment(word, secret_names);
            // A quoted value with spaces: drop the rest of it too.
            if let Some(q) = open {
                let end = rest.find(q).map_or(rest.len(), |i| i + 1);
                rest = &rest[end..];
            }
            word
        };
        after_bearer = word
            .trim_start_matches(['"', '\''])
            .eq_ignore_ascii_case("bearer");
        out.push_str(&redact_nvapi(&word));
    }
    out
}

/// `word` with a secret value replaced, and the quote its value opened without closing.
fn redact_assignment(word: &str, secret_names: &[String]) -> (String, Option<char>) {
    let Some((name, value)) = word.split_once('=') else {
        return (word.to_owned(), None);
    };
    let bare = name.trim_start_matches(['-', '"', '\'']);
    let upper = bare.to_ascii_uppercase().replace('-', "_");
    let secret = !bare.is_empty()
        && bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && (secret_names.iter().any(|n| n == bare)
            || ["KEY", "TOKEN", "SECRET", "PASSWORD"]
                .iter()
                .any(|s| upper.ends_with(s)));
    if !secret {
        return (word.to_owned(), None);
    }
    let open = value
        .chars()
        .next()
        .filter(|q| matches!(q, '"' | '\'') && value[1..].find(*q).is_none());
    (format!("{name}={REDACTED}"), open)
}

fn redact_nvapi(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(i) = rest.find("nvapi-") {
        out.push_str(&rest[..i]);
        out.push_str(REDACTED);
        rest = &rest[i..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(rest.len());
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Slack for file systems whose timestamps come from a clock a few ticks behind the system's.
const MTIME_SLACK: Duration = Duration::from_millis(100);

/// Regular files under `root` modified since `since`, the start of a `bash` call (§B2). A
/// whole-second modification time (a coarse-mtime file system) counts from the second before
/// `since`'s; a finer one from `since` less [`MTIME_SLACK`], so a file written a moment before the
/// call is not the call's. Symlinks are not followed and not recorded; [`SKIPPED_DIRS`],
/// `build/CMakeFiles` and `ignore` are not entered, and what the project's `.gitignore` and
/// `.ignore` files exclude is neither walked nor counted (T75-004). Stops after [`SCAN_MAX_ENTRIES`] directory
/// entries or [`SCAN_MAX_TIME`] with `capped`.
pub fn scan_tree(root: &Path, since: SystemTime, ignore: &[String]) -> TreeDelta {
    scan_tree_dirs(root, since, ignore, Some(since), &[]).0
}

/// [`scan_tree`], and what else changed that the trace does not count, for plan mode's
/// `exit_plan` check (V0.2.1-PLAN-FIX §5, T40-006), each entry project-relative and described:
/// a directory whose own modification or change time moved with no changed file in it (an
/// entry deleted, renamed or created: directly under a skipped directory too), a file whose
/// change time moved but not its modification time (written, then its time set back), and
/// `.git`'s `config`, `config.worktree` and `hooks` (git runs them). On non-Unix systems change
/// times are not read.
///
/// `rules`: the start of the turn, to leave out what the ignore files exclude; `None` (plan mode:
/// a write to an ignored `.env` is still a write) walks it too. The rules are also dropped when
/// an ignore file of a walked directory changed since then: a turn cannot hide its own writes.
/// A changed file matching a `protected` glob is seen and listed first, ignored or not.
pub(crate) fn scan_tree_dirs(
    root: &Path,
    since: SystemTime,
    ignore: &[String],
    rules: Option<SystemTime>,
    protected: &[String],
) -> (TreeDelta, Vec<String>) {
    let fine = since - MTIME_SLACK;
    let secs = since
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let coarse = SystemTime::UNIX_EPOCH + Duration::from_secs(secs.saturating_sub(1));
    let changed_since = move |m: SystemTime| {
        m >= fine
            || (m >= coarse
                && m.duration_since(SystemTime::UNIX_EPOCH)
                    .is_ok_and(|d| d.subsec_nanos() == 0))
    };
    // Either time: a writer can set the modification time back, not the change time.
    let touched = move |path: &Path| {
        std::fs::symlink_metadata(path).is_ok_and(|m| {
            m.modified().is_ok_and(changed_since) || change_time(&m).is_some_and(changed_since)
        })
    };
    let started = Instant::now();
    let mut delta = TreeDelta::default();
    let mut changed = Vec::new();
    let mut unseen = Vec::new();
    let mut entries = 0usize;
    // Filled from the walk's filter: skipped directories that moved, and `.git`'s watched files.
    let pruned: Arc<Mutex<(Vec<String>, Vec<String>)>> = Arc::default();
    let filter = {
        let (pruned, root, ignore) = (pruned.clone(), root.to_path_buf(), ignore.to_vec());
        move |entry: &ignore::DirEntry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|t| t.is_dir()) {
                return true;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy();
            if name == ".git" {
                // Not `.git` itself, whose index git rewrites on a plain `git status`.
                let hooks = path.join("hooks");
                let hook_files = std::fs::read_dir(&hooks)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path());
                for watched in [
                    path.join("config"),
                    path.join("config.worktree"),
                    hooks.clone(),
                ]
                .into_iter()
                .chain(hook_files)
                {
                    if touched(&watched) {
                        crate::run::lock(&pruned).1.push(relative(&watched, &root));
                    }
                }
                false
            } else if skipped(path, &name, &ignore) {
                if touched(path) {
                    crate::run::lock(&pruned).0.push(relative(path, &root));
                }
                false
            } else {
                true
            }
        }
    };
    // T75-004: what the project's `.gitignore` and `.ignore` files exclude is not walked, with
    // or without a repository; nothing outside the project root decides it.
    let walk = ignore::WalkBuilder::new(root)
        .hidden(false)
        .parents(false)
        .ignore(rules.is_some())
        .git_ignore(rules.is_some())
        .git_global(false)
        .git_exclude(false)
        .require_git(false)
        .filter_entry(filter)
        .build();
    let mut moved_dirs = Vec::new();
    for entry in walk.flatten() {
        let path = entry.path();
        if entry.depth() > 0 {
            entries += 1;
        }
        if entries > SCAN_MAX_ENTRIES || started.elapsed() > SCAN_MAX_TIME {
            delta.capped = true;
            break;
        }
        let Some(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if let Some(turn) = rules
                && [".gitignore", ".ignore"]
                    .iter()
                    .any(|name| rewritten(&path.join(name), turn))
            {
                return scan_tree_dirs(root, since, ignore, None, protected);
            }
            if touched(path) {
                moved_dirs.push(relative(path, root));
            }
        } else if kind.is_file() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            // fix-T91r: a name the walk met through a folder swapped for a link is not kept
            // (only changed files are looked up again).
            let changed_now = meta.modified().is_ok_and(changed_since)
                || change_time(&meta).is_some_and(changed_since);
            if changed_now && !hae_config::opened::name_below(root, path) {
                continue;
            }
            if meta.modified().is_ok_and(changed_since) {
                delta.count += 1;
                changed.push(relative(path, root));
            } else if change_time(&meta).is_some_and(changed_since) {
                unseen.push(format!(
                    "{} (changed, its modification time set back)",
                    relative(path, root)
                ));
            }
        }
    }
    let (skipped, watched) = std::mem::take(&mut *crate::run::lock(&pruned));
    moved_dirs.extend(skipped);
    unseen.extend(watched);
    if !protected.is_empty() {
        // Found apart from the walk above, which the ignore rules or its budget may keep from them.
        let seen: HashSet<&String> = changed.iter().collect();
        let (mut found, capped) = protected_changes(root, ignore, protected, changed_since);
        found.retain(|path| !seen.contains(path));
        delta.count += found.len() as u32;
        delta.capped |= capped;
        changed.extend(found);
    }
    changed.sort_by_cached_key(|path| (!matches_any(path, protected), path.clone()));
    // A directory whose entries changed with no changed file in it lost, gained or renamed one.
    for dir in moved_dirs {
        let has_change = changed.iter().any(|file| {
            let parent = Path::new(file).parent().map(|p| p.to_string_lossy());
            match parent.as_deref() {
                None | Some("") => dir == ".",
                Some(p) => p == dir,
            }
        });
        if !has_change {
            unseen.push(format!("{dir}/ (an entry created, deleted or renamed)"));
        }
    }
    unseen.sort();
    unseen.truncate(MAX_PATHS);
    changed.truncate(MAX_PATHS);
    delta.changed = changed;
    (delta, unseen)
}

fn skipped(path: &Path, name: &str, ignore: &[String]) -> bool {
    let cmake = name == "CMakeFiles"
        && (path.parent().and_then(Path::file_name)).is_some_and(|p| p == "build");
    SKIPPED_DIRS.contains(&name) || ignore.iter().any(|i| i == name) || cmake
}

/// Whether the ignore file at `path` (or what it links to) changed since `turn`.
fn rewritten(path: &Path, turn: SystemTime) -> bool {
    let fine = turn - MTIME_SLACK;
    [std::fs::symlink_metadata(path), std::fs::metadata(path)]
        .into_iter()
        .flatten()
        .any(|m| {
            m.modified().is_ok_and(|t| t >= fine) || change_time(&m).is_some_and(|t| t >= fine)
        })
}

fn matches_any(path: &str, globs: &[String]) -> bool {
    globs.iter().any(|g| wildcard_match(path, g))
}

/// The changed files matching a `protected` glob, ignore rules or not, and whether the time
/// budget ran out. Only a directory a glob's literal start can reach is entered, so `tests/*`
/// costs `tests/`; a glob starting with `*` enters every directory, reading names only.
fn protected_changes(
    root: &Path,
    ignore: &[String],
    protected: &[String],
    changed_since: impl Fn(SystemTime) -> bool,
) -> (Vec<String>, bool) {
    let starts: Vec<String> = (protected.iter())
        .map(|g| {
            let g = g.replace('\\', "/");
            g[..g.find(['*', '?']).unwrap_or(g.len())].to_owned()
        })
        .collect();
    let (base, ignore) = (root.to_path_buf(), ignore.to_vec());
    let walk = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .filter_entry(move |entry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|t| t.is_dir()) {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            let dir = format!("{}/", relative(entry.path(), &base));
            name != ".git"
                && !skipped(entry.path(), &name, &ignore)
                && (starts.iter()).any(|s| s.starts_with(&dir) || dir.starts_with(s.as_str()))
        })
        .build();
    let started = Instant::now();
    let mut found = Vec::new();
    for entry in walk.flatten() {
        if started.elapsed() > PROTECTED_MAX_TIME {
            return (found, true);
        }
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = relative(entry.path(), root);
        if matches_any(&path, protected)
            && (entry.metadata()).is_ok_and(|m| m.modified().is_ok_and(&changed_since))
            && hae_config::opened::name_below(root, entry.path())
        {
            found.push(path);
        }
    }
    (found, false)
}

/// The inode change time, which no writer can set back.
#[cfg(unix)]
fn change_time(meta: &std::fs::Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt;
    let secs = u64::try_from(meta.ctime()).ok()?;
    let nanos = u32::try_from(meta.ctime_nsec()).ok()?;
    Some(SystemTime::UNIX_EPOCH + Duration::new(secs, nanos))
}

#[cfg(not(unix))]
fn change_time(_: &std::fs::Metadata) -> Option<SystemTime> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SUBAGENTS SA0 (§9.3, additive under trace 1): a `subagent` line of today reads and writes
    /// byte-equal; the new fields round-trip when set.
    #[test]
    fn subagent_record_fields_are_optional() {
        let old = r#"{"kind":"subagent","turn":1,"step":2,"call_id":"t","session":"ses_c","end":"completed","evidence":"no_change"}"#;
        let record: TraceRecord = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&record).unwrap(), old);
        let TraceRecord::Subagent {
            turn,
            step,
            call_id,
            session,
            end,
            evidence,
            ..
        } = record
        else {
            panic!("{record:?}");
        };
        let full = TraceRecord::Subagent {
            turn,
            step,
            call_id,
            session,
            end,
            evidence,
            agent: Some("explore".into()),
            read_only: true,
            by: Some("person".into()),
            steps: 7,
            prompt_tokens: 17_000,
            completion_tokens: 1_400,
            seconds: 41,
            cut: Some("timeout".into()),
        };
        let text = serde_json::to_string(&full).unwrap();
        assert!(
            text.ends_with(r#""agent":"explore","read_only":true,"by":"person","steps":7,"prompt_tokens":17000,"completion_tokens":1400,"seconds":41,"cut":"timeout"}"#),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<TraceRecord>(&text).unwrap(), full);
    }

    /// T43-007: the live engine passes `Some(is_mcp)` for a failed call; hints never clear it.
    #[test]
    fn outside_effect_rule() {
        let meta = serde_json::json!({"mcp": {"annotations": {"readOnlyHint": true}}});
        let null = serde_json::Value::Null;
        assert!(!outside_effect("x_list", &meta, false, None));
        assert!(outside_effect("x_list", &meta, false, Some(false)));
        assert!(outside_effect("x_list", &null, false, Some(true)));
        assert!(!outside_effect("read", &null, false, Some(false)));
        assert!(!outside_effect("x_make", &null, true, Some(true)));
        assert!(outside_effect("task", &null, false, Some(false)));
        assert!(hae_tool("bash") && hae_tool("task") && hae_tool("skill"));
        assert!(!hae_tool("linear_create_issue"));
    }

    /// T61-008: the traces folder is `0700` and its files `0600`, new or made `0644` by an older build.
    #[cfg(unix)]
    #[test]
    fn traces_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap().keep().join("traces");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let old = dir.join("ses_old.jsonl");
        std::fs::write(&old, "").unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();
        let header = |id: &str| TraceHeader {
            v: 1,
            session: id.into(),
            model: "m".into(),
            agent: "build".into(),
            protocol_version: 1,
            started_at: 0,
        };
        let note = TraceRecord::Reminder {
            turn: 1,
            step: 1,
            reminder: "x".into(),
            child: None,
        };
        for id in ["ses_old", "ses_new"] {
            Trace::new(dir.join(format!("{id}.jsonl")), header(id)).append(&note);
            assert_eq!(mode(&dir.join(format!("{id}.jsonl"))), 0o600, "{id}");
        }
        assert_eq!(mode(&dir), 0o700);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn redaction_hides_key_variables_bearer_tokens_nvapi_tokens_and_heredoc_bodies() {
        let keys = names(&["NVIDIA_API_KEY", "key"]);
        let cases = [
            (
                "NVIDIA_API_KEY=abc123 hae run hi",
                "NVIDIA_API_KEY=<redacted> hae run hi",
            ),
            ("export key=s3cr3t && echo", "export key=<redacted> && echo"),
            (
                "GH_TOKEN=x DB_PASSWORD='p w' MY_SECRET=y make",
                "GH_TOKEN=<redacted> DB_PASSWORD=<redacted> MY_SECRET=<redacted> make",
            ),
            (
                "curl -H \"Authorization: Bearer sk-live-1\" https://x",
                "curl -H \"Authorization: Bearer <redacted>\" https://x",
            ),
            ("curl --api-key=zzz u", "curl --api-key=<redacted> u"),
            ("echo nvapi-AbC_9-x.y >k", "echo <redacted> >k"),
            ("PATH=/bin ls", "PATH=/bin ls"),
            (
                "cat > a.py <<'EOF'\nKEY = 'nvapi-zz'\nprint(1)\nEOF\npython3 a.py",
                "cat > a.py <<'EOF' …>\npython3 a.py",
            ),
            (
                "python3 - <<-PY\n\tsecret\n\tPY\necho done <<< here",
                "python3 - <<-PY …>\necho done <<< here",
            ),
        ];
        for (command, expected) in cases {
            assert_eq!(redact_command(command, &keys), expected, "{command}");
        }
        let long = format!("echo {}", "a".repeat(400));
        assert_eq!(redact_command(&long, &keys).chars().count(), 256);
    }

    #[test]
    fn programs_are_basenames_after_assignments_and_unreadable_commands_are_unparsed() {
        let patterns = names(&["FOO=1 /usr/bin/cargo test", "cat x", "cargo build"]);
        assert_eq!(programs(&patterns), names(&["cargo", "cat"]));
        let patterns = names(&["ls", hae_tools::builtin::BASH_INTERPRETER_INPUT]);
        assert_eq!(programs(&patterns), names(&[UNPARSED_PROGRAM]));
        assert_eq!(bash_class(&names(&["ls", "cat"]), None), CallClass::Look);
        assert_eq!(bash_class(&names(&["ls", "pytest"]), None), CallClass::Run);
        assert_eq!(
            bash_class(&names(&[UNPARSED_PROGRAM]), None),
            CallClass::Run
        );
        let moved = TreeDelta {
            changed: names(&["f"]),
            count: 1,
            capped: false,
        };
        assert_eq!(
            bash_class(&names(&["echo"]), Some(&moved)),
            CallClass::Change
        );
    }

    /// A trace line by line: `turn n` (its message `2 * (n - 1)`), `refused n`, `back n`, `files n`,
    /// `redo n`.
    fn records(script: &[&str]) -> Vec<TraceRecord> {
        (script.iter())
            .flat_map(|line| {
                let (what, n) = line.split_once(' ').unwrap();
                let n: u32 = n.parse().unwrap();
                let turn = |message| TraceRecord::Turn {
                    turn: n,
                    ts: 1,
                    child: None,
                    message,
                };
                let note = TraceRecord::Note {
                    turn: n,
                    text: format!("of {n}"),
                };
                let back = |what| TraceRecord::Rewind {
                    turn: n - 1,
                    from: n,
                    cut: 2 * (n - 1),
                    what,
                    turns: 1,
                    back: 0,
                    left: 0,
                    ts: 1,
                };
                match what {
                    "turn" => vec![turn(Some(2 * (n - 1))), note],
                    "refused" => vec![turn(None)],
                    "back" => vec![back(RewindWhat::All)],
                    "files" => vec![back(RewindWhat::Files)],
                    _ => vec![TraceRecord::Redo {
                        turn: n - 1,
                        from: n,
                        ts: 1,
                    }],
                }
            })
            .collect()
    }

    /// The turns whose note still stands.
    fn stand(script: &[&str]) -> Vec<u32> {
        (standing(records(script)).iter())
            .filter(|r| matches!(r, TraceRecord::Note { .. }))
            .map(TraceRecord::turn)
            .collect()
    }

    #[test]
    fn standing_voids_and_redo_unvoids() {
        let chat = ["turn 1", "turn 2", "turn 3"];
        let with = |more: &[&str]| stand(&[&chat[..], more].concat());
        assert_eq!(with(&[]), [1, 2, 3]);
        assert_eq!(with(&["back 2"]), [1]);
        assert_eq!(with(&["back 2", "redo 2"]), [1, 2, 3]);
        assert_eq!(with(&["back 3", "back 2", "redo 2"]), [1, 2]);
        assert_eq!(with(&["back 3", "back 2", "redo 2", "redo 3"]), [1, 2, 3]);
        // The files only form voids nothing, and its redo gives nothing else back.
        assert_eq!(with(&["back 3", "files 2", "redo 2"]), [1, 2]);
        // A number is used again: what left stays gone, whatever comes after.
        assert_eq!(with(&["back 2", "turn 2"]), [1, 2]);
        assert_eq!(with(&["back 2", "turn 2", "redo 2"]), [1, 2]);
        assert_eq!(with(&["back 2", "turn 2", "back 2"]), [1]);
        assert_eq!(with(&["back 2", "turn 2", "back 2", "redo 2"]), [1, 2]);
        // A command that was refused is no message.
        assert_eq!(with(&["back 2", "refused 2", "redo 2"]), [1, 2, 3]);
        // The records of the going-back itself stay.
        let all = records(&["turn 1", "back 1", "redo 1", "back 1"]);
        assert_eq!(standing(all).len(), 3);
    }

    fn trace_header() -> TraceHeader {
        TraceHeader {
            v: TRACE_FORMAT_VERSION,
            session: "s".into(),
            model: "m".into(),
            agent: "build".into(),
            protocol_version: 5,
            started_at: 0,
        }
    }

    #[test]
    fn numbering_continues_at_the_turn_that_left() {
        let dir = tempfile::tempdir().unwrap();
        for (i, (script, next)) in [
            (&["turn 1", "turn 2", "turn 3"][..], 4),
            (&["turn 1", "turn 2", "turn 3", "back 2"], 2),
            (&["turn 1", "turn 2", "turn 3", "back 2", "redo 2"], 4),
            (&["turn 1", "back 1"], 1),
        ]
        .into_iter()
        .enumerate()
        {
            let path = dir.path().join(i.to_string());
            let trace = Trace::new(path.clone(), trace_header());
            records(script).iter().for_each(|r| trace.append(r));
            assert_eq!(
                Trace::new(path, trace_header()).begin_turn(),
                next,
                "{script:?}"
            );
        }
    }

    /// 0.3.1's reader skips a record whose `kind` it does not know, and a turn's `message`.
    #[test]
    fn an_older_reader_skips_the_new_records() {
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case")]
        enum Of031 {
            Turn { turn: u32, child: Option<String> },
            Note { turn: u32 },
        }
        let lines = records(&["turn 1", "turn 2", "back 2", "redo 2", "turn 3"]);
        let read: Vec<Of031> = (lines.iter())
            .map(|r| serde_json::to_string(r).unwrap())
            .filter_map(|l| serde_json::from_str(&l).ok())
            .collect();
        let turns: Vec<u32> = (read.iter())
            .filter_map(|r| match r {
                Of031::Turn { turn, child: None } => Some(*turn),
                Of031::Turn { .. } => None,
                Of031::Note { turn } => Some(*turn),
            })
            .collect();
        assert_eq!(turns, [1, 1, 2, 2, 3, 3]);
    }

    #[test]
    fn a_pipeline_ending_in_a_filter_masks_the_exit() {
        assert!(exit_masked("cargo test 2>&1 | tail -5"));
        assert!(exit_masked("cd x && make | /usr/bin/grep -v warn"));
        assert!(!exit_masked("cargo test | tail -5; cargo build"));
        assert!(!exit_masked("cargo test || echo failed"));
        assert!(!exit_masked("echo 'a | tail'"));
        assert!(!exit_masked("ps aux | python3 x.py"));
        let meta = serde_json::json!({"exit": 0, "timedOut": false});
        assert_eq!(bash_exit("pytest | tail", &meta, ""), ExitStatus::Unknown);
        assert_eq!(bash_exit("pytest", &meta, ""), ExitStatus::Code(0));
        let meta = serde_json::json!({"exit": null, "timedOut": true});
        assert_eq!(bash_exit("sleep 9", &meta, ""), ExitStatus::Timeout);
        let meta = serde_json::json!({"exit": null, "timedOut": false});
        assert_eq!(
            bash_exit("x", &meta, "out\n<killed by signal 9>"),
            ExitStatus::Signal(9)
        );
        assert_eq!(bash_exit("x", &meta, "out"), ExitStatus::Unknown);
    }

    #[test]
    fn shell_writes_are_redirect_tee_sed_i_cp_and_mv_targets() {
        let cases: &[(&str, &[&str])] = &[
            ("echo hi > f.txt && cat f.txt", &["f.txt"]),
            ("make 2>&1 | tee build.log", &["build.log"]),
            (
                "cmd >> out.log 2> err.log >/dev/null",
                &["out.log", "err.log"],
            ),
            ("cmd &> all.log", &["all.log"]),
            ("sed -i 's/a/b/' x.py y.py", &["x.py", "y.py"]),
            ("sed -i.bak -e 's/a > b/c/' z.py", &["z.py"]),
            ("sed 's/a/b/' x.py", &[]),
            ("cp -r src/a 'dst dir/b'", &["dst dir/b"]),
            ("mv a.txt /app/b.txt; ls", &["/app/b.txt"]),
            (
                "cat > /app/run.py << 'EOF'\nif a > b:\n    print(1)\nEOF\npython3 /app/run.py",
                &["/app/run.py"],
            ),
            ("python3 << EOF\nopen('x', 'w').write('>y')\nEOF", &[]),
            ("echo 'a > b' \"c > d\" # > e", &[]),
            ("ls -la; grep -r foo . | head", &[]),
            ("test 1 -gt 0 && wc -l < in.txt", &[]),
        ];
        for (command, want) in cases {
            assert_eq!(shell_writes(command), *want, "{command}");
        }
    }

    #[test]
    fn lsp_errors_counts_listed_and_elided_errors() {
        let block = "Errors reported by x for this file after the edit (fix the ones your change caused):\n<diagnostics file=\"a.rs\">\nERROR [1:2] a\nERROR [3:4] b\n… and 5 more\n</diagnostics>";
        assert_eq!(lsp_errors(block), 7);
        assert_eq!(lsp_errors("no block"), 0);
    }

    #[test]
    fn paths_outside_the_root_are_marked() {
        let root = Path::new("/p/root");
        assert_eq!(relative(Path::new("/p/root/src/a.rs"), root), "src/a.rs");
        assert_eq!(relative(Path::new("/p/other/a.rs"), root), OUTSIDE);
        assert_eq!(relative(Path::new("/p/root/../x"), root), OUTSIDE);
    }

    /// T106-008: the file tools take the project by another name of its folder (`/var/…` on
    /// macOS), so the record of what they did names the file too.
    #[cfg(unix)]
    #[test]
    fn a_path_through_a_link_to_the_project_is_inside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a.rs"), "").unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert_eq!(relative(&alias.join("a.rs"), &root), "a.rs");
        assert_eq!(relative(&alias.join("new/b.rs"), &root), "new/b.rs");
        assert_eq!(relative(&alias, &root), ".");
        assert_eq!(relative(&dir.path().join("other.rs"), &root), OUTSIDE);
        assert_eq!(relative(&alias.join("../other.rs"), &root), OUTSIDE);
    }

    #[test]
    fn the_scan_skips_build_dirs_and_symlinks_and_caps_at_its_entry_budget() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let since = SystemTime::now();
        for path in [
            "a.txt",
            "src/b.rs",
            ".git/index",
            "target/x",
            "build/CMakeFiles/y",
            "skip/z",
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("a.txt"), root.join("link")).unwrap();
        let delta = scan_tree(root, since, &names(&["skip"]));
        assert_eq!(delta.changed, names(&["a.txt", "src/b.rs"]));
        assert_eq!((delta.count, delta.capped), (2, false));
        let later = SystemTime::now() + Duration::from_secs(5);
        assert_eq!(scan_tree(root, later, &[]).count, 0);

        // A file written 150 ms before the call is not the call's, unless its time is a
        // whole second (coarse mtime), which counts back to the second before the call's.

        let now = SystemTime::now();
        let whole = SystemTime::UNIX_EPOCH
            + Duration::from_secs(
                now.duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            );
        let fresh = tempfile::tempdir().unwrap();
        let root = fresh.path();
        let at = |path: &str, time: SystemTime| {
            let file = File::create(root.join(path)).unwrap();
            file.set_modified(time).unwrap();
        };
        at("before", now - Duration::from_millis(150));
        at("coarse", whole - Duration::from_secs(1));
        at("older", whole - Duration::from_secs(2));
        assert_eq!(scan_tree(root, now, &[]).changed, names(&["coarse"]));
        let root = dir.path();

        let many = root.join("many");
        std::fs::create_dir(&many).unwrap();
        for i in 0..SCAN_MAX_ENTRIES {
            File::create(many.join(i.to_string())).unwrap();
        }
        let delta = scan_tree(root, since, &[]);
        assert!(delta.capped);
        assert!(delta.count as usize <= SCAN_MAX_ENTRIES);
        assert_eq!(delta.changed.len(), MAX_PATHS);
    }

    #[test]
    fn the_file_stops_taking_call_records_at_its_cap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.jsonl");
        let header = TraceHeader {
            v: TRACE_FORMAT_VERSION,
            session: "s".into(),
            model: "m".into(),
            agent: "build".into(),
            protocol_version: 3,
            started_at: 0,
        };
        let filler = format!(
            "{{\"kind\":\"note\",\"turn\":4,\"text\":\"{}\"}}\n",
            "x".repeat(1000)
        );
        let mut content = serde_json::to_string(&header).unwrap() + "\n";
        while (content.len() as u64) < MAX_TRACE_BYTES {
            content.push_str(&filler);
        }
        std::fs::write(&path, &content).unwrap();
        let trace = Trace::new(path.clone(), header);
        assert!(trace.capped());
        assert_eq!(trace.turn(), 4);
        let call = TraceRecord::Reminder {
            turn: 5,
            step: 1,
            reminder: "verify_edits".into(),
            child: None,
        };
        trace.append(&call);
        trace.append(&TraceRecord::Turn {
            turn: 5,
            ts: 1,
            child: None,
            message: None,
        });
        let written = std::fs::read_to_string(&path).unwrap();
        let tail = &written[content.len()..];
        assert_eq!(
            tail,
            "{\"kind\":\"turn\",\"turn\":5,\"ts\":1,\"child\":null}\n"
        );

        // Under the cap, the first drop writes one note.
        let path = dir.path().join("u.jsonl");
        let trace = Trace::new(
            path.clone(),
            TraceHeader {
                session: "u".into(),
                ..trace.header.clone()
            },
        );
        crate::run::lock(&trace.state).bytes = MAX_TRACE_BYTES;
        trace.append(&call);
        trace.append(&call);
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written.lines().count(), 1, "{written}");
        assert!(written.contains("\"kind\":\"note\""));
        assert!(trace.capped());
    }

    /// SUBAGENTS SA4 (§6.4): the digest's window is per writer.
    #[test]
    fn interleaved_children_do_not_push_the_parents_records_out() {
        let trace = Trace::in_memory(TraceHeader {
            v: TRACE_FORMAT_VERSION,
            session: "s".into(),
            model: "m".into(),
            agent: "build".into(),
            protocol_version: 3,
            started_at: 0,
        });
        let change = |seq: usize, child: Option<&str>| TraceRecord::Call {
            turn: 1,
            step: 1,
            seq: seq as u32,
            call_id: "c".into(),
            tool: "edit".into(),
            class: CallClass::Change,
            paths: vec![format!("{seq}.rs")],
            programs: Vec::new(),
            command: None,
            exit: ExitStatus::Unknown,
            error_text: false,
            truncated: false,
            duration_ms: 0,
            tree: None,
            lsp_errors: 0,
            child: child.map(str::to_owned),
            outside: false,
        };
        trace.append(&change(0, None));
        for seq in 1..=MAX_DIGEST_RECORDS + 1 {
            trace.append(&change(seq, Some("a")));
            trace.append(&change(seq, Some("b")));
        }
        let kept = trace.digest_records();
        let of = |child: Option<&str>| -> Vec<u32> {
            (kept.iter())
                .filter(|r| crate::run::record_child(r) == child)
                .map(|r| match r {
                    TraceRecord::Call { seq, .. } => *seq,
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(of(None), [0], "the parent's own change is still there");
        for child in ["a", "b"] {
            let own = of(Some(child));
            assert_eq!(
                (own.len(), own[0]),
                (MAX_DIGEST_RECORDS, 2),
                "its oldest left"
            );
        }
    }
}
