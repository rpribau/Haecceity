//! The `Provider` contract.

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use hae_protocol::{FinishReason, Message, ToolCall, ToolDefinition, Usage};

use crate::ProviderError;

/// One chat-completions request, already resolved by core (agent + model overrides applied).
/// The provider always streams (`stream: true`, `stream_options.include_usage: true`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatRequest {
    /// Provider id (`hae_config::Config::provider_ids`); empty means the default provider.
    /// Not part of the body: [`crate::ProviderSet`] routes by it.
    pub provider: String,
    /// The chat this request belongs to (a subagent's: its caller's); empty for one of no chat. Not
    /// part of the body: [`Provider::scratch`] is a folder of that chat.
    pub chat: String,
    /// The model id as the provider knows it (no provider segment).
    pub model: String,
    /// System prompt first, then history.
    pub messages: Vec<Message>,
    /// Empty means no `tools` field is sent.
    pub tools: Vec<ToolDefinition>,
    pub tool_choice: ToolChoice,
    pub parallel_tool_calls: Option<bool>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    /// `max_tokens` (includes reasoning tokens).
    pub max_tokens: Option<u32>,
    /// Thinking, rendered by the dialect for the model's reasoning kind (PV3).
    pub reasoning: ReasoningRequest,
    /// Serialise `Message::Assistant::reasoning` as `reasoning_content` in history.
    pub preserve_reasoning: bool,
    /// Wait this long for the response headers instead of the provider's
    /// `first_byte_timeout_ms` (a profile's value, PV2). Not part of the body.
    pub first_byte_timeout_ms: Option<u64>,
    /// Extra top-level body fields (from `ModelOverride::options`), merged last.
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl ChatRequest {
    /// Drop the body field `name` (its wire name, as a server's 400 names it). Returns whether the
    /// body changed, so a retry without it is not the same request again.
    pub fn without_param(&mut self, name: &str) -> bool {
        fn take<T>(field: &mut Option<T>) -> bool {
            field.take().is_some()
        }
        let typed = match name {
            "temperature" => take(&mut self.temperature),
            "top_p" => take(&mut self.top_p),
            "top_k" => take(&mut self.top_k),
            "max_tokens" => take(&mut self.max_tokens),
            "parallel_tool_calls" => take(&mut self.parallel_tool_calls),
            "reasoning_budget" => take(&mut self.reasoning.budget),
            "chat_template_kwargs" => take(&mut self.reasoning.on),
            "reasoning_effort" | "reasoning" => take(&mut self.reasoning.effort),
            "thinking" => take(&mut self.reasoning.on) | take(&mut self.reasoning.budget),
            // One form of Anthropic's `thinking` (T105-001). The model always thinks: off becomes
            // the lowest effort; a request with thinking on stays as it is.
            "thinking.type.disabled" => {
                let r = &mut self.reasoning;
                let off = r.on == Some(false) || r.effort == Some(Effort::None);
                if off {
                    (r.on, r.budget, r.effort) = (None, None, Some(Effort::Low));
                }
                off
            }
            // No fixed budget: `adaptive` is left.
            "thinking.type.enabled" => take(&mut self.reasoning.budget),
            // Only a fixed budget: the model's default (no thinking) is left.
            "thinking.type.adaptive" => {
                self.reasoning.on == Some(true) && take(&mut self.reasoning.on)
            }
            _ => false,
        };
        // `extra` (`options`) is merged last and can carry the same name.
        self.extra.remove(name).is_some() | typed
    }
}

/// How a model's reasoning is controlled (providers.md §4.6). Picked by the model profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReasoningKind {
    /// Nothing is sent.
    #[default]
    None,
    /// `chat_template_kwargs.enable_thinking` and top-level `reasoning_budget` (NVIDIA Nemotron).
    Nemotron,
    /// `chat_template_kwargs.enable_thinking` only.
    Toggle,
    /// Top-level `reasoning_effort` (OpenAI, Ollama, Gemini's compatible endpoint).
    Effort,
    /// `reasoning: {effort}` (OpenRouter).
    OpenRouter,
    /// Anthropic Messages `thinking` (`adaptive`, `enabled` with a budget, `disabled`).
    Anthropic,
}

