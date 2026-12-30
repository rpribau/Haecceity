//! Anthropic Messages dialect against a local mock speaking Messages SSE (PV5a). No real API
//! calls: fixtures follow the examples on the streaming docs page.

use std::time::Duration;

use futures::StreamExt;
use hae_config::ProviderConfig;
use hae_protocol::{FinishReason, Message, ToolCall, ToolDefinition, Usage};
use hae_provider::anthropic::{ANTHROPIC_VERSION, AnthropicProvider};
use hae_provider::{ApiKey, ChatRequest, Provider, ProviderError, ProviderEvent, ToolChoice};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use ProviderEvent::*;

const MODEL: &str = "claude-opus-5-5";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/anthropic/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn provider(server: &MockServer) -> AnthropicProvider {
    let config = ProviderConfig {
        base_url: server.uri(),
        api_key: Some("test-key".into()),
        stream_idle_timeout_ms: 5_000,
        ..ProviderConfig::default()
    };
    let key = ApiKey::resolve(&config, &Default::default(), std::path::Path::new(".")).unwrap();
    AnthropicProvider::new(&config, key).unwrap()
}

fn sse(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(fixture(name), "text/event-stream")
}

/// A server answering every `POST /messages` (with the auth and version headers) with `name`.
async fn server_with(name: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .and(header("x-api-key", "test-key"))
        .and(header("anthropic-version", ANTHROPIC_VERSION))
        .respond_with(sse(name))
        .mount(&server)
        .await;
    server
}

fn user(text: &str) -> ChatRequest {
    ChatRequest {
        model: MODEL.into(),
        messages: vec![Message::user(text)],
        ..ChatRequest::default()
    }
}

async fn collect(
    provider: &AnthropicProvider,
    req: ChatRequest,
) -> Vec<Result<ProviderEvent, ProviderError>> {
    provider.stream_chat(req).await.unwrap().collect().await
}

fn ok(items: Vec<Result<ProviderEvent, ProviderError>>) -> Vec<ProviderEvent> {
    items.into_iter().map(Result::unwrap).collect()
}

async fn bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

fn weather_tool() -> ToolDefinition {
    ToolDefinition {
        name: "get_weather".into(),
        description: "Current weather for a location.".into(),
        parameters: json!({
            "type": "object",
            "properties": { "location": { "type": "string" } },
            "required": ["location"]
        }),
    }
}

#[tokio::test]
async fn text_stream() {
    let server = server_with("text.sse").await;
    let got = ok(collect(&provider(&server), user("Hello")).await);
    assert_eq!(
        got,
        vec![
            TextDelta("Hello".into()),
            TextDelta("!".into()),
            Usage(Usage {
                prompt_tokens: 25,
                completion_tokens: 15,
                reasoning_tokens: 0,
                total_tokens: 40,
                cached_tokens: 0,
            }),
            Finish(FinishReason::Stop),
        ]
    );
}

#[tokio::test]
async fn parallel_tool_calls_and_golden_request() {
    let server = server_with("parallel_tools.sse").await;
    let p = provider(&server);
    let req = ChatRequest {
        model: MODEL.into(),
        messages: vec![
            Message::System {
                content: "You are terse.".into(),
            },
            Message::user("Weather in Madrid?"),
            Message::Assistant {
                content: None,
                reasoning: None,
                tool_calls: vec![
                    ToolCall {
                        id: "toolu_a".into(),
                        name: "get_weather".into(),
                        arguments: r#"{"location":"Madrid"}"#.into(),
                    },
                    ToolCall {
                        id: "toolu_b".into(),
                        name: "get_weather".into(),
                        arguments: "not json".into(),
                    },
                ],
            },
            Message::Tool {
                tool_call_id: "toolu_a".into(),
                content: "21C".into(),
                is_error: false,
                metadata: serde_json::Value::Null,
            },
            Message::Tool {
                tool_call_id: "toolu_b".into(),
                content: "error: invalid arguments".into(),
                is_error: false,
                metadata: serde_json::Value::Null,
            },
            Message::user("And San Francisco?"),
        ],
        tools: vec![weather_tool()],
        tool_choice: ToolChoice::Auto,
        parallel_tool_calls: Some(false),
        // Sampling is never sent: API version 2026-10-21 rejects it on every model.
        temperature: Some(0.6),
        top_p: Some(0.95),
        top_k: Some(20),
        max_tokens: Some(4096),
        ..ChatRequest::default()
    };
    let got = ok(collect(&p, req).await);
    assert_eq!(
        got,
        vec![
            TextDelta("Checking both".into()),
            TextDelta(" cities:".into()),
            ToolCall(ToolCall {
                id: "toolu_01T1x1fJ34qAmk2tNTrN7Up6".into(),
                name: "get_weather".into(),
                arguments: r#"{"location": "San Francisco, CA"}"#.into(),
            }),
            ToolCall(ToolCall {
                id: "toolu_02Madrid0000000000000000".into(),
                name: "get_weather".into(),
                arguments: r#"{"location": "Madrid"}"#.into(),
            }),
            Usage(Usage {
                prompt_tokens: 472,
                completion_tokens: 89,
                reasoning_tokens: 0,
                total_tokens: 561,
                cached_tokens: 0,
            }),
            Finish(FinishReason::ToolCalls),
        ]
    );
    let body = bodies(&server).await.remove(0);
    insta::assert_json_snapshot!("anthropic_request_tools", body);
}

