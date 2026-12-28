//! T99: the live two-person test's faults of headless runs, commands and sessions, against the
//! built binary (mock NVIDIA server, dummy key, a temporary home).
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

/// T99-003, T103-002: a turn with refused asks says what it changed; each refused call is answered
/// by itself, and the turn goes on to its answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_turn_gives_its_verdict() {
    let p = Project::new();
    let path = p.path("a.txt").display().to_string();
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": path, "content": "two\n"}))]),
        calls(&[
            ("b1", "bash", json!({"command": "python3 -m unittest -q"})),
            ("b2", "bash", json!({"command": "python3 -c 1"})),
        ]),
        answer("changed, not tested"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let run = hae(
        &p,
        &cfg,
        &[
            "--permission-mode",
            "accept-edits",
            "run",
            "--format",
            "json",
            "change it",
        ],
    )
    .await;
    assert_eq!(p.read("a.txt"), "two\n", "{run:?}");
    let events = run.events();
    let verdict = (events.iter().find_map(|e| match e {
        hae_protocol::AgentEvent::TurnVerdict { verdict } => Some(verdict),
        _ => None,
    }))
    .unwrap_or_else(|| panic!("no verdict: {run:?}"));
    assert_eq!(verdict.changed_files, 1);
    assert_eq!(run.turn_end(), Some(hae_protocol::TurnEnd::Completed));
    let results = run.tool_results();
    for (result, _) in &results[1..] {
        assert!(result.starts_with("refused: nobody"), "{results:?}");
    }
    assert_eq!((results.len(), server.requests().len()), (3, 3));
}

/// T99-005: a new chat answers `/usage` and `/export` in words, and a resumed one shows
/// the verdict and the context of its last turn.
#[tokio::test(flavor = "multi_thread")]
async fn new_and_resumed_chats_answer_the_session_commands() {
    let p = Project::new();
    let path = p.path("a.txt").display().to_string();
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": path, "content": "two\n"}))]),
        Reply::Sse(vec![text("done"), finish("stop"), usage(100, 5)]),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "/usage"]).await;
    assert!(
        run.success && run.stdout.contains("session: 0 in, 0 out"),
        "{run:?}"
    );
    let run = hae(&p, &cfg, &["run", "/export"]).await;
    assert!(
        run.stderr.contains("this chat has no message yet"),
        "{run:?}"
    );

    let run = hae(&p, &cfg, &["run", "--auto", "write it"]).await;
    assert!(run.success, "{run:?}");
    let run = hae(&p, &cfg, &["run", "-c", "/trace"]).await;
    assert!(
        run.success && !run.stdout.contains("no verdict yet"),
        "{run:?}"
    );
    assert!(run.stdout.contains("changed"), "{run:?}");
    let run = hae(&p, &cfg, &["run", "-c", "/context"]).await;
    assert!(
        run.success && !run.stdout.contains("no model step yet"),
        "{run:?}"
    );
    let run = hae(&p, &cfg, &["run", "-c", "/export x.json json"]).await;
    assert!(run.success, "{run:?}");
    let saved: serde_json::Value = serde_json::from_str(&p.read("x.json")).unwrap();
    assert!(saved.is_object(), "{saved}");
}

/// T99-009: bad or early input is answered here, with a failing exit.
#[tokio::test(flavor = "multi_thread")]
async fn bad_input_is_answered_here() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "  "]).await;
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("the prompt is empty"), "{run:?}");
    assert!(server.requests().is_empty());

    let run = hae(&p, &cfg, &[]).await;
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(
        run.stderr.contains("needs a terminal") && run.stdout.is_empty(),
        "{run:?}"
    );

    // the models of the provider in use, not of the default one
    let acme = json!({
        "model": "acme/some-chat",
        "providers": {"acme": {"base_url": server.url(), "api_key": "k"}},
    });
    let run = hae(&p, &acme, &["models"]).await;
    assert!(!run.stderr.contains("NVIDIA_API_KEY"), "{run:?}");
    assert!(run.success && run.stdout.contains("acme/"), "{run:?}");
}
