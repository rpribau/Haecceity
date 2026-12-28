//! Request serialisation, error decoding and `/models` against wiremock (ARCHITECTURE §9.1 6, 7, 10).

mod common;

use common::*;
use hae_protocol::{Message, ToolCall, ToolDefinition};
use hae_provider::{
    ChatRequest, Effort, Provider, ProviderError, ReasoningKind, ReasoningRequest, ToolChoice,
};
use serde_json::{Value, json};
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn sent_body(req: ChatRequest) -> (Value, String) {
    let server = sse_server("data: [DONE]\n\n".into()).await;
    let _ = provider(&server.uri(), 5_000)
        .stream_chat(req)
        .await
        .unwrap();
    let received = &server.received_requests().await.unwrap()[0];
    let auth = received.headers["authorization"]
        .to_str()
        .unwrap()
        .to_owned();
    (serde_json::from_slice(&received.body).unwrap(), auth)
}

fn full_request(tool_choice: ToolChoice, preserve_reasoning: bool) -> ChatRequest {
    let mut extra = serde_json::Map::new();
    extra.insert("seed".into(), json!(42));
    extra.insert("max_tokens".into(), json!(9000));
    ChatRequest {
        chat: String::new(),
        provider: String::new(),
        model: MODEL.into(),
        first_byte_timeout_ms: None,
        messages: vec![
            Message::System {
                content: "You are terse.".into(),
            },
            Message::User {
                content: "Weather in Madrid?".into(),
            },
            Message::Assistant {
                content: None,
                reasoning: Some("Need the weather tool.".into()),
                tool_calls: vec![ToolCall {
                    id: "call-1".into(),
                    name: "get_weather".into(),
                    arguments: r#"{"city":"Madrid"}"#.into(),
                }],
            },
            Message::Tool {
                tool_call_id: "call-1".into(),
                content: "22C, sunny".into(),
                is_error: false,
                metadata: serde_json::Value::Null,
            },
        ],
        tools: vec![ToolDefinition {
            name: "get_weather".into(),
            description: "Get weather for a city".into(),
            parameters: json!({"type":"object","properties":{"city":{"type":"string"}},"required":["city"]}),
        }],
        tool_choice,
        parallel_tool_calls: Some(false),
        temperature: Some(1.0),
        top_p: Some(0.95),
        top_k: Some(20),
        max_tokens: Some(16384),
        reasoning: ReasoningRequest {
            kind: ReasoningKind::Nemotron,
            on: Some(true),
            budget: Some(4096),
            ..ReasoningRequest::default()
        },
        preserve_reasoning,
        extra,
    }
}

#[tokio::test]
async fn request_body_snapshot() {
    let (body, auth) = sent_body(full_request(ToolChoice::Auto, true)).await;
    assert_eq!(auth, "Bearer test-key");
    insta::assert_json_snapshot!(body);

    let (body, _) = sent_body(full_request(ToolChoice::Auto, false)).await;
    assert!(body["messages"][2].get("reasoning_content").is_none());

    for (choice, expected) in [
        (ToolChoice::None, json!("none")),
        (ToolChoice::Required, json!("required")),
        (
            ToolChoice::Function("get_weather".into()),
            json!({"type":"function","function":{"name":"get_weather"}}),
        ),
    ] {
        let (body, _) = sent_body(full_request(choice, false)).await;
        assert_eq!(body["tool_choice"], expected);
    }

    let (body, _) = sent_body(request()).await;
    for absent in [
        "tools",
        "tool_choice",
        "parallel_tool_calls",
        "chat_template_kwargs",
    ] {
        assert!(body.get(absent).is_none(), "{absent} must be omitted");
    }
}

async fn error_for(status: u16, body: &str) -> ProviderError {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&server)
        .await;
    match provider(&server.uri(), 5_000).stream_chat(request()).await {
        Err(e) => e,
        Ok(_) => panic!("expected an error for {status}"),
    }
}

