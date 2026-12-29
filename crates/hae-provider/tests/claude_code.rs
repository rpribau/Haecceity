//! `claude-subscription` (CS1) end to end against fakes only: a fake `claude` (Python, in a temp
//! HOME, never a real login) and a local wiremock upstream standing in for api.anthropic.com
//! (`upstream_url`). No real Claude Code, login or model API is touched.

use std::collections::BTreeMap;
use std::path::PathBuf;

use futures::StreamExt;
use hae_config::{Dialect, ProviderConfig};
use hae_protocol::{FinishReason, Message, ToolCall, ToolDefinition};
use hae_provider::{ChatRequest, ClaudeCodeProvider, Provider, ProviderError, ProviderEvent};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "sk-ant-oat01-FAKE-TEST-TOKEN-never-real";

/// The slot pool is one per process (`max_concurrent` across every call of the process), and
/// this binary's tests share one process: each test takes this turn, so a slot another test's
/// fake holds (a slow usage probe, a hung stream) never makes it wait for a slot. No assertion
/// depends on the order.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Fake {
    _home: tempfile::TempDir,
    home: PathBuf,
    env: BTreeMap<String, String>,
}

impl Fake {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let script = format!(
            "{}/tests/fixtures/claude_code/fake_claude.py",
            env!("CARGO_MANIFEST_DIR")
        );
        let claude = bin.join("claude");
        std::fs::write(
            &claude,
            format!("#!/bin/sh\nexec python3 -I '{script}' \"$@\"\n"),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = home.path().to_owned();
        // The fake is pinned and first on PATH: a test must never reach a real Claude Code (the
        // resolver also probes /opt/homebrew/bin and /usr/local/bin, as the original does).
        let env = BTreeMap::from([
            (
                "CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND".to_owned(),
                claude.display().to_string(),
            ),
            ("HOME".to_owned(), path.display().to_string()),
            (
                "PATH".to_owned(),
                format!("{}:/usr/bin:/bin", bin.display()),
            ),
            ("USER".to_owned(), "tester".to_owned()),
            // Only the pinned fake can ever start (setup::NO_REAL_CLAUDE_ENV).
            ("HAE_NO_REAL_CLAUDE".to_owned(), "1".to_owned()),
            (
                "FAKE_LOG".to_owned(),
                path.join("log.jsonl").display().to_string(),
            ),
            ("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), TOKEN.to_owned()),
            (
                "NVIDIA_API_KEY".to_owned(),
                "nvapi-other-provider-key".to_owned(),
            ),
        ]);
        Self {
            _home: home,
            home: path,
            env,
        }
    }

    fn provider(&self, settings: Value) -> ClaudeCodeProvider {
        let config = ProviderConfig {
            dialect: Dialect::ClaudeCode,
            first_byte_timeout_ms: 20_000,
            settings: serde_json::from_value(settings).unwrap(),
            ..ProviderConfig::default()
        };
        ClaudeCodeProvider::new(&config, &self.env, &["NVIDIA_API_KEY".to_owned()])
    }

    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(self.home.join("log.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect()
}

fn text_reply(text: &str) -> String {
    sse(&[
        json!({"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"claude-sonnet-5-5","content":[],"stop_reason":null,"usage":{"input_tokens":10,"cache_read_input_tokens":100,"cache_creation_input_tokens":5,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":&text[..2]}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":&text[2..]}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":7}}),
        json!({"type":"message_stop"}),
    ])
}

fn tool_reply() -> String {
    sse(&[
        json!({"type":"message_start","message":{"id":"msg_2","type":"message","role":"assistant","model":"claude-sonnet-5-5","content":[],"stop_reason":null,"usage":{"input_tokens":3,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_01","name":"mcp__hae__read","input":{}}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"\"a.txt\"}"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}),
        json!({"type":"message_stop"}),
    ])
}

async fn upstream(response: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(response)
        .mount(&server)
        .await;
    server
}

fn ok(body: String) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("request-id", "req_test1")
        // The plan-window headers Anthropic sends with every answer (as on 2026-12-17).
        .insert_header("anthropic-ratelimit-unified-5h-status", "allowed")
        .insert_header("anthropic-ratelimit-unified-5h-utilization", "0.12")
        .insert_header("anthropic-ratelimit-unified-5h-reset", "1797508800")
        .insert_header("anthropic-ratelimit-unified-overage-status", "rejected")
        .insert_header(
            "anthropic-ratelimit-unified-overage-disabled-reason",
            "out_of_credits",
        )
        .set_body_raw(body, "text/event-stream")
}

fn read_tool() -> ToolDefinition {
    ToolDefinition {
        name: "read".into(),
        description: "Read a file".into(),
        parameters: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    }
}

fn request(messages: Vec<Message>) -> ChatRequest {
    ChatRequest {
        provider: "claude-subscription".into(),
        model: "sonnet".into(),
        messages,
        tools: vec![read_tool()],
        max_tokens: Some(32_000),
        ..ChatRequest::default()
    }
}

async fn collect(
    p: &ClaudeCodeProvider,
    req: ChatRequest,
) -> Result<Vec<ProviderEvent>, ProviderError> {
    let stream = p.stream_chat(req).await?;
    stream.collect::<Vec<_>>().await.into_iter().collect()
}

fn settings(server: &MockServer) -> Value {
    json!({"upstream_url": server.uri()})
}

fn has_arg(argv: &[Value], flag: &str, value: &str) -> bool {
    argv.windows(2).any(|w| w[0] == flag && w[1] == value)
}

#[tokio::test]
async fn a_text_turn_runs_native_once_with_the_original_argv_and_env() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::new();
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(settings(&server));
    let events = collect(
        &p,
        request(vec![
            Message::System {
                content: "You are Haecceity.".into(),
            },
            Message::user("hi"),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(events[0], ProviderEvent::ReasoningDelta("hmm".into()));
    assert_eq!(events[1], ProviderEvent::TextDelta("He".into()));
    assert_eq!(events[2], ProviderEvent::TextDelta("llo".into()));
    assert!(
        matches!(events[3], ProviderEvent::Usage(u) if u.prompt_tokens == 115 && u.cached_tokens == 100 && u.completion_tokens == 7)
    );
    assert_eq!(events[4], ProviderEvent::Finish(FinishReason::Stop));

    let log = fake.log();
    let run = &log[0];
    let argv = run["argv"].as_array().unwrap();
    for (flag, value) in [
        ("--model", "claude-sonnet-5-5[1m]"),
        ("--max-turns", "1"),
        ("--permission-mode", "dontAsk"),
        ("--tools", ""),
        ("--setting-sources", ""),
        ("--input-format", "stream-json"),
    ] {
        assert!(has_arg(argv, flag, value), "{flag} {value}: {argv:?}");
    }
    for flag in [
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--include-partial-messages",
    ] {
        assert!(argv.iter().any(|a| a == flag), "{flag}");
    }
    let env = &run["env"];
    assert!(
        env["CLAUDE_CODE_ENTRYPOINT"].is_null(),
        "claude-code-default by default"
    );
    assert_eq!(env["CLAUDE_CODE_MAX_RETRIES"], "0");
    assert_eq!(env["ENABLE_TOOL_SEARCH"], "false");
    assert_eq!(env["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"], "1");
    assert_eq!(env["CLAUDE_CODE_MAX_OUTPUT_TOKENS"], "32000");
    assert_eq!(env["USER"], "tester");
    let names: Vec<&str> = run["env_names"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        !names.contains(&"NVIDIA_API_KEY"),
        "another provider's key never reaches the child"
    );
    assert!(
        names.contains(&"CLAUDE_CODE_OAUTH_TOKEN"),
        "the login reaches Claude Code itself"
    );
    assert_eq!(run["frames"][0]["text_not_typed"], true);
    // The relay forwarded native's own bearer and request, once, with tool arguments streamed.
    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(
        received[0].headers["authorization"],
        format!("Bearer {TOKEN}")
    );
    let body: Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(body["tools"][0]["name"], "mcp__hae__read");
    assert_eq!(body["tools"][0]["eager_input_streaming"], true);
    assert_eq!(body["system"][1]["text"], "You are Haecceity.");
}

/// T99-006: Claude Code names its working folder to the model, so it is one the agent may write:
/// outside Haecceity's data folder, closed to others, and the same for the next process.
#[tokio::test]
async fn the_folder_native_names_is_one_the_agent_may_use() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    let temp = tempfile::tempdir().unwrap();
    fake.env
        .insert("TMPDIR".into(), temp.path().display().to_string());
    let server = upstream(ok(text_reply("Hello"))).await;
    for _ in 0..2 {
        let user = Message::user("hi");
        collect(&fake.provider(settings(&server)), request(vec![user]))
            .await
            .unwrap();
    }
    let log = fake.log();
    let cwd = PathBuf::from(log[0]["cwd"].as_str().unwrap());
    assert_eq!(log[0]["cwd"], log[1]["cwd"], "the cache prefix stays");
    assert!(
        cwd.starts_with(temp.path().canonicalize().unwrap()),
        "{cwd:?}"
    );
    assert!(!cwd.starts_with(fake.home.join(".local/share/hae")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&cwd).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}

/// T108-004: each chat has a folder of its own, the same in all its requests, and it goes with what
/// is in it when that chat ends; a chat name that is no plain name gives none.
#[tokio::test]
async fn the_folder_native_names_is_the_chats_own() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    let temp = tempfile::tempdir().unwrap();
    fake.env
        .insert("TMPDIR".into(), temp.path().display().to_string());
    let server = upstream(ok(text_reply("Hello"))).await;
    let provider = fake.provider(settings(&server));
    for chat in ["ses_a", "ses_a", "ses_b", "../ses_c"] {
        let mut request = request(vec![Message::user("hi")]);
        request.chat = chat.into();
        collect(&provider, request).await.unwrap();
    }
    let log = fake.log();
    let cwd = |i: usize| PathBuf::from(log[i]["cwd"].as_str().unwrap());
    let (a, b) = (cwd(0), cwd(2));
    assert_eq!(a, cwd(1), "the cache prefix stays");
    assert!(a.ends_with("ses_a") && b.ends_with("ses_b"), "{a:?} {b:?}");
    assert_eq!(a.parent(), b.parent());
    assert_eq!(Some(cwd(3).as_path()), a.parent());
    assert_eq!(provider.scratch("", "ses_a"), Some(a.clone()));
    for none in ["", ".", "..", "../ses_c"] {
        assert_eq!(provider.scratch("", none), None, "{none}");
        provider.chat_ended(none);
    }
    std::fs::write(a.join("x"), "x").unwrap();
    provider.chat_ended("ses_a");
    assert!(!a.exists() && b.is_dir());
}

#[tokio::test]
async fn a_tool_turn_is_admitted_once_and_native_recovery_is_denied() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    fake.env.insert("FAKE_SECOND_REQUEST".into(), "1".into());
    let server = upstream(ok(tool_reply())).await;
    let p = fake.provider(settings(&server));
    let events = collect(&p, request(vec![Message::user("read a.txt")]))
        .await
        .unwrap();
    assert_eq!(
        events[0],
        ProviderEvent::ToolCall(ToolCall {
            id: "toolu_01".into(),
            name: "read".into(),
            arguments: r#"{"path":"a.txt"}"#.into()
        })
    );
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::ToolCalls))
    );
    // Native's second attempt never left the machine.
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    let log = fake.log();
    assert_eq!(log[0]["second"], 400);
    assert!(
        log[0]["second_body"]
            .as_str()
            .unwrap()
            .contains("HAE_MODEL_ADMISSION_CONSUMED")
    );

    // The next request replays the history: earlier frames are acknowledged without a query,
    // the tool_use goes back under its native name with Haecceity's result.
    let next = request(vec![
        Message::user("read a.txt"),
        Message::Assistant {
            content: None,
            reasoning: None,
            tool_calls: vec![ToolCall {
                id: "toolu_01".into(),
                name: "read".into(),
                arguments: r#"{"path":"a.txt"}"#.into(),
            }],
        },
        Message::Tool {
            tool_call_id: "toolu_01".into(),
            content: "contents".into(),
            is_error: false,
            metadata: Value::Null,
        },
    ]);
    let server2 = upstream(ok(text_reply("Done"))).await;
    let p2 = fake.provider(settings(&server2));
    collect(&p2, next).await.unwrap();
    let run = fake.log().pop().unwrap();
    assert_eq!(run["frames"][0]["shouldQuery"], false);
    assert_eq!(
        run["frames"][1]["message"]["content"][0]["name"],
        "mcp__hae__read"
    );
    assert_eq!(
        run["frames"][2]["message"]["content"][0]["type"],
        "tool_result"
    );
    // Restoration: the relay sent Haecceity's own frame, without native's added mark moved off it.
    let body: Value =
        serde_json::from_slice(&server2.received_requests().await.unwrap()[0].body).unwrap();
    assert_eq!(body["messages"][2]["content"][0]["content"], "contents");
}

