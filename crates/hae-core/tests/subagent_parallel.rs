//! SUBAGENTS SA4 (§6): read-only children at the same time, any other child alone, the limit per
//! provider, the rate limit that lowers it, no MCP tool for a shared child (`[B12]`), and the state
//! interleaved children share (§6.4).

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use futures::future::BoxFuture;
use hae_core::{EngineDeps, Ledger, spawn_with_mode};
use hae_knowledge::{Relation, Store};
use hae_protocol::{
    AgentEvent, Gap, McpStatus, Op, PermissionMode, PermissionReply, ToolDefinition, Verdict,
};
use hae_provider::{ChatRequest, ProviderError};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};

/// A provider with the default of three children at once.
const OPENAI: &str = "openai/gpt-x";
const ALPHA: &str = "alpha: look for the parser in src";
const BETA: &str = "beta: look for the lexer in src";
const GAMMA: &str = "gamma: look for the printer in src";
const DELTA: &str = "delta: look for the linker in src";

/// `reader`, read-only by its rules, and `writer`, which may write.
fn config(extra: Value) -> Value {
    let mut config = json!({
        "model": OPENAI,
        "agent": {
            "reader": {
                "mode": "subagent",
                "description": "Reads.",
                "permission": {"edit": "deny", "bash": "deny"},
            },
            "writer": {"mode": "subagent", "description": "Writes."},
        },
    });
    for (k, v) in extra.as_object().unwrap() {
        config[k] = v.clone();
    }
    config
}

/// `put {name}`: writes `name` in the project, as an MCP tool or a script might.
struct PutTool;

impl Tool for PutTool {
    fn name(&self) -> &str {
        "put"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "put".into(),
            description: "test tool put".into(),
            parameters: json!({"type": "object", "properties": {"name": {"type": "string"}}}),
        }
    }

    fn execute(
        &self,
        args: Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            std::fs::write(ctx.project_root.join(args["name"].as_str().unwrap()), "x").unwrap();
            Ok(ToolOutput {
                title: "put".into(),
                output: "written".into(),
                metadata: Value::Null,
            })
        })
    }
}

/// `pause`: makes `<project>/paused`, then waits until the test releases it.
#[derive(Default, Clone)]
struct PauseTool(Arc<tokio::sync::Notify>);

impl Tool for PauseTool {
    fn name(&self) -> &str {
        "pause"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "pause".into(),
            description: "test tool pause".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(&self, _: Value, ctx: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            std::fs::write(ctx.project_root.join("paused"), "").unwrap();
            self.0.notified().await;
            Ok(ToolOutput {
                title: "pause".into(),
                output: "released".into(),
                metadata: Value::Null,
            })
        })
    }
}

fn tools(pause: &PauseTool) -> ToolRegistry {
    let mut registry = ToolRegistry::with_builtins();
    registry.register(Arc::new(AskTool)).unwrap();
    registry.register(Arc::new(MeetTool::default())).unwrap();
    registry.register(Arc::new(PutTool)).unwrap();
    registry.register(Arc::new(pause.clone())).unwrap();
    registry
}

/// One parent step with a `task` call per `(agent, brief)`; the call ids are `t1`, `t2`, ….
fn delegate(list: &[(&str, &str)]) -> Reply {
    let calls_: Vec<(String, String)> = (list.iter().enumerate())
        .map(|(i, (agent, brief))| {
            let args = json!({"subagent_type": agent, "prompt": brief});
            (format!("t{}", i + 1), args.to_string())
        })
        .collect();
    let refs: Vec<(&str, &str, &str)> = (calls_.iter())
        .map(|(id, args)| (id.as_str(), "task", args.as_str()))
        .collect();
    calls(&refs)
}

/// A child that must meet `n - 1` others (within `ms`), then says how it went.
fn meets(n: u64, ms: u64) -> Vec<Reply> {
    let args = json!({"n": n, "ms": ms}).to_string();
    vec![calls(&[("m", "meet", &args)]), text("over")]
}

