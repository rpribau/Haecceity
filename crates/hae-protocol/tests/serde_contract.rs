//! Wire-shape tests for the shared protocol: these JSON forms are a contract with session
//! files and the headless `--format json` output.

use hae_protocol::{
    AgentEvent, CallClass, CallRef, CheckRef, Evidence, ExitStatus, Flag, Gap, Message, Op,
    PermissionReply, QueueChange, ToolCall, TurnEnd, Verdict,
};
use serde_json::json;

#[test]
fn assistant_message_omits_empty_fields() {
    let msg = Message::Assistant {
        content: Some("hi".into()),
        reasoning: None,
        tool_calls: vec![],
    };
    assert_eq!(
        serde_json::to_value(&msg).unwrap(),
        json!({"role": "assistant", "content": "hi"})
    );
}

#[test]
fn tool_call_message_round_trips() {
    let msg = Message::Assistant {
        content: None,
        reasoning: Some("think".into()),
        tool_calls: vec![ToolCall {
            id: "call-1".into(),
            name: "read".into(),
            arguments: r#"{"filePath":"a"}"#.into(),
        }],
    };
    let back: Message = serde_json::from_value(serde_json::to_value(&msg).unwrap()).unwrap();
    assert_eq!(back, msg);
}

#[test]
fn events_and_ops_are_tagged() {
    let ev = AgentEvent::TurnFinished {
        reason: TurnEnd::Completed,
    };
    assert_eq!(
        serde_json::to_value(&ev).unwrap(),
        json!({"type": "turn_finished", "reason": {"type": "completed"}})
    );
    let op: Op = serde_json::from_value(json!({
        "type": "permission_reply", "request_id": "p1", "reply": {"type": "reject", "feedback": "no"}
    }))
    .unwrap();
    assert_eq!(
        op,
        Op::PermissionReply {
            request_id: "p1".into(),
            reply: PermissionReply::Reject {
                feedback: Some("no".into())
            }
        }
    );
}

/// A verdict with every optional part present, so the schema pins the nested shapes.
fn full_verdict() -> Verdict {
    Verdict {
        evidence: Evidence::Failing,
        flags: vec![Flag::ProtectedWritten],
        gaps: vec![Gap::ExitMasked],
        last_change: Some(CallRef {
            seq: 3,
            step: 2,
            path: Some("src/lib.rs".into()),
            program: None,
            exit: Some(ExitStatus::NotApplicable),
        }),
        last_run: Some(CallRef {
            seq: 5,
            step: 3,
            path: None,
            program: Some("cargo".into()),
            exit: Some(ExitStatus::Code(101)),
        }),
        check: Some(CheckRef {
            source: "verify.command".into(),
            exit: ExitStatus::Code(1),
            duration_ms: 12_400,
        }),
        changed_files: 1,
        flagged_paths: vec!["tests/test_x.py".into()],
        backoff_ms: 0,
        tool_timeout_ms: 0,
        wall_ms: 30_000,
        summary: "failing: cargo test exited 101 after the change to src/lib.rs".into(),
        looked_at: vec!["src/lib.rs".into()],
        outside_calls: vec!["linear_create_issue".into()],
    }
}

