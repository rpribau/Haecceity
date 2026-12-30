//! Re-test of the T1-014 and T2-002 fixes (docs/bugs/T3-summary.md). Tests that fail because of
//! a new defect are ignored with their T3 id.

mod common;

use common::*;
use hae_protocol::{AgentEvent, FinishReason, McpStatus, Message, Op, TrustDecision, TurnEnd};
use hae_provider::ProviderEvent;
use serde_json::json;

fn last_user(request: &hae_provider::ChatRequest) -> String {
    request
        .messages
        .iter()
        .rev()
        .find_map(|m| match m {
            Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap()
}

/// T1-014: prompts sent while a turn runs are answered one turn each, in the order sent.
#[tokio::test]
async fn queued_prompts_run_in_order() {
    let script = vec![text("a1"), text("a2"), text("a3")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    for p in ["one", "two", "three"] {
        h.send(Op::UserInput {
            text: p.into(),
            attachments: Vec::new(),
        })
        .await;
    }
    for _ in 0..3 {
        let events = h.collect(&mut |_| Vec::new()).await;
        assert_eq!(finish_reason(&events), TurnEnd::Completed);
    }
    let sent: Vec<String> = h.provider.requests().iter().map(last_user).collect();
    assert_eq!(sent, ["one", "two", "three"]);
}

/// T3-007: Esc while a prompt is queued must not cancel the queued prompt. It is stored in the
/// history as a user message, its turn ends `Interrupted` at once, and the model never sees it.
#[tokio::test]
async fn interrupt_does_not_cancel_a_prompt_queued_before_it() {
    let stall = Reply::Stall(vec![ProviderEvent::TextDelta("working".into())]);
    let mut h = Harness::start(vec![stall, text("second answer")], fake_tools(), json!({})).await;
    let first = h
        .turn_with("first", |e| match e {
            AgentEvent::TextDelta { .. } => vec![
                Op::UserInput {
                    text: "second".into(),
                    attachments: Vec::new(),
                },
                Op::Interrupt,
            ],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&first), TurnEnd::Interrupted);
    let second = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&second), TurnEnd::Completed, "{second:?}");
    assert_eq!(last_user(&h.provider.requests()[1]), "second");
}

/// T3-007: one Esc ends only the running turn; every prompt queued behind it is still answered.
#[tokio::test]
async fn interrupt_answers_every_prompt_queued_before_it() {
    let stall = Reply::Stall(vec![ProviderEvent::TextDelta("working".into())]);
    let script = vec![stall, text("second answer"), text("third answer")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let first = h
        .turn_with("first", |e| match e {
            AgentEvent::TextDelta { .. } => vec![
                Op::UserInput {
                    text: "second".into(),
                    attachments: Vec::new(),
                },
                Op::UserInput {
                    text: "third".into(),
                    attachments: Vec::new(),
                },
                Op::Interrupt,
            ],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&first), TurnEnd::Interrupted);
    for _ in 0..2 {
        let events = h.collect(&mut |_| Vec::new()).await;
        assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    }
    let sent: Vec<String> = h.provider.requests().iter().map(last_user).collect();
    assert_eq!(sent, ["first", "second", "third"]);
}

/// T3-007: an Interrupt that arrives after a queued prompt has started cancels that prompt's
/// turn, and the prompt queued after it still runs.
#[tokio::test]
async fn interrupt_cancels_only_the_queued_turn_that_is_running() {
    let first_stall = Reply::Stall(vec![ProviderEvent::TextDelta("working".into())]);
    let second_stall = Reply::Stall(vec![ProviderEvent::TextDelta("working".into())]);
    let script = vec![first_stall, second_stall, text("third answer")];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let first = h
        .turn_with("first", |e| match e {
            AgentEvent::TextDelta { .. } => vec![
                Op::UserInput {
                    text: "second".into(),
                    attachments: Vec::new(),
                },
                Op::Interrupt,
            ],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&first), TurnEnd::Interrupted);
    let mut interrupted = false;
    let second = h
        .collect(&mut |e| match e {
            AgentEvent::TextDelta { .. } if !interrupted => {
                interrupted = true;
                vec![
                    Op::UserInput {
                        text: "third".into(),
                        attachments: Vec::new(),
                    },
                    Op::Interrupt,
                ]
            }
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&second), TurnEnd::Interrupted, "{second:?}");
    let third = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&third), TurnEnd::Completed, "{third:?}");
    let sent: Vec<String> = h.provider.requests().iter().map(last_user).collect();
    assert_eq!(sent, ["first", "second", "third"]);
}

/// T3-007: an Interrupt sent while no turn runs does not cancel the prompt sent after it.
#[tokio::test]
async fn interrupt_while_idle_does_not_cancel_the_next_prompt() {
    let mut h = Harness::start(vec![text("answer")], fake_tools(), json!({})).await;
    h.send(Op::Interrupt).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
}