/// SUBAGENTS SA6 (`[B19]`, audit-2 row 13): a `/task` turn's history holds the harness's own
/// `task` call with no thinking block, and the request may define no `task` tool (a small
/// profile, `subagents.explore: "off"`). The fake CLI replays it as any tool turn: the call
/// under its native name, Haecceity's result answering it by id.
#[tokio::test]
async fn a_harness_made_task_call_replays_through_the_cli() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::new();
    let id = "call_person_00112233aabbccdd";
    let next = request(vec![
        Message::user("Run this in the subagent explore and answer from its report:\nwhere is it?"),
        Message::Assistant {
            content: None,
            reasoning: None,
            tool_calls: vec![ToolCall {
                id: id.into(),
                name: "task".into(),
                arguments: r#"{"prompt":"where is it?","subagent_type":"explore"}"#.into(),
            }],
        },
        Message::Tool {
            tool_call_id: id.into(),
            content: "<task agent=\"explore\" status=\"completed\">src/a.rs:1</task>".into(),
            is_error: false,
            metadata: Value::Null,
        },
    ]);
    assert!(next.tools.iter().all(|t| t.name != "task"));
    let server = upstream(ok(text_reply("Done"))).await;
    let p = fake.provider(settings(&server));
    let events = collect(&p, next).await.unwrap();
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Finish(FinishReason::Stop))
    );
    let run = fake.log().pop().unwrap();
    assert_eq!(run["frames"][0]["shouldQuery"], false);
    let call = &run["frames"][1]["message"]["content"][0];
    assert_eq!(call["type"], "tool_use");
    // Not offered in this request, so not mapped to a native `mcp__hae__` name: it goes back
    // under its own (pinned here; see docs/design/notes/SUB-SA6.md, Known limits).
    assert_eq!(call["name"], "task");
    let answer = &run["frames"][2]["message"]["content"][0];
    assert_eq!(answer["type"], "tool_result");
    assert_eq!(answer["tool_use_id"], call["id"]);
    let body: Value =
        serde_json::from_slice(&server.received_requests().await.unwrap()[0].body).unwrap();
    let sent = &body["messages"];
    assert_eq!(sent[1]["content"][0]["type"], "tool_use");
    assert!(
        (sent[1]["content"].as_array().unwrap().iter()).all(|b| b["type"] != "thinking"),
        "no thinking block to give back"
    );
    assert_eq!(
        sent[2]["content"][0]["tool_use_id"],
        sent[1]["content"][0]["id"]
    );
    assert!(
        sent[2]["content"][0]["content"]
            .to_string()
            .contains("src/a.rs:1")
    );
}