/// One value of every `AgentEvent`, `TurnEnd`, `ReminderKind` and `McpStatus` variant. The
/// matches are exhaustive so a new variant stops this file compiling until it is listed here.
fn one_of_each() -> Vec<AgentEvent> {
    use hae_protocol::{
        McpFailure, McpStatus, PermissionRequest, ReminderKind, Todo, TodoPriority, TodoStatus,
        Usage,
    };
    let call = ToolCall {
        id: "c".into(),
        name: "read".into(),
        arguments: "{}".into(),
    };
    let request = PermissionRequest {
        id: "p".into(),
        session_id: "s".into(),
        tool_call_id: Some("c".into()),
        permission: "bash".into(),
        patterns: vec!["x".into()],
        always: vec!["x *".into()],
        metadata: json!({"k": "v"}),
        child: None,
    };
    let reminders = [
        ReminderKind::EmptyAnswer,
        ReminderKind::Markup,
        ReminderKind::AnnouncedIntent,
        ReminderKind::FailedCommand,
        ReminderKind::Degenerate,
        ReminderKind::VerifyEdits,
        ReminderKind::RepeatedError,
        ReminderKind::CutOff,
        ReminderKind::Hook,
        ReminderKind::Verdict,
        ReminderKind::KnowledgeHint,
    ];
    for kind in reminders {
        match kind {
            ReminderKind::EmptyAnswer
            | ReminderKind::Markup
            | ReminderKind::AnnouncedIntent
            | ReminderKind::FailedCommand
            | ReminderKind::Degenerate
            | ReminderKind::VerifyEdits
            | ReminderKind::RepeatedError
            | ReminderKind::CutOff
            | ReminderKind::Hook
            | ReminderKind::Verdict
            | ReminderKind::KnowledgeHint => {}
        }
    }
    let ends = [
        TurnEnd::Completed,
        TurnEnd::Interrupted,
        TurnEnd::PermissionRejected,
        TurnEnd::MaxSteps,
        TurnEnd::Failed {
            message: "m".into(),
        },
    ];
    for end in &ends {
        match end {
            TurnEnd::Completed
            | TurnEnd::Interrupted
            | TurnEnd::PermissionRejected
            | TurnEnd::MaxSteps
            | TurnEnd::Failed { .. } => {}
        }
    }
    let statuses = [
        McpStatus::Pending,
        McpStatus::Connecting,
        McpStatus::Connected { tool_count: 1 },
        McpStatus::Disabled,
        McpStatus::Failed {
            error: "e".into(),
            cause: McpFailure::NotFound,
            stderr: vec!["line".into()],
        },
        McpStatus::NeedsAuth { error: "e".into() },
    ];
    for status in &statuses {
        match status {
            McpStatus::Pending
            | McpStatus::Connecting
            | McpStatus::Connected { .. }
            | McpStatus::Disabled
            | McpStatus::Failed { .. }
            | McpStatus::NeedsAuth { .. } => {}
        }
    }
    let mut events = vec![
        AgentEvent::SessionStarted {
            protocol_version: hae_protocol::PROTOCOL_VERSION,
            session_id: "s".into(),
            agent: "build".into(),
            model: "m".into(),
            thinking: false,
            reasoning_budget: Some(1024),
        },
        AgentEvent::SettingsChanged {
            agent: "build".into(),
            model: "m".into(),
            thinking: true,
            reasoning_budget: Some(4096),
        },
        AgentEvent::TurnStarted,
        AgentEvent::StepStarted { step: 1 },
        AgentEvent::ReasoningDelta { text: "r".into() },
        AgentEvent::TextDelta { text: "t".into() },
        AgentEvent::ToolCallStarted { call },
        AgentEvent::ToolCallFinished {
            call_id: "c".into(),
            title: "t".into(),
            output: "o".into(),
            is_error: false,
            metadata: json!({"diff": "d"}),
        },
        AgentEvent::PermissionRequested { request },
        AgentEvent::PermissionResolved {
            request_id: "p".into(),
            reply: PermissionReply::Once,
        },
        AgentEvent::Retrying {
            attempt: 1,
            delay_ms: 1,
            message: "m".into(),
        },
        AgentEvent::UsageUpdated {
            usage: Usage::default(),
            context_window: 1,
        },
        AgentEvent::TodosUpdated {
            todos: vec![Todo {
                content: "c".into(),
                status: TodoStatus::Pending,
                priority: TodoPriority::High,
            }],
        },
        AgentEvent::CompactionStarted { auto: true },
        AgentEvent::CompactionFinished,
        AgentEvent::Error {
            message: "m".into(),
        },
        AgentEvent::Subagent {
            parent_call_id: "c".into(),
            session_id: "s".into(),
            agent: "explore".into(),
            start: None,
            event: Box::new(AgentEvent::TextDelta { text: "t".into() }),
        },
        AgentEvent::HookFinished {
            id: "h".into(),
            event: "pre_tool".into(),
            tool_call_id: Some("c".into()),
            exit_code: Some(2),
            duration_ms: 1,
            outcome: "block".into(),
        },
        AgentEvent::TurnVerdict {
            verdict: full_verdict(),
        },
        AgentEvent::TrustPending {
            item: Box::new(hae_protocol::TrustItem {
                id: "docs".into(),
                sources: vec!["hae.jsonc".into()],
                env_reads: vec!["TOKEN".into()],
                files: [("/p/fmt.sh".to_owned(), "ab".to_owned())].into(),
                cwd_resolved: Some("/p".into()),
                definition: hae_protocol::TrustDefinition::Verify {
                    command: "make".into(),
                    timeout_ms: 1,
                },
            }),
            hash: "h".into(),
            changed: vec!["command".into()],
            content_not_bound: false,
            request: Box::new(PermissionRequest {
                id: "trust:verify:verify.command".into(),
                session_id: "s".into(),
                tool_call_id: None,
                permission: "project_code".into(),
                patterns: vec!["make".into()],
                always: vec![],
                metadata: json!({"kind": "verify"}),
                child: None,
            }),
        },
        AgentEvent::TrustState {
            items: vec![hae_protocol::TrustEntry {
                item: hae_protocol::TrustItem {
                    id: "docs".into(),
                    sources: vec![],
                    env_reads: vec![],
                    files: Default::default(),
                    cwd_resolved: None,
                    definition: hae_protocol::TrustDefinition::Verify {
                        command: "make".into(),
                        timeout_ms: 1,
                    },
                },
                hash: "h".into(),
                status: hae_protocol::TrustStatus::Remembered,
                changed: vec![],
                content_not_bound: true,
                request: PermissionRequest {
                    id: "trust:verify:verify.command".into(),
                    session_id: "s".into(),
                    tool_call_id: None,
                    permission: "project_code".into(),
                    patterns: vec!["make".into()],
                    always: vec![],
                    metadata: json!({"kind": "verify"}),
                    child: None,
                },
            }],
        },
        AgentEvent::TrustResolved {
            kind: hae_protocol::TrustKind::Mcp,
            id: "docs".into(),
            decision: hae_protocol::TrustDecision::Remember,
        },
        AgentEvent::CommandReply {
            name: "help".into(),
            format: hae_protocol::commands::ReplyFormat::Markdown,
            text: "t".into(),
            is_error: false,
            data: json!({"rows": 1}),
        },
        AgentEvent::SessionLoaded {
            session_id: "s".into(),
            title: Some("t".into()),
            messages: vec![hae_protocol::Message::user("hi")],
            went_back: Some(went_back()),
        },
    ];
    events.extend(
        statuses
            .into_iter()
            .map(|status| AgentEvent::McpStatusChanged {
                server: "s".into(),
                status,
            }),
    );
    events.extend(reminders.map(|kind| AgentEvent::Reminder { kind }));
    events.extend(ends.map(|reason| AgentEvent::TurnFinished { reason }));
    events.push(AgentEvent::ModeChanged {
        mode: hae_protocol::PermissionMode::AcceptEdits,
    });
    events.push(AgentEvent::KnowledgeUpdated {
        nodes: 3,
        edges: 2,
        model_nodes: 1,
        building: false,
        rejected_items: 0,
        added: Some(vec![hae_protocol::KnowledgeRef {
            key: "sym:src/a.rs::run".into(),
            kind: "symbol".into(),
            label: "run".into(),
            origin: "det".into(),
            session: Some("ses_1".into()),
        }]),
        capped: true,
    });
    events.push(AgentEvent::KnowledgeAttached {
        hits: 2,
        paths: vec!["Sources/Net/Frame.swift".into()],
    });
    events.push(AgentEvent::TeamUpdated {
        syncing: false,
        directives: 3,
        new_directives: 1,
        cards: 12,
        withheld: 0,
        pending_publish: true,
    });
    events.push(AgentEvent::CardProposed {
        request_id: "card-1".into(),
        card: "card:github.com/acme/billing#42".into(),
        title: "Invoice export timeout".into(),
        share: 0.5,
        reasons: vec!["same folder crates/billing/src".into()],
    });
    events.push(AgentEvent::Attached {
        attachments: vec![attached()],
    });
    events.push(AgentEvent::Steered {
        text: "only the parser".into(),
        cancelled: 1,
    });
    for change in [
        QueueChange::Edited,
        QueueChange::Withdrawn,
        QueueChange::Started,
    ] {
        events.push(AgentEvent::QueueChanged {
            nth: 2,
            change,
            text: (change == QueueChange::Edited).then(|| "then the lexer".into()),
        });
    }
    events.push(AgentEvent::McpOffers {
        server: "linear".into(),
        prompts: vec![hae_protocol::McpPrompt {
            name: "triage".into(),
            summary: "Triage an issue".into(),
            args: vec![hae_protocol::McpPromptArg {
                name: "issue".into(),
                required: true,
            }],
        }],
        resources: 12,
    });
    for event in &events {
        match event {
            AgentEvent::SessionStarted { .. }
            | AgentEvent::SettingsChanged { .. }
            | AgentEvent::TurnStarted
            | AgentEvent::StepStarted { .. }
            | AgentEvent::ReasoningDelta { .. }
            | AgentEvent::TextDelta { .. }
            | AgentEvent::ToolCallStarted { .. }
            | AgentEvent::ToolCallFinished { .. }
            | AgentEvent::PermissionRequested { .. }
            | AgentEvent::PermissionResolved { .. }
            | AgentEvent::Retrying { .. }
            | AgentEvent::UsageUpdated { .. }
            | AgentEvent::TodosUpdated { .. }
            | AgentEvent::CompactionStarted { .. }
            | AgentEvent::CompactionFinished
            | AgentEvent::McpStatusChanged { .. }
            | AgentEvent::Error { .. }
            | AgentEvent::Reminder { .. }
            | AgentEvent::TurnFinished { .. }
            | AgentEvent::Subagent { .. }
            | AgentEvent::HookFinished { .. }
            | AgentEvent::TurnVerdict { .. }
            | AgentEvent::TrustPending { .. }
            | AgentEvent::TrustResolved { .. }
            | AgentEvent::TrustState { .. }
            | AgentEvent::CommandReply { .. }
            | AgentEvent::SessionLoaded { .. }
            | AgentEvent::ModeChanged { .. }
            | AgentEvent::KnowledgeUpdated { .. }
            | AgentEvent::KnowledgeAttached { .. }
            | AgentEvent::TeamUpdated { .. }
            | AgentEvent::CardProposed { .. }
            | AgentEvent::Attached { .. }
            | AgentEvent::Steered { .. }
            | AgentEvent::QueueChanged { .. }
            | AgentEvent::McpOffers { .. } => {}
        }
    }
    events
}

