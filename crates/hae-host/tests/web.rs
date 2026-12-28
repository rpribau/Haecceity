//! WE9: a person asks a question and gets a cited answer through the path every front end shares:
//! `Host::spawn` (the TUI, `hae run`) and a slot (`hae serve`, the web UI), each engine getting the
//! process's web engine from the host. Fixture web only; scripted provider only.

mod common;

use std::sync::Arc;

use common::*;
use hae_core::responder::Responder;
use hae_core::web::WebStack;
use hae_fixture_web::FixtureWeb;
use hae_host::{Host, Notice, Slots, SlotsConfig, SpawnOptions};
use hae_net::{Net, NetConfig};
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply, keys};

const SEARCH: &str = r#"{"query": "async runtime crate", "sources": ["crates"], "max_results": 2}"#;

struct World {
    _dir: tempfile::TempDir,
    fixture: FixtureWeb,
    host: Arc<Host>,
}

async fn world(replies: Vec<Reply>) -> World {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    let loaded = hae_config::load(&hae_config::LoadOptions {
        cwd: project.clone(),
        global_dir: Some(dir.path().join("global")),
        ..Default::default()
    })
    .unwrap();
    let fixture = FixtureWeb::start().await;
    let net = Net::for_tests(
        NetConfig {
            allow: Default::default(),
            deny: Default::default(),
            cache_dir: dir.path().join("cache"),
            cache_max_bytes: 10 << 20,
            log_file: None,
            global_inflight: 16,
        },
        fixture.resolver(),
    );
    let stack = Arc::new(WebStack::given(net, Default::default()).unwrap());
    let host = Host::from_parts(
        loaded,
        Scripted::new(replies),
        project,
        Vec::new(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap()
    .with_web(stack);
    World {
        _dir: dir,
        fixture,
        host: Arc::new(host),
    }
}

fn script() -> Vec<Reply> {
    vec![
        calls(&[("s1", "web_search", SEARCH)]),
        text(&["The first result answers it [1]."]),
    ]
}

/// The framed, cited block the model got.
fn assert_cited(events: &[AgentEvent]) {
    let output = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                output, is_error, ..
            } => Some((output.clone(), *is_error)),
            _ => None,
        })
        .expect("the web_search call finished");
    assert!(!output.1, "{}", output.0);
    assert!(output.0.contains(hae_web::result::HEADER), "{}", output.0);
    assert!(output.0.contains("\n[1] "), "{}", output.0);
    assert!(output.0.contains("<web_page n=\"1\">"), "{}", output.0);
    assert!(output.0.trim_end().ends_with(hae_web::result::CITE));
    assert!(matches!(
        events.last(),
        Some(AgentEvent::TurnFinished {
            reason: hae_protocol::TurnEnd::Completed
        })
    ));
}

async fn drive(
    handle: &mut hae_core::EngineHandle,
    mut answer: impl FnMut(&AgentEvent) -> Option<Op>,
) -> Vec<AgentEvent> {
    handle
        .ops
        .send(Op::UserInput {
            text: "which async runtime crate?".into(),
            attachments: Vec::new(),
        })
        .await
        .unwrap();
    let mut events = Vec::new();
    loop {
        let e = tokio::time::timeout(std::time::Duration::from_secs(30), handle.events.recv())
            .await
            .unwrap()
            .unwrap();
        if let Some(op) = answer(&e) {
            handle.ops.send(op).await.unwrap();
        }
        let done = matches!(e, AgentEvent::TurnFinished { .. });
        events.push(e);
        if done {
            return events;
        }
    }
}

/// The TUI: manual mode, the person approves the one `web_search` ask (with its `contacts:` hosts).
#[tokio::test]
async fn tui_gets_a_cited_answer() {
    let w = world(script()).await;
    let mut handle = w.host.spawn(SpawnOptions {
        resume: None,
        mode: PermissionMode::Manual,
        yolo: false,
        headless: false,
        person: true,
        questions: true,
        snippet_ask: false,
        uploads: Default::default(),
    });
    let mut asked = Vec::new();
    let events = drive(&mut handle, |e| match e {
        AgentEvent::PermissionRequested { request } => {
            asked.push(request.clone());
            Some(Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Once,
            })
        }
        _ => None,
    })
    .await;
    assert_cited(&events);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].permission, keys::WEB_SEARCH);
    assert_eq!(asked[0].metadata["hosts"], serde_json::json!(["crates.io"]));
    // The first-use notice is not shown for an engine given by a test (no data directory marker).
    assert!(!w.fixture.requests().is_empty());
}

/// `hae run --auto`: the unattended responder approves `web_search`.
#[tokio::test]
async fn headless_run_gets_a_cited_answer() {
    let w = world(script()).await;
    let mut handle = w.host.spawn(SpawnOptions {
        resume: None,
        mode: PermissionMode::Auto,
        yolo: false,
        headless: true,
        person: false,
        questions: false,
        snippet_ask: false,
        uploads: Default::default(),
    });
    let mut responder = Responder::new(true, false, false);
    let events = drive(&mut handle, |e| responder.on_event(e)).await;
    assert_cited(&events);
}

/// `hae serve` (the web UI): a browser's slot, the same engine path and the same approval.
#[tokio::test]
async fn web_ui_slot_gets_a_cited_answer() {
    let w = world(script()).await;
    let slots = Slots::new(w.host.clone(), SlotsConfig::default());
    let client = connect(&slots, browser());
    let (opened, mut rx) = open(&slots, &client, new_session()).await;
    slots
        .op(
            &client.id,
            &opened.slot,
            Op::UserInput {
                text: "which async runtime crate?".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let asked = until(&mut rx, |e| {
        matches!(e, AgentEvent::PermissionRequested { .. })
    })
    .await;
    let Some(Notice::Event {
        event: AgentEvent::PermissionRequested { request },
        ..
    }) = asked.last()
    else {
        unreachable!()
    };
    assert_eq!(request.permission, keys::WEB_SEARCH);
    slots
        .op(
            &client.id,
            &opened.slot,
            Op::PermissionReply {
                request_id: request.id.clone(),
                reply: PermissionReply::Once,
            },
        )
        .await
        .unwrap();
    let events: Vec<AgentEvent> = until_finished(&mut rx)
        .await
        .into_iter()
        .filter_map(|n| match n {
            Notice::Event { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    assert_cited(&events);
}