#[tokio::test]
async fn tool_choice_variants() {
    let server = MockServer::start().await;
    let p = provider(&server);
    let choice = |c: ToolChoice, parallel: Option<bool>| {
        let req = ChatRequest {
            tools: vec![weather_tool()],
            tool_choice: c,
            parallel_tool_calls: parallel,
            ..user("x")
        };
        p.request_body(&req)["tool_choice"].clone()
    };
    assert_eq!(choice(ToolChoice::Auto, None), json!({ "type": "auto" }));
    assert_eq!(
        choice(ToolChoice::None, Some(false)),
        json!({ "type": "none" })
    );
    assert_eq!(choice(ToolChoice::Required, None), json!({ "type": "any" }));
    assert_eq!(
        choice(ToolChoice::Function("get_weather".into()), Some(false)),
        json!({ "type": "tool", "name": "get_weather", "disable_parallel_tool_use": true })
    );
    // No tools: neither `tools` nor `tool_choice`; `max_tokens` gets its default.
    let body = p.request_body(&user("x"));
    assert!(body.get("tools").is_none() && body.get("tool_choice").is_none());
    assert_eq!(body["max_tokens"], json!(32_000));
}

/// Turn 1 streams thinking (signature in two deltas), redacted thinking and a tool call; turn 2
/// must send those blocks back unmodified, in order, before the tool_use.
#[tokio::test]
async fn thinking_round_trip_preserves_signatures() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(sse("thinking_tool.sse"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(sse("thinking_text.sse"))
        .mount(&server)
        .await;
    let p = provider(&server);
    let mut req = ChatRequest {
        model: "claude-sonnet-4-6".into(),
        tools: vec![weather_tool()],
        max_tokens: Some(16_000),
        reasoning: hae_provider::ReasoningRequest {
            kind: hae_provider::ReasoningKind::Anthropic,
            budget: Some(10_000),
            ..Default::default()
        },
        ..user("Weather in Paris?")
    };
    let first = ok(collect(&p, req.clone()).await);
    let reasoning: String = first
        .iter()
        .filter_map(|e| match e {
            ReasoningDelta(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        reasoning,
        "The user wants the weather. I should call get_weather."
    );
    let calls: Vec<ToolCall> = first
        .iter()
        .filter_map(|e| match e {
            ToolCall(c) => Some(c.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        first.last(),
        Some(&Finish(FinishReason::ToolCalls)),
        "{first:?}"
    );
    assert!(first.contains(&Usage(Usage {
        prompt_tokens: 300,
        completion_tokens: 120,
        reasoning_tokens: 90,
        total_tokens: 420,
        cached_tokens: 0,
    })));

    // What core appends after the step: the assistant message and the tool result.
    req.messages.push(Message::Assistant {
        content: None,
        reasoning: Some(reasoning),
        tool_calls: calls.clone(),
    });
    req.messages.push(Message::Tool {
        tool_call_id: calls[0].id.clone(),
        content: "20C, sunny".into(),
        is_error: false,
        metadata: serde_json::Value::Null,
    });
    let second = ok(collect(&p, req).await);
    assert_eq!(second.last(), Some(&Finish(FinishReason::Stop)));

    let body = bodies(&server).await.remove(1);
    assert_eq!(
        body["messages"][1]["content"][0],
        json!({
            "type": "thinking",
            "thinking": "The user wants the weather. I should call get_weather.",
            "signature": "EqQBCgIYAhIM1gbcDa9GJwZA2b3hGgxBdjrkzLoky3dl1pkiMOYds+SECONDPART=="
        })
    );
    insta::assert_json_snapshot!("anthropic_request_thinking_round_trip", body);
}

#[tokio::test]
async fn error_event_mid_stream() {
    let server = server_with("error_midstream.sse").await;
    let got = collect(&provider(&server), user("x")).await;
    // Deltas already decoded before the error are delivered; the error ends the stream.
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0], Ok(TextDelta("Partial".into())));
    let err = got[1].clone().unwrap_err();
    assert_eq!(
        err,
        ProviderError::Server {
            status: 529,
            message: "Overloaded".into()
        }
    );
    assert!(err.is_retryable());
}

#[tokio::test]
async fn max_tokens_stop() {
    let server = server_with("max_tokens.sse").await;
    let got = ok(collect(&provider(&server), user("x")).await);
    assert_eq!(got.first(), Some(&TextDelta("Once upon a".into())));
    assert_eq!(got.last(), Some(&Finish(FinishReason::Length)));
}

async fn error_response(status: u16, body: &str, retry_after: Option<&str>) -> ProviderError {
    let server = MockServer::start().await;
    let mut response = ResponseTemplate::new(status).set_body_string(body);
    if let Some(v) = retry_after {
        response = response.insert_header("retry-after", v);
    }
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(response)
        .mount(&server)
        .await;
    match provider(&server).stream_chat(user("x")).await {
        Err(e) => e,
        Ok(_) => panic!("expected an error for HTTP {status}"),
    }
}

fn error_body(kind: &str, message: &str) -> String {
    json!({ "type": "error", "error": { "type": kind, "message": message }, "request_id": "req_011CSHoEeqs5C35K2UUqR7Fy" })
        .to_string()
}

#[tokio::test]
async fn http_error_mapping() {
    assert_eq!(
        error_response(
            401,
            &error_body("authentication_error", "invalid x-api-key"),
            None
        )
        .await,
        ProviderError::Auth {
            status: 401,
            message: "invalid x-api-key".into()
        }
    );
    assert_eq!(
        error_response(
            429,
            &error_body(
                "rate_limit_error",
                "Number of request tokens has exceeded your per-minute rate limit"
            ),
            Some("7")
        )
        .await,
        ProviderError::RateLimited {
            message: "Number of request tokens has exceeded your per-minute rate limit".into(),
            retry_after: Some(Duration::from_secs(7)),
        }
    );
    let overloaded = error_response(529, &error_body("overloaded_error", "Overloaded"), None).await;
    assert_eq!(
        overloaded,
        ProviderError::Server {
            status: 529,
            message: "Overloaded".into()
        }
    );
    assert!(overloaded.is_retryable());
    let bad = error_response(
        400,
        &error_body("invalid_request_error", "max_tokens: Field required"),
        None,
    )
    .await;
    assert_eq!(
        bad,
        ProviderError::BadRequest {
            message: "max_tokens: Field required".into()
        }
    );
    assert!(!bad.is_retryable());
    assert!(matches!(
        error_response(
            400,
            &error_body(
                "invalid_request_error",
                "prompt is too long: 1000042 tokens > 1000000 maximum"
            ),
            None
        )
        .await,
        ProviderError::ContextOverflow { .. }
    ));
}

#[tokio::test]
async fn list_models() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .and(header("anthropic-version", ANTHROPIC_VERSION))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                { "type": "model", "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5" },
                { "type": "model", "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5" }
            ],
            "has_more": false, "first_id": "claude-opus-5-5", "last_id": "claude-haiku-5-5"
        })))
        .mount(&server)
        .await;
    assert_eq!(
        provider(&server).list_models().await.unwrap(),
        vec!["claude-opus-5-5", "claude-haiku-5-5"]
    );
}