fn went_back() -> hae_protocol::WentBack {
    hae_protocol::WentBack {
        redone: false,
        turn: 4,
        what: hae_protocol::RewindWhat::All,
        turns: 3,
        back: 5,
        left: vec![hae_protocol::FileLeft {
            path: ".env".into(),
            why: hae_protocol::LeftWhy::Env,
        }],
        more: 0,
        redo: true,
        editor: Some(hae_protocol::Draft {
            text: "/review src/".into(),
            attachments: vec![attached()],
        }),
        again: false,
    }
}

/// 0.3.2 RW1: what 0.3.1 wrote for a `SessionLoaded` is what is written when nobody went back.
#[test]
fn a_session_loaded_without_went_back_serialises_as_before() {
    let event = AgentEvent::SessionLoaded {
        session_id: "s".into(),
        title: None,
        messages: Vec::new(),
        went_back: None,
    };
    let old = r#"{"type":"session_loaded","session_id":"s","messages":[]}"#;
    assert_eq!(serde_json::to_string(&event).unwrap(), old);
    assert_eq!(serde_json::from_str::<AgentEvent>(old).unwrap(), event);
    // The required fields and no more, where nothing else is to say.
    let least = json!({"turn": 1, "what": "chat", "turns": 1, "back": 0, "redo": true});
    let read: hae_protocol::WentBack = serde_json::from_value(least.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), least);
}

/// 0.3.2 RW1: a typed message has no `typed`; a command's does.
#[test]
fn a_user_message_without_typed_serialises_as_before() {
    let old = r#"{"role":"user","content":"hi"}"#;
    assert_eq!(serde_json::to_string(&Message::user("hi")).unwrap(), old);
    let command = Message::User {
        content: "Review the code in src/".into(),
        attachments: Vec::new(),
        steer: false,
        typed: Some("/review src/".into()),
    };
    let value = serde_json::to_value(&command).unwrap();
    assert_eq!(value["typed"], "/review src/");
    assert_eq!(serde_json::from_value::<Message>(value).unwrap(), command);
}

