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
    User { content: String },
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
        // One exception: `image` (`{media_type, data}`), the picture a `read` attached, which
        // the Anthropic dialect sends (T76-001).
        #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
        metadata: serde_json::Value,
    },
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
