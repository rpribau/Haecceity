//! `ProviderTier`: the knowledge core's model tier over a `hae_provider::Provider`
//! (docs/design/KNOWLEDGE-CORE.md §3.2, §13 KC3). Owner: KC3. The constructor's shape is the
//! contract KC4 calls (FROZEN during the wave).

use std::sync::Arc;

use futures::StreamExt;
use hae_config::DEFAULT_PROVIDER;
use hae_knowledge::ModelTier;
use hae_protocol::Message;
use hae_protocol::text::scrub_urls;
use hae_provider::{ChatRequest, Provider, ProviderError, ProviderEvent};

/// One non-streaming completion per call: the streamed reply collected, no tools, `model` is the
/// resolved model id (`knowledge.model.model` or the session's).
pub struct ProviderTier {
    provider: Arc<dyn Provider>,
    model: String,
    /// The provider id `ChatRequest.provider` routes by; empty is the default provider.
    route: String,
    /// Body fields the model's profile says it rejects (`ModelProfile::rejects`).
    rejects: Vec<String>,
}

impl ProviderTier {
    pub fn new(provider: Arc<dyn Provider>, model: String) -> Self {
        Self {
            provider,
            model,
            route: String::new(),
            rejects: Vec::new(),
        }
    }

    /// The provider id to route to (`""`: the default) and the fields the resolved profile
    /// rejects; the built-in profile's are always added.
    pub fn with_route(mut self, provider: String, rejects: Vec<String>) -> Self {
        self.route = provider;
        self.rejects = rejects;
        self
    }

    /// The request of one call: system and user message, no tools, no reasoning fields, the
    /// output cap, and every field the profile rejects dropped (PV0's `without_param`).
    pub fn request(&self, system: &str, user: &str, max_output_tokens: u32) -> ChatRequest {
        let mut request = ChatRequest {
            provider: self.route.clone(),
            model: self.model.clone(),
            messages: vec![
                Message::System {
                    content: system.to_owned(),
                },
                Message::User {
                    content: user.to_owned(),
                },
            ],
            max_tokens: Some(max_output_tokens),
            ..ChatRequest::default()
        };
        let route = if self.route.is_empty() {
            DEFAULT_PROVIDER
        } else {
            &self.route
        };
        let builtin = hae_provider::profile::builtin(route, &self.model)
            .map(|p| p.rejects)
            .unwrap_or_default();
        for field in self.rejects.iter().chain(&builtin) {
            request.without_param(field);
        }
        request
    }

    async fn collect(&self, request: ChatRequest) -> Result<String, ProviderError> {
        let mut stream = self.provider.stream_chat(request).await?;
        let mut text = String::new();
        while let Some(event) = stream.next().await {
            match event? {
                ProviderEvent::TextDelta(t) => text.push_str(&t),
                ProviderEvent::Finish(_) => break,
                // Thinking, tool calls (none were offered) and usage are not the answer.
                _ => {}
            }
        }
        Ok(text)
    }
}

impl ModelTier for ProviderTier {
    fn complete(
        &self,
        system: &str,
        user: &str,
        max_output_tokens: u32,
    ) -> futures::future::BoxFuture<'_, Result<String, String>> {
        let mut request = self.request(system, user, max_output_tokens);
        Box::pin(async move {
            let error = match self.collect(request.clone()).await {
                Ok(text) => return Ok(text),
                Err(e) => e,
            };
            // One retry without the fields a 400 named, as the engine does (providers.md §4.5).
            let retry = match &error {
                ProviderError::UnsupportedParam { names, .. } => names
                    .iter()
                    .fold(false, |any, n| request.without_param(n) | any),
                _ => false,
            };
            let result = if retry {
                self.collect(request).await
            } else {
                Err(error)
            };
            result.map_err(|e| scrub_urls(&e.to_string()))
        })
    }
}