/// 0.3.2 RW1 (REWIND.md §11.3): the replies' data, field by field.
#[test]
fn the_rewind_list_and_plan_keep_their_shape() {
    let turn = json!({"n": 4, "message": 12, "is": "0123abcd", "prompt": "fix the parser",
        "at": 1766000000, "edits": 2, "commands": 1, "outside": 1, "kept": false});
    let list = json!({"turns": [turn], "redo": {"turn": 6, "turns": 1, "files": 2},
        "interrupted": null, "first": true, "store_bytes": 4096});
    let read: hae_protocol::RewindList = serde_json::from_value(list.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), list);
    let plan = json!({"turn": turn, "turns": 3,
        "back": [{"path": "src/a.rs", "how": "restore", "bytes": 12},
                 {"path": "src/new.rs", "how": "remove", "bytes": 3}],
        "changed": [{"path": "src/b.rs", "how": "create", "bytes": 9}],
        "left": [{"path": ".git/hooks/x", "why": "runs_later"}],
        "more": [0, 0, 2],
        "by_commands": {"paths": ["Cargo.lock"], "count": 1, "cut": false, "watched": true},
        "commands": ["cargo test"], "commands_count": 1, "commits": ["1a2b3c4"],
        "outside": [{"server": "linear", "tool": "create_issue", "calls": 2}],
        "children": 1, "running": false, "record": "published", "lost_attachments": 0,
        "force": "ab".repeat(32)});
    let read: hae_protocol::RewindPlan = serde_json::from_value(plan.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), plan);
}

fn attached() -> hae_protocol::Attached {
    hae_protocol::Attached {
        kind: hae_protocol::AttachKind::Image,
        name: "queue.png".into(),
        path: Some("docs/queue.png".into()),
        url: None,
        bytes: 70,
        picture: Some(hae_protocol::Picture {
            media_type: "image/png".into(),
            width: 1,
            height: 1,
            bytes: 70,
            sha256: "ab".repeat(32),
            data: None,
            unsent: false,
        }),
        refused: None,
        note: None,
    }
}

/// 0.3.2 AT1: session format 2 and the provider's copy are byte for byte what 0.3.1 wrote for a
/// message with no attachment, and a 0.3.1 file reads back.
#[test]
fn a_user_message_without_attachments_serialises_as_before() {
    let message = hae_protocol::Message::user("hi");
    let old = r#"{"role":"user","content":"hi"}"#;
    assert_eq!(serde_json::to_string(&message).unwrap(), old);
    assert_eq!(
        serde_json::from_str::<hae_protocol::Message>(old).unwrap(),
        message
    );
    let full = hae_protocol::Message::User {
        content: "look".into(),
        attachments: vec![attached()],
        steer: true,
        typed: None,
    };
    let value = serde_json::to_value(&full).unwrap();
    assert_eq!(value["attachments"][0]["kind"], "image");
    assert!(
        value["attachments"][0]["picture"].get("data").is_none(),
        "{value}"
    );
    assert_eq!(
        serde_json::from_value::<hae_protocol::Message>(value).unwrap(),
        full
    );
}

/// 0.3.2 AT1: the ops of a 0.3.1 front end are still ops, and are written as it wrote them.
#[test]
fn a_0_3_1_user_input_still_parses() {
    for old in [
        json!({"type": "user_input", "text": "hi"}),
        json!({"type": "run_command", "name": "fix", "arguments": "a b"}),
    ] {
        let op: Op = serde_json::from_value(old.clone()).unwrap();
        match &op {
            Op::UserInput { attachments, .. } | Op::RunCommand { attachments, .. } => {
                assert!(attachments.is_empty());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(serde_json::to_value(&op).unwrap(), old);
    }
    let new = json!({"type": "steer", "text": "only the parser", "attachments": [
        {"from": "path", "path": "a.rs"},
        {"from": "url", "url": "https://example.com/"},
        {"from": "upload", "id": "u1"},
    ]});
    let op: Op = serde_json::from_value(new.clone()).unwrap();
    assert_eq!(serde_json::to_value(&op).unwrap(), new);
}

/// 0.3.2 B0: what a 0.3.1 host and page sent each other (its own golden and recorded lines) is read,
/// and is written back as it was: nothing added since is required, nor written where it is not used.
#[test]
fn a_0_3_1_stream_still_parses() {
    fn round<T: serde::Serialize + serde::de::DeserializeOwned>(old: &serde_json::Value) {
        let read: T = serde_json::from_value(old.clone()).unwrap_or_else(|e| panic!("{e}: {old}"));
        assert_eq!(&serde_json::to_value(&read).unwrap(), old);
    }
    let lines = include_str!("fixtures/stream-0.3.1.jsonl");
    assert!(lines.lines().count() > 25);
    for line in lines.lines() {
        let line: serde_json::Value = serde_json::from_str(line).unwrap();
        let (kind, old) = line.as_object().unwrap().iter().next().unwrap();
        match kind.as_str() {
            "event" => round::<AgentEvent>(old),
            "op" => round::<Op>(old),
            "snapshot" => round::<hae_protocol::wire::Snapshot>(old),
            other => panic!("{other}"),
        }
    }
}

/// 0.3.2 B0: the words of a changed queue and of a server's offers.
#[test]
fn a_changed_prompt_and_an_offer_keep_their_shape() {
    let withdraw: Op = serde_json::from_value(json!({"type": "change_queued", "nth": 3})).unwrap();
    assert_eq!(withdraw, Op::ChangeQueued { nth: 3, text: None });
    assert_eq!(
        serde_json::to_value(AgentEvent::QueueChanged {
            nth: 3,
            change: QueueChange::Withdrawn,
            text: None,
        })
        .unwrap(),
        json!({"type": "queue_changed", "nth": 3, "change": "withdrawn"})
    );
    let least = json!({"type": "mcp_offers", "server": "linear", "prompts": [{"name": "triage"}]});
    let read: AgentEvent = serde_json::from_value(least).unwrap();
    assert_eq!(
        serde_json::to_value(&read).unwrap(),
        json!({"type": "mcp_offers", "server": "linear", "prompts": [{"name": "triage"}], "resources": 0})
    );
}

/// Every event variant validates against `$defs/AgentEvent` of the generated wire schema (UI2;
/// it replaced the hand-pinned shape file of protocol 5), and the schema names this version.
/// A changed event shape fails here until `HAE_UPDATE_SCHEMA=1 cargo test -p
/// hae-protocol --test wire_contract` regenerates the schema.
#[test]
fn event_protocol_is_versioned() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schema/wire-v1.schema.json")).unwrap();
    assert_eq!(schema["x-protocol"], json!(hae_protocol::PROTOCOL_VERSION));
    let validator = jsonschema::validator_for(&json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$ref": "#/$defs/AgentEvent",
        "$defs": schema["$defs"],
    }))
    .unwrap();
    for event in one_of_each() {
        let value = serde_json::to_value(&event).unwrap();
        let errors: Vec<String> = validator
            .iter_errors(&value)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{errors:?}\n{value}");
    }
}

