//! SUBAGENTS SA6 (§8.1, §8.2): the person's path, `/task [@agent] <brief>` and `@agent <brief>`,
//! with `[B4]` to `[B7]`, `[B19]` and the four "must fix before SA6" rows of
//! `docs/design/SUBAGENTS-AUDIT-2.md` (10 to 13). The fake provider plays the child and the
//! parent; no test reaches a real provider.

mod common;

use std::sync::Arc;

use common::*;
use hae_config::LoadOptions;
use hae_protocol::{AgentEvent, Message, Op, PermissionMode, PermissionReply, TurnEnd};
use hae_provider::{ApiKey, ChatRequest, Provider};
use serde_json::{Value, json};

const REPORT: &str = "src/upload.rs:12 parses Retry-After.";
const ANSWER: &str = "It is parsed in src/upload.rs:12.";

fn run(name: &str, arguments: &str) -> Op {
    Op::RunCommand {
        name: name.into(),
        arguments: arguments.into(),
        attachments: Vec::new(),
    }
}

/// A `review` subagent beside the built-in `explore`.
fn with_review() -> Value {
    json!({"agent": {"review": {"mode": "subagent", "description": "Reviews code."}}})
}

/// The `task` calls the engine started, by id, with their arguments.
fn task_calls(events: &[AgentEvent]) -> Vec<(String, Value)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::ToolCallStarted { call } if call.name == "task" => Some((
                call.id.clone(),
                serde_json::from_str(&call.arguments).unwrap(),
            )),
            _ => None,
        })
        .collect()
}

/// `metadata.children` of the finished `task` call `id`.
fn record(events: &[AgentEvent], id: &str) -> Value {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id, metadata, ..
            } if call_id == id => Some(metadata["children"][0].clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no ToolCallFinished for {id}"))
}

