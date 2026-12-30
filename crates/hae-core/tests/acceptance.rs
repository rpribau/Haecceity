//! Acceptance tests of docs/ARCHITECTURE.md §9.5, one function per listed item.

mod common;

use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_config::{CommandConfig, CompactionConfig, DEFAULT_MODEL};
use hae_core::*;
use hae_protocol::{
    AgentEvent, FinishReason, Message, Op, PermissionAction, PermissionMode, PermissionReply,
    PermissionRule, Ruleset, ToolDefinition, TurnEnd, Usage,
};
use hae_provider::{ProviderError, ProviderEvent, ToolChoice};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};

const INVALID: &str = "The arguments provided to the tool are invalid: ";

#[tokio::test]
async fn text_turn() {
    let script = vec![Reply::Events(vec![
        ProviderEvent::ReasoningDelta("hmm".into()),
        ProviderEvent::TextDelta("Hel".into()),
        ProviderEvent::TextDelta("lo".into()),
        ProviderEvent::Usage(usage(42)),
        ProviderEvent::Finish(FinishReason::Stop),
    ])];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    assert_eq!(
        kinds(&events),
        [
            "turn_started",
            "step_started",
            "reasoning_delta",
            "text_delta",
            "text_delta",
            "usage_updated",
            "turn_verdict",
            "turn_finished"
        ]
    );
    assert_eq!(events[1], AgentEvent::StepStarted { step: 1 });
    assert_eq!(
        events[5],
        AgentEvent::UsageUpdated {
            usage: usage(42),
            context_window: 262_144
        }
    );
    assert_eq!(finish_reason(&events), TurnEnd::Completed);

    let session = h.store().load(&h.session_id).unwrap();
    assert_eq!(
        session.messages,
        [
            Message::user("hi"),
            Message::Assistant {
                content: Some("Hello".into()),
                reasoning: Some("hmm".into()),
                tool_calls: vec![]
            }
        ]
    );
    assert_eq!(session.last_usage, usage(42));
    assert_eq!(session.title.as_deref(), Some("hi"));
    let request = &h.provider.requests()[0];
    assert!(matches!(request.messages[0], Message::System { .. }));
    assert_eq!(request.model, DEFAULT_MODEL);
    assert_eq!(request.tool_choice, ToolChoice::Auto);
}