#[test]
fn command_op_and_reply_round_trip() {
    let op: Op = serde_json::from_value(json!({"type": "command", "name": "help"})).unwrap();
    assert_eq!(
        op,
        Op::Command {
            name: "help".into(),
            args: String::new()
        }
    );
    let reply: AgentEvent = serde_json::from_value(
        json!({"type": "command_reply", "name": "version", "text": "hae 0.3.0"}),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&reply).unwrap(),
        json!({"type": "command_reply", "name": "version", "format": "plain",
               "text": "hae 0.3.0", "is_error": false})
    );
}

#[test]
fn subagent_and_hook_events_round_trip() {
    let subagent = AgentEvent::Subagent {
        parent_call_id: "call-1".into(),
        session_id: "ses-child".into(),
        agent: "explore".into(),
        start: None,
        event: Box::new(AgentEvent::TurnFinished {
            reason: TurnEnd::Completed,
        }),
    };
    let value = serde_json::to_value(&subagent).unwrap();
    assert_eq!(
        value,
        json!({
            "type": "subagent", "parent_call_id": "call-1", "session_id": "ses-child",
            "agent": "explore",
            "event": {"type": "turn_finished", "reason": {"type": "completed"}},
        })
    );
    assert_eq!(
        serde_json::from_value::<AgentEvent>(value).unwrap(),
        subagent
    );

    let hook = AgentEvent::HookFinished {
        id: "tests-pass".into(),
        event: "turn_end".into(),
        tool_call_id: None,
        exit_code: None,
        duration_ms: 60_000,
        outcome: "timeout".into(),
    };
    let value = serde_json::to_value(&hook).unwrap();
    assert_eq!(
        value,
        json!({
            "type": "hook_finished", "id": "tests-pass", "event": "turn_end",
            "tool_call_id": null, "exit_code": null, "duration_ms": 60_000, "outcome": "timeout",
        })
    );
    assert_eq!(serde_json::from_value::<AgentEvent>(value).unwrap(), hook);

    let reminder = AgentEvent::Reminder {
        kind: hae_protocol::ReminderKind::Hook,
    };
    assert_eq!(
        serde_json::to_value(&reminder).unwrap(),
        json!({"type": "reminder", "kind": "hook"})
    );
}

#[test]
fn session_started_without_version_reads_as_zero() {
    let event: AgentEvent = serde_json::from_value(json!({
        "type": "session_started", "session_id": "s", "agent": "build", "model": "m"
    }))
    .unwrap();
    assert!(matches!(
        event,
        AgentEvent::SessionStarted {
            protocol_version: 0,
            ..
        }
    ));
}

/// U3: the thinking fields round trip, and a stream or op without them reads as before.
#[test]
fn thinking_fields_round_trip_and_default() {
    for event in &one_of_each()[..2] {
        let back: AgentEvent =
            serde_json::from_value(serde_json::to_value(event).unwrap()).unwrap();
        assert_eq!(&back, event);
    }
    let old: AgentEvent = serde_json::from_value(json!({
        "type": "settings_changed", "agent": "build", "model": "m", "thinking": true
    }))
    .unwrap();
    assert!(matches!(
        old,
        AgentEvent::SettingsChanged {
            reasoning_budget: None,
            ..
        }
    ));
    let op = Op::SetModel {
        model: "m".into(),
        thinking: Some(true),
        reasoning_budget: Some(1024),
    };
    assert_eq!(
        serde_json::to_value(&op).unwrap(),
        json!({"type": "set_model", "model": "m", "thinking": true, "reasoning_budget": 1024})
    );
    let by_hand: Op = serde_json::from_value(json!({"type": "set_model", "model": "m"})).unwrap();
    assert_eq!(
        by_hand,
        Op::SetModel {
            model: "m".into(),
            thinking: None,
            reasoning_budget: None,
        }
    );
}