#[tokio::test]
async fn error_mapping() {
    let unavailable = |status, message: &str| ProviderError::ModelUnavailable {
        model: MODEL.into(),
        status,
        message: message.into(),
    };
    let cases = [
        (401, "Header of type `authorization` was missing", ProviderError::Auth {
            status: 401,
            message: "Header of type `authorization` was missing".into(),
        }),
        (403, r#"{"status":403,"title":"Forbidden","detail":"Authorization failed"}"#, ProviderError::Auth {
            status: 403,
            message: "Authorization failed".into(),
        }),
        (
            404,
            r#"{"status":404,"title":"Not Found","detail":"Function 'abc': Not found for account 'x'"}"#,
            unavailable(404, "Function 'abc': Not found for account 'x'"),
        ),
        (404, "404 page not found\n", unavailable(404, "404 page not found")),
        (
            410,
            r#"{"type":"about:blank","title":"Gone","status":410,"detail":"The model has reached its end of life"}"#,
            unavailable(410, "The model has reached its end of life"),
        ),
        (
            400,
            r#"{"message":"Validation: The 'messages' field cannot be empty. At least one message is required.","type":"Bad Request","code":400}"#,
            ProviderError::BadRequest {
                message: "Validation: The 'messages' field cannot be empty. At least one message is required.".into(),
            },
        ),
        (
            400,
            r#"{"message":"This model's maximum context length is 262144 tokens. However, you requested 300000 tokens.","type":"Bad Request","code":400}"#,
            ProviderError::ContextOverflow {
                message: "This model's maximum context length is 262144 tokens. However, you requested 300000 tokens.".into(),
            },
        ),
        (
            400,
            // Measured on NVIDIA for 5 non-Nemotron models (providers.md §2.3); account id removed.
            r#"{"status":400,"title":"Bad Request","detail":"Validation: Unsupported parameter(s): `reasoning_budget`"}"#,
            ProviderError::UnsupportedParam {
                names: vec!["reasoning_budget".into()],
                message: "Validation: Unsupported parameter(s): `reasoning_budget`".into(),
            },
        ),
        (
            400,
            r#"{"message":"unsupported parameters: `top_k`, `reasoning_budget`"}"#,
            ProviderError::UnsupportedParam {
                names: vec!["top_k".into(), "reasoning_budget".into()],
                message: "unsupported parameters: `top_k`, `reasoning_budget`".into(),
            },
        ),
        // Mistral's answer to `reasoning_effort: "none"` names no field: a plain bad request.
        (400, r#"{"detail":"Invalid request"}"#, ProviderError::BadRequest {
            message: "Invalid request".into(),
        }),
        (429, r#"{"status":429,"title":"Too Many Requests"}"#, ProviderError::RateLimited {
            message: "Too Many Requests".into(),
            retry_after: None,
        }),
        (502, "Bad Gateway", ProviderError::Server { status: 502, message: "Bad Gateway".into() }),
        (503, "", ProviderError::Server { status: 503, message: String::new() }),
    ];
    for (status, body, expected) in cases {
        assert_eq!(error_for(status, body).await, expected, "status {status}");
    }

    let retryable = [
        (ProviderError::MissingApiKey { tried: vec![] }, false),
        (
            ProviderError::UnsupportedParam {
                names: vec!["x".into()],
                message: String::new(),
            },
            false,
        ),
        (ProviderError::FirstByteTimeout { ms: 1 }, true),
        (
            ProviderError::Auth {
                status: 401,
                message: String::new(),
            },
            false,
        ),
        (unavailable(404, ""), false),
        (
            ProviderError::BadRequest {
                message: String::new(),
            },
            false,
        ),
        (
            ProviderError::ContextOverflow {
                message: String::new(),
            },
            false,
        ),
        (
            ProviderError::RateLimited {
                message: String::new(),
                retry_after: None,
            },
            true,
        ),
        (
            ProviderError::Server {
                status: 500,
                message: String::new(),
            },
            true,
        ),
        (ProviderError::Transport(String::new()), true),
        (ProviderError::StreamIdle { ms: 1 }, true),
        (ProviderError::Decode(String::new()), false),
    ];
    for (err, expected) in retryable {
        assert_eq!(err.is_retryable(), expected, "{err:?}");
    }
}

/// T17-001: `Retry-After` on 429 and on 503 is read from the response and kept on the error.
#[tokio::test]
async fn retry_after_header_marks_429_and_503_as_rate_limited() {
    for status in [429, 503] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("retry-after", "7")
                    .set_body_string("busy"),
            )
            .mount(&server)
            .await;
        match provider(&server.uri(), 5_000).stream_chat(request()).await {
            Err(e) => assert_eq!(
                e,
                ProviderError::RateLimited {
                    message: "busy".into(),
                    retry_after: Some(Duration::from_secs(7)),
                },
                "status {status}"
            ),
            Ok(_) => panic!("expected an error for {status}"),
        }
    }
}

#[tokio::test]
async fn list_models_hides_only_non_chat_models() {
    let server = MockServer::start().await;
    let ids = [
        "nvidia/nemotron-3-ultra-550b-a55b",
        "nvidia/llama-3.1-nemotron-70b-instruct",
        "nvidia/nemotron-3-embed-1b",
        "minimaxai/minimax-m3.1-flash",
        "nvidia/llama-3.1-nemoguard-8b-content-safety",
        "z-ai/glm-5.3-flash",
    ];
    let data: Vec<Value> = ids
        .iter()
        .map(|id| json!({"id": id, "object": "model", "created": 735790403, "owned_by": "nvidia"}))
        .collect();
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"object":"list","data":data})),
        )
        .mount(&server)
        .await;
    let models = provider(&server.uri(), 5_000).list_models().await.unwrap();
    assert_eq!(
        models,
        [
            "nvidia/nemotron-3-ultra-550b-a55b",
            "nvidia/llama-3.1-nemotron-70b-instruct",
            "minimaxai/minimax-m3.1-flash",
            "z-ai/glm-5.3-flash",
        ]
    );
}