/// T105-001: each form of `thinking` a model refuses (the texts of Anthropic's docs, and as
/// Claude Code repeats them), and what the request sends once that form is dropped.
#[tokio::test]
async fn a_refused_form_of_thinking_is_named_and_dropped() {
    let always = r#""thinking.type.disabled" is not supported for this model. Use "thinking.type.adaptive" and to minimize thinking, set "output_config.effort" to "low"."#;
    let between = r#"To turn thinking off on this model, send "thinking": {"type": "between_tools"} instead of {"type": "disabled"}. The model does not think before responding."#;
    let budget = r#""thinking.type.enabled" is not supported for this model. Use "thinking.type.adaptive" and "output_config.effort" to control thinking behavior."#;
    let adaptive = "adaptive thinking is not supported on this model";
    let low = json!({"effort": "low"});
    let on = json!({"type": "adaptive", "display": "summarized"});
    for (said, on_off, tokens, thinking, output) in [
        (always, Some(false), None, None, Some(&low)),
        (between, Some(false), None, None, Some(&low)),
        (budget, Some(true), Some(2048), Some(&on), None),
        (adaptive, Some(true), None, None, None),
    ] {
        let error = error_response(400, &error_body("invalid_request_error", said), None).await;
        let ProviderError::UnsupportedParam { names, .. } = &error else {
            panic!("{said}: {error:?}");
        };
        let mut req = user("x");
        req.model = "claude-nova-1".into();
        req.reasoning = hae_provider::ReasoningRequest {
            kind: hae_provider::ReasoningKind::Anthropic,
            on: on_off,
            budget: tokens,
            ..Default::default()
        };
        assert!(req.without_param(&names[0]), "{said}");
        assert!(!req.without_param(&names[0]), "only once: {said}");
        let server = server_with("text.sse").await;
        let body = provider(&server).request_body(&req);
        assert_eq!(body.get("thinking"), thinking, "{said}");
        assert_eq!(body.get("output_config"), output, "{said}");
    }
    // A request with thinking on is not touched by what was learned about `disabled`.
    let mut req = user("x");
    req.reasoning.on = Some(true);
    assert!(!req.without_param("thinking.type.disabled"));
    assert_eq!(req.reasoning.on, Some(true));
}