/// Every value of the verdict enums has a fixed wire form and survives a round trip inside
/// `TurnVerdict`. The matches are exhaustive so a new variant stops this file compiling.
#[test]
fn turn_verdict_round_trips_every_enum_value() {
    let evidence = [
        (Evidence::NoChange, "no_change"),
        (Evidence::Unchecked, "unchecked"),
        (Evidence::Failing, "failing"),
        (Evidence::Checked, "checked"),
        (Evidence::Verified, "verified"),
    ];
    let flags = [
        (Flag::ProtectedWritten, "protected_written"),
        (Flag::DeliverableMissing, "deliverable_missing"),
        (Flag::VcsRestore, "vcs_restore"),
        (Flag::LspErrorsUnresolved, "lsp_errors_unresolved"),
        (Flag::OutsideEffect, "outside_effect"),
    ];
    let gaps = [
        (Gap::Compacted, "compacted"),
        (Gap::Truncated, "truncated"),
        (Gap::TreeScanCapped, "tree_scan_capped"),
        (Gap::ExitMasked, "exit_masked"),
        (Gap::SubagentUnknown, "subagent_unknown"),
        (Gap::TraceCapped, "trace_capped"),
        (Gap::TreeUnobserved, "tree_unobserved"),
    ];
    let exits = [
        (ExitStatus::Code(-1), json!({"code": -1})),
        (ExitStatus::Signal(9), json!({"signal": 9})),
        (ExitStatus::Timeout, json!("timeout")),
        (ExitStatus::ToolError, json!("tool_error")),
        (ExitStatus::Unknown, json!("unknown")),
        (ExitStatus::NotApplicable, json!("not_applicable")),
    ];
    let classes = [
        (CallClass::Change, "change"),
        (CallClass::Run, "run"),
        (CallClass::Look, "look"),
        (CallClass::Read, "read"),
        (CallClass::Other, "other"),
    ];
    for (value, _) in &evidence {
        match value {
            Evidence::NoChange
            | Evidence::Unchecked
            | Evidence::Failing
            | Evidence::Checked
            | Evidence::Verified => {}
        }
    }
    for (value, _) in &flags {
        match value {
            Flag::ProtectedWritten
            | Flag::DeliverableMissing
            | Flag::VcsRestore
            | Flag::LspErrorsUnresolved
            | Flag::OutsideEffect => {}
        }
    }
    for (value, _) in &gaps {
        match value {
            Gap::Compacted
            | Gap::Truncated
            | Gap::TreeScanCapped
            | Gap::ExitMasked
            | Gap::SubagentUnknown
            | Gap::TraceCapped
            | Gap::TreeUnobserved => {}
        }
    }
    for (value, _) in &exits {
        match value {
            ExitStatus::Code(_)
            | ExitStatus::Signal(_)
            | ExitStatus::Timeout
            | ExitStatus::ToolError
            | ExitStatus::Unknown
            | ExitStatus::NotApplicable => {}
        }
    }
    for (value, _) in &classes {
        match value {
            CallClass::Change
            | CallClass::Run
            | CallClass::Look
            | CallClass::Read
            | CallClass::Other => {}
        }
    }
    for (value, wire) in &classes {
        assert_eq!(serde_json::to_value(value).unwrap(), json!(wire));
        assert_eq!(
            serde_json::from_value::<CallClass>(json!(wire)).unwrap(),
            *value
        );
    }

    let mut verdicts = Vec::new();
    for (i, (ev, ev_wire)) in evidence.iter().enumerate() {
        let (exit, exit_wire) = &exits[i % exits.len()];
        let mut verdict = full_verdict();
        verdict.evidence = *ev;
        verdict.check = Some(CheckRef {
            source: "hook:tests".into(),
            exit: *exit,
            duration_ms: 1,
        });
        let value = serde_json::to_value(AgentEvent::TurnVerdict {
            verdict: verdict.clone(),
        })
        .unwrap();
        assert_eq!(value["type"], "turn_verdict");
        assert_eq!(value["verdict"]["evidence"], json!(ev_wire));
        assert_eq!(&value["verdict"]["check"]["exit"], exit_wire);
        verdicts.push(verdict);
    }
    let mut every = full_verdict();
    every.flags = flags.iter().map(|(f, _)| *f).collect();
    every.gaps = gaps.iter().map(|(g, _)| *g).collect();
    every.last_change = None;
    every.last_run = Some(CallRef {
        seq: 0,
        step: 0,
        path: None,
        program: None,
        exit: None,
    });
    every.check = None;
    let value = serde_json::to_value(&every).unwrap();
    assert_eq!(
        value["flags"],
        json!(flags.iter().map(|(_, w)| *w).collect::<Vec<_>>())
    );
    assert_eq!(
        value["gaps"],
        json!(gaps.iter().map(|(_, w)| *w).collect::<Vec<_>>())
    );
    assert_eq!(value["last_change"], json!(null));
    verdicts.push(every);
    for (exit, _) in &exits {
        let mut verdict = full_verdict();
        verdict.last_run.as_mut().unwrap().exit = Some(*exit);
        verdicts.push(verdict);
    }

    for verdict in verdicts {
        let event = AgentEvent::TurnVerdict { verdict };
        let back: AgentEvent =
            serde_json::from_value(serde_json::to_value(&event).unwrap()).unwrap();
        assert_eq!(back, event);
        let wrapped = AgentEvent::Subagent {
            parent_call_id: "c".into(),
            session_id: "s".into(),
            agent: "general".into(),
            start: None,
            event: Box::new(event),
        };
        let back: AgentEvent =
            serde_json::from_value(serde_json::to_value(&wrapped).unwrap()).unwrap();
        assert_eq!(back, wrapped);
    }
    assert_eq!(
        serde_json::to_value(AgentEvent::Reminder {
            kind: hae_protocol::ReminderKind::Verdict
        })
        .unwrap(),
        json!({"type": "reminder", "kind": "verdict"})
    );
}

