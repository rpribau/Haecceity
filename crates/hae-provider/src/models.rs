//! Built-in Nemotron model table. `/models` carries no metadata, so limits and recommended
//! sampling come from the model cards (docs/research/nemotron.md §1, §5).

/// Static facts about a supported model; users override via `Config::models`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelInfo {
    pub id: &'static str,
    /// Conservative effective window (cards say up to 1M; hosted cap unverified).
    pub context_window: u64,
    pub default_max_tokens: u32,
    pub supports_reasoning: bool,
    pub supports_parallel_tool_calls: bool,
    pub temperature: f32,
    pub top_p: f32,
    /// Default top-level `reasoning_budget` (nemotron.md §4); `ModelOverride` wins.
    pub reasoning_budget: Option<u32>,
    /// The top-level `reasoning_budget` values measured to cap reasoning with a correct answer on
    /// the hosted API (`eval/thinking_budget_check.py`, nemotron.md §4, 2026-11-21): a fact about
    /// the API on that date. A session's picker budget (`low` 1024, `medium` 4096) reaches the
    /// request only when it is listed here.
    pub verified_budgets: &'static [u32],
    /// Shown next to the id by `hae models`.
    pub note: Option<&'static str>,
}

/// Default first, then the documented fallback order.
pub const KNOWN_MODELS: &[ModelInfo] = &[
    ModelInfo {
        id: "nvidia/nemotron-3-ultra-550b-a55b",
        context_window: 262_144,
        default_max_tokens: 16_384,
        supports_reasoning: true,
        supports_parallel_tool_calls: true,
        temperature: 1.0,
        top_p: 0.95,
        reasoning_budget: None,
        verified_budgets: &[1024, 4096],
        note: None,
    },
    ModelInfo {
        id: "nvidia/nemotron-3.5-super-vl-120b-a12b",
        context_window: 262_144,
        default_max_tokens: 16_384,
        supports_reasoning: true,
        supports_parallel_tool_calls: true,
        temperature: 1.0,
        top_p: 0.95,
        reasoning_budget: None,
        verified_budgets: &[1024],
        note: None,
    },
    ModelInfo {
        id: "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning",
        context_window: 262_144,
        default_max_tokens: 20_480,
        supports_reasoning: true,
        supports_parallel_tool_calls: true,
        temperature: 0.6,
        top_p: 0.95,
        reasoning_budget: None,
        verified_budgets: &[4096],
        note: None,
    },
    ModelInfo {
        id: "nvidia/nemotron-3.5-lightning-30b-a3b",
        context_window: 262_144,
        default_max_tokens: 16_384,
        supports_reasoning: true,
        supports_parallel_tool_calls: false,
        temperature: 1.0,
        top_p: 0.95,
        reasoning_budget: None,
        verified_budgets: &[4096],
        note: None,
    },
    ModelInfo {
        id: "nvidia/nemotron-3.5-bolt-e4b",
        context_window: 65_536,
        default_max_tokens: 8_192,
        supports_reasoning: false,
        supports_parallel_tool_calls: true,
        temperature: 1.0,
        top_p: 0.95,
        reasoning_budget: None,
        verified_budgets: &[],
        note: Some("not recommended for the build agent"),
    },
];

/// Look up a model in [`KNOWN_MODELS`].
pub fn model_info(id: &str) -> Option<&'static ModelInfo> {
    KNOWN_MODELS.iter().find(|m| m.id == id)
}

/// Name parts of models that are not chat models (embedding, rerank, guard, speech, ...).
const NOT_CHAT: &[&str] = &[
    "embed", "rerank", "safety", "guard", "parse", "clip", "gliner", "detector", "riva", "whisper",
    "tts",
];

/// A soft filter for model lists and pickers only: false for ids whose name says they are not
/// chat models. Never a refusal; any id can still be configured and called.
pub fn looks_like_chat(id: &str) -> bool {
    let id = id.to_lowercase();
    !NOT_CHAT.iter().any(|w| id.contains(w))
}