/// 0.3.2 AT3a: a person's picture is an image block after the text of its message, in the shape a
/// tool result's has; one the engine gave no bytes for (an older one, another model) is only named.
#[tokio::test]
async fn a_user_picture_is_an_image_block_after_the_text() {
    let picture = |data: Option<&str>| {
        let picture = json!({"kind": "image", "name": "a.png", "picture": {
            "media_type": "image/png", "width": 1, "height": 1, "bytes": 3,
            "sha256": "00", "data": data }});
        serde_json::from_value(picture).unwrap()
    };
    let server = server_with("text.sse").await;
    let mut request = user("");
    request.messages = vec![Message::User {
        content: "look\n\n[picture 1: \"a.png\"]\n\n[picture 2: \"a.png\"]".into(),
        attachments: vec![picture(Some("AAAA")), picture(None)],
        steer: false,
        typed: None,
    }];
    ok(collect(&provider(&server), request).await);
    let body = &bodies(&server).await[0];
    let content = body["messages"][0]["content"].as_array().unwrap();
    assert_eq!(content.len(), 2, "{content:?}");
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["type"], "image");
    assert_eq!(
        content[1]["source"],
        json!({"type": "base64", "media_type": "image/png", "data": "AAAA"})
    );
}

/// REWIND.md D15: the API takes no two messages of the person in a row, so what the model is told
/// after going back is the last block of the person's message (the subscription path sends the same
/// messages).
#[tokio::test]
async fn a_reminder_behind_the_persons_message_joins_it() {
    let note = "<system-reminder>The person went back.</system-reminder>";
    let server = server_with("text.sse").await;
    let mut request = user("");
    request.messages = vec![Message::user("go on"), Message::user(note)];
    ok(collect(&provider(&server), request).await);
    let messages = bodies(&server).await[0]["messages"].clone();
    assert_eq!(messages.as_array().unwrap().len(), 1, "{messages}");
    let texts: Vec<&str> = (messages[0]["content"].as_array().unwrap().iter())
        .map(|block| block["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["go on", note]);
}