/// TR2: the trust decision op is its own op carrying the hash the screen showed.
#[test]
fn trust_decide_round_trips() {
    let op: Op = serde_json::from_value(json!({
        "type": "trust_decide", "kind": "mcp", "id": "docs", "hash": "h", "decision": "remember"
    }))
    .unwrap();
    assert_eq!(
        op,
        Op::TrustDecide {
            kind: hae_protocol::TrustKind::Mcp,
            id: "docs".into(),
            hash: "h".into(),
            decision: hae_protocol::TrustDecision::Remember,
        }
    );
}

#[test]
fn session_control_ops_round_trip() {
    for (op, value) in [
        (Op::NewSession, json!({"type": "new_session"})),
        (
            Op::LoadSession { id: "ses_1".into() },
            json!({"type": "load_session", "id": "ses_1"}),
        ),
        (
            Op::SetTitle { title: "t".into() },
            json!({"type": "set_title", "title": "t"}),
        ),
        (
            Op::CompactFocus { focus: "f".into() },
            json!({"type": "compact_focus", "focus": "f"}),
        ),
        (
            Op::KnowledgeRebuild { all: true },
            json!({"type": "knowledge_rebuild", "all": true}),
        ),
        (Op::TeamSync {}, json!({"type": "team_sync"})),
        (Op::SessionLeft {}, json!({"type": "session_left"})),
        (Op::ReloadSkills {}, json!({"type": "reload_skills"})),
        (
            Op::CardLink {
                request_id: Some("card-1".into()),
                card: Some("card:github.com/acme/billing#42".into()),
                confirmed: true,
            },
            json!({"type": "card_link", "request_id": "card-1",
                   "card": "card:github.com/acme/billing#42", "confirmed": true}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&op).unwrap(), value);
        assert_eq!(serde_json::from_value::<Op>(value).unwrap(), op);
    }
    let event: AgentEvent =
        serde_json::from_value(json!({"type": "session_loaded", "session_id": "s"})).unwrap();
    assert_eq!(
        event,
        AgentEvent::SessionLoaded {
            session_id: "s".into(),
            title: None,
            messages: Vec::new(),
            went_back: None,
        }
    );
}

/// UI9: a tool message keeps its error flag and display data; a message without them (0.2.0
/// and older session files) reads with the defaults, and the defaults are omitted on write.
#[test]
fn tool_message_display_data_is_optional() {
    let old: Message =
        serde_json::from_value(json!({"role": "tool", "tool_call_id": "c", "content": "x"}))
            .unwrap();
    assert_eq!(
        old,
        Message::Tool {
            tool_call_id: "c".into(),
            content: "x".into(),
            is_error: false,
            metadata: serde_json::Value::Null,
        }
    );
    assert_eq!(
        serde_json::to_value(&old).unwrap(),
        json!({"role": "tool", "tool_call_id": "c", "content": "x"})
    );
    let new = Message::Tool {
        tool_call_id: "c".into(),
        content: "x".into(),
        is_error: true,
        metadata: json!({"title": "a.rs", "diff": "-a\n+b"}),
    };
    let value = serde_json::to_value(&new).unwrap();
    assert_eq!(value["is_error"], true);
    assert_eq!(serde_json::from_value::<Message>(value).unwrap(), new);
}

#[test]
fn mode_changed_round_trips() {
    let event = AgentEvent::ModeChanged {
        mode: hae_protocol::PermissionMode::Plan,
    };
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(value, json!({"type": "mode_changed", "mode": "plan"}));
    assert_eq!(serde_json::from_value::<AgentEvent>(value).unwrap(), event);
}

/// KC0b: the knowledge core's event and op (docs/design/KNOWLEDGE-CORE.md §5.6).
#[test]
fn knowledge_event_and_op_round_trip() {
    let event = AgentEvent::KnowledgeUpdated {
        nodes: 7,
        edges: 9,
        model_nodes: 1,
        building: true,
        rejected_items: 2,
        added: None,
        capped: false,
    };
    let value = serde_json::to_value(&event).unwrap();
    // Without added nodes the event is exactly protocol 5's first shape.
    assert_eq!(
        value,
        json!({"type": "knowledge_updated", "nodes": 7, "edges": 9, "model_nodes": 1,
               "building": true, "rejected_items": 2})
    );
    assert_eq!(serde_json::from_value::<AgentEvent>(value).unwrap(), event);
    // UID-W4: the optional `added` (additive under protocol 5).
    let event = AgentEvent::KnowledgeUpdated {
        nodes: 8,
        edges: 9,
        model_nodes: 2,
        building: false,
        rejected_items: 0,
        added: Some(vec![hae_protocol::KnowledgeRef {
            key: "decision:keep-the-parser".into(),
            kind: "decision".into(),
            label: "Keep the parser".into(),
            origin: "model".into(),
            session: None,
        }]),
        capped: false,
    };
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(
        value["added"],
        json!([{"key": "decision:keep-the-parser", "kind": "decision",
                "label": "Keep the parser", "origin": "model"}])
    );
    assert_eq!(serde_json::from_value::<AgentEvent>(value).unwrap(), event);
    let op: Op = serde_json::from_value(json!({"type": "knowledge_rebuild"})).unwrap();
    assert_eq!(op, Op::KnowledgeRebuild { all: false });
}