#[tokio::test]
async fn a_native_sign_in_error_names_the_next_step() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    fake.env.insert(
        "FAKE_NATIVE_ERROR".into(),
        "authentication_failed:Not logged in".into(),
    );
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(settings(&server));
    let error = collect(&p, request(vec![Message::user("hi")]))
        .await
        .unwrap_err();
    let ProviderError::ModelUnavailable {
        status: 401,
        message,
        ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert!(
        message.starts_with(
            "Claude Code isn't signed in where Haecceity runs it. Sign in with `claude auth login`"
        ),
        "{message}"
    );
    assert!(!error.to_string().contains(TOKEN));
}

#[tokio::test]
async fn a_spent_plan_window_falls_back_and_a_throttle_retries() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::new();
    let body = r#"{"type":"error","error":{"type":"rate_limit_error","message":"limit reached"}}"#;
    let spent = ResponseTemplate::new(429)
        .insert_header("anthropic-ratelimit-unified-status", "rejected")
        .insert_header("anthropic-ratelimit-unified-reset", "4102444800")
        .set_body_raw(body, "application/json");
    let server = upstream(spent).await;
    let error = collect(
        &fake.provider(settings(&server)),
        request(vec![Message::user("hi")]),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&error, ProviderError::ModelUnavailable { status: 429, message, .. }
            if message.contains("upstream said: limit reached") && message.contains("plan window resets at 2100-01-01T00:00:00Z")),
        "{error:?}"
    );
    let throttle = ResponseTemplate::new(429).set_body_raw(body, "application/json");
    let server = upstream(throttle).await;
    let error = collect(
        &fake.provider(settings(&server)),
        request(vec![Message::user("hi")]),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error, ProviderError::RateLimited { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn refusals_before_spawn() {
    let _one = ONE_AT_A_TIME.lock().await;
    let fake = Fake::new();
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(settings(&server));
    let mut req = request(vec![Message::user("hi")]);
    req.model = "gpt-5.1".into();
    let error = collect(&p, req).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Model not found for provider claude-subscription"),
        "{error}"
    );
    let mut fake = Fake::new();
    fake.env.insert(
        "ANTHROPIC_BASE_URL".into(),
        "https://elsewhere.example".into(),
    );
    let error = collect(
        &fake.provider(settings(&server)),
        request(vec![Message::user("hi")]),
    )
    .await
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "bad request: OAuth provider refuses conflicting native auth/backend overrides: ANTHROPIC_BASE_URL"
    );
    let fake = Fake::new();
    let error = collect(
        &fake.provider(json!({"upstream_url": "http://not-loopback.example"})),
        request(vec![Message::user("hi")]),
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("upstream_url must be an https:// URL"),
        "{error}"
    );
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn the_picker_and_usage_come_from_claude_code_itself() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    fake.env.insert(
        "FAKE_MODELS".into(),
        json!([{"value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5"}])
            .to_string(),
    );
    fake.env.insert(
        "FAKE_USAGE".into(),
        json!({"rate_limits": {"limits": [{"kind": "session", "percent": 12}]}, "rate_limits_available": true}).to_string(),
    );
    let p = fake.provider(json!({}));
    let models = p.list_models().await.unwrap();
    assert_eq!(models[0], "claude-opus-5-5[1m]");
    assert!(
        models.contains(&"claude-sonnet-5-5[1m]".to_owned()),
        "pinned routes appended"
    );
    assert_eq!(p.usage().await.unwrap(), ["Current session: 12%"]);
    // T99-005: a sign-in by token whose limits Claude Code does not tell is still a sign-in.
    fake.env.insert(
        "FAKE_USAGE".into(),
        json!({"rate_limits": null}).to_string(),
    );
    let said = match fake.provider(json!({})).usage().await {
        Ok(lines) => lines.join("\n"),
        Err(reason) => reason,
    };
    assert!(
        said.contains("tells no plan limits for this sign-in"),
        "{said}"
    );
    let status = p.setup_status();
    assert!(status.logged_in);
    assert_eq!(status.plan, "Claude Max");
    // Logged out: the picker falls back to the pinned catalog.
    fake.env
        .insert("FAKE_AUTH".into(), r#"{"loggedIn": false}"#.into());
    fake.env.remove("CLAUDE_CODE_OAUTH_TOKEN");
    let p = fake.provider(json!({}));
    assert_eq!(p.list_models().await.unwrap().len(), 11);
    assert_eq!(
        p.discover_models().await.unwrap_err(),
        "Claude Code is signed out"
    );
    assert!(
        p.setup_status()
            .detail
            .starts_with("Claude Code isn't signed in. Sign in with `claude auth login`")
    );
}

#[tokio::test]
async fn ask_mode_refuses_while_the_account_spills() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    fake.env.insert(
        "FAKE_USAGE".into(),
        json!({"rate_limits": {"extra_usage": {"is_enabled": true},
                "limits": [{"kind": "weekly_all", "percent": 100, "resets_at": "2099-01-01T00:00:00Z"}]}}).to_string(),
    );
    // A distinct login, so this account's state is its own in the process-wide policy.
    fake.env.insert(
        "CLAUDE_CONFIG_DIR".into(),
        fake.home.join("ask-login").display().to_string(),
    );
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(json!({"upstream_url": server.uri(), "extra_usage": "ask"}));
    let error = collect(&p, request(vec![Message::user("hi")]))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ProviderError::ModelUnavailable { status: 429, message, .. }
            if message.starts_with("Claude plan limit reached (resets at 2099-01-01T00:00:00Z)")
                && message.contains("extra_usage_allowed_until")),
        "{error:?}"
    );
    assert!(
        server.received_requests().await.unwrap().is_empty(),
        "refused before any request"
    );
}

