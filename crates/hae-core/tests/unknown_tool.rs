//! T19-002: a call to a tool that does not exist. The error names the tools that exist; a name that
//! means "I am done" is told the turn ends on a reply without a tool call; and the doom-loop guard
//! counts such calls like any other failing call.

mod common;

use common::*;
use hae_protocol::{AgentEvent, Op, PermissionReply, TurnEnd};
use serde_json::json;

const DONE_SENTENCE: &str = "There is no tool `";
const DONE_TAIL: &str = "`. The turn ends when you reply without a tool call.";

#[tokio::test]
async fn finish_gets_the_no_such_tool_text_and_the_real_tool_names() {
    let script = vec![
        calls(&[("f1", "finish", "{}")]),
        text("done"),
        text("stopping"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    let requests = h.provider.requests();
    let (id, content) = tool_results(&requests[1]).pop().unwrap();
    assert_eq!(id, "f1");
    assert!(
        // The web tools are offered as a front end offers them (`common::deps`, WE9).
        content
            .contains("unknown tool `finish`. Available tools: ask, echo, web_search, webfetch."),
        "{content}"
    );
    assert!(
        content.ends_with(&format!("{DONE_SENTENCE}finish{DONE_TAIL}")),
        "{content}"
    );
}

#[tokio::test]
async fn done_words_in_any_variant_get_the_turn_ends_text_and_other_names_do_not() {
    for name in ["task_complete", "submit", "end_turn", "Done", "close"] {
        let script = vec![calls(&[("f1", name, "{}")]), text("done"), text("stopping")];
        let mut h = Harness::start(script, fake_tools(), json!({})).await;
        h.turn("go").await;
        let (_, content) = tool_results(&h.provider.requests()[1]).pop().unwrap();
        assert!(content.contains(DONE_SENTENCE), "{name}: {content}");
    }
    for name in ["append", "send", "endpoint"] {
        let script = vec![calls(&[("f1", name, "{}")]), text("done"), text("stopping")];
        let mut h = Harness::start(script, fake_tools(), json!({})).await;
        h.turn("go").await;
        let (_, content) = tool_results(&h.provider.requests()[1]).pop().unwrap();
        assert!(!content.contains(DONE_SENTENCE), "{name}: {content}");
        assert!(
            content.contains("Available tools: ask, echo"),
            "{name}: {content}"
        );
    }
}

#[tokio::test]
async fn a_repeated_unknown_call_asks_the_doom_loop_guard_like_any_failing_call() {
    let script = vec![
        calls(&[("f1", "finish", "{}")]),
        calls(&[("f2", "finish", "{}")]),
        calls(&[("f3", "finish", "{}")]),
        text("stopped"),
        text("stopping"),
    ];
    let mut h = Harness::start(script, fake_tools(), json!({})).await;
    let events = h
        .turn_with("go", |e| match e {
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
    assert_eq!(asks[0].patterns, ["finish"]);
    assert_eq!(asks[0].tool_call_id.as_deref(), Some("f3"));
    assert_eq!(asks[0].metadata["failures"], 2);
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
}