#[tokio::test]
async fn tool_loop() {
    // finish_reason `stop` despite tool calls: the loop must continue anyway.
    let script = vec![
        calls_with(
            &[
                ("c1", "echo", r#"{"text":"a"}"#),
                ("c2", "echo", r#"{"text":"b"}"#),
            ],
            FinishReason::Stop,
        ),
        text("done"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(events.contains(&AgentEvent::StepStarted { step: 2 }));
    let started: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::ToolCallStarted { call } => Some(call.id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(started, ["c1", "c2"]);
    assert!(events.contains(&AgentEvent::ToolCallFinished {
        call_id: "c2".into(),
        title: "echo".into(),
        output: "b".into(),
        is_error: false,
        metadata: serde_json::Value::Null,
    }));

    let requests = h.provider.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        tool_results(&requests[1]),
        [("c1".into(), "a".into()), ("c2".into(), "b".into())]
    );
    match &requests[1].messages[2] {
        Message::Assistant { tool_calls, .. } => assert_eq!(tool_calls.len(), 2),
        other => panic!("expected the assistant tool-call message, got {other:?}"),
    }
}

#[tokio::test]
async fn invalid_calls() {
    let script = vec![
        calls(&[
            ("c1", "nope", "{}"),
            ("c2", "echo", "{"),
            ("c3", "echo", r#"{"text": 5}"#),
            ("c4", "ECHO", r#"{"text": "case"}"#),
        ]),
        text("ok"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let results = tool_results(&h.provider.requests()[1]);
    for (id, content) in &results[..3] {
        assert!(content.starts_with(INVALID), "{id}: {content}");
    }
    assert!(results[0].1.contains("unknown tool"));
    assert!(results[1].1.contains("not valid JSON"));
    assert!(results[2].1.contains("schema"));
    assert_eq!(results[3].1, "case");
}

#[tokio::test]
async fn doom_loop() {
    let same = r#"{"text":"x"}"#;
    let script = vec![
        calls(&[("c1", "echo", same)]),
        calls(&[("c2", "echo", same)]),
        calls(&[("c3", "echo", same)]),
        text("stopped"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h
        .turn_with("loop", |e| match e {
            AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Once,
            }],
            _ => vec![],
        })
        .await;
    let asks: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].permission, "doom_loop");
    assert_eq!(asks[0].patterns, ["echo"]);
    assert_eq!(asks[0].tool_call_id.as_deref(), Some("c3"));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}

#[tokio::test]
async fn max_steps() {
    let script = vec![calls(&[("c1", "echo", r#"{"text":"a"}"#)]), text("summary")];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::MaxSteps);
    let requests = h.provider.requests();
    assert_eq!(requests[0].tool_choice, ToolChoice::Auto);
    assert_eq!(requests[1].tool_choice, ToolChoice::Auto);
    assert!(!requests[1].tools.is_empty(), "definitions are kept");
    assert_eq!(
        requests[1].messages.last(),
        Some(&Message::user(MAX_STEPS_PROMPT))
    );
    // The prompt is request-only, never stored.
    let session = h.store().load(&h.session_id).unwrap();
    assert!(!session.messages.iter().any(|m| matches!(
        m,
        Message::User { content, .. } if content == MAX_STEPS_PROMPT
    )));
}

#[tokio::test]
async fn max_steps_text_drops_tool_markup() {
    // The model writes a tool call as text on the last step: it must not become the answer.
    let markup = "Let me run the tests.\n<tool_call>\n<function=exec>\n<parameter=command>\ncargo test\n</parameter>\n</function>\n</tool_call>";
    let script = vec![calls(&[("c1", "echo", r#"{"text":"a"}"#)]), text(markup)];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::MaxSteps);
    let session = h.store().load(&h.session_id).unwrap();
    assert_eq!(
        session.messages.last(),
        Some(&Message::Assistant {
            content: Some("Let me run the tests.".into()),
            reasoning: None,
            tool_calls: vec![]
        })
    );
}

#[tokio::test(start_paused = true)]
async fn retries() {
    let rate_limited = || {
        Reply::Error(ProviderError::RateLimited {
            message: "Too Many Requests".into(),
            retry_after: None,
        })
    };
    let mut h = Harness::start(
        vec![rate_limited(), rate_limited(), text("ok")],
        fake_tools(),
        json!({}),
    )
    .await;
    let start = tokio::time::Instant::now();
    let events = h.turn("hi").await;
    let elapsed = start.elapsed().as_millis() as u64;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let retries: Vec<(u32, u64)> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Retrying {
                attempt, delay_ms, ..
            } => Some((*attempt, *delay_ms)),
            _ => None,
        })
        .collect();
    assert_eq!(retries.len(), 2);
    assert_eq!(retries[0].0, 1);
    assert!((2_000..=2_500).contains(&retries[0].1), "{retries:?}");
    assert_eq!(retries[1].0, 2);
    assert!((4_000..=5_000).contains(&retries[1].1), "{retries:?}");
    let waited = retries[0].1 + retries[1].1;
    assert!(
        (waited..waited + 50).contains(&elapsed),
        "{elapsed} vs {waited}"
    );

    // Auth errors fail at once.
    let auth = Reply::Error(ProviderError::Auth {
        status: 403,
        message: "Authorization failed".into(),
    });
    let mut h = Harness::start(vec![auth], fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    assert!(
        matches!(finish_reason(&events), TurnEnd::Failed { message } if message.contains("Authorization failed"))
    );
    assert!(!kinds(&events).contains(&"retrying".to_owned()));
    assert_eq!(h.provider.requests().len(), 1);

    // 404/410 move to the next fallback model.
    let fallback = "nvidia/nemotron-3.5-super-vl-120b-a12b";
    let gone = Reply::Error(ProviderError::ModelUnavailable {
        model: DEFAULT_MODEL.into(),
        status: 410,
        message: "Gone".into(),
    });
    let config = json!({"fallback_models": [fallback]});
    let mut h = Harness::start(vec![gone, text("ok")], fake_tools(), config).await;
    let events = h.turn("hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(events.contains(&AgentEvent::SettingsChanged {
        agent: "build".into(),
        model: fallback.into(),
        thinking: true,
        reasoning_budget: None,
    }));
    let requests = h.provider.requests();
    assert_eq!(requests[0].model, DEFAULT_MODEL);
    assert_eq!(requests[1].model, fallback);
}

#[tokio::test]
async fn length_recovery() {
    let truncated = Reply::Events(vec![
        ProviderEvent::ReasoningDelta("long thoughts".into()),
        ProviderEvent::Usage(usage(16_384)),
        ProviderEvent::Finish(FinishReason::Length),
    ]);
    let mut h = Harness::start(vec![truncated, text("ok")], fake_tools(), json!({})).await;
    let events = h.turn("hi").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].reasoning.on, Some(true));
    assert_eq!(requests[1].reasoning.on, Some(false));
    assert_eq!(
        kinds(&events)
            .iter()
            .filter(|k| *k == "step_started")
            .count(),
        1
    );
}

fn reply_to(reply: PermissionReply) -> impl FnMut(&AgentEvent) -> Vec<Op> {
    let mut answered = false;
    move |e| match e {
        AgentEvent::PermissionRequested { request } if !answered => {
            answered = true;
            vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: reply.clone(),
            }]
        }
        _ => vec![],
    }
}

fn count(events: &[AgentEvent], kind: &str) -> usize {
    kinds(events).iter().filter(|k| *k == kind).count()
}

/// `AskTool` under a look's name: since T75-005 only looks are pending at the same time.
struct LookAsk;

impl Tool for LookAsk {
    fn name(&self) -> &str {
        "list"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "list".into(),
            ..AskTool.definition()
        }
    }

    fn execute(
        &self,
        args: Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move { AskTool.execute(args, ctx).await })
    }
}

#[tokio::test]
async fn permissions() {
    // wildcard_match
    for (input, pattern, want) in [
        ("git status", "git *", true),
        ("git", "git *", true),
        ("gitx", "git *", false),
        ("git status --short", "git status *", true),
        ("src/main.rs", "*.rs", true),
        ("src/main.rs", "src/*", true),
        ("a.txt", "?.txt", true),
        ("ab.txt", "?.txt", false),
        (r"C:\dir\file", "C:/dir/*", true),
        ("anything", "*", true),
        ("", "*", true),
        ("abc", "abc", true),
        ("abcd", "abc", false),
        ("xabc", "abc", false),
        ("a.env", "*.env", true),
        (".env.example", "*.env.*", true),
    ] {
        assert_eq!(wildcard_match(input, pattern), want, "{input} vs {pattern}");
    }

    // evaluate: last match wins, no match → ask
    let rules = |list: &[(&str, &str, PermissionAction)]| {
        Ruleset(
            list.iter()
                .map(|(permission, pattern, action)| PermissionRule {
                    permission: (*permission).into(),
                    pattern: (*pattern).into(),
                    action: *action,
                })
                .collect(),
        )
    };
    use PermissionAction::*;
    let base = rules(&[("bash", "*", Ask), ("bash", "git *", Allow)]);
    let user = rules(&[("bash", "git push *", Deny)]);
    assert_eq!(evaluate("bash", "git status", &[&base, &user]), Allow);
    assert_eq!(evaluate("bash", "git push origin", &[&base, &user]), Deny);
    assert_eq!(evaluate("bash", "ls", &[&base, &user]), Ask);
    assert_eq!(evaluate("edit", "x", &[&base, &user]), Ask);
    let defaults = default_ruleset();
    assert_eq!(evaluate("read", "src/a.rs", &[&defaults]), Allow);
    assert_eq!(evaluate("read", ".env", &[&defaults]), Ask);
    assert_eq!(evaluate("read", "cfg/.env.local", &[&defaults]), Ask);
    assert_eq!(evaluate("read", ".env.example", &[&defaults]), Allow);
    assert_eq!(evaluate("doom_loop", "echo", &[&defaults]), Ask);
    assert_eq!(evaluate("external_directory", "/tmp/*", &[&defaults]), Ask);
    assert_eq!(evaluate("mcp_project_server", "x", &[&defaults]), Ask);

    let ask_rules = json!({"permission": {"ask": "ask"}});

    // Once
    let mut h = Harness::start(
        vec![calls(&[("c1", "ask", r#"{"pattern":"p"}"#)]), text("ok")],
        fake_tools(),
        ask_rules.clone(),
    )
    .await;
    let events = h.turn_with("go", reply_to(PermissionReply::Once)).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let request = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(request.session_id, h.session_id);
    assert_eq!(request.tool_call_id.as_deref(), Some("c1"));
    assert!(events.contains(&AgentEvent::PermissionResolved {
        request_id: request.id.clone(),
        reply: PermissionReply::Once
    }));
    assert_eq!(tool_results(&h.provider.requests()[1])[0].1, "done");

    // Always auto-resolves the other pending request with the same pattern, and is remembered.
    let both = calls(&[
        ("c1", "list", r#"{"pattern":"x"}"#),
        ("c2", "list", r#"{"pattern":"x"}"#),
    ]);
    // Extra key: not a third identical call (that would trip the doom-loop guard).
    let again = calls(&[("c3", "list", r#"{"pattern":"x","n":1}"#)]);
    let mut h = Harness::start(
        vec![both, again, text("ok")],
        registry(vec![Arc::new(LookAsk)]),
        ask_rules.clone(),
    )
    .await;
    let mut seen = 0;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { request } => {
                seen += 1;
                if seen == 1 {
                    // Answer only after both are pending.
                    vec![]
                } else {
                    vec![Op::PermissionReply {
                        request_id: request.id.clone(),
                        reply: PermissionReply::Always,
                    }]
                }
            }
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(count(&events, "permission_requested"), 2);
    assert_eq!(count(&events, "permission_resolved"), 2);
    let results = tool_results(&h.provider.requests()[2]);
    assert!(results.iter().all(|(_, c)| c == "done"), "{results:?}");

    // Reject without feedback cascades to every pending request and stops the turn.
    let two = calls(&[
        ("c1", "list", r#"{"pattern":"r1"}"#),
        ("c2", "list", r#"{"pattern":"r2"}"#),
    ]);
    let mut h = Harness::start(
        vec![two],
        registry(vec![Arc::new(LookAsk)]),
        ask_rules.clone(),
    )
    .await;
    let mut pending = Vec::new();
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { request } => {
                pending.push(request.id.clone());
                if pending.len() == 2 {
                    vec![Op::PermissionReply {
                        request_id: pending[0].clone(),
                        reply: PermissionReply::Reject { feedback: None },
                    }]
                } else {
                    vec![]
                }
            }
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::PermissionRejected);
    assert_eq!(count(&events, "permission_resolved"), 2);
    let session = h.store().load(&h.session_id).unwrap();
    let rejected: Vec<_> = session
        .messages
        .iter()
        .filter(|m| matches!(m, Message::Tool { content, .. } if content == "This tool call was rejected, which ended the turn."))
        .collect();
    assert_eq!(rejected.len(), 2);
    assert_eq!(h.provider.requests().len(), 1);

    // Reject with feedback becomes the tool error and the loop continues.
    let mut h = Harness::start(
        vec![calls(&[("c1", "ask", r#"{"pattern":"p"}"#)]), text("ok")],
        fake_tools(),
        ask_rules,
    )
    .await;
    let feedback = PermissionReply::Reject {
        feedback: Some("use the other file".into()),
    };
    let events = h.turn_with("go", reply_to(feedback)).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(
        tool_results(&h.provider.requests()[1])[0].1,
        "use the other file"
    );

    // Fully denied tools are absent from the definitions (config deny and plan mode).
    let mut h = Harness::start(
        vec![text("a"), text("b")],
        ToolRegistry::with_builtins(),
        json!({"permission": {"webfetch": "deny"}}),
    )
    .await;
    h.turn("one").await;
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    h.turn("two").await;
    let names = |i: usize| -> Vec<String> {
        h.provider.requests()[i]
            .tools
            .iter()
            .map(|t| t.name.clone())
            .collect()
    };
    let build = names(0);
    assert!(build.contains(&"edit".into()) && build.contains(&"write".into()));
    assert!(!build.contains(&"webfetch".into()));
    let plan = names(1);
    assert!(!plan.contains(&"edit".into()) && !plan.contains(&"write".into()));
    assert!(plan.contains(&"read".into()) && plan.contains(&"bash".into()));

    // `.env` reads ask by default (real read tool).
    let mut h = Harness::start(
        vec![
            calls(&[("c1", "read", r#"{"filePath":".env"}"#)]),
            text("ok"),
        ],
        ToolRegistry::with_builtins(),
        json!({}),
    )
    .await;
    std::fs::write(h.project().join(".env"), "SECRET=1\n").unwrap();
    let events = h
        .turn_with("read it", reply_to(PermissionReply::Once))
        .await;
    let asked = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::PermissionRequested { request } => Some(request.clone()),
            _ => None,
        })
        .expect(".env read must ask");
    assert_eq!(asked.permission, "read");
    assert_eq!(asked.patterns, [".env"]);
    assert!(
        tool_results(&h.provider.requests()[1])[0]
            .1
            .contains("SECRET=1")
    );
}

#[tokio::test]
async fn interrupt() {
    // Mid-stream.
    let stall = Reply::Stall(vec![ProviderEvent::TextDelta("partial".into())]);
    let mut h = Harness::start(vec![stall, text("after")], fake_tools(), json!({})).await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::TextDelta { .. } => vec![Op::Interrupt],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    // The engine is still usable.
    assert_eq!(finish_reason(&h.turn("again").await), TurnEnd::Completed);

    // Mid-tool.
    let wait = WaitTool::default();
    let token = wait.token.clone();
    let tools = registry(vec![Arc::new(wait), Arc::new(EchoTool)]);
    let script = vec![calls(&[
        ("c1", "wait", "{}"),
        ("c2", "echo", r#"{"text":"quick"}"#),
    ])];
    let mut h = Harness::start(script, tools, json!({})).await;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let mut events = Vec::new();
    while token.lock().unwrap().is_none() {
        events.push(recv(&mut h.handle).await);
    }
    h.send(Op::Interrupt).await;
    events.extend(h.collect(&mut |_| vec![]).await);
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    assert!(token.lock().unwrap().as_ref().unwrap().is_cancelled());
    assert!(events.contains(&AgentEvent::ToolCallFinished {
        call_id: "c1".into(),
        title: "wait".into(),
        output: "[Tool execution was interrupted]".into(),
        is_error: true,
        metadata: serde_json::Value::Null,
    }));
    let session = h.store().load(&h.session_id).unwrap();
    assert!(session.messages.contains(&Message::Tool {
        tool_call_id: "c1".into(),
        content: "[Tool execution was interrupted]".into(),
        // UI9: the stored message keeps what the event showed.
        is_error: true,
        metadata: json!({"title": "wait"}),
    }));
}

fn tool_message(content: String) -> Message {
    Message::Tool {
        tool_call_id: "t".into(),
        content,
        is_error: false,
        metadata: serde_json::Value::Null,
    }
}

fn user(content: &str) -> Message {
    Message::user(content)
}

#[tokio::test]
async fn compaction() {
    // is_overflow arithmetic
    let config = CompactionConfig::default();
    let at = |total| Usage {
        total_tokens: total,
        ..Usage::default()
    };
    // reserved = min(20_000, max_output) = 16_384 → threshold 100_000 - 16_384 = 83_616
    assert!(!is_overflow(&at(83_615), 100_000, 16_384, &config));
    assert!(is_overflow(&at(83_616), 100_000, 16_384, &config));
    // reserved capped at 20_000
    assert!(!is_overflow(&at(79_999), 100_000, 64_000, &config));
    assert!(is_overflow(&at(80_000), 100_000, 64_000, &config));
    let explicit = CompactionConfig {
        reserved_tokens: Some(1_000),
        ..CompactionConfig::default()
    };
    assert!(!is_overflow(&at(98_999), 100_000, 64_000, &explicit));
    assert!(is_overflow(&at(99_000), 100_000, 64_000, &explicit));
    let off = CompactionConfig {
        auto: false,
        ..CompactionConfig::default()
    };
    assert!(!is_overflow(&at(1_000_000), 100_000, 16_384, &off));
    assert_eq!(estimate_tokens("abcd"), 1);
    assert_eq!(estimate_tokens("abcdef"), 2);
    assert_eq!(estimate_tokens(""), 0);

    // prune: protect the last two user turns and the newest 40k tokens; need ≥ 20k.
    let big = || "x".repeat(120_000); // 30k tokens
    let mut messages = vec![
        user("u1"),
        tool_message(big()),
        tool_message(big()),
        tool_message(big()),
        user("u2"),
        tool_message(big()),
        user("u3"),
        tool_message(big()),
    ];
    assert_eq!(prune(&mut messages), 60_000);
    let cleared =
        |m: &Message| matches!(m, Message::Tool { content, .. } if content == PRUNED_TOOL_OUTPUT);
    let flags: Vec<bool> = messages.iter().map(cleared).collect();
    assert_eq!(
        flags,
        [false, true, true, false, false, false, false, false]
    );
    // A second pass finds nothing new.
    assert_eq!(prune(&mut messages), 0);

    let small = || "x".repeat(40_000); // 10k tokens
    let mut messages = vec![user("u1")];
    messages.extend((0..5).map(|_| tool_message(small())));
    messages.extend([user("u2"), user("u3")]);
    let before = messages.clone();
    assert_eq!(prune(&mut messages), 0, "only 10k would be cleared");
    assert_eq!(messages, before);

    // ContextOverflow → compaction → one retry; history then starts at the summary.
    let overflow = Reply::Error(ProviderError::ContextOverflow {
        message: "maximum context length exceeded".into(),
    });
    let script = vec![text("first"), overflow, text("SUMMARY"), text("answer")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    h.turn("one").await;
    let events = h.turn("two").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(events.contains(&AgentEvent::CompactionStarted { auto: true }));
    assert!(events.contains(&AgentEvent::CompactionFinished));
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 4);
    let summariser = &requests[2];
    assert!(summariser.tools.is_empty());
    match (&summariser.messages[0], &summariser.messages[1]) {
        (Message::System { content: system }, Message::User { content, .. }) => {
            assert!(system.starts_with("You are a context summarization agent"));
            assert!(content.contains("User: one") && content.contains("User: two"));
            assert!(content.contains("You MUST summarize the conversation above"));
        }
        other => panic!("unexpected summariser request {other:?}"),
    }
    let retry = &requests[3];
    assert_eq!(
        retry.messages[1],
        Message::Assistant {
            // The harness's digest follows the model's summary (V7); nothing ran here.
            content: Some(
                "SUMMARY\n\n<trace-digest>\nchanges: none\nruns: none\ncheck: none\nflags: none\n</trace-digest>"
                    .into()
            ),
            reasoning: None,
            tool_calls: vec![]
        }
    );
    assert!(
        matches!(&retry.messages[2], Message::User { content, .. } if content.starts_with("Continue"))
    );
    let session = h.store().load(&h.session_id).unwrap();
    let index = session.summary_index.unwrap();
    assert_eq!(retry.messages[1..], session.messages[index..index + 2]);

    // Auto compaction from the last usage before the next step.
    let near_full = Reply::Events(vec![
        ProviderEvent::TextDelta("big".into()),
        ProviderEvent::Usage(usage(250_000)),
        ProviderEvent::Finish(FinishReason::Stop),
    ]);
    let script = vec![near_full, text("SUMMARY"), text("fine")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    h.turn("one").await;
    let events = h.turn("two").await;
    assert!(events.contains(&AgentEvent::CompactionStarted { auto: true }));
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 3);
}

#[tokio::test]
async fn reasoning_history() {
    let thinking = || {
        Reply::Events(vec![
            ProviderEvent::ReasoningDelta("secret thoughts".into()),
            ProviderEvent::TextDelta("a".into()),
            ProviderEvent::Finish(FinishReason::Stop),
        ])
    };
    let assistant_reasoning = |h: &Harness| match &h.provider.requests()[1].messages[2] {
        Message::Assistant { reasoning, .. } => reasoning.clone(),
        other => panic!("expected assistant, got {other:?}"),
    };

    let mut h = Harness::start(vec![thinking(), text("b")], fake_tools(), json!({})).await;
    h.turn("one").await;
    h.turn("two").await;
    assert_eq!(assistant_reasoning(&h), None);
    assert!(!h.provider.requests()[1].preserve_reasoning);
    // Still stored for display.
    let session = h.store().load(&h.session_id).unwrap();
    assert!(
        matches!(&session.messages[1], Message::Assistant { reasoning: Some(r), .. } if r == "secret thoughts")
    );

    let config = json!({"models": {DEFAULT_MODEL: {"preserve_reasoning_in_history": true}}});
    let mut h = Harness::start(vec![thinking(), text("b")], fake_tools(), config).await;
    h.turn("one").await;
    h.turn("two").await;
    assert_eq!(assistant_reasoning(&h).as_deref(), Some("secret thoughts"));
    assert!(h.provider.requests()[1].preserve_reasoning);
}

#[tokio::test]
async fn sessions() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().join("s"),
    };
    assert!(store.list().unwrap().is_empty());
    let session = |id: &str, updated_at| Session {
        id: id.into(),
        title: Some(format!("title {id}")),
        agent: "build".into(),
        model: DEFAULT_MODEL.into(),
        thinking: true,
        messages: vec![
            user("hi"),
            Message::Assistant {
                content: None,
                reasoning: Some("r".into()),
                tool_calls: vec![call("c1", "read", "{\"filePath\":\"a\"}")],
            },
            Message::Tool {
                tool_call_id: "c1".into(),
                content: "x".into(),
                is_error: false,
                metadata: serde_json::Value::Null,
            },
        ],
        summary_index: Some(1),
        last_usage: usage(10),
        total_usage: usage(30),
        created_at: 1,
        updated_at,
        ..Session::default()
    };
    for (id, updated) in [("a", 1), ("b", 3), ("c", 2)] {
        store.save(&session(id, updated)).unwrap();
    }
    assert_eq!(store.load("b").unwrap(), session("b", 3));
    let ids: Vec<_> = store.list().unwrap().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, ["b", "c", "a"]);
    assert_eq!(store.list().unwrap()[0].title.as_deref(), Some("title b"));
    assert!(matches!(
        store.load("zzz"),
        Err(CoreError::SessionNotFound(_))
    ));
    assert!(matches!(
        store.load("../a"),
        Err(CoreError::SessionNotFound(_))
    ));
    // Overwrite is atomic and leaves no temp files.
    store.save(&session("a", 9)).unwrap();
    assert_eq!(store.list().unwrap()[0].id, "a");
    assert_eq!(std::fs::read_dir(&store.dir).unwrap().count(), 3);

    // Resume continues the history.
    let mut h = Harness::start(vec![text("first answer")], fake_tools(), json!({})).await;
    h.turn("first question").await;
    let id = h.session_id.clone();
    let dir = h.shutdown().await;
    let provider = ScriptedProvider::new(vec![text("second answer")]);
    let mut resumed = deps(dir.path(), provider.clone(), fake_tools(), json!({}));
    resumed.resume = Some(id.clone());
    let mut h = Harness::from_deps(resumed, provider, dir).await;
    assert_eq!(h.session_id, id);
    h.turn("second question").await;
    let messages = &h.provider.requests()[0].messages;
    assert_eq!(messages[1], user("first question"));
    assert_eq!(messages[3], user("second question"));
    assert_eq!(h.store().load(&id).unwrap().messages.len(), 4);

    // Unknown resume id: an error event and no session.
    let dir = tempfile::tempdir().unwrap();
    let mut missing = deps(
        dir.path(),
        ScriptedProvider::new(vec![]),
        fake_tools(),
        json!({}),
    );
    missing.resume = Some("missing".into());
    let mut handle = spawn(missing);
    assert!(
        matches!(recv(&mut handle).await, AgentEvent::Error { message } if message.contains("missing"))
    );
}

#[tokio::test]
async fn commands_and_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("notes.txt"), "NOTES").unwrap();
    let command = CommandConfig {
        template: "Do $ARGUMENTS / first=$1 second=$2 third=$3 / !`echo hi` / @notes.txt, @missing.txt mail@notes.txt".into(),
        ..CommandConfig::default()
    };
    let expanded = expand_command(&command, "a b", root).await.unwrap();
    assert_eq!(
        expanded,
        "Do a b / first=a second=b third= / hi / NOTES, @missing.txt mail@notes.txt"
    );

    // AGENTS.md from the project root down to cwd.
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(root.join("AGENTS.md"), "root rules").unwrap();
    std::fs::write(sub.join("AGENTS.md"), "sub rules").unwrap();
    std::fs::write(root.join("extra.md"), "extra rules").unwrap();
    let config: hae_config::Config =
        serde_json::from_value(json!({"instructions": ["*.md"]})).unwrap();
    let instructions = load_instructions(root, &sub, &config, &mut Vec::new());
    let find = |content: &str| instructions.iter().position(|(_, c)| c == content);
    assert!(find("root rules").unwrap() < find("sub rules").unwrap());
    assert!(find("extra rules").is_some());
    assert_eq!(
        instructions
            .iter()
            .filter(|(_, c)| c == "root rules")
            .count(),
        1
    );

    let agent = builtin_agents().remove(0);
    let env = EnvInfo {
        cwd: sub.clone(),
        project_root: Some(root.to_path_buf()),
        is_git_repo: true,
        platform: "linux".into(),
        date: "2026-11-11".into(),
        model: DEFAULT_MODEL.into(),
    };
    let mcp = [("fs".to_owned(), "use fs tools".to_owned())];
    let prompt = build_system_prompt(&agent, &env, &instructions, &mcp, false, None);
    assert!(prompt.contains(&format!(
        "<env>\n  Working directory: {}\n  Workspace root folder: {}\n  Is directory a git repo: yes\n  Platform: linux\n  Today's date: 2026-11-11\n</env>",
        sub.display(),
        root.display()
    )));
    assert!(prompt.contains(&format!(
        "Instructions from: {}\nroot rules",
        root.join("AGENTS.md").display()
    )));
    assert!(prompt.contains(
        "<mcp_instructions>\n  <server name=\"fs\">\nuse fs tools\n  </server>\n</mcp_instructions>"
    ));
    let custom = AgentProfile {
        prompt: Some("CUSTOM BODY".into()),
        ..agent
    };
    let prompt = build_system_prompt(&custom, &env, &[], &[], false, None);
    assert!(prompt.starts_with("CUSTOM BODY\n") && prompt.contains("<env>"));
    // PV4: the model's addendum follows the (custom or base) prompt, before `<env>`.
    let prompt = build_system_prompt(&custom, &env, &[], &[], false, Some("PER-MODEL"));
    assert!(prompt.starts_with("CUSTOM BODY\n\nPER-MODEL\n\nYou are powered by"));

    // Through the engine: `/name args`, user `@file` and AGENTS.md in the system prompt.
    let config = json!({"command": {"greet": {"template": "Say hello to $1 !`echo there`"}}});
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), config).await;
    std::fs::write(h.project().join("AGENTS.md"), "project rules").unwrap();
    std::fs::write(h.project().join("f.txt"), "FILE BODY").unwrap();
    h.send(Op::RunCommand {
        name: "greet".into(),
        arguments: "bob".into(),
        attachments: Vec::new(),
    })
    .await;
    h.collect(&mut |_| vec![]).await;
    h.turn("look at @f.txt").await;
    let requests = h.provider.requests();
    // RW5: the command's line is kept beside the expanded text, for `/retry` and Edit.
    let mut greeted = user("Say hello to bob there");
    if let Message::User { typed, .. } = &mut greeted {
        *typed = Some("/greet bob".into());
    }
    assert_eq!(requests[0].messages[1], greeted);
    assert!(
        matches!(&requests[1].messages[3], Message::User { content, .. }
        if content.starts_with("look at @f.txt") && content.contains("FILE BODY"))
    );
    // AGENTS.md is read when the engine starts, so it was absent here; a new engine sees it.
    let dir = h.shutdown().await;
    let provider = ScriptedProvider::new(vec![text("c")]);
    let config = json!({"models": {(DEFAULT_MODEL): {"prompt_addendum": "PER-MODEL TEXT"}}});
    let deps = deps(dir.path(), provider.clone(), fake_tools(), config);
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn("hi").await;
    match &h.provider.requests()[0].messages[0] {
        Message::System { content } => {
            assert!(content.contains("<env>"));
            assert!(content.contains("overwriting them.\n\nPER-MODEL TEXT\n\nYou are powered by"));
            assert!(content.contains("Instructions from: ") && content.contains("project rules"));
        }
        other => panic!("expected system prompt, got {other:?}"),
    }
}

#[tokio::test]
async fn project_mcp_trust() {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![]);
    let config =
        json!({"mcp": {"proj": {"type": "local", "command": ["/nonexistent/hae-test-mcp"]}}});
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), config);
    deps.start_mcp = true;
    deps.config.project_mcp_servers.insert("proj".into());
    let mut h = Harness::from_deps(deps, provider, dir).await;

    // TR2: no dialog; the server is announced pending and does not start.
    let (mut pending, mut status) = (None, None);
    while pending.is_none() || status.is_none() {
        match recv(&mut h.handle).await {
            AgentEvent::TrustPending {
                item,
                hash,
                request,
                ..
            } => {
                assert_eq!(request.permission, "mcp_project_server");
                assert_eq!(request.patterns, ["proj"]);
                pending = Some((item.kind(), item.id.clone(), hash));
            }
            AgentEvent::McpStatusChanged { server, status: s } => {
                assert_eq!(server, "proj");
                status = Some(s);
            }
            AgentEvent::TrustState { items } => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].status, hae_protocol::TrustStatus::Pending);
            }
            other => panic!("expected the pending item first, got {other:?}"),
        }
    }
    assert_eq!(status, Some(hae_protocol::McpStatus::Pending));
    // Not started while undecided.
    let quiet = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        h.handle.events.recv(),
    )
    .await;
    assert!(
        quiet.is_err(),
        "unexpected event before the decision: {quiet:?}"
    );

    let (kind, id, hash) = pending.unwrap();
    h.send(Op::TrustDecide {
        kind,
        id,
        hash,
        decision: hae_protocol::TrustDecision::Session,
    })
    .await;
    let mut statuses = Vec::new();
    while statuses.len() < 2 {
        match recv(&mut h.handle).await {
            AgentEvent::McpStatusChanged { server, status } => {
                assert_eq!(server, "proj");
                statuses.push(status);
            }
            AgentEvent::TrustResolved { id, .. } => assert_eq!(id, "proj"),
            AgentEvent::TrustState { items } => {
                assert_eq!(items[0].status, hae_protocol::TrustStatus::Session);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(statuses[0], hae_protocol::McpStatus::Connecting);
    assert!(matches!(
        statuses[1],
        hae_protocol::McpStatus::Failed { .. }
    ));
    h.shutdown().await;
}

/// T99-003: calls beside one a person rejected were not rejected by anybody: they did not run.
#[tokio::test]
async fn calls_after_a_rejected_one_say_they_did_not_run() {
    let two = calls(&[
        ("b1", "bash", r#"{"command":"python3 -c 1"}"#),
        ("b2", "bash", r#"{"command":"python3 -c 2"}"#),
    ]);
    let mut h = Harness::start(
        vec![two],
        hae_tools::ToolRegistry::with_builtins(),
        json!({"permission": {"bash": "ask"}}),
    )
    .await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Reject { feedback: None },
            }],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::PermissionRejected);
    let told: Vec<&str> = (events.iter())
        .filter_map(|e| match e {
            AgentEvent::ToolCallFinished { output, .. } => Some(output.as_str()),
            _ => None,
        })
        .collect();
    assert!(told[0].contains("This tool call was rejected"), "{told:?}");
    assert!(told[1].contains("Not run and not asked"), "{told:?}");
}

/// T103-011: a `/compact` whose summary is empty ends in its error; nothing says "compacted".
#[tokio::test]
async fn an_empty_summary_is_not_a_finished_compaction() {
    for (summary, finished) in [("  ", false), ("what was done", true)] {
        let mut h = Harness::start(
            vec![text("ok"), text(summary), text("more")],
            fake_tools(),
            json!({}),
        )
        .await;
        h.turn("go").await;
        h.send(Op::Compact).await;
        let mut events = Vec::new();
        loop {
            let event = recv(&mut h.handle).await;
            let end = matches!(
                event,
                AgentEvent::Error { .. } | AgentEvent::CompactionFinished
            );
            events.push(event);
            if end {
                break;
            }
        }
        assert_eq!(
            events.contains(&AgentEvent::CompactionFinished),
            finished,
            "{events:?}"
        );
    }
}
