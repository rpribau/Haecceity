//! Conversation history types, provider-neutral.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One entry of the conversation history.
///
/// `hae-provider` maps this onto the OpenAI chat-completions wire format; `hae-core`
/// persists it in session files. The system prompt is always the single first message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
    /// System prompt. Exactly one, first in the list (Nemotron treats late system messages oddly).
    System { content: String },
    /// Text typed by the user (after custom-command / `@file` expansion).
    User {
        content: String,
        /// What the person attached (0.3.2). Display data and picture references; the text of
        /// a file, a page or a folder is in `content`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attached>,
        /// The person redirected a running turn with this message (0.3.2): not a turn start.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        steer: bool,
        /// What the person typed when it is not the start of `content` (0.3.2): a command line
        /// (`/review src/`) or `@agent …`. Absent for a typed message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        typed: Option<String>,
    },
    /// One model response (one agent-loop step).
    Assistant {
        /// Visible answer text; `None` when the model only called tools.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<String>,
        /// Thinking trace (`reasoning_content`). Stored for display; sent back to the model
        /// only when the model's `preserve_reasoning_in_history` option is set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reasoning: Option<String>,
        /// Tool calls in the order the model emitted them. Must be echoed back unchanged.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tool_calls: Vec<ToolCall>,
    },
    /// Result of one tool call; `tool_call_id` matches a [`ToolCall::id`] of the preceding
    /// assistant message.
    Tool {
        tool_call_id: String,
        content: String,
        /// The call ended in an error (UI9): display data for a resumed transcript and the wire,
        /// never sent to the model. Absent in files written before 0.3.0.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_error: bool,
        /// Display data of the call (UI9): `{title, diff?}`, as `ToolCallFinished` carried it;
        /// never sent to the model; `null` (omitted) when there is none, as in older files.
        // One exception: `image` (a [`Picture`]), the picture a `read` attached, which the
        // Anthropic dialect sends (T76-001).
        #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
        metadata: serde_json::Value,
    },
}

impl Message {
    /// A user message of `text` alone: no attachment, no steer mark.
    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            content: text.into(),
            attachments: Vec::new(),
            steer: false,
            typed: None,
        }
    }
}

/// What a person can attach to a message (docs/design/ATTACH-STEER-IMAGES.md §4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AttachKind {
    File,
    Image,
    Folder,
    Url,
}

/// One attachment of a person's message, as the engine resolved it (0.3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Attached {
    pub kind: AttachKind,
    /// A file's name, a folder's path, a page's title or host; cleaned and cut by the engine.
    pub name: String,
    /// As the tools name it: project-relative, or absolute outside the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The final address, with the secret shapes hidden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    /// Why nothing of it reached the model, in the engine's fixed words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The model got less than the whole: a cut file, a picture not sent, a listing only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A picture of the chat, by reference: its bytes are a blob of the session
/// (`<data_dir>/blobs/<session id>/<sha256>`). Also the shape of a tool result's
/// `metadata.image`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Picture {
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`, as sniffed from the content.
    pub media_type: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub bytes: u64,
    /// 64 lowercase hex characters: the blob's name. Empty in a file written before 0.3.2.
    #[serde(default)]
    pub sha256: String,
    /// Base64. Only in the copy of the history a provider gets, and in files written before
    /// 0.3.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Pruned: shown in the chat, no longer sent to the model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsent: bool,
}

/// A complete tool call requested by the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ToolCall {
    /// Opaque id (NVIDIA uses `call-<uuid>`); never parse it.
    pub id: String,
    /// Tool name as sent by the model (may differ in case from the registered name).
    pub name: String,
    /// Raw JSON arguments string, exactly as streamed. May be invalid JSON; the agent loop
    /// parses it and turns failures into a tool result for the model.
    pub arguments: String,
}

/// Tool definition advertised to the model (`tools[].function`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ToolDefinition {
    /// Unique name, `[a-zA-Z0-9_-]+`. MCP tools are `<server>_<tool>`.
    pub name: String,
    /// Model-facing description.
    pub description: String,
    /// JSON Schema (object) for the arguments, with `$schema`/`title` stripped and no `$ref`.
    pub parameters: serde_json::Value,
}

/// Token usage as reported by the API (`usage` object).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Usage {
    pub prompt_tokens: u64,
    /// Includes `reasoning_tokens`.
    pub completion_tokens: u64,
    /// `completion_tokens_details.reasoning_tokens`; 0 when absent.
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    /// SUBAGENTS SA0 (additive under protocol 5): prompt tokens the provider reports as read
    /// from its prompt cache; omitted when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cached_tokens: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Why a model response ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Stop,
    ToolCalls,
    /// Output budget exhausted (often by reasoning, with empty content).
    Length,
    ContentFilter,
    /// Missing or unrecognised `finish_reason` (e.g. a stream that ended early).
    Unknown,
}

/// One entry of the session todo list (`todowrite` tool).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Todo {
    /// Brief description of the task.
    pub content: String,
    /// Current status of the task.
    pub status: TodoStatus,
    /// Priority level of the task.
    pub priority: TodoPriority,
}

/// Status of a [`Todo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

/// Priority of a [`Todo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TodoPriority {
    High,
    Medium,
    Low,
}