/// T3-007: Shutdown cancels the running turn and the prompts queued behind it. The queued one
/// streams nothing and the engine exits.
#[tokio::test]
async fn shutdown_cancels_prompts_queued_behind_the_running_turn() {
    let stall = Reply::Stall(vec![ProviderEvent::TextDelta("working".into())]);
    let mut h = Harness::start(vec![stall, text("never shown")], fake_tools(), json!({})).await;
    let first = h
        .turn_with("first", |e| match e {
            AgentEvent::TextDelta { .. } => vec![
                Op::UserInput {
                    text: "second".into(),
                    attachments: Vec::new(),
                },
                Op::Shutdown,
            ],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&first), TurnEnd::Interrupted);
    let second = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&second), TurnEnd::Interrupted, "{second:?}");
    assert!(
        !second
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { .. })),
        "{second:?}"
    );
    h.handle.task.await.unwrap();
}

/// Text of every `TextDelta` a turn showed.
fn shown_text(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Content of the last assistant message the session stored.
fn stored_answer(h: &Harness) -> String {
    let session = h.store().load(&h.session_id).unwrap();
    match session.messages.last() {
        Some(Message::Assistant {
            content: Some(content),
            ..
        }) => content.clone(),
        other => panic!("{other:?}"),
    }
}

/// T3-006: on the max-steps step the markup is stripped from the stored answer only; the
/// `TextDelta`s the front ends print (TUI, `hae run` stdout) still carry it.
#[tokio::test]
async fn max_steps_markup_is_not_streamed_to_the_user() {
    let markup = "Let me run the tests.\n<tool_call>\n<function=exec>\n<parameter=command>\ncargo test\n</parameter>\n</function>\n</tool_call>";
    let script = vec![calls(&[("c1", "echo", r#"{"text":"a"}"#)]), text(markup)];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::MaxSteps);
    let shown: String = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(!shown.contains("<tool_call>"), "{shown}");
}

/// T3-006: markup that arrives one character per delta is still hidden, and the shown text is
/// the stored answer.
#[tokio::test]
async fn max_steps_markup_split_across_deltas_is_not_shown() {
    let markup = "Let me run the tests.\n<tool_call>\n<function=exec>\n</tool_call>";
    let mut events: Vec<ProviderEvent> = markup
        .chars()
        .map(|c| ProviderEvent::TextDelta(c.to_string()))
        .collect();
    events.push(ProviderEvent::Finish(FinishReason::Stop));
    let script = vec![
        calls(&[("c1", "echo", r#"{"text":"a"}"#)]),
        Reply::Events(events),
    ];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let turn = h.turn("go").await;
    assert_eq!(finish_reason(&turn), TurnEnd::MaxSteps);
    assert_eq!(shown_text(&turn), "Let me run the tests.");
    assert_eq!(stored_answer(&h), "Let me run the tests.");
}

/// T3-006: an interrupt on the last step shows the partial answer without its markup, and the
/// stored partial is the same text.
#[tokio::test]
async fn max_steps_interrupted_partial_is_shown_without_markup() {
    let stall = Reply::Stall(vec![
        ProviderEvent::ReasoningDelta("planning".into()),
        ProviderEvent::TextDelta("Done.\n<tool_call>\n<function=exec>".into()),
    ]);
    let config = json!({"agent": {"build": {"steps": 2}}});
    let script = vec![calls(&[("c1", "echo", r#"{"text":"a"}"#)]), stall];
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h
        .turn_with("go", |e| match e {
            AgentEvent::ReasoningDelta { .. } => vec![Op::Interrupt],
            _ => vec![],
        })
        .await;
    assert_eq!(finish_reason(&events), TurnEnd::Interrupted);
    assert_eq!(shown_text(&events), "Done.");
    assert_eq!(stored_answer(&h), "Done.");
}

/// T3-006: several markup blocks with text between them: what is shown is exactly what is stored.
#[tokio::test]
async fn max_steps_shown_text_matches_stored_text_with_several_blocks() {
    let markup = "First.\n<tool_call>a</tool_call>\nSecond.\n<tool_call>b</tool_call>";
    let script = vec![calls(&[("c1", "echo", r#"{"text":"a"}"#)]), text(markup)];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::MaxSteps);
    let shown = shown_text(&events);
    assert!(!shown.contains("<tool_call>"), "{shown}");
    assert_eq!(shown, "First.\n\nSecond.");
    assert_eq!(stored_answer(&h), shown);
}

/// T3-006: a last step without markup shows its text unchanged.
#[tokio::test]
async fn max_steps_plain_text_is_shown_unchanged() {
    let script = vec![calls(&[("c1", "echo", r#"{"text":"a"}"#)]), text("summary")];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::MaxSteps);
    assert_eq!(shown_text(&events), "summary");
    assert_eq!(stored_answer(&h), "summary");
}

/// T2-002: real tool calls on the last step are not run, and each gets a result.
#[tokio::test]
async fn max_steps_last_step_tool_calls_are_not_executed() {
    let script = vec![
        calls(&[("c1", "echo", r#"{"text":"a"}"#)]),
        calls(&[("c2", "echo", r#"{"text":"b"}"#)]),
        text("ok"),
    ];
    let config = json!({"agent": {"build": {"steps": 2}}});
    let mut h = Harness::start(script, fake_tools(), config).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::MaxSteps);
    let started = events
        .iter()
        .filter(|e| matches!(e, AgentEvent::ToolCallStarted { .. }))
        .count();
    assert_eq!(started, 1, "{events:?}");
    h.turn("again").await;
    let results = tool_results(&h.provider.requests()[2]);
    assert_eq!(results.len(), 2, "{results:?}");
}

/// Harness whose only MCP server is project-defined `proj`, so it needs an approval. The server
/// never answers the MCP handshake: its connect attempt ends at `timeout_ms`.
async fn project_server(script: Vec<Reply>, timeout_ms: u64) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let server = json!({"type": "local", "command": ["sleep", "3"], "timeout_ms": timeout_ms});
    let config = json!({"mcp": {"proj": server}});
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), config);
    deps.start_mcp = true;
    deps.config.project_mcp_servers.insert("proj".into());
    Harness::from_deps(deps, provider, dir).await
}

/// The project server's pending item, announced first (TR2: no dialog), and the op that decides
/// it `decision` for the hash it showed.
async fn decide_op(h: &mut Harness, decision: TrustDecision) -> Op {
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::TrustPending { item, hash, .. } => {
                return Op::TrustDecide {
                    kind: item.kind(),
                    id: item.id.clone(),
                    hash,
                    decision,
                };
            }
            AgentEvent::McpStatusChanged { .. } => {}
            other => panic!("expected the pending item first, got {other:?}"),
        }
    }
}

/// T3-010, TR2: a project server approved before the turn is awaited: the first request is sent
/// only after its connect attempt has ended. (A pending one is not: `trust_pending.rs`.)
#[tokio::test]
async fn approved_project_server_is_awaited_before_the_first_request() {
    // Long enough that `Connecting` is seen well before the connect attempt ends.
    let mut h = project_server(vec![text("answer")], 1000).await;
    let decide = decide_op(&mut h, TrustDecision::Session).await;
    h.send(decide).await;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let mut events = Vec::new();
    while !matches!(
        events.last(),
        Some(AgentEvent::McpStatusChanged {
            status: McpStatus::Connecting,
            ..
        })
    ) {
        events.push(recv(&mut h.handle).await);
    }
    assert!(h.provider.requests().is_empty(), "{events:?}");
    events.extend(h.collect(&mut |_| Vec::new()).await);
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(h.provider.requests().len(), 1);
    h.shutdown().await;
}

/// T3-010: a project server that never connects holds the turn only until its `timeout_ms`, then
/// the turn runs without it.
#[tokio::test]
async fn unresponsive_project_server_releases_the_turn_at_its_timeout() {
    let mut h = project_server(vec![text("answer")], 300).await;
    let decide = decide_op(&mut h, TrustDecision::Session).await;
    h.send(decide).await;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    // Status events are forwarded separately from the turn's, so wait for both.
    let mut events = Vec::new();
    while !events
        .iter()
        .any(|e| matches!(e, AgentEvent::TurnFinished { .. }))
        || !events.iter().any(|e| {
            matches!(
                e,
                AgentEvent::McpStatusChanged {
                    status: McpStatus::Failed { error, .. },
                    ..
                } if error.contains("timed out")
            )
        })
    {
        events.push(recv(&mut h.handle).await);
    }
    assert!(
        events.iter().any(|e| matches!(
            e,
            AgentEvent::TurnFinished {
                reason: TurnEnd::Completed
            }
        )),
        "{events:?}"
    );
    assert_eq!(h.provider.requests().len(), 1);
    h.shutdown().await;
}

/// T3-010: a rejected project server does not hold the turn: nothing is started to wait for,
/// so later turns are not blocked either.
#[tokio::test]
async fn denied_project_server_does_not_hold_the_turn() {
    let mut h = project_server(vec![text("answer"), text("again")], 5000).await;
    let decide = decide_op(&mut h, TrustDecision::Reject).await;
    h.send(decide).await;
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed, "{events:?}");
    assert_eq!(finish_reason(&h.turn("again").await), TurnEnd::Completed);
    assert_eq!(h.provider.requests().len(), 2);
    h.shutdown().await;
}