/// TK0: the team layer's events, ops, permission key and trust kind (docs/design/
/// KNOWLEDGE-CORE-2.md §10.4, §8.3 e), additive under protocol 5.
#[test]
fn team_events_ops_and_trust_kind() {
    let event = AgentEvent::TeamUpdated {
        syncing: true,
        directives: 2,
        new_directives: 1,
        cards: 40,
        withheld: 1,
        pending_publish: false,
    };
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(
        value,
        json!({"type": "team_updated", "syncing": true, "directives": 2, "new_directives": 1,
               "cards": 40, "withheld": 1, "pending_publish": false})
    );
    assert_eq!(serde_json::from_value::<AgentEvent>(value).unwrap(), event);
    let event = AgentEvent::CardProposed {
        request_id: "r1".into(),
        card: "card:github.com/acme/billing#42".into(),
        title: "Invoice export timeout".into(),
        share: 0.75,
        reasons: vec![
            "same symbol retry_after".into(),
            "title matches export".into(),
        ],
    };
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(
        value,
        json!({"type": "card_proposed", "request_id": "r1",
               "card": "card:github.com/acme/billing#42", "title": "Invoice export timeout",
               "share": 0.75, "reasons": ["same symbol retry_after", "title matches export"]})
    );
    assert_eq!(serde_json::from_value::<AgentEvent>(value).unwrap(), event);
    // "Later": no card, not confirmed; the optional fields may be absent.
    let op: Op = serde_json::from_value(json!({"type": "card_link", "confirmed": false})).unwrap();
    assert_eq!(
        op,
        Op::CardLink {
            request_id: None,
            card: None,
            confirmed: false
        }
    );
    let op: Op = serde_json::from_value(json!({"type": "team_sync"})).unwrap();
    assert_eq!(op, Op::TeamSync {});
    assert_eq!(hae_protocol::keys::TEAM_FILE, "team_file");
    assert_eq!(hae_protocol::TrustKind::TeamKey.as_str(), "team_key");
    assert_eq!(
        hae_protocol::TrustKind::parse("team_key"),
        Some(hae_protocol::TrustKind::TeamKey)
    );
    let item = hae_protocol::TrustItem {
        id: "team_key.acct:github.com/lead".into(),
        sources: vec!["team/roster.json".into()],
        env_reads: Vec::new(),
        files: Default::default(),
        cwd_resolved: None,
        definition: hae_protocol::TrustDefinition::TeamKey {
            account: "acct:github.com/lead".into(),
            key_fingerprint: "SHA256:abc".into(),
        },
    };
    assert_eq!(item.kind(), hae_protocol::TrustKind::TeamKey);
    let value = serde_json::to_value(&item).unwrap();
    assert_eq!(value["kind"], "team_key");
    assert_eq!(value["account"], "acct:github.com/lead");
    assert_eq!(value["key_fingerprint"], "SHA256:abc");
    assert_eq!(
        serde_json::from_value::<hae_protocol::TrustItem>(value).unwrap(),
        item
    );
}

/// SUBAGENTS SA0 (§9.1, additive under protocol 5): `PermissionRequest.child` and
/// `Usage.cached_tokens` are omitted when unset, so older lines read and write unchanged, and
/// round-trip when set; both forms validate against the generated schema.
#[test]
fn subagent_fields_are_optional_and_round_trip() {
    use hae_protocol::{ChildRef, PermissionRequest, Usage};
    let old = json!({
        "id": "p1", "session_id": "s", "tool_call_id": null, "permission": "bash",
        "patterns": ["ls"], "always": [], "metadata": {}
    });
    let request: PermissionRequest = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(request.child, None);
    assert_eq!(serde_json::to_value(&request).unwrap(), old);
    let with = PermissionRequest {
        child: Some(ChildRef {
            agent: "explore".into(),
            call_id: "call_1".into(),
            label: "find users table".into(),
        }),
        ..request
    };
    let value = serde_json::to_value(&with).unwrap();
    assert_eq!(
        value["child"],
        json!({"agent": "explore", "call_id": "call_1", "label": "find users table"})
    );
    assert_eq!(
        serde_json::from_value::<PermissionRequest>(value).unwrap(),
        with
    );

    let old = json!({"prompt_tokens": 3, "completion_tokens": 2, "reasoning_tokens": 0, "total_tokens": 5});
    let usage: Usage = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(usage.cached_tokens, 0);
    assert_eq!(serde_json::to_value(usage).unwrap(), old);
    let cached = Usage {
        cached_tokens: 2,
        ..usage
    };
    let value = serde_json::to_value(cached).unwrap();
    assert_eq!(value["cached_tokens"], 2);
    assert_eq!(serde_json::from_value::<Usage>(value).unwrap(), cached);

    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../schema/wire-v1.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$ref": "#/$defs/AgentEvent",
        "$defs": schema["$defs"],
    }))
    .unwrap();
    for event in [
        AgentEvent::PermissionRequested { request: with },
        AgentEvent::UsageUpdated {
            usage: cached,
            context_window: 1,
        },
    ] {
        let value = serde_json::to_value(&event).unwrap();
        let errors: Vec<String> = validator
            .iter_errors(&value)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{errors:?}\n{value}");
    }
}
