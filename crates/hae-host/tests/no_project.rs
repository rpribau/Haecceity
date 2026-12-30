//! A chat with no folder (docs/design/SIDEBAR.md R7), at the host: what a page may ask of it. The
//! home is the temporary one of `scripts/test-home.sh`.
#![cfg(unix)]

mod common;

use std::sync::Arc;

use common::*;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::{SessionOpenParams, codes};
use hae_protocol::{AgentEvent, Op, PermissionMode, keys};
use serde_json::json;

fn slots(dir: &tempfile::TempDir, replies: Vec<Reply>, config: SlotsConfig) -> Slots {
    assert!(std::env::var_os("HAE_TEST_REAL_HOME").is_some());
    let home = std::env::home_dir().unwrap();
    let data = hae_config::data_dir().unwrap();
    let folder = hae_config::places::make_no_project(&data).unwrap();
    let loaded = hae_config::load(&hae_config::LoadOptions {
        cwd: folder,
        global_dir: Some(dir.path().join("global")),
        ..Default::default()
    })
    .unwrap();
    let host = Host::from_parts(
        loaded,
        Scripted::new(replies),
        home,
        Vec::new(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap();
    Slots::new(Arc::new(host), config)
}

#[tokio::test]
async fn a_page_opens_a_chat_with_no_folder_in_manual_or_plan_only() {
    let dir = tempfile::tempdir().unwrap();
    // `--permission-mode auto`: every tab is told Manual from the first look on.
    let config = SlotsConfig {
        start_mode: Some(PermissionMode::Auto),
        ..SlotsConfig::default()
    };
    let slots = slots(&dir, Vec::new(), config);
    let page = connect(&slots, browser());
    let with = |mode| SessionOpenParams {
        mode: Some(mode),
        ..new_session()
    };
    for mode in [PermissionMode::AcceptEdits, PermissionMode::Auto] {
        let e = slots.open(&page.id, with(mode)).await.unwrap_err();
        assert_eq!(e.code, codes::OP_NOT_ALLOWED, "{mode:?}");
        assert!(e.message.contains("only Manual and Plan"), "{}", e.message);
    }
    let (plan, _rx) = open(&slots, &page, with(PermissionMode::Plan)).await;
    let shown = |slot: &str| slots.snapshot(&page.id, slot).unwrap().mode;
    assert_eq!(shown(&plan.slot), PermissionMode::Plan);
    let (manual, mut rx) = open(&slots, &page, new_session()).await;
    assert_eq!(shown(&manual.slot), PermissionMode::Manual);
    // And the chat says why.
    let says = |event: &AgentEvent| {
        matches!(event, AgentEvent::Error { message }
            if message.starts_with("This chat has no folder, so it is in Manual"))
    };
    let mut said = (manual.snapshot.turn.iter()).any(|e| says(&e.event));
    while !said {
        said = matches!(next(&mut rx).await, hae_host::Notice::Event { event, .. } if says(&event));
    }
    slots.shutdown().await;
}

/// A plan approved into a mode that needs a project is refused before its question is answered.
#[tokio::test]
async fn a_refused_mode_leaves_the_plans_question_open() {
    let dir = tempfile::tempdir().unwrap();
    let plan = json!({"plan": "1. do it"}).to_string();
    let replies = vec![calls(&[("p", "exit_plan", &plan)]), text(&["done"])];
    let slots = slots(&dir, replies, SlotsConfig::default());
    let page = connect(&slots, browser());
    let params = SessionOpenParams {
        mode: Some(PermissionMode::Plan),
        ..new_session()
    };
    let (chat, mut rx) = open(&slots, &page, params).await;
    let go = Op::UserInput {
        text: "plan it".into(),
        attachments: Vec::new(),
    };
    slots.op(&page.id, &chat.slot, go).await.unwrap();
    let id = loop {
        if let hae_host::Notice::Event {
            event: AgentEvent::PermissionRequested { request },
            ..
        } = next(&mut rx).await
        {
            assert_eq!(request.permission, keys::EXIT_PLAN);
            break request.id;
        }
    };
    let approve = |mode| Op::SetMode {
        mode,
        approve: Some(id.clone()),
    };
    let e = slots
        .op(&page.id, &chat.slot, approve(PermissionMode::Auto))
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::OP_NOT_ALLOWED);
    let pending = || slots.snapshot(&page.id, &chat.slot).unwrap().pending.len();
    assert_eq!(pending(), 1);
    let approved = slots.op(&page.id, &chat.slot, approve(PermissionMode::Manual));
    approved.await.unwrap();
    until_finished(&mut rx).await;
    assert_eq!(pending(), 0);
    slots.shutdown().await;
}