/// FR2 (`[P5]`): a model list over 2 MiB is an error, never read whole; 402 and 407 keep their
/// status (the set-up's check names them) and read as before.
#[tokio::test]
async fn a_model_list_is_capped_and_402_407_keep_their_status() {
    let server = MockServer::start().await;
    let big = format!(
        r#"{{"data":[{{"id":"{}"}}]}}"#,
        "m".repeat(2 * 1024 * 1024 + 1)
    );
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_string(big))
        .mount(&server)
        .await;
    match provider(&server.uri(), 5_000).list_models().await {
        Err(ProviderError::Decode(why)) => assert!(why.contains("larger than"), "{why}"),
        other => panic!("{other:?}"),
    }
    for status in [402, 407] {
        let e = error_for(status, r#"{"message":"pay"}"#).await;
        assert_eq!(
            e,
            ProviderError::Refused {
                status,
                message: "pay".into()
            }
        );
        assert_eq!(e.to_string(), format!("bad request: HTTP {status}: pay"));
        assert!(!e.is_retryable());
    }
}

/// PV0: a model outside the Nemotron table is sent as is.
#[tokio::test]
async fn unknown_model_is_sent() {
    let mut req = request();
    req.model = "z-ai/glm-5.3-flash".into();
    let (body, _) = sent_body(req).await;
    assert_eq!(body["model"], "z-ai/glm-5.3-flash");
}

/// Headers slower than the idle limit but within `first_byte_timeout_ms` are waited for (GLM
/// answered after 142-175 s, providers.md §2.3; scaled down here); slower ones time out.
#[tokio::test]
async fn first_byte_timeout_is_separate_from_the_idle_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw("data: [DONE]\n\n", "text/event-stream")
                .set_delay(Duration::from_millis(600)),
        )
        .mount(&server)
        .await;
    let with = |first_byte_ms| {
        let config = hae_config::ProviderConfig {
            base_url: server.uri(),
            stream_idle_timeout_ms: 200,
            first_byte_timeout_ms: first_byte_ms,
            requests_per_minute: None,
            ..Default::default()
        };
        hae_provider::NvidiaProvider::new(&config, key()).unwrap()
    };
    assert!(with(5_000).stream_chat(request()).await.is_ok());
    match with(300).stream_chat(request()).await {
        Err(e) => assert_eq!(e, ProviderError::FirstByteTimeout { ms: 300 }),
        Ok(_) => panic!("expected a first-byte timeout"),
    }
}

/// `without_param` drops a typed field or an `options` key and says whether the body changed.
#[test]
fn without_param_drops_the_named_field() {
    let mut req = full_request(ToolChoice::Auto, false);
    req.reasoning.budget = Some(1024);
    req.reasoning.on = Some(true);
    for name in [
        "reasoning_budget",
        "chat_template_kwargs",
        "top_k",
        "seed",
        "parallel_tool_calls",
    ] {
        assert!(req.without_param(name), "{name}");
        assert!(!req.without_param(name), "{name} again");
    }
    assert!(!req.without_param("unknown_field"));
    // `max_tokens` is both a typed field and an `options` key here: both go.
    assert!(req.without_param("max_tokens"));
    assert_eq!(req.max_tokens, None);
    assert!(!req.extra.contains_key("max_tokens"));
    assert_eq!(
        (req.reasoning.budget, req.reasoning.on, req.top_k),
        (None, None, None)
    );
    assert!(!req.extra.contains_key("seed"));
}

/// PV3: the thinking fields of each reasoning kind on the OpenAI chat dialect (providers.md
/// §4.6). The Nemotron body is the `request_body_snapshot` above, unchanged.
#[tokio::test]
async fn request_body_snapshot_per_reasoning_kind() {
    let kinds = [
        (
            "toggle",
            ReasoningKind::Toggle,
            Some(false),
            None,
            Some(4096),
        ),
        (
            "effort",
            ReasoningKind::Effort,
            Some(true),
            Some(Effort::Low),
            Some(4096),
        ),
        (
            "effort_off",
            ReasoningKind::Effort,
            Some(false),
            Some(Effort::None),
            None,
        ),
        (
            "openrouter",
            ReasoningKind::OpenRouter,
            Some(true),
            Some(Effort::Medium),
            None,
        ),
        (
            "none",
            ReasoningKind::None,
            Some(true),
            Some(Effort::High),
            Some(1024),
        ),
        (
            "anthropic_on_chat",
            ReasoningKind::Anthropic,
            Some(true),
            None,
            Some(1024),
        ),
    ];
    for (name, kind, on, effort, budget) in kinds {
        let mut req = request();
        req.reasoning = ReasoningRequest {
            kind,
            on,
            effort,
            budget,
            ..ReasoningRequest::default()
        };
        let (body, _) = sent_body(req).await;
        let thinking: serde_json::Map<String, Value> = body
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| {
                [
                    "chat_template_kwargs",
                    "reasoning_budget",
                    "reasoning_effort",
                    "reasoning",
                    "thinking",
                ]
                .contains(&k.as_str())
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        insta::assert_json_snapshot!(format!("reasoning_kind_{name}"), thinking);
    }
}
