//! Client for OpenAI-compatible chat-completions APIs (NVIDIA's by default); any model id.
//!
//! The rest of the system talks to the model only through the [`Provider`] trait, so the agent
//! loop can be tested with a scripted provider and the HTTP client can be developed in
//! isolation. Wire-format serde types, SSE parsing, retries of the initial request and the
//! idle watchdog are private to this crate.

pub mod anthropic;
pub mod claude_code;
mod client;
mod error;
mod http;
mod models;
pub mod profile;
mod registry;
mod request;
mod sse;
mod wire;

pub use claude_code::ClaudeCodeProvider;
pub use client::{ApiKey, NvidiaProvider, local_models};
pub use error::ProviderError;
pub use http::{build_client, build_client_for_an_update, direct_if_local};
pub use models::{KNOWN_MODELS, ModelInfo, looks_like_chat, model_info};
pub use profile::ModelProfile;
pub use registry::ProviderSet;
pub use request::{
    ChatRequest, Effort, EventStream, Provider, ProviderEvent, ReasoningKind, ReasoningRequest,
    ToolChoice,
};
