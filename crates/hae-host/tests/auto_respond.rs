//! UI5: a slot opened by an `auto_respond` connection has its asks answered by the host with
//! `hae run`'s policy, which never approves; a person's slot is never answered by it.

mod common;

use common::*;
use hae_host::{ConnectionInfo, Notice};
use hae_protocol::wire::SessionOpenParams;
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply, TurnEnd};

fn auto_client() -> ConnectionInfo {
    ConnectionInfo {
        auto_respond: true,
        ..ConnectionInfo::default()
    }
}

fn events(notices: &[Notice]) -> Vec<&AgentEvent> {
    notices
        .iter()
        .filter_map(|n| match n {
            Notice::Event { event, .. } => Some(event),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_host_rejects_an_auto_slots_ask_and_nothing_runs() {
    let env = env(vec![
        calls(&[(
            "b",
            "bash",
            r#"{"command":"touch pwned","description":"x"}"#,
        )]),
        text(&["not done: refused"]),
    ]);
    let client = connect(&env.slots, auto_client());
    let params = SessionOpenParams {
        mode: Some(PermissionMode::Manual),
        ..new_session()
    };
    let (open, mut rx) = open(&env.slots, &client, params).await;
    assert!(open.snapshot.auto);
    env.slots
        .op(
            &client.id,
            &open.slot,
            Op::UserInput {
                text: "go".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let notices = until_finished(&mut rx).await;
    let events = events(&notices);
    let asked = events
        .iter()
        .position(|e| matches!(e, AgentEvent::PermissionRequested { .. }))
        .expect("an ask");
    let resolved = events
        .iter()
        .position(|e| {
            matches!(
                e,
                AgentEvent::PermissionResolved {
                    reply: PermissionReply::Reject { feedback: Some(_) },
                    ..
                }
            )
        })
        .expect("the host's rejection");
    assert!(asked < resolved);
    assert!(matches!(
        events.last(),
        Some(AgentEvent::TurnFinished {
            reason: TurnEnd::Completed
        })
    ));
    assert!(!env.project().join("pwned").exists());
}

#[tokio::test]
async fn an_auto_slot_in_plan_mode_keeps_planning() {
    let env = env(vec![
        calls(&[("w", "webfetch", r#"{"url":"https://example.com"}"#)]),
        text(&["the plan"]),
    ]);
    let client = connect(&env.slots, auto_client());
    let params = SessionOpenParams {
        mode: Some(PermissionMode::Plan),
        ..new_session()
    };
    let (open, mut rx) = open(&env.slots, &client, params).await;
    env.slots
        .op(
            &client.id,
            &open.slot,
            Op::UserInput {
                text: "go".into(),
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap();
    let notices = until_finished(&mut rx).await;
    let feedback = events(&notices).into_iter().find_map(|e| match e {
        AgentEvent::PermissionResolved {
            reply: PermissionReply::Reject { feedback: Some(f) },
            ..
        } => Some(f.clone()),
        _ => None,
    });
    assert_eq!(feedback.as_deref(), Some(hae_core::responder::PLAN_REFUSED));
}
