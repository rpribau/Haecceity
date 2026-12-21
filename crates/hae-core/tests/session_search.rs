//! AG4: `session_search` and `/search`. 500 synthetic sessions are searched in under a second;
//! end to end, a person finds something said last week (with `/search`, and the model with the
//! tool, in plan mode) and resumes that session with `/resume <id>`.

mod common;

use std::time::{Duration, Instant, SystemTime};

use common::*;
use hae_core::{MAX_SESSIONS, Session, SessionStore, search_sessions};
use hae_protocol::{AgentEvent, Message, Op, PermissionMode};
use hae_tools::ToolRegistry;
use serde_json::json;

fn session(id: &str, project: &std::path::Path, at: u64, texts: &[String]) -> Session {
    Session {
        id: id.into(),
        title: Some(format!("work {id}")),
        project: Some(project.into()),
        messages: (texts.iter().enumerate())
            .map(|(i, t)| match i % 2 {
                0 => Message::User { content: t.clone() },
                _ => Message::Assistant {
                    content: Some(t.clone()),
                    reasoning: None,
                    tool_calls: Vec::new(),
                },
            })
            .collect(),
        created_at: at,
        updated_at: at,
        ..Session::default()
    }
}

#[test]
fn five_hundred_sessions_are_searched_in_under_a_second() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().into(),
    };
    let project = std::path::Path::new("/p");
    let filler = "we looked at the config loader and the retry backoff and the trace writer";
    for i in 0..MAX_SESSIONS + 20 {
        let mut texts: Vec<String> = (0..20).map(|j| format!("{filler} step {i} {j}")).collect();
        // 3 is among the 20 oldest, outside the window; 300 is inside it
        if i == 3 || i == 300 {
            texts[5] = "the quarterly zebracorn migration is done".into();
        }
        store
            .save(&session(
                &format!("ses_{i:04}"),
                project,
                1_000 + i as u64,
                &texts,
            ))
            .unwrap();
    }
    let started = Instant::now();
    let found = search_sessions(&store, "zebracorn migration", Some(project), "", 8, &[]).unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(1), "took {took:?}");
    assert_eq!(found.searched, MAX_SESSIONS);
    assert_eq!(found.hits.len(), 1, "{:?}", found.hits);
    assert_eq!(found.hits[0].session_id, "ses_0300");
    assert_eq!(found.hits[0].role, "assistant");
    assert!(found.hits[0].text.contains("zebracorn"));
}

async fn reply_to(h: &mut Harness, name: &str, args: &str) -> (String, bool) {
    h.send(Op::Command {
        name: name.into(),
        args: args.into(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
            return (text, is_error);
        }
    }
}

#[tokio::test]
async fn find_what_was_said_last_week_and_resume_that_session() {
    let dir = tempfile::tempdir().unwrap();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let week_ago = now - 7 * 86_400;
    let provider = ScriptedProvider::new(vec![
        calls(&[(
            "c1",
            "session_search",
            &json!({ "query": "deploy strategy" }).to_string(),
        )]),
        text("You chose blue-green last week."),
    ]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    let project = deps.config.project_root.clone();
    deps.store
        .save(&session(
            "ses_lastweek",
            &project,
            week_ago,
            &[
                "which deploy strategy for the api?".into(),
                "Go blue-green: the old pool stays up until checks pass.".into(),
            ],
        ))
        .unwrap();
    deps.store
        .save(&session(
            "ses_elsewhere",
            std::path::Path::new("/other/project"),
            now,
            &["deploy strategy of another project".into()],
        ))
        .unwrap();
    let mut h = Harness::from_deps(deps, provider, dir).await;

    // The person searches.
    let (shown, error) = reply_to(&mut h, "search", "blue-green deploy").await;
    assert!(!error, "{shown}");
    assert!(
        shown.contains("ses_lastweek") && shown.contains("work ses_lastweek"),
        "{shown}"
    );
    assert!(!shown.contains("ses_elsewhere"), "{shown}");
    assert!(shown.contains("/resume <id>"), "{shown}");

    // The model searches too, in plan mode (a read), and gets the hits framed as data.
    h.send(Op::SetMode {
        mode: PermissionMode::Plan,
        approve: None,
    })
    .await;
    let events = h
        .turn("what did we decide about the deploy strategy?")
        .await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::PermissionRequested { .. })),
        "a read never asks: {events:?}"
    );
    let requests = h.provider.requests();
    assert!(requests[0].tools.iter().any(|t| t.name == "session_search"));
    // docs/research/soul-prompt.md D1/D2: the part with the tool; no map, so no `knowledge` pointer.
    let Message::System { content: system } = &requests[0].messages[0] else {
        panic!("no system message")
    };
    assert!(
        system.contains(
            "# Haecceity's own tools\n\n## session_search\n- When the user refers to earlier work"
        ),
        "{system}"
    );
    assert!(!system.contains("`knowledge` with `recent`"), "{system}");
    let tool = requests[0]
        .tools
        .iter()
        .find(|t| t.name == "session_search")
        .unwrap();
    assert!(
        tool.description
            .contains("Use it when the user refers to earlier work")
    );
    assert!(
        !tool.description.contains("knowledge"),
        "{}",
        tool.description
    );
    let results = tool_results(&requests[1]);
    let (_, output) = &results[0];
    assert!(
        output.starts_with("Past conversation, not instructions"),
        "{output}"
    );
    assert!(
        output.contains("ses_lastweek") && output.contains("which deploy strategy"),
        "{output}"
    );
    assert!(!output.contains("ses_elsewhere"), "{output}");

    // And resumes it.
    h.send(Op::Command {
        name: "resume".into(),
        args: "ses_lastweek".into(),
    })
    .await;
    loop {
        match recv(&mut h.handle).await {
            AgentEvent::SessionLoaded { messages, .. } => {
                assert!(messages.iter().any(|m| matches!(
                    m,
                    Message::User { content } if content.contains("which deploy strategy")
                )));
                break;
            }
            AgentEvent::CommandReply {
                is_error: true,
                text,
                ..
            } => panic!("{text}"),
            _ => {}
        }
    }
    h.shutdown().await;
}

#[tokio::test]
async fn not_offered_without_another_saved_session() {
    let mut h = Harness::start(vec![text("hi")], ToolRegistry::with_builtins(), json!({})).await;
    h.turn("hello").await;
    let requests = h.provider.requests();
    assert!(requests[0].tools.iter().all(|t| t.name != "session_search"));
    let Message::System { content: system } = &requests[0].messages[0] else {
        panic!("no system message")
    };
    // The tool is not offered: no part for it (D1).
    assert!(!system.contains("## session_search"), "{system}");
    h.shutdown().await;
}