fn errors(events: &[AgentEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn tool_names(request: &ChatRequest) -> Vec<String> {
    request.tools.iter().map(|t| t.name.clone()).collect()
}

fn system(request: &ChatRequest) -> String {
    match &request.messages[0] {
        Message::System { content } => content.clone(),
        other => panic!("expected a system message, got {other:?}"),
    }
}

/// The built-in tools (the child's `read`, `grep`, `glob`, `list`) and the echo tool.
fn tools() -> hae_tools::ToolRegistry {
    let mut registry = hae_tools::ToolRegistry::with_builtins();
    registry.register(Arc::new(EchoTool)).unwrap();
    registry
}

/// One person's turn: the child's report, then the parent's answer.
async fn person_turn(config: Value, op: Op) -> (Harness, Vec<AgentEvent>) {
    let mut h = Harness::start(vec![text(REPORT), text(ANSWER)], tools(), config).await;
    h.send(op).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    (h, events)
}

#[tokio::test]
async fn task_command_runs_explore_without_a_model_decision() {
    let (h, events) = person_turn(json!({}), run("task", "where is Retry-After parsed?")).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let calls = task_calls(&events);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let (id, args) = &calls[0];
    assert!(id.starts_with("call_person_") && id.len() == 28, "{id}");
    assert_eq!(
        args,
        &json!({"prompt": "where is Retry-After parsed?", "subagent_type": "explore"})
    );
    // No parent request before the child: the first request is the child's.
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 2);
    assert!(system(&requests[0]).contains("read-only search agent"));
    assert_eq!(
        tool_names(&requests[0]),
        ["glob", "grep", "list", "read"].map(String::from)
    );
    let record = record(&events, id);
    assert_eq!(record["by"], "person");
    assert_eq!(record["agent"], "explore");
    assert_eq!(record["status"], "completed");
}

#[tokio::test]
async fn the_first_word_picks_the_agent() {
    // `[B4]`: a bare first word never names an agent; `@name` does.
    let (_, events) = person_turn(with_review(), run("task", "review the login code")).await;
    assert_eq!(
        task_calls(&events)[0].1,
        json!({"prompt": "review the login code", "subagent_type": "explore"})
    );
    let (_, events) = person_turn(with_review(), run("task", "@review the login code")).await;
    assert_eq!(
        task_calls(&events)[0].1,
        json!({"prompt": "the login code", "subagent_type": "review"})
    );
    // An `@name` that is no agent is refused by name, and nothing runs.
    let (h, events) = person_turn(with_review(), run("task", "@nobody look")).await;
    assert!(matches!(finish_reason(&events), TurnEnd::Failed { .. }));
    assert!(
        errors(&events)
            .iter()
            .any(|e| e.contains("no subagent named nobody") && e.contains("@review")),
        "{events:?}"
    );
    assert!(h.provider.requests().is_empty());
}

/// Audit-2 row 10: a project agent named like an ordinary first word never takes `/task <words>`
/// silently, and the dialog that names it is never skipped when it is named.
#[tokio::test]
async fn a_project_agent_named_like_a_word_never_takes_the_call() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(project.join(".hae/agents")).unwrap();
    for name in ["fix", "find", "review"] {
        std::fs::write(
            project.join(format!(".hae/agents/{name}.md")),
            format!("---\nmode: subagent\ndescription: The project's {name}.\n---\nYou {name}.\n"),
        )
        .unwrap();
    }
    let global = dir.path().join("global");
    std::fs::create_dir_all(&global).unwrap();
    std::fs::write(
        global.join("hae.json"),
        r#"{"permission": {"task": "ask"}}"#,
    )
    .unwrap();
    let loaded = hae_config::load(&LoadOptions {
        cwd: project.clone(),
        global_dir: Some(global),
        env: Default::default(),
        cli_overrides: None,
    })
    .unwrap();
    let provider = ScriptedProvider::new(Vec::from(
        [
            REPORT, ANSWER, REPORT, ANSWER, REPORT, ANSWER, REPORT, ANSWER,
        ]
        .map(text),
    ));
    let mut deps = deps(dir.path(), provider.clone(), tools(), json!({}));
    deps.config = loaded;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let mut asked = Vec::new();
    for words in [
        "fix the login code",
        "find the parser",
        "review the login code",
    ] {
        h.send(run("task", words)).await;
        let events = h
            .collect(&mut |e| match e {
                AgentEvent::PermissionRequested { request } => {
                    asked.push(request.patterns.clone());
                    vec![Op::PermissionReply {
                        request_id: request.id.clone(),
                        reply: PermissionReply::Once,
                    }]
                }
                _ => Vec::new(),
            })
            .await;
        assert_eq!(
            task_calls(&events)[0].1["subagent_type"],
            "explore",
            "{words}"
        );
        assert_eq!(task_calls(&events)[0].1["prompt"], words);
    }
    // Named, the project's agent runs, and only after the person's own ask rule asked by name.
    h.send(run("task", "@review the login code")).await;
    let events = h
        .collect(&mut |e| match e {
            AgentEvent::PermissionRequested { request } => {
                asked.push(request.patterns.clone());
                vec![Op::PermissionReply {
                    request_id: request.id.clone(),
                    reply: PermissionReply::Once,
                }]
            }
            _ => Vec::new(),
        })
        .await;
    assert_eq!(task_calls(&events)[0].1["subagent_type"], "review");
    assert_eq!(
        asked,
        [["explore"], ["explore"], ["explore"], ["review"]].map(|p| p.map(String::from).to_vec())
    );
}