/// The usage probe waits for a slow, healthy Claude Code: its answer after 9 s (a CLI starting
/// and fetching its limits on a loaded machine) still decides the request. Before the usage
/// probe's deadline was raised to 30 s, the 8 s deadline refused it with "did not answer in time".
#[tokio::test]
async fn ask_mode_waits_for_a_slow_claude_code_before_refusing() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    fake.env.insert("FAKE_USAGE_DELAY".into(), "9".into());
    fake.env.insert(
        "FAKE_USAGE".into(),
        json!({"rate_limits": {"extra_usage": {"is_enabled": true},
                "limits": [{"kind": "weekly_all", "percent": 100, "resets_at": "2099-01-01T00:00:00Z"}]}}).to_string(),
    );
    fake.env.insert(
        "CLAUDE_CONFIG_DIR".into(),
        fake.home.join("slow-login").display().to_string(),
    );
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(json!({"upstream_url": server.uri(), "extra_usage": "ask"}));
    let error = collect(&p, request(vec![Message::user("hi")]))
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ProviderError::ModelUnavailable { status: 429, message, .. }
            if message.starts_with("Claude plan limit reached (resets at 2099-01-01T00:00:00Z)")),
        "{error:?}"
    );
    assert!(
        server.received_requests().await.unwrap().is_empty(),
        "refused before any request"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn dropping_the_stream_kills_native() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    fake.env.insert("FAKE_HANG".into(), "1".into());
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(settings(&server));
    let mut stream = p
        .stream_chat(request(vec![Message::user("hi")]))
        .await
        .unwrap();
    assert_eq!(
        stream.next().await.unwrap().unwrap(),
        ProviderEvent::TextDelta("started".into())
    );
    let pid = fake.log()[0]["pid"].as_u64().unwrap().to_string();
    drop(stream);
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", &pid])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while alive() && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!alive(), "native outlived its cancelled request");
}