/// A reasoning effort word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    /// Off, where the model accepts it.
    None,
    Low,
    Medium,
    High,
    /// Claude Code's two levels above `high` (UIB1), on the routes its model table gives them.
    XHigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// The thinking part of a request. Each field is sent only where `kind` uses it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReasoningRequest {
    pub kind: ReasoningKind,
    /// Thinking on or off (`enable_thinking`; Anthropic `adaptive`/`disabled`); `None` = default.
    pub on: Option<bool>,
    /// `Effort` and `OpenRouter` kinds; Anthropic's `output_config.effort` when set.
    pub effort: Option<Effort>,
    /// Nemotron's `reasoning_budget`; Anthropic's `budget_tokens`.
    pub budget: Option<u32>,
    /// Split `<think>…</think>` out of the text (a model that reasons inline).
    pub think_tags: bool,
}

/// `tool_choice`. `Auto` is the default: forced choices make Nemotron fabricate arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ToolChoice {
    #[default]
    Auto,
    /// Used for the final step after the step limit (tool definitions are still sent).
    None,
    Required,
    Function(String),
}

/// Normalised stream item.
///
/// Ordering contract: any number of `ReasoningDelta`/`TextDelta` (interleaving allowed), then
/// the accumulated `ToolCall`s in index order (arguments concatenated across fragments, emitted
/// only once the stream has ended), then at most one `Usage`, then exactly one `Finish` as
/// the last item. A stream that ends without `[DONE]`/`finish_reason` yields
/// `Finish(FinishReason::Unknown)` after whatever it received; transport errors and idle
/// timeouts yield an `Err` item and end the stream.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
    ReasoningDelta(String),
    TextDelta(String),
    ToolCall(ToolCall),
    /// The model's window as the server side states it with this answer (Claude Code does).
    ContextWindow(u64),
    Usage(Usage),
    Finish(FinishReason),
}

impl ProviderEvent {
    /// T56-011: a text, reasoning or tool-call argument that may hold `key` (any form
    /// `hae_config::keys::echoes` knows) is replaced by the fixed sentence.
    pub fn without_key(mut self, key: &str) -> Self {
        let text = match &mut self {
            Self::ReasoningDelta(t) | Self::TextDelta(t) => t,
            Self::ToolCall(call) => &mut call.arguments,
            Self::ContextWindow(_) | Self::Usage(_) | Self::Finish(_) => return self,
        };
        if hae_config::keys::echoes(text, key) {
            *text = hae_config::keys::NOT_SHOWN.into();
        }
        self
    }
}

/// Stream of normalised events for one request. Dropping it cancels the HTTP request.
pub type EventStream = BoxStream<'static, Result<ProviderEvent, ProviderError>>;

/// A chat model backend. Implemented by [`crate::NvidiaProvider`] and by test doubles.
pub trait Provider: Send + Sync {
    /// Start a streaming completion. Errors before the first byte (HTTP status, connect
    /// failure) are returned here; the caller decides on retries via
    /// [`ProviderError::is_retryable`]. A stream that fails after output is retried by the
    /// caller only for `StreamIdle` and `Transport`, and the partial output of that attempt is
    /// discarded.
    fn stream_chat(
        &self,
        request: ChatRequest,
    ) -> BoxFuture<'_, Result<EventStream, ProviderError>>;

    /// `GET /models`, without ids that are clearly not chat models ([`crate::looks_like_chat`]).
    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>>;

    /// The folder `provider`'s model is told of in `chat` and may use ([`crate::ProviderSet`]:
    /// `claude-subscription`, T103-009): the engine allows it without an ask. No other chat has the
    /// same one (T108-004).
    fn scratch(&self, _provider: &str, _chat: &str) -> Option<std::path::PathBuf> {
        None
    }

    /// `chat` ended: the folder [`Self::scratch`] gave it goes, with what is in it (T108-004).
    fn chat_ended(&self, _chat: &str) {}

    /// What `provider`'s own server says about `model` (window, output limit, tools), when it
    /// says anything ([`crate::ProviderSet`]: Ollama, LM Studio, OpenRouter). Never an error.
    fn discover(
        &self,
        _provider: &str,
        _model: &str,
    ) -> BoxFuture<'_, Option<crate::ModelProfile>> {
        Box::pin(async { None })
    }
}