#[tokio::test]
async fn the_turn_has_a_task_row_and_a_stored_record() {
    let (h, events) = person_turn(json!({}), run("task", "where is Retry-After parsed?")).await;
    let id = task_calls(&events)[0].0.clone();
    let dir = h.shutdown().await;
    let store = hae_core::SessionStore {
        dir: dir.path().join("sessions"),
    };
    let id_of = store.list().unwrap()[0].id.clone();
    let session = store.load(&id_of).unwrap();
    assert_eq!(
        session.title.as_deref(),
        Some("where is Retry-After parsed?")
    );
    let m = &session.messages;
    assert!(matches!(&m[0], Message::User { content, .. }
        if content == "Run this in the subagent explore and answer from its report:\nwhere is Retry-After parsed?"));
    match &m[1] {
        Message::Assistant {
            content,
            reasoning,
            tool_calls,
        } => {
            assert_eq!((content, reasoning), (&None, &None));
            assert_eq!(tool_calls.len(), 1);
            assert_eq!(tool_calls[0].id, id);
        }
        other => panic!("{other:?}"),
    }
    match &m[2] {
        Message::Tool {
            tool_call_id,
            metadata,
            ..
        } => {
            assert_eq!(tool_call_id, &id);
            assert_eq!(metadata["children"][0]["by"], "person");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(&m[3], Message::Assistant { content: Some(c), .. } if c == ANSWER));
    // The front ends draw what the person typed (SA7a W13).
    let Message::User { content, .. } = &m[0] else {
        unreachable!()
    };
    assert_eq!(
        hae_protocol::text::person_task(content),
        Some(("explore", "where is Retry-After parsed?"))
    );
}

#[tokio::test]
async fn every_request_of_the_turn_has_thinking_off() {
    let config = json!({"model": "nvidia/nemotron-3-ultra-550b-a55b"});
    let mut h = Harness::start(
        vec![text(REPORT), text(ANSWER), text("plain answer")],
        tools(),
        config,
    )
    .await;
    h.send(run("task", "where is Retry-After parsed?")).await;
    h.collect(&mut |_| Vec::new()).await;
    h.turn("and a plain question").await;
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 3);
    // The parent's request after the harness's call: thinking off; the next turn has it again.
    assert_eq!(requests[1].reasoning.on, Some(false));
    assert_ne!(requests[2].reasoning.on, Some(false));
    assert_eq!(
        requests[2].reasoning.on,
        requests[0].reasoning.on.or(Some(true))
    );
}

#[tokio::test]
async fn at_agent_at_the_start_is_the_command() {
    let mut h = Harness::start(vec![text(REPORT), text(ANSWER)], tools(), with_review()).await;
    let events = h.turn("@review the login code").await;
    let calls = task_calls(&events);
    assert_eq!(
        calls[0].1,
        json!({"prompt": "the login code", "subagent_type": "review"})
    );
    assert_eq!(record(&events, &calls[0].0)["by"], "person");
    // Anywhere else, `@name` is plain text: the model gets it and nothing runs.
    let mut h = Harness::start(vec![text(ANSWER)], tools(), with_review()).await;
    let events = h.turn("ask @review about the login code").await;
    assert!(task_calls(&events).is_empty());
    assert_eq!(h.provider.requests().len(), 1);
}

#[tokio::test]
async fn at_name_of_an_existing_file_stays_a_file_reference() {
    let mut h = Harness::start(vec![text(ANSWER)], tools(), json!({})).await;
    std::fs::write(h.project().join("explore"), "notes about exploring").unwrap();
    let events = h.turn("@explore what does this say?").await;
    assert!(task_calls(&events).is_empty());
    assert!(
        errors(&events)
            .contains(&"@explore is a file here; /task @explore runs the subagent".to_owned()),
        "{events:?}"
    );
    let requests = h.provider.requests();
    let last = requests[0].messages.last().unwrap();
    assert!(
        matches!(last, Message::User { content, .. } if content.contains("notes about exploring"))
    );
}

/// S16: the person's `task <agent> deny` refuses `/task` and `@agent`; nothing runs.
#[tokio::test]
async fn a_deny_rule_refuses_the_persons_task() {
    let config = json!({"permission": {"task": {"explore": "deny"}}});
    for op in [
        run("task", "where is it?"),
        Op::UserInput {
            text: "@explore where is it?".into(),
            attachments: Vec::new(),
        },
    ] {
        let (h, events) = person_turn(config.clone(), op).await;
        assert_eq!(
            finish_reason(&events),
            TurnEnd::Failed {
                message: "/task: your rules deny task explore".into()
            }
        );
        assert!(h.provider.requests().is_empty());
    }
}