/// CS2: the request pinned to what the original produces for the same input: the whole argv in
/// its order (directsdk.py:1222-1233), every variable it sets on the child and nothing a parent
/// Claude Code session exported (`agent-sdk/…` in the User-Agent marks a third-party app), native's
/// headers forwarded as sent except hop-by-hop ones and `accept-encoding: identity`
/// (admission.py:975-977), the body as native built it plus the relay's transforms, and the
/// `HAE_CLAUDE_SHAPE` line with nothing secret in it.
#[tokio::test]
async fn the_request_matches_the_original_and_a_parent_session_does_not_leak() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    let host_session = [
        "CLAUDECODE",
        "CLAUDE_AGENT_SDK_VERSION",
        "CLAUDE_AGENT_SDK_CLIENT_APP",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_CONTAINER_ID",
        "CLAUDE_CODE_MESSAGING_TOKEN",
        "CLAUDE_EFFORT",
    ];
    for name in host_session {
        fake.env.insert(name.into(), "1".into());
    }
    let shape_file = fake.home.join("shape.jsonl");
    fake.env
        .insert("HAE_CLAUDE_SHAPE".into(), shape_file.display().to_string());
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(settings(&server));
    collect(
        &p,
        request(vec![
            Message::System {
                content: "You are Haecceity.".into(),
            },
            Message::user("di hola"),
        ]),
    )
    .await
    .unwrap();
    let run = &fake.log()[0];

    // argv, whole and in order; only per-request paths, the relay route and the session id vary.
    let argv: Vec<String> = run["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_owned())
        .collect();
    let at = |flag: &str| argv[argv.iter().position(|a| a == flag).unwrap() + 1].clone();
    let (system, settings_file, mcp, session) = (
        at("--system-prompt-file"),
        at("--settings"),
        at("--mcp-config"),
        at("--session-id"),
    );
    assert!(system.ends_with("/system.md") && settings_file.ends_with("/settings.json"));
    let expected: Vec<String> = [
        "-p",
        "--model",
        "claude-sonnet-5-5[1m]",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--tools",
        "",
        "--system-prompt-file",
        &system,
        "--settings",
        &settings_file,
        "--setting-sources",
        "",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--max-turns",
        "1",
        "--permission-mode",
        "dontAsk",
        "--no-session-persistence",
        "--mcp-config",
        &mcp,
        "--session-id",
        &session,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    assert_eq!(argv, expected);

    // The child env: what the original sets, with the same values.
    let env = &run["env"];
    let base_url = env_value(run, "ANTHROPIC_BASE_URL");
    for (name, value) in [
        ("ENABLE_TOOL_SEARCH", "false"),
        ("CLAUDE_CODE_MAX_RETRIES", "0"),
        ("DISABLE_AUTO_COMPACT", "1"),
        ("DISABLE_COMPACT", "1"),
        ("DISABLE_AUTOUPDATER", "1"),
        ("DISABLE_FEEDBACK_COMMAND", "1"),
        ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "1"),
        ("CLAUDE_CODE_DISABLE_ARTIFACT", "1"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("DISABLE_TELEMETRY", "1"),
        ("DISABLE_ERROR_REPORTING", "1"),
        ("CLAUDE_CODE_TOTAL_TOKENS_REMINDER", "off"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
        ("CLAUDE_CODE_DISABLE_FILE_MENTIONS", "1"),
        ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "32000"),
        ("USER", "tester"),
        ("LOGNAME", "tester"),
    ] {
        assert_eq!(env[name], value, "{name}");
    }
    assert!(base_url.is_none(), "the base URL is not echoed by the fake");
    // Exactly: the inherited variables Haecceity keeps, plus the original's own.
    // The `/bin/sh` wrapper and the system python add their own (PWD, SHLVL, SDKROOT, …): only
    // names Haecceity could have passed or set are compared.
    let names: Vec<&str> = run["env_names"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|n| {
            fake.env.contains_key(*n)
                || n.starts_with("CLAUDE")
                || n.starts_with("ANTHROPIC")
                || n.contains("DISABLE")
                || ["ENABLE_TOOL_SEARCH", "LOGNAME"].contains(n)
        })
        .collect();
    let mut want = vec![
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_DISABLE_ARTIFACT",
        "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
        "CLAUDE_CODE_DISABLE_CLAUDE_MDS",
        "CLAUDE_CODE_DISABLE_FILE_MENTIONS",
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
        "CLAUDE_CODE_DISABLE_TERMINAL_TITLE",
        "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
        "CLAUDE_CODE_MAX_RETRIES",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_TOTAL_TOKENS_REMINDER",
        "CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND",
        "DISABLE_AUTOUPDATER",
        "DISABLE_AUTO_COMPACT",
        "DISABLE_COMPACT",
        "DISABLE_ERROR_REPORTING",
        "DISABLE_FEEDBACK_COMMAND",
        "DISABLE_TELEMETRY",
        "ENABLE_TOOL_SEARCH",
        "FAKE_LOG",
        "HOME",
        "LOGNAME",
        "PATH",
        "HAE_CLAUDE_SHAPE",
        "HAE_NO_REAL_CLAUDE",
        "USER",
    ];
    want.sort_unstable();
    assert_eq!(names, want, "no parent-session marker reaches the child");

    // Native's headers as it sent them; transfer encoding identity; no gzip to a non-Anthropic host.
    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let sent = &received[0];
    assert_eq!(sent.url.query(), Some("beta=true"));
    let mut header_names: Vec<&str> = sent.headers.keys().map(|k| k.as_str()).collect();
    header_names.sort_unstable();
    assert_eq!(
        header_names,
        [
            "accept",
            "accept-encoding",
            "anthropic-version",
            "authorization",
            "content-length",
            "content-type",
            "host",
            "user-agent"
        ]
    );
    assert_eq!(sent.headers["accept-encoding"], "identity");
    assert_eq!(sent.headers["accept"], "application/json");
    assert_eq!(
        sent.headers["user-agent"],
        "claude-cli/2.1.300 (external, sdk-cli)"
    );
    // The body: native's, plus `eager_input_streaming` on each tool (admission.py:453).
    let mut native = run["body"].clone();
    for tool in native["tools"].as_array_mut().unwrap() {
        tool["eager_input_streaming"] = json!(true);
    }
    let forwarded: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(forwarded, native);

    // The shape line: diagnostic, and secret-free.
    let text = std::fs::read_to_string(&shape_file).unwrap();
    assert!(!text.contains(TOKEN) && !text.contains("di hola") && !text.contains("/admit/"));
    let line: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert!(line["entrypoint"].is_null());
    assert_eq!(
        line["sent"]["headers"]["user-agent"],
        "claude-cli/2.1.300 (external, sdk-cli)"
    );
    assert_eq!(line["sent"]["path"], "/v1/messages?beta=true");
    assert_eq!(
        line["sent"]["body"]["messages"][0]["content"][0]["text"],
        "<len 7>"
    );
    assert_eq!(line["received"]["status"], 200);
    assert!(line["argv"].to_string().contains("<relay>/mcp"));
    assert!(
        !line["env_names"]
            .to_string()
            .contains("CLAUDE_AGENT_SDK_VERSION"),
        "{line}"
    );
}

fn env_value<'a>(run: &'a Value, name: &str) -> Option<&'a str> {
    run["env"].get(name).and_then(Value::as_str)
}

