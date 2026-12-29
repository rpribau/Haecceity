//! Going back in a chat (docs/design/REWIND.md §11.2, §11.3): what [`crate::AgentEvent::SessionLoaded`]
//! says after it, and the `data` of the replies to `/rewind`, `/undo`, `/redo` and `/retry`. There
//! is no op and no wire method for it: it is a person's command (R1).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Attached;

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What a going-back covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum RewindWhat {
    /// The chat and the files.
    All,
    Chat,
    Files,
}

/// The person went back in this chat, or brought turns back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct WentBack {
    /// `/redo`: the fields say what came back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redone: bool,
    /// The chat now ends before this turn (a redo: this turn is the first that came back).
    pub turn: u32,
    pub what: RewindWhat,
    pub turns: u32,
    /// Files written or removed.
    pub back: u32,
    /// At most 200; `more` counts the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<FileLeft>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
    /// `/redo` would bring something back.
    pub redo: bool,
    /// The first turn's message for the editor: `/rewind` and `/undo` in their chat forms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor: Option<Draft>,
    /// `/retry`: the turn starts again now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
}

/// A message back in the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Draft {
    pub text: String,
    pub attachments: Vec<Attached>,
}

/// A file that was not put back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FileLeft {
    pub path: String,
    pub why: LeftWhy,
}

/// Why no copy of a file was kept, or why it is not put back (§9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum LeftWhy {
    /// A `.env` file.
    Env,
    /// In a place commands may not write: Haecceity's own folders, its program, the launch agents.
    Protected,
    /// It shapes what runs later (a config, a git hook).
    RunsLater,
    /// An approved hook or server runs it.
    Bound,
    /// Outside the project.
    Outside,
    /// The person's rules deny or ask about its `edit` or its `read`.
    Rule,
    /// In a `.git` folder.
    Git,
    /// It has another name, or is no ordinary file.
    Linked,
    /// Larger than 4 MiB.
    Large,
    /// The chat's checkpoints were full.
    Full,
    /// The copy could not be kept.
    Error,
    /// The copy was too old.
    Aged,
    /// The copy is missing or damaged.
    Gone,
    /// Changed before copies were kept.
    Before,
    /// Changed since, by the person or a command.
    Changed,
}

/// `/rewind --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RewindList {
    /// Newest first, at most 200.
    pub turns: Vec<RewindTurn>,
    pub redo: Option<RedoInfo>,
    /// A going-back that stopped half-way.
    pub interrupted: Option<RedoInfo>,
    /// The next going-back makes this chat unreadable by 0.3.1.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
    /// The bytes of this chat's checkpoint objects.
    pub store_bytes: u64,
}

/// One turn of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RewindTurn {
    pub n: u32,
    /// The index in the session's messages of the turn's first message: what a front end matches
    /// its own row by, never a count.
    pub message: u32,
    /// 8 lowercase hex: what `--is` takes.
    pub is: String,
    /// Part of `prompt` was hidden: a front end does not compare the line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The first line of what the person typed, at most 120 characters.
    pub prompt: String,
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    pub edits: u32,
    pub commands: u32,
    pub outside: u32,
    /// Every file its edits changed has a copy.
    pub kept: bool,
}

/// What `/redo` would bring back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RedoInfo {
    pub turn: u32,
    pub turns: u32,
    pub files: u32,
}

/// `/rewind <n> --json`: what going back to before the turn would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RewindPlan {
    pub turn: RewindTurn,
    pub turns: u32,
    pub back: Vec<FileBack>,
    pub changed: Vec<FileBack>,
    pub left: Vec<FileLeft>,
    /// How many of `back`, `changed` and `left` were cut at 200.
    pub more: [u32; 3],
    pub by_commands: SeenChanged,
    /// Redacted, each cut at 80 characters, at most 8; `commands_count` is all of them.
    pub commands: Vec<String>,
    pub commands_count: u32,
    /// Short ids.
    pub commits: Vec<String>,
    pub outside: Vec<OutsideCalls>,
    /// `task` calls whose children were not read-only.
    pub children: u32,
    /// A command of these turns may still be running.
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<RecordState>,
    /// Attachments of the turn's message that cannot be attached again.
    pub lost_attachments: u32,
    /// 64 hex, what `--force` takes; empty when `changed` is empty.
    pub force: String,
}

/// What putting a file back does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum BackHow {
    Restore,
    Remove,
    Create,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FileBack {
    pub path: String,
    pub how: BackHow,
    pub bytes: u64,
}

/// Files seen to change while commands ran: never all of them (§5.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SeenChanged {
    pub paths: Vec<String>,
    pub count: u32,
    /// The list was cut.
    pub cut: bool,
    /// The trace recorded the commands of every one of these turns.
    pub watched: bool,
}

/// Calls that reached outside and are not undone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OutsideCalls {
    pub server: Option<String>,
    pub tool: String,
    pub calls: u32,
}

/// The team's record of the chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum RecordState {
    Waiting,
    Published,
}