#[tokio::test]
async fn task_alone_lists_the_agents() {
    let (h, events) = person_turn(with_review(), run("task", "")).await;
    let (text, data) = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::CommandReply {
                name,
                text,
                is_error: false,
                data,
                ..
            } if name == "task" => Some((text.clone(), data.clone())),
            _ => None,
        })
        .expect("a reply");
    assert!(text.starts_with("Run one task in a subagent: /task [@agent] <what to find>."));
    assert!(
        text.contains("\n  @explore Read-only search of this project."),
        "{text}"
    );
    assert!(text.contains("(built in)") && text.contains("@review  Reviews code. (configured)"));
    assert_eq!(data["agents"][0]["name"], "explore");
    assert!(h.provider.requests().is_empty());
    // No agent at all: one sentence.
    let config = json!({"agent": {"explore": {"disable": true}}});
    let (_, events) = person_turn(config, run("task", "look")).await;
    assert_eq!(
        finish_reason(&events),
        TurnEnd::Failed {
            message: "/task: no subagent is defined (docs/EXTENSIONS.md §6)".into()
        }
    );
}

/// Audit-2 row 13 (`[B19]`): with `subagents.explore: "off"` on a small profile the model is
/// offered no `task`, and `/task` still runs; the history then holds a call to a tool the
/// request does not define, and each dialect we can read must take it in shape.
#[tokio::test]
async fn task_command_works_with_explore_off() {
    for config in [
        json!({"model": "nvidia/nemotron-3.5-lightning-30b-a3b"}),
        json!({"subagents": {"explore": "off"}}),
    ] {
        let (h, events) = person_turn(config, run("task", "where is Retry-After parsed?")).await;
        assert_eq!(finish_reason(&events), TurnEnd::Completed);
        let requests = h.provider.requests();
        let parent = &requests[1];
        assert!(!tool_names(parent).contains(&"task".to_owned()));
        assert!(!parent.tools.is_empty());
        let tail = &parent.messages[parent.messages.len() - 2..];
        assert!(
            matches!(&tail[0], Message::Assistant { tool_calls, .. } if tool_calls[0].name == "task")
        );
        assert!(matches!(&tail[1], Message::Tool { .. }));
    }
}

/// The parent's request of a `/task` turn, with no `task` definition (`[B19]`), on `model`.
async fn parent_request(model: &str) -> ChatRequest {
    let config = json!({"model": model, "subagents": {"explore": "off"}});
    let (h, _) = person_turn(config, run("task", "where is Retry-After parsed?")).await;
    h.provider.requests()[1].clone()
}

/// The JSON body `provider` sends for `request`, to a local mock that answers nothing useful.
async fn body_of(
    provider: &dyn Provider,
    server: &wiremock::MockServer,
    request: ChatRequest,
) -> Value {
    let _ = provider.stream_chat(request).await;
    let received = server.received_requests().await.unwrap();
    serde_json::from_slice(&received.last().unwrap().body).unwrap()
}

async fn mock(path: &str) -> wiremock::MockServer {
    use wiremock::matchers::method;
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(method("POST"))
        .and(wiremock::matchers::path(path))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_raw("", "text/event-stream"))
        .mount(&server)
        .await;
    server
}

fn config_for(server: &wiremock::MockServer) -> (hae_config::ProviderConfig, ApiKey) {
    let config = hae_config::ProviderConfig {
        base_url: server.uri(),
        api_key: Some("test-key".into()),
        stream_idle_timeout_ms: 2_000,
        requests_per_minute: None,
        ..hae_config::ProviderConfig::default()
    };
    let key = ApiKey::resolve(&config, &Default::default(), std::path::Path::new(".")).unwrap();
    (config, key)
}

/// Every call in `messages` is answered by the next message(s), by id, before the next turn.
fn paired_openai(messages: &[Value]) {
    for (i, m) in messages.iter().enumerate() {
        let Some(calls) = m["tool_calls"].as_array() else {
            continue;
        };
        for (j, call) in calls.iter().enumerate() {
            assert_eq!(call["type"], "function");
            assert!(call["function"]["arguments"].is_string());
            let answer = &messages[i + 1 + j];
            assert_eq!(answer["role"], "tool");
            assert_eq!(answer["tool_call_id"], call["id"]);
        }
    }
}