/// CS2: `caller` = `claude-code-default` (the default; setting or `HAE_CLAUDE_CALLER`) leaves
/// Claude Code its own caller name (an inherited one is removed); any other value, another product's name
/// included, is refused before Claude Code starts.
#[tokio::test]
async fn the_caller_setting_has_two_values_and_refuses_any_other() {
    let _one = ONE_AT_A_TIME.lock().await;
    async fn turn(fake: &Fake, settings: Value) -> Result<(Value, Value, Value), ProviderError> {
        let server = upstream(ok(text_reply("Hello"))).await;
        let mut settings = settings;
        settings["upstream_url"] = json!(server.uri());
        let p = fake.provider(settings);
        collect(&p, request(vec![Message::user("di hola")])).await?;
        let run = fake.log().pop().unwrap();
        let sent = server.received_requests().await.unwrap();
        let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
        let ua = json!(sent[0].headers["user-agent"].to_str().unwrap());
        Ok((run, body["system"][0].clone(), ua))
    }
    let mut fake = Fake::new();
    // `hae` when set: Haecceity's own caller name.
    let (run, billing, ua) = turn(&fake, json!({"caller": "hae"})).await.unwrap();
    assert_eq!(run["env"]["CLAUDE_CODE_ENTRYPOINT"], "hae");
    assert_eq!(ua, "claude-cli/2.1.300 (external, hae)");
    assert!(
        billing["text"]
            .as_str()
            .unwrap()
            .contains("cc_entrypoint=hae;")
    );
    // The default: no caller name set, an inherited one removed, Claude Code's own used.
    fake.env
        .insert("CLAUDE_CODE_ENTRYPOINT".into(), "inherited".into());
    let shape = fake.home.join("shape.jsonl");
    fake.env
        .insert("HAE_CLAUDE_SHAPE".into(), shape.display().to_string());
    let (run, billing, ua) = turn(&fake, json!({})).await.unwrap();
    assert!(run["env"]["CLAUDE_CODE_ENTRYPOINT"].is_null(), "{run}");
    assert_eq!(ua, "claude-cli/2.1.300 (external, sdk-cli)");
    assert!(
        billing["text"]
            .as_str()
            .unwrap()
            .contains("cc_entrypoint=sdk-cli;")
    );
    let line: Value = serde_json::from_str(
        std::fs::read_to_string(&shape)
            .unwrap()
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(line["caller"], "claude-code-default");
    assert!(line["entrypoint"].is_null());
    assert_eq!(
        line["sent"]["headers"]["user-agent"],
        "claude-cli/2.1.300 (external, sdk-cli)"
    );
    assert!(
        line["sent"]["body"]["system"][0]["text"]
            .as_str()
            .unwrap()
            .contains("cc_entrypoint=sdk-cli")
    );
    // `/usage` shows the plan window the last answer reported.
    let usage = fake.provider(json!({})).usage().await.unwrap();
    assert!(
        usage.contains(
            &"  5-hour window: allowed, 12% used, resets 2026-12-17T12:00:00Z".to_owned()
        ) && usage.contains(&"  Extra usage: rejected, (out_of_credits)".to_owned()),
        "{usage:?}"
    );
    // The one-run override wins over the setting, and never reaches Claude Code.
    fake.env
        .insert("HAE_CLAUDE_CALLER".into(), "claude-code-default".into());
    let (run, _, ua) = turn(&fake, json!({"caller": "hae"})).await.unwrap();
    assert_eq!(ua, "claude-cli/2.1.300 (external, sdk-cli)");
    assert!(!run["env_names"].to_string().contains("HAE_CLAUDE_CALLER"));
    fake.env.insert("HAE_CLAUDE_CALLER".into(), "hae".into());
    let (_, _, ua) = turn(&fake, json!({"caller": "claude-code-default"}))
        .await
        .unwrap();
    assert_eq!(ua, "claude-cli/2.1.300 (external, hae)");
    fake.env.remove("HAE_CLAUDE_CALLER");
    // Anything else is refused before Claude Code starts, naming the two values.
    let before = fake.log().len();
    for (settings, env) in [
        (json!({"caller": "hermes-agent"}), None),
        (json!({"caller": 3}), None),
        (json!({}), Some("hermes-agent")),
        (json!({}), Some("sdk-cli")),
    ] {
        match env {
            Some(v) => fake.env.insert("HAE_CLAUDE_CALLER".into(), v.into()),
            None => fake.env.remove("HAE_CLAUDE_CALLER"),
        };
        let err = turn(&fake, settings.clone()).await.unwrap_err();
        let text = err.to_string();
        assert!(matches!(err, ProviderError::BadRequest { .. }), "{text}");
        assert!(
            text.contains("`hae` or `claude-code-default`"),
            "{settings} {env:?}: {text}"
        );
    }
    assert_eq!(fake.log().len(), before, "no Claude Code was started");
}

/// UIB1: Claude Code's two levels above `high` reach the CLI as `--effort xhigh|max` and the
/// upstream body's `output_config.effort`, as Claude Code itself sets them.
#[tokio::test]
async fn xhigh_and_max_reach_the_cli_flag_and_the_body() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (effort, word) in [
        (hae_provider::Effort::XHigh, "xhigh"),
        (hae_provider::Effort::Max, "max"),
    ] {
        let fake = Fake::new();
        let server = upstream(ok(text_reply("Hello"))).await;
        let p = fake.provider(settings(&server));
        let mut req = request(vec![Message::user("hi")]);
        req.model = "opus".into();
        req.reasoning.effort = Some(effort);
        collect(&p, req).await.unwrap();
        let log = fake.log();
        let run = &log[0];
        let argv = run["argv"].as_array().unwrap();
        assert!(has_arg(argv, "--effort", word), "{word}: {argv:?}");
        assert!(has_arg(argv, "--model", "claude-opus-5-5[1m]"), "{argv:?}");
        assert_eq!(run["body"]["output_config"], json!({"effort": word}));
    }
}