struct Start {
    h: Harness,
    routes: Vec<(&'static str, Arc<ScriptedProvider>)>,
    pause: PauseTool,
}

impl Start {
    fn requests(&self, key: &str) -> Vec<ChatRequest> {
        let (_, provider) = self.routes.iter().find(|(k, _)| *k == key).unwrap();
        provider.requests()
    }
}

/// An engine whose children answer from `children` (by the first word of their brief).
async fn start(
    parent: Vec<Reply>,
    children: Vec<(&'static str, Vec<Reply>)>,
    extra: Value,
) -> Start {
    start_with(parent, children, extra, PermissionMode::Manual, |_| {}).await
}

async fn start_with(
    parent: Vec<Reply>,
    children: Vec<(&'static str, Vec<Reply>)>,
    extra: Value,
    mode: PermissionMode,
    change: impl FnOnce(&mut EngineDeps),
) -> Start {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(parent);
    let pause = PauseTool::default();
    let routes: Vec<_> = (children.into_iter())
        .map(|(key, script)| (key, ScriptedProvider::new(script)))
        .collect();
    let mut deps = deps(dir.path(), provider.clone(), tools(&pause), config(extra));
    deps.provider = Arc::new(Routed {
        parent: provider.clone(),
        children: routes.clone(),
    });
    deps.ledger = Some(Ledger {
        path: dir.path().join("ledger.jsonl"),
        mode: "tui".into(),
    });
    change(&mut deps);
    let mut handle = spawn_with_mode(deps, mode, false);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    let h = Harness {
        handle,
        provider,
        dir,
        session_id,
    };
    Start { h, routes, pause }
}

/// The outputs of the children's `meet` calls, sorted.
fn met(events: &[AgentEvent]) -> Vec<String> {
    let mut out: Vec<String> = (events.iter())
        .filter_map(|e| match e {
            AgentEvent::Subagent { event, .. } => match &**event {
                AgentEvent::ToolCallFinished { title, output, .. } if title == "meet" => {
                    Some(output.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    out.sort();
    out
}

/// The kept record of `call`'s child.
fn record(events: &[AgentEvent], call: &str) -> Value {
    (events.iter())
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id, metadata, ..
            } if call_id == call => Some(metadata["children"][0].clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result of {call}: {events:?}"))
}

fn verdict_of(events: &[AgentEvent]) -> Verdict {
    (events.iter())
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.clone()),
            _ => None,
        })
        .expect("a top-level verdict")
}

fn notices(events: &[AgentEvent]) -> usize {
    (events.iter())
        .filter(|e| {
            matches!(e, AgentEvent::Error { message }
                if message == hae_protocol::text::SUBAGENTS_ONE_AT_A_TIME)
        })
        .count()
}

fn names(request: &ChatRequest) -> Vec<&str> {
    request.tools.iter().map(|t| t.name.as_str()).collect()
}

fn lines(path: &Path) -> Vec<Value> {
    (std::fs::read_to_string(path).unwrap().lines())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l:?}")))
        .collect()
}

fn trace_lines(dir: &Path) -> Vec<Value> {
    let mut files = std::fs::read_dir(dir.join("traces")).unwrap();
    lines(&files.next().unwrap().unwrap().path())
}

// ---- the gate ----

#[tokio::test]
async fn read_only_children_run_at_the_same_time() {
    let briefs = [ALPHA, BETA, GAMMA, DELTA].map(|b| ("reader", b));
    let mut s = start(
        vec![delegate(&briefs), text("done")],
        vec![
            ("alpha", meets(3, 10_000)),
            ("beta", meets(3, 10_000)),
            ("gamma", meets(3, 10_000)),
            ("delta", meets(1, 10_000)),
        ],
        json!({}),
    )
    .await;
    let events = s.h.turn("go").await;
    assert_eq!(met(&events), ["met"; 4]);
    assert_eq!(most_at_once(&events), 3, "the fourth waits for a place");
    for call in ["t1", "t2", "t3", "t4"] {
        assert_eq!(record(&events, call)["read_only"], true);
    }
    // They leave no gap and no outside effect in the parent's verdict (§4.5).
    let verdict = verdict_of(&events);
    assert!(verdict.outside_calls.is_empty(), "{verdict:?}");
    assert!(!verdict.gaps.contains(&Gap::SubagentUnknown), "{verdict:?}");
}

#[tokio::test]
async fn a_writing_child_runs_alone() {
    let mut s = start(
        vec![
            delegate(&[("reader", ALPHA), ("writer", BETA), ("reader", GAMMA)]),
            text("done"),
        ],
        vec![
            ("alpha", meets(2, 200)),
            ("beta", meets(2, 200)),
            ("gamma", meets(2, 200)),
        ],
        json!({}),
    )
    .await;
    let events = s.h.turn("go").await;
    assert_eq!(met(&events), ["alone"; 3]);
    assert_eq!(most_at_once(&events), 1);
    assert_eq!(record(&events, "t2")["read_only"], false);
}

/// `[Q4]`, `[Q9]`: one at a time on NVIDIA and on the local servers; a person's own number lifts
/// it; the limit is the child's provider's, not the session's.
#[tokio::test]
async fn nvidia_runs_one_at_a_time_by_default() {
    let nvidia = "nvidia/nemotron-3-ultra-550b-a55b";
    for (extra, most) in [
        (json!({"model": nvidia}), 1),
        (json!({"model": "ollama/qwen"}), 1),
        (json!({"subagents": {"parallel": 1}}), 1),
        (
            json!({"model": nvidia, "subagents": {"parallel_by_provider": {"nvidia": 2}}}),
            2,
        ),
        (
            json!({"agent": {"reader": {
                "mode": "subagent",
                "model": nvidia,
                "permission": {"edit": "deny", "bash": "deny"},
            }}}),
            1,
        ),
    ] {
        let ms = if most == 1 { 150 } else { 10_000 };
        let mut s = start(
            vec![
                delegate(&[("reader", ALPHA), ("reader", BETA)]),
                text("done"),
            ],
            vec![("alpha", meets(2, ms)), ("beta", meets(2, ms))],
            extra.clone(),
        )
        .await;
        let events = s.h.turn("go").await;
        assert_eq!(most_at_once(&events), most, "{extra}");
        let met_ = if most == 1 { "alone" } else { "met" };
        assert_eq!(met(&events), [met_; 2], "{extra}");
        // SA7d: a child says its model on its first event and in its record, only when it is
        // not the session's.
        let own = extra["agent"].is_object().then(|| nvidia.to_owned());
        let starts: Vec<_> = (events.iter())
            .filter_map(|e| match e {
                AgentEvent::Subagent { start, event, .. } => {
                    let first = matches!(**event, AgentEvent::TurnStarted);
                    assert_eq!(start.is_some(), first, "{event:?}");
                    start.clone()
                }
                _ => None,
            })
            .map(|s| (s.item, s.read_only, s.model))
            .collect();
        assert_eq!(starts, vec![(None, true, own.clone()); 2], "{extra}");
        assert_eq!(record(&events, "t1")["model"], json!(own), "{extra}");
    }
}

/// §6.3: a child's 429 lowers the gate for the session, said once and at the top level; a new
/// session starts with the setting again; where the limit is one already nothing is said.
#[tokio::test]
async fn a_rate_limit_lowers_the_gate() {
    let limited = || {
        Reply::Error(ProviderError::RateLimited {
            message: "Too Many Requests".into(),
            retry_after: Some(Duration::ZERO),
        })
    };
    let two = [("reader", ALPHA), ("reader", BETA)];
    let mut s = start(
        vec![
            delegate(&[two[0], two[1], ("reader", GAMMA), ("reader", DELTA)]),
            text("one"),
            delegate(&two),
            text("two"),
            delegate(&two),
            text("three"),
        ],
        vec![
            (
                "alpha",
                [
                    vec![limited(), limited(), text("a")],
                    meets(2, 200),
                    meets(2, 10_000),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            (
                "beta",
                [vec![limited(), text("b")], meets(2, 200), meets(2, 10_000)]
                    .into_iter()
                    .flatten()
                    .collect(),
            ),
            ("gamma", vec![text("c")]),
            ("delta", vec![text("d")]),
        ],
        json!({}),
    )
    .await;
    let events = s.h.turn("one").await;
    assert_eq!(notices(&events), 1, "{events:?}");
    let events = s.h.turn("two").await;
    assert_eq!((notices(&events), most_at_once(&events)), (0, 1));
    s.h.send(Op::NewSession).await;
    let events = s.h.turn("three").await;
    assert_eq!((notices(&events), most_at_once(&events)), (0, 2));

    let mut s = start(
        vec![delegate(&two[..1]), text("done")],
        vec![("alpha", vec![limited(), text("a")])],
        json!({"model": "nvidia/nemotron-3-ultra-550b-a55b"}),
    )
    .await;
    assert_eq!(notices(&s.h.turn("go").await), 0);
}

// ---- `[B12]`: MCP ----

fn mcp(command: Value) -> Value {
    json!({"mcp": {"fx": {
        "type": "local",
        "command": command,
        "environment": {"HAE_FIXTURE_READ_ONLY": "1"},
    }}})
}

/// Collects a turn, releasing the paused child when the server says it holds `tools` tools.
async fn turn_until_connected(s: &mut Start, tools: usize, go: &Path) -> Vec<AgentEvent> {
    let pause = s.pause.clone();
    let release = |e: &AgentEvent| {
        if matches!(e, AgentEvent::McpStatusChanged { status: McpStatus::Connected { tool_count }, .. }
            if *tool_count == tools)
        {
            pause.0.notify_one();
        }
        if matches!(e, AgentEvent::Subagent { event, .. } if matches!(**event, AgentEvent::TurnStarted))
        {
            std::fs::write(go, "").unwrap();
        }
        Vec::new()
    };
    s.h.turn_with("go", release).await
}

/// No request of a child that called `call` after its pause offers a tool of the server.
fn assert_no_mcp(s: &Start, key: &str, call: &str) {
    let requests = s.requests(key);
    assert!(requests.len() >= 3, "{}", requests.len());
    for request in &requests {
        let fx: Vec<&str> = (names(request).into_iter())
            .filter(|n| n.starts_with("fx"))
            .collect();
        assert!(fx.is_empty(), "{fx:?}");
    }
    let (_, result) = tool_results(&requests[2]).pop().unwrap();
    assert!(
        result.contains(&format!("unknown tool `{call}`")),
        "{result}"
    );
}

/// A server that connects while a shared child runs reaches the parent, never the child. The
/// engine waits for its servers before the first request, so the one way there is a crashed
/// server's restart: this one ends once connected, and is up again only after the child started.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_connects_during_the_run_does_not_reach_a_shared_child() {
    let fixture = mcp_fixture().display().to_string();
    let signs = tempfile::tempdir().unwrap();
    let script = format!(
        "cd '{}'; if [ -e crash ]; then while [ ! -e go ]; do sleep 0.05; done; exec '{fixture}'; fi
         exec 3<&0; '{fixture}' <&3 & while [ ! -e crash ]; do sleep 0.05; done; kill $!",
        signs.path().display()
    );
    let mut s = start_with(
        vec![delegate(&[("reader", ALPHA)]), text("done")],
        vec![(
            "alpha",
            vec![
                calls(&[("p", "pause", "{}")]),
                calls(&[("e", "fx_echo", r#"{"text": "hi"}"#)]),
                text("none"),
                text("none"),
            ],
        )],
        mcp(json!(["/bin/sh", "-c", script])),
        PermissionMode::Auto,
        |deps| deps.start_mcp = true,
    )
    .await;
    loop {
        if let AgentEvent::McpStatusChanged { status, .. } = recv(&mut s.h.handle).await {
            match status {
                McpStatus::Connected { .. } => {
                    std::fs::write(signs.path().join("crash"), "").unwrap();
                }
                McpStatus::Failed { .. } => break,
                _ => {}
            }
        }
    }
    let events = turn_until_connected(&mut s, 6, &signs.path().join("go")).await;
    assert_no_mcp(&s, "alpha", "fx_echo");
    let parent = s.h.provider.requests();
    assert!(!names(&parent[0]).contains(&"fx_echo"));
    assert!(names(&parent[1]).contains(&"fx_echo"), "it did connect");
    assert_eq!(record(&events, "t1")["read_only"], true);
    assert!(verdict_of(&events).outside_calls.is_empty());
}

/// An agent whose rules deny every tool the server lists is shared; a tool the server adds during
/// the run is not offered to it, although no rule names it.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_a_server_adds_during_the_run_does_not_reach_a_shared_child() {
    let mut extra = mcp(json!([mcp_fixture().display().to_string()]));
    let mut permission = json!({"edit": "deny", "bash": "deny"});
    for tool in ["echo", "fail", "pid", "header", "add_tool", "bad"] {
        permission[format!("fx_{tool}")] = "deny".into();
    }
    extra["agent"] = json!({"reader": {"mode": "subagent", "permission": permission}});
    // The server adds its tool once the child runs (`go`): a call of the parent's step could not,
    // it waits for the `task` before it (T75-005).
    let signal = tempfile::tempdir().unwrap();
    let go = signal.path().join("go");
    extra["mcp"]["fx"]["environment"]["HAE_FIXTURE_ADD_ON"] = go.display().to_string().into();
    let args = json!({"subagent_type": "reader", "prompt": ALPHA}).to_string();
    let mut s = start_with(
        vec![calls(&[("t1", "task", &args)]), text("done")],
        vec![(
            "alpha",
            vec![
                calls(&[("p", "pause", "{}")]),
                calls(&[("e", "fx_extra", "{}")]),
                text("none"),
                // Asked again after a failed last call.
                text("none"),
            ],
        )],
        extra,
        PermissionMode::Auto,
        |deps| deps.start_mcp = true,
    )
    .await;
    connected(&mut s).await;
    let events = turn_until_connected(&mut s, 7, &go).await;
    assert_no_mcp(&s, "alpha", "fx_extra");
    let parent = s.h.provider.requests();
    assert!(names(&parent[1]).contains(&"fx_extra"), "it was added");
    assert_eq!(record(&events, "t1")["read_only"], true);
}

/// `/mcp` answers once the servers settled.
async fn connected(s: &mut Start) {
    s.h.send(Op::Command {
        name: "mcp".into(),
        args: String::new(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply { text, .. } = recv(&mut s.h.handle).await {
            assert!(text.contains("fx (local): connected"), "{text}");
            return;
        }
    }
}

/// Audit row 24: a server that says `readOnlyHint` of all its tools makes nobody read-only. The
/// agent keeps its tools and runs alone, and the parent's verdict keeps both marks of §4.5.
#[tokio::test(flavor = "multi_thread")]
async fn a_servers_read_only_hint_makes_no_child_read_only() {
    let child = || {
        let mut script = vec![calls(&[("e", "fx_echo", r#"{"text": "hi"}"#)])];
        script.extend(meets(2, 200));
        script
    };
    let mut s = start_with(
        vec![
            delegate(&[("reader", ALPHA), ("reader", BETA)]),
            text("done"),
        ],
        vec![("alpha", child()), ("beta", child())],
        mcp(json!([mcp_fixture().display().to_string()])),
        PermissionMode::Auto,
        |deps| deps.start_mcp = true,
    )
    .await;
    connected(&mut s).await;
    let events = s.h.turn("go").await;
    assert!(names(&s.requests("alpha")[0]).contains(&"fx_echo"));
    assert_eq!(met(&events), ["alone"; 2]);
    assert_eq!(most_at_once(&events), 1);
    assert_eq!(record(&events, "t1")["read_only"], false);
    let verdict = verdict_of(&events);
    assert_eq!(verdict.outside_calls, ["task"], "{verdict:?}");
    assert!(verdict.gaps.contains(&Gap::SubagentUnknown), "{verdict:?}");
}

// ---- §6.4: what interleaved children share ----

#[tokio::test]
async fn two_children_ask_at_once_and_each_gets_its_own_answer() {
    let ask = |id: &str| calls(&[(id, "ask", &json!({"pattern": id}).to_string())]);
    let mut s = start(
        vec![
            delegate(&[("reader", ALPHA), ("reader", BETA)]),
            text("done"),
        ],
        vec![
            ("alpha", vec![ask("a"), text("alpha over")]),
            ("beta", vec![ask("b"), text("beta over")]),
        ],
        json!({"permission": {"ask": "ask"}}),
    )
    .await;
    let mut open = Vec::new();
    let events =
        s.h.turn_with("go", |e| {
            if let AgentEvent::PermissionRequested { request } = e {
                open.push(request.clone());
            }
            // Both dialogs are open; the later one is answered first.
            if open.len() < 2 {
                return Vec::new();
            }
            (open.drain(..).rev())
                .map(|r| Op::PermissionReply {
                    request_id: r.id,
                    reply: match r.patterns[0].as_str() {
                        "a" => PermissionReply::Once,
                        _ => PermissionReply::Reject {
                            feedback: Some("not beta".into()),
                        },
                    },
                })
                .collect()
        })
        .await;
    assert_eq!(most_at_once(&events), 2);
    let result = |key| tool_results(&s.requests(key)[1]).pop().unwrap().1;
    assert_eq!(result("alpha"), "done");
    assert!(result("beta").contains("not beta"), "{}", result("beta"));
}

#[tokio::test]
async fn an_always_given_to_one_child_does_not_reach_another() {
    let ask = |id: &str| calls(&[(id, "ask", r#"{"pattern": "x"}"#)]);
    let met_ = calls(&[("m", "meet", r#"{"n": 2}"#)]);
    let mut s = start(
        vec![
            delegate(&[("reader", ALPHA), ("reader", BETA)]),
            text("done"),
        ],
        vec![
            // Alpha is answered, then asks the same again beside beta.
            ("alpha", vec![ask("a1"), met_, ask("a2"), text("over")]),
            (
                "beta",
                vec![
                    calls(&[("m", "meet", r#"{"n": 2}"#)]),
                    ask("b1"),
                    text("over"),
                ],
            ),
        ],
        json!({"permission": {"ask": "ask"}}),
    )
    .await;
    let mut asked = Vec::new();
    s.h.turn_with("go", |e| match e {
        AgentEvent::PermissionRequested { request } => {
            asked.push(request.tool_call_id.clone().unwrap());
            vec![Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Always,
            }]
        }
        _ => Vec::new(),
    })
    .await;
    assert_eq!(asked, ["a1", "b1"], "a2 is covered, b1 is not");
}

#[tokio::test]
async fn each_childs_evidence_comes_from_its_own_calls() {
    let read = |file: &str| {
        let args = json!({ "filePath": file }).to_string();
        let mut script = vec![calls(&[("r", "read", &args)])];
        script.extend(meets(2, 10_000));
        script
    };
    let mut s = start(
        vec![
            delegate(&[("reader", ALPHA), ("reader", BETA)]),
            text("done"),
        ],
        vec![("alpha", read("a.rs")), ("beta", read("b.rs"))],
        json!({}),
    )
    .await;
    for file in ["a.rs", "b.rs"] {
        std::fs::write(s.h.project().join(file), "x").unwrap();
    }
    let events = s.h.turn("go").await;
    assert_eq!(met(&events), ["met"; 2]);
    for (call, file) in [("t1", "a.rs"), ("t2", "b.rs")] {
        let looked: Vec<Vec<String>> = (events.iter())
            .filter_map(|e| match e {
                AgentEvent::Subagent {
                    parent_call_id,
                    event,
                    ..
                } if parent_call_id == call => match &**event {
                    AgentEvent::TurnVerdict { verdict } => Some(verdict.looked_at.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(looked, [[file]], "{call}");
        assert_eq!(record(&events, call)["read"], json!([file]));
        assert_eq!(record(&events, call)["evidence"], "no_change");
    }
}

/// `planning`'s change list (T39-001): what two children changed while planning, one after the
/// other, is all in the refusal of `exit_plan`.
#[tokio::test]
async fn changes_of_two_children_are_both_recorded() {
    let put = |name: &str| {
        let args = json!({ "name": name }).to_string();
        vec![calls(&[("p", "put", &args)]), text("over")]
    };
    let mut s = start_with(
        vec![
            delegate(&[("writer", ALPHA), ("writer", BETA)]),
            calls(&[("x", "exit_plan", r#"{"plan": "1. go"}"#)]),
            text("done"),
            text("done"),
        ],
        vec![("alpha", put("a.txt")), ("beta", put("b.txt"))],
        json!({}),
        PermissionMode::Plan,
        |_| {},
    )
    .await;
    let events = s.h.turn("plan").await;
    let refusal = (events.iter())
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id, output, ..
            } if call_id == "x" => Some(output.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        refusal.contains("files changed while planning: a.txt, b.txt."),
        "{refusal}"
    );
}

/// The session's total is the parent's two requests and every child's, 100 tokens each; the trace
/// and the ledger hold whole lines, one record per child (`lines` parses each).
#[tokio::test]
async fn the_sessions_total_is_the_sum_of_every_child() {
    let mut s = parallel_three(|_| {}).await;
    let id = s.h.session_id.clone();
    let events = s.h.turn("go").await;
    assert_eq!(most_at_once(&events), 3);
    let total = s.h.store().load(&id).unwrap().total_usage.total_tokens;
    assert_eq!(total, 2 * 100 + 3 * 2 * 100);
}

#[tokio::test]
async fn trace_and_ledger_lines_stay_whole() {
    let mut s = parallel_three(|_| {}).await;
    s.h.turn("go").await;
    let dir = s.h.shutdown().await;
    let trace = trace_lines(dir.path());
    let of = |kind: &str| trace.iter().filter(|r| r["kind"] == kind).count();
    assert_eq!(of("subagent"), 3, "{trace:?}");
    let mut children: Vec<&str> = (trace.iter())
        .filter(|r| r["kind"] == "call" && r["tool"] == "meet")
        .map(|r| r["child"].as_str().unwrap())
        .collect();
    children.sort_unstable();
    children.dedup();
    assert_eq!(children.len(), 3, "each call names its own child");
    assert_eq!(lines(&dir.path().join("ledger.jsonl")).len(), 4);
}

async fn parallel_three(change: impl FnOnce(&mut EngineDeps)) -> Start {
    start_with(
        vec![
            delegate(&[("reader", ALPHA), ("reader", BETA), ("reader", GAMMA)]),
            text("done"),
        ],
        vec![
            ("alpha", meets(3, 10_000)),
            ("beta", meets(3, 10_000)),
            ("gamma", meets(3, 10_000)),
        ],
        json!({}),
        PermissionMode::Manual,
        change,
    )
    .await
}

/// Calls of interleaved children are rows of the parent's turn, through the one write worker.
#[tokio::test]
async fn calls_of_two_children_land_in_the_store() {
    let store = Arc::new(hae_knowledge::MemStore::new());
    let mut s = parallel_three(|deps| deps.knowledge = Some(store.clone())).await;
    let id = s.h.session_id.clone();
    let events = s.h.turn("go").await;
    for call in ["t1", "t2", "t3"] {
        let child = record(&events, call)["session"]
            .as_str()
            .unwrap()
            .to_owned();
        // The write worker stores a call a moment after its event.
        let node = loop {
            match store.node(&format!("ses:{child}")).unwrap() {
                Some(node) if store.edges_of(node.id).unwrap().len() > 1 => break node,
                _ => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        let calls: Vec<String> = (store.edges_of(node.id).unwrap().into_iter())
            .filter(|e| e.src == node.id && e.relation == Relation::Contains)
            .map(|e| store.node_by_id(e.dst).unwrap().unwrap().key)
            .collect();
        assert_eq!(calls.len(), 1, "its one call: {calls:?}");
        assert!(calls[0].starts_with(&format!("call:{id}/1/")), "{calls:?}");
    }
}