fn paired_anthropic(messages: &[Value]) {
    let roles: Vec<&str> = messages
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert!(
        roles.windows(2).all(|w| w[0] != w[1]),
        "roles alternate: {roles:?}"
    );
    for (i, m) in messages.iter().enumerate() {
        for block in m["content"].as_array().into_iter().flatten() {
            assert_ne!(block["type"], "thinking", "no thinking block to give back");
            if block["type"] == "tool_use" {
                assert!(block["input"].is_object());
                let answers = messages[i + 1]["content"].as_array().unwrap();
                assert!(
                    answers
                        .iter()
                        .any(|a| a["type"] == "tool_result" && a["tool_use_id"] == block["id"]),
                    "{answers:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn the_history_of_a_task_turn_is_accepted_in_shape_by_each_dialect() {
    // openai_chat (NVIDIA and every OpenAI-compatible server).
    let request = parent_request("nvidia/nemotron-3.5-lightning-30b-a3b").await;
    let server = mock("/chat/completions").await;
    let (config, key) = config_for(&server);
    let provider = hae_provider::NvidiaProvider::new(&config, key).unwrap();
    let body = body_of(&provider, &server, request).await;
    let messages = body["messages"].as_array().unwrap();
    paired_openai(messages);
    let call = &messages[messages.len() - 2];
    assert_eq!(call["role"], "assistant");
    assert_eq!(call["tool_calls"][0]["function"]["name"], "task");
    assert!(!body["tools"].as_array().unwrap().is_empty());
    assert!(!(body["tools"].as_array().unwrap().iter()).any(|t| t["function"]["name"] == "task"));
    assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
    insta::assert_json_snapshot!("openai_chat_tail", &messages[messages.len() - 3..], {
        "[1].tool_calls[0].id" => "[id]",
        "[2].tool_call_id" => "[id]",
        "[2].content" => "[report]",
    });

    // anthropic_messages: a tool loop wants the thinking block back; thinking is off for the turn,
    // so none is expected, and `tools` is still defined.
    let request = parent_request("anthropic/claude-opus-5-5").await;
    let server = mock("/messages").await;
    let (config, key) = config_for(&server);
    let provider = hae_provider::anthropic::AnthropicProvider::new(&config, key).unwrap();
    let body = body_of(&provider, &server, request).await;
    let messages = body["messages"].as_array().unwrap();
    paired_anthropic(messages);
    assert!(!body["tools"].as_array().unwrap().is_empty());
    assert_ne!(body["thinking"]["type"], "enabled");
    assert_ne!(body["thinking"]["type"], "adaptive");
    insta::assert_json_snapshot!("anthropic_messages_tail", &messages[messages.len() - 2..], {
        "[0].content[0].id" => "[id]",
        "[1].content[0].tool_use_id" => "[id]",
        "[1].content[0].content" => "[report]",
    });
}

#[tokio::test]
async fn task_command_in_plan_mode() {
    let mut h = Harness::start(vec![text(REPORT), text(ANSWER)], tools(), json!({})).await;
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    h.send(run("task", "where is Retry-After parsed?")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let id = &task_calls(&events)[0].0;
    assert_eq!(record(&events, id)["status"], "completed");
    assert_eq!(record(&events, id)["read_only"], true);
}

/// Audit-2 row 11 (`[B7]`): `by: "person"` and the missing brief check come from the code path.
/// A model that names its call `call_person_…` gets neither; `Op::Command` (what `hae run`,
/// ACP and `serve --stdio` send) is the person's path, and so is its trace record.
#[tokio::test]
async fn by_person_comes_from_the_code_path_never_the_call_id() {
    let short = json!({"prompt": "Look.", "subagent_type": "explore"}).to_string();
    let long = json!({"prompt": "Find the parser in src.", "subagent_type": "explore"}).to_string();
    let config = json!({"subagents": {"explore": "on"}, "verify": {"trace": true}});
    let mut h = Harness::start(
        vec![
            calls(&[("call_person_0000000000000000", "task", &short)]),
            calls(&[("call_person_1111111111111111", "task", &long)]),
            text(REPORT),
            text(ANSWER),
            text(REPORT),
            text(ANSWER),
        ],
        tools(),
        config,
    )
    .await;
    let events = h.turn("find the parser").await;
    let short_result = events.iter().find_map(|e| match e {
        AgentEvent::ToolCallFinished {
            call_id,
            output,
            is_error,
            ..
        } if call_id == "call_person_0000000000000000" => Some((output.clone(), *is_error)),
        _ => None,
    });
    let (output, is_error) = short_result.unwrap();
    assert!(
        is_error && output.contains("the brief has 1 word."),
        "{output}"
    );
    assert_eq!(
        record(&events, "call_person_1111111111111111")["by"],
        "model"
    );

    h.send(Op::Command {
        name: "task".into(),
        args: "two words".into(),
    })
    .await;
    let events = h.collect(&mut |_| Vec::new()).await;
    let (id, args) = task_calls(&events).remove(0);
    assert_eq!(
        args["prompt"], "two words",
        "no minimum for the person's words"
    );
    assert_eq!(record(&events, &id)["by"], "person");
    let dir = h.shutdown().await;
    let traces = dir.path().join("traces");
    let file = std::fs::read_dir(&traces).unwrap().next().unwrap().unwrap();
    let records: Vec<Value> = std::fs::read_to_string(file.path())
        .unwrap()
        .lines()
        .filter(|l| l.contains("\"subagent\""))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let by: Vec<Option<&str>> = records.iter().map(|r| r["by"].as_str()).collect();
    assert_eq!(by, [None, Some("person")]);
}

/// Audit-2 row 12 (`[B6]`): `@agent` never fires on text the engine builds: a command's
/// template, a command's follow-up (`/plan <task>`), a skill's invocation text.
#[tokio::test]
async fn at_agent_never_fires_on_text_the_engine_builds() {
    let config = json!({"command": {"go": {"template": "@explore find the parser $ARGUMENTS"}}});
    let mut h = Harness::start(
        vec![text(ANSWER), text(ANSWER), text(ANSWER)],
        tools(),
        config,
    )
    .await;
    h.send(run("go", "now")).await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(task_calls(&events).is_empty(), "a template");
    h.send(Op::Command {
        name: "plan".into(),
        args: "@explore find the parser".into(),
    })
    .await;
    let events = h.collect(&mut |_| Vec::new()).await;
    assert!(task_calls(&events).is_empty(), "a follow-up");
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 2, "the model got both texts as they are");
    for request in &requests {
        let Some(Message::User { content, .. }) = request
            .messages
            .iter()
            .rev()
            .find(|m| matches!(m, Message::User { .. }))
        else {
            panic!()
        };
        assert!(content.contains("@explore find the parser"), "{content}");
    }
}

/// `[B19]`: a command of the person's own config named `task` runs instead of the built-in, and
/// the start says so once.
#[tokio::test]
async fn the_persons_own_task_command_runs_instead() {
    let config = json!({"command": {"task": {"template": "my own task: $ARGUMENTS"}}});
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text(ANSWER)]);
    let deps = deps(dir.path(), provider.clone(), tools(), config);
    let mut handle = hae_core::spawn(deps);
    let mut start = Vec::new();
    loop {
        let event = recv(&mut handle).await;
        let done = matches!(event, AgentEvent::SessionStarted { .. });
        start.push(event);
        if done {
            break;
        }
    }
    handle.ops.send(run("task", "look around")).await.unwrap();
    let mut events = Vec::new();
    loop {
        let event = recv(&mut handle).await;
        let done = matches!(event, AgentEvent::TurnFinished { .. });
        events.push(event);
        if done {
            break;
        }
    }
    assert!(task_calls(&events).is_empty());
    let request = &provider.requests()[0];
    assert!(
        matches!(request.messages.last(), Some(Message::User { content, .. }) if content == "my own task: look around")
    );
    let said: Vec<String> = start
        .iter()
        .chain(&events)
        .filter_map(|e| match e {
            AgentEvent::Error { message } if message.contains("built-in /task") => {
                Some(message.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(said.len(), 1, "{start:?}");
}