/// T105-001: thinking off reaches a model that always thinks as the lowest effort; `disabled` is
/// sent where it is taken, and a model that refuses it names it, through the CLI's escaped error.
#[tokio::test]
async fn thinking_off_per_model_and_the_named_refusal() {
    let _one = ONE_AT_A_TIME.lock().await;
    let off = |model: &str| {
        let mut req = request(vec![Message::user("summarise")]);
        req.model = model.into();
        req.reasoning.effort = Some(hae_provider::Effort::None);
        req
    };
    let fake = Fake::new();
    let server = upstream(ok(text_reply("Hello"))).await;
    let p = fake.provider(settings(&server));
    for model in ["claude-sonnet-5-6", "claude-opus-5"] {
        collect(&p, off(model)).await.unwrap();
    }
    let log = fake.log();
    assert!(log[0]["body"].get("thinking").is_none(), "{}", log[0]);
    assert_eq!(log[0]["body"]["output_config"], json!({"effort": "low"}));
    assert_eq!(log[1]["body"]["thinking"], json!({"type": "disabled"}));

    let said = "\"thinking.type.disabled\" is not supported for this model. Use \"thinking.type.adaptive\" and to minimize thinking, set \"output_config.effort\" to \"low\".";
    let server = upstream(ResponseTemplate::new(400).set_body_json(
        json!({"type": "error", "error": {"type": "invalid_request_error", "message": said}}),
    ))
    .await;
    let p = fake.provider(settings(&server));
    let mut req = off("claude-nova-1");
    let error = collect(&p, req.clone()).await.unwrap_err();
    assert!(
        matches!(&error, ProviderError::UnsupportedParam { names, .. } if names == &["thinking.type.disabled"]),
        "{error:?}"
    );
    assert!(req.without_param("thinking.type.disabled"));
    let body: Value = serde_json::from_str(&p.prepare(&req).unwrap().body).unwrap();
    assert_eq!(body["thinking"]["type"], "adaptive");
    assert_eq!(body["output_config"], json!({"effort": "low"}));
}

