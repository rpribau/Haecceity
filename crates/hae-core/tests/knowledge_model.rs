//! KC3: `ProviderTier`, the knowledge core's model tier over a `Provider` (§3.2, §10 Adapter).
//! One call, no tools, no reasoning fields, the output cap, the profile's rejected fields left
//! out, one retry without the fields a 400 names.

mod common;

use std::sync::Arc;

use common::*;
use hae_core::knowledge_model::ProviderTier;
use hae_knowledge::ModelTier;
use hae_protocol::{FinishReason, Message, ToolCall};
use hae_provider::{ChatRequest, ProviderError, ProviderEvent, ReasoningRequest, ToolChoice};

fn scripted(script: Vec<Reply>) -> (ProviderTier, Arc<ScriptedProvider>) {
    let provider = ScriptedProvider::new(script);
    (
        ProviderTier::new(provider.clone(), "some/model".into()),
        provider,
    )
}

#[tokio::test]
async fn one_call_no_tools_the_text_collected() {
    let (tier, provider) = scripted(vec![Reply::Events(vec![
        ProviderEvent::ReasoningDelta("thinking out loud".into()),
        ProviderEvent::TextDelta("{\"facts\":".into()),
        ProviderEvent::TextDelta(" []}".into()),
        ProviderEvent::ToolCall(ToolCall {
            id: "c1".into(),
            name: "read".into(),
            arguments: "{}".into(),
        }),
        ProviderEvent::Usage(usage(10)),
        ProviderEvent::Finish(FinishReason::Stop),
    ])]);
    let out = tier.complete("SYSTEM", "USER", 1_000).await;
    assert_eq!(out.as_deref(), Ok("{\"facts\": []}"));
    let requests = provider.requests();
    assert_eq!(requests.len(), 1);
    let want = ChatRequest {
        provider: String::new(),
        model: "some/model".into(),
        messages: vec![
            Message::System {
                content: "SYSTEM".into(),
            },
            Message::User {
                content: "USER".into(),
            },
        ],
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        max_tokens: Some(1_000),
        reasoning: ReasoningRequest::default(),
        ..ChatRequest::default()
    };
    assert_eq!(requests[0], want);
    // Nothing a profile might forbid is sent.
    let r = &requests[0];
    assert!(r.temperature.is_none() && r.top_p.is_none() && r.top_k.is_none());
    assert!(r.parallel_tool_calls.is_none() && r.extra.is_empty());
    assert!(r.reasoning.on.is_none() && r.reasoning.effort.is_none());
    assert!(r.reasoning.budget.is_none());
}

#[tokio::test]
async fn the_route_and_the_profiles_rejected_fields() {
    let provider = ScriptedProvider::new(vec![text("{}")]);
    let tier = ProviderTier::new(provider.clone(), "m".into())
        .with_route("openrouter".into(), vec!["max_tokens".into()]);
    assert_eq!(tier.complete("s", "u", 500).await.as_deref(), Ok("{}"));
    let r = &provider.requests()[0];
    assert_eq!(r.provider, "openrouter");
    assert_eq!(r.max_tokens, None, "the profile rejects max_tokens");
}

#[tokio::test]
async fn one_retry_without_the_fields_a_400_names() {
    let (tier, provider) = scripted(vec![
        Reply::Error(ProviderError::UnsupportedParam {
            names: vec!["max_tokens".into()],
            message: "Unsupported parameter: max_tokens".into(),
        }),
        text("{}"),
    ]);
    assert_eq!(tier.complete("s", "u", 500).await.as_deref(), Ok("{}"));
    let requests = provider.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].max_tokens, Some(500));
    assert_eq!(requests[1].max_tokens, None);

    // A 400 naming a field that was never sent is not retried.
    let (tier, provider) = scripted(vec![
        Reply::Error(ProviderError::UnsupportedParam {
            names: vec!["temperature".into()],
            message: "Unsupported parameter: temperature".into(),
        }),
        text("{}"),
    ]);
    assert!(tier.complete("s", "u", 500).await.is_err());
    assert_eq!(provider.requests().len(), 1);
}

#[tokio::test]
async fn errors_come_back_as_text_without_the_providers_words() {
    let (tier, provider) = scripted(vec![Reply::Error(ProviderError::BadRequest {
        message: "see https://user:pass@example.com/x?key=abc".into(), // T75-002
    })]);
    let err = tier.complete("s", "u", 500).await.unwrap_err();
    // Not the body at all, so no URL credential and no account identifier.
    assert_eq!(err, "some/model: request refused");
    assert_eq!(provider.requests().len(), 1, "no retry of a plain error");

    // A stream that breaks after output is a failure, not a partial answer.
    let (tier, _) = scripted(vec![Reply::FailAfter(
        vec![ProviderEvent::TextDelta("{\"facts\"".into())],
        ProviderError::Transport("connection reset".into()),
    )]);
    assert!(tier.complete("s", "u", 500).await.is_err());
}