/// T105-002: the window Claude Code used comes with the answer, before its usage; its own "Prompt
/// is too long" (no request, no status) is an overflow, not a transport error to repeat.
#[tokio::test]
async fn the_window_and_the_overflow_claude_code_reports() {
    let _one = ONE_AT_A_TIME.lock().await;
    let ask = || {
        let mut req = request(vec![Message::user("hi")]);
        req.model = "claude-sonnet-5-6".into();
        req
    };
    let mut fake = Fake::new();
    let server = upstream(ok(text_reply("Hello"))).await;
    fake.env.insert("FAKE_WINDOW".into(), "200000".into());
    let events = collect(&fake.provider(settings(&server)), ask()).await;
    let events = events.unwrap();
    let at = |f: fn(&ProviderEvent) -> bool| events.iter().position(f);
    let window = at(|e| matches!(e, ProviderEvent::ContextWindow(200_000)));
    let usage = at(|e| matches!(e, ProviderEvent::Usage(_)));
    assert!(window.is_some() && window < usage, "{events:?}");

    fake.env.insert(
        "FAKE_NATIVE_ERROR".into(),
        "invalid_request:Prompt is too long".into(),
    );
    let error = collect(&fake.provider(settings(&server)), ask()).await;
    let error = error.unwrap_err();
    assert!(
        matches!(error, ProviderError::ContextOverflow { .. }),
        "{error:?}"
    );
}

/// 0.3.2 AT3a: the subscription path carries a person's picture in the frame it gives the CLI, and
/// the diagnostic of the request says only how long it is.
#[tokio::test]
async fn the_frames_carry_the_picture_and_the_shape_log_does_not() {
    let _one = ONE_AT_A_TIME.lock().await;
    let mut fake = Fake::new();
    let shape = fake.home.join("shape.jsonl");
    fake.env
        .insert("HAE_CLAUDE_SHAPE".into(), shape.display().to_string());
    let server = upstream(ok(text_reply("Hello"))).await;
    let data = "UElDVFVSRS1CWVRFUw==";
    let picture = json!({"kind": "image", "name": "a.png", "picture": {
        "media_type": "image/png", "width": 1, "height": 1, "bytes": 13,
        "sha256": "00", "data": data }});
    let message = Message::User {
        content: "look\n\n[picture 1: \"a.png\"]".into(),
        attachments: vec![serde_json::from_value(picture).unwrap()],
        steer: false,
        typed: None,
    };
    collect(&fake.provider(settings(&server)), request(vec![message]))
        .await
        .unwrap();
    let frames = fake.log()[0]["frames"].to_string();
    assert!(frames.contains(data), "{frames}");
    assert!(frames.contains("\"type\":\"image\""), "{frames}");
    let shape = std::fs::read_to_string(shape).unwrap();
    assert!(shape.contains("\"image\""), "{shape}");
    assert!(!shape.contains(data), "{shape}");
}
