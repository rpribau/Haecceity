//! UI3 slots through real engines: fan-out without waiting, replay and resync, prompts echoed,
//! asks answered once, the error codes of WIRE §7 and the idle close.

mod common;

use std::time::{Duration, Instant};

use common::*;
use hae_host::{ConnectionInfo, Control, Notice, SlotsConfig};
use hae_protocol::wire::{AttachResult, CloseReason, SessionOpenParams, codes};
use hae_protocol::{AgentEvent, Op, PermissionMode, PermissionReply};
use serde_json::json;

fn input(text: &str) -> Op {
    Op::UserInput {
        text: text.into(),
        attachments: Vec::new(),
    }
}

fn is_event(notice: &Notice, pred: impl Fn(&AgentEvent) -> bool) -> bool {
    matches!(notice, Notice::Event { event, .. } if pred(event))
}

/// The row's timed test: a subscriber that never reads does not delay the turn: the slot
/// reaches `TurnFinished` while the subscriber's queue is full, and it is dropped with one
/// `session/resync`; it re-attaches with its last `seq`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_subscriber_never_delays_turn_finished() {
    let parts: Vec<String> = (0..400).map(|i| format!("w{i} ")).collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let config = SlotsConfig {
        queue: 8,
        ..SlotsConfig::default()
    };
    let env = env_with(vec![text(&parts)], None, config);
    let mut stalled = connect(&env.slots, browser());
    // The opener never reads its receiver either.
    let (open, _never_read) = open(&env.slots, &stalled, new_session()).await;
    let start = Instant::now();
    env.slots
        .op(&stalled.id, &open.slot, input("go"))
        .await
        .unwrap();
    let finished = loop {
        let snapshot = env.slots.snapshot(&stalled.id, &open.slot).unwrap();
        if !snapshot.busy && snapshot.history.len() >= 2 {
            break snapshot;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the turn did not finish within 5 s"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert!(
        finished.seq > 400,
        "every delta was numbered: {}",
        finished.seq
    );
    let resync = loop {
        match stalled.control.recv().await.unwrap() {
            Control::Resync(r) => break r,
            Control::SessionsChanged => {}
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(resync.slot, open.slot);
    // It re-attaches with its last seq; the ring holds everything here, so a replay.
    let (answer, mut replay) = env.slots.attach(&stalled.id, &open.slot, Some(5)).unwrap();
    assert_eq!(
        answer,
        AttachResult::Replay {
            from_seq: 6,
            to_seq: finished.seq
        }
    );
    assert_eq!(next(&mut replay).await.seq(), 6);
}

#[tokio::test]
async fn attach_replays_from_the_ring_or_answers_with_a_snapshot() {
    let env = env(vec![text(&["hello ", "there"])]);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    env.slots.op(&a.id, &open.slot, input("hi")).await.unwrap();
    let notices = until_finished(&mut rx).await;
    let last = notices.last().unwrap().seq();
    let (answer, mut replay) = env
        .slots
        .attach(&b.id, &open.slot, Some(open.snapshot.seq))
        .unwrap();
    assert_eq!(
        answer,
        AttachResult::Replay {
            from_seq: open.snapshot.seq + 1,
            to_seq: last
        }
    );
    let mut got = Vec::new();
    for _ in 0..notices.len() {
        got.push(next(&mut replay).await);
    }
    assert_eq!(
        got, notices,
        "the replay is the same notices in the same order"
    );
    // Up to date: an empty replay.
    let (answer, _) = env.slots.attach(&b.id, &open.slot, Some(last)).unwrap();
    assert_eq!(
        answer,
        AttachResult::Replay {
            from_seq: last + 1,
            to_seq: last
        }
    );
    // From another server run: a snapshot.
    let (answer, _) = env
        .slots
        .attach(&b.id, &open.slot, Some(last + 100))
        .unwrap();
    let snapshot = snapshot_of(answer);
    assert_eq!(snapshot.seq, last);
    assert!(!snapshot.busy);
    assert_eq!(snapshot.history.len(), 2, "{:?}", snapshot.history);
}

/// 0.3.2 AT1: what `attach/put` and `blob/get` stand on. Only a connection attached to the slot gets
/// its session and its uploads.
#[tokio::test]
async fn a_slots_uploads_and_session_are_its_subscribers_alone() {
    let env = env(vec![]);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, _rx) = open(&env.slots, &a, new_session()).await;
    let mine = env.slots.subscribed(&a.id, &open.slot).unwrap();
    assert_eq!(mine.session_id, open.snapshot.session_id);
    assert!(!mine.auto && mine.conn.paired);
    assert!(env.slots.subscribed(&b.id, &open.slot).is_err());
    assert!(env.slots.subscribed(&a.id, "s99").is_err());
    env.slots.attach(&b.id, &open.slot, None).unwrap();
    assert!(env.slots.subscribed(&b.id, &open.slot).is_ok());
}

/// The coordinator's addition: a prompt is published to every subscriber, numbered before the
/// turn it starts, and a snapshot taken mid-turn carries it.
#[tokio::test]
async fn a_prompt_reaches_every_subscriber_and_the_snapshot() {
    let env = env(vec![Reply {
        events: vec![hae_provider::ProviderEvent::TextDelta("thinking".into())],
        stall: true,
        gate: None,
    }]);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, _rx) = open(&env.slots, &a, new_session()).await;
    let (_, mut b_rx) = env.slots.attach(&b.id, &open.slot, None).unwrap();
    env.slots
        .op(&a.id, &open.slot, input("<b>bold</b> plan"))
        .await
        .unwrap();
    let first = next(&mut b_rx).await;
    assert!(
        matches!(&first, Notice::Prompt { text, queued: false, .. } if text == "<b>bold</b> plan"),
        "{first:?}"
    );
    let notification = first.notification(&open.slot);
    assert_eq!(notification.method, "session/prompt");
    assert_eq!(notification.params["text"], "<b>bold</b> plan");
    until(&mut b_rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    env.slots
        .op(&a.id, &open.slot, input("next one"))
        .await
        .unwrap();
    let queued = next(&mut b_rx).await;
    assert!(
        matches!(&queued, Notice::Prompt { queued: true, .. }),
        "{queued:?}"
    );
    let snapshot = env.slots.snapshot(&b.id, &open.slot).unwrap();
    assert!(snapshot.busy);
    let prompts: Vec<&str> = snapshot.prompts.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(prompts, ["<b>bold</b> plan", "next one"]);
    let started = snapshot
        .turn
        .iter()
        .find(|e| matches!(e.event, AgentEvent::TurnStarted))
        .unwrap();
    assert!(
        snapshot.prompts[0].seq < started.seq,
        "numbered before its turn"
    );
}

/// A permission ask is answered once: the second answer, from another tab, gets -32014 with
/// the reply that won; a non-interactive or auto-responding connection may not answer.
#[tokio::test]
async fn an_ask_is_answered_once_and_only_by_an_entitled_subscriber() {
    let bash = json!({"command": "echo hi", "description": "x"}).to_string();
    let env = env(vec![calls(&[("c1", "bash", &bash)]), text(&["done"])]);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let watcher = connect(
        &env.slots,
        ConnectionInfo {
            interactive: false,
            ..ConnectionInfo::default()
        },
    );
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    let _b_rx = env.slots.attach(&b.id, &open.slot, None).unwrap();
    let _w_rx = env.slots.attach(&watcher.id, &open.slot, None).unwrap();
    env.slots
        .op(&a.id, &open.slot, input("run it"))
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
    assert_eq!(
        env.slots.snapshot(&a.id, &open.slot).unwrap().pending.len(),
        1
    );
    let reply = |reply| Op::PermissionReply {
        request_id: request.id.clone(),
        reply,
    };
    let e = env
        .slots
        .op(&watcher.id, &open.slot, reply(PermissionReply::Once))
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::OP_NOT_ALLOWED);
    assert_eq!(e.data.unwrap()["reason"], "not_entitled");
    env.slots
        .op(&a.id, &open.slot, reply(PermissionReply::Once))
        .await
        .unwrap();
    let e = env
        .slots
        .op(
            &b.id,
            &open.slot,
            reply(PermissionReply::Reject { feedback: None }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::ALREADY_ANSWERED);
    assert_eq!(e.data.unwrap()["resolved_by"], json!({"type": "once"}));
    let rest = until_finished(&mut rx).await;
    assert!(rest.iter().any(|n| is_event(n, |e| matches!(
        e,
        AgentEvent::ToolCallFinished {
            is_error: false,
            ..
        }
    ))));
    // After the turn the ask is gone for good.
    let e = env
        .slots
        .op(&b.id, &open.slot, reply(PermissionReply::Once))
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::ALREADY_ANSWERED);
}

#[tokio::test]
async fn refusals_carry_their_codes() {
    let env = env(vec![Reply {
        events: vec![],
        stall: true,
        gate: None,
    }]);
    let a = connect(&env.slots, browser());
    let stranger = connect(&env.slots, browser());
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    let op = |op| env.slots.op(&a.id, &open.slot, op);
    assert_eq!(
        op(Op::Shutdown).await.unwrap_err().code,
        codes::OP_NOT_ALLOWED
    );
    assert_eq!(
        env.slots
            .op(&a.id, "s99", Op::Compact)
            .await
            .unwrap_err()
            .code,
        codes::UNKNOWN_SLOT_OR_SESSION
    );
    assert_eq!(
        env.slots
            .op(&stranger.id, &open.slot, Op::Compact)
            .await
            .unwrap_err()
            .code,
        codes::UNKNOWN_SLOT_OR_SESSION,
        "ops need a subscription"
    );
    let e = env
        .slots
        .open(
            &a.id,
            SessionOpenParams {
                mode: Some(PermissionMode::Yolo),
                ..new_session()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::YOLO_NOT_ALLOWED);
    let e = env
        .slots
        .open(
            &a.id,
            SessionOpenParams {
                resume: Some("ses_nope".into()),
                ..new_session()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::UNKNOWN_SLOT_OR_SESSION);
    // A running turn: close is refused.
    op(input("go")).await.unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::StepStarted { .. })).await;
    assert_eq!(
        env.slots.close(&a.id, &open.slot).await.unwrap_err().code,
        codes::BUSY
    );
    op(Op::Interrupt).await.unwrap();
    until_finished(&mut rx).await;
    env.slots.close(&a.id, &open.slot).await.unwrap();
}

/// `LoadSession` of a session live in another slot: -32006 naming that slot.
#[tokio::test]
async fn load_session_of_a_live_session_is_refused() {
    let env = env(vec![]);
    let a = connect(&env.slots, browser());
    let (first, _rx1) = open(&env.slots, &a, new_session()).await;
    let (second, _rx2) = open(&env.slots, &a, new_session()).await;
    let e = env
        .slots
        .op(
            &a.id,
            &second.slot,
            Op::LoadSession {
                id: first.snapshot.session_id.clone(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::SESSION_LIVE_ELSEWHERE);
    assert_eq!(e.data.unwrap()["slot"], first.slot);
    // Opening it again attaches to the live slot instead of starting a second engine.
    let (again, _rx3) = env
        .slots
        .open(
            &a.id,
            SessionOpenParams {
                resume: Some(first.snapshot.session_id.clone()),
                ..new_session()
            },
        )
        .await
        .unwrap();
    assert!(again.attached);
    assert_eq!(again.slot, first.slot);
}

/// The limit closes the oldest idle slot first; with none idle, -32007.
#[tokio::test]
async fn the_slot_limit_closes_an_idle_slot_or_refuses() {
    let config = SlotsConfig {
        max_live: 1,
        ..SlotsConfig::default()
    };
    let env = env_with(vec![], None, config);
    let mut a = connect(&env.slots, browser());
    let (first, _rx) = open(&env.slots, &a, new_session()).await;
    let e = env.slots.open(&a.id, new_session()).await.unwrap_err();
    assert_eq!(e.code, codes::SLOT_LIMIT);
    assert_eq!(e.data.unwrap()["limit"], 1);
    env.slots.detach(&a.id, &first.slot).unwrap();
    let (second, _rx2) = open(&env.slots, &a, new_session()).await;
    assert_ne!(second.slot, first.slot);
    let closed = loop {
        if let Control::Closed(c) = a.control.recv().await.unwrap() {
            break c;
        }
    };
    assert_eq!(
        (closed.slot, closed.reason),
        (first.slot, CloseReason::Idle)
    );
}

/// A slot opened by an auto-responding connection is invisible to the others (audit A6).
#[tokio::test]
async fn an_auto_slot_is_its_owners_alone() {
    let env = env(vec![]);
    let auto = connect(
        &env.slots,
        ConnectionInfo {
            auto_respond: true,
            ..ConnectionInfo::default()
        },
    );
    let person = connect(&env.slots, browser());
    let (open, _rx) = open(&env.slots, &auto, new_session()).await;
    assert!(open.snapshot.auto);
    let e = env
        .slots
        .open(
            &person.id,
            SessionOpenParams {
                resume: Some(open.snapshot.session_id.clone()),
                ..new_session()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, codes::SESSION_LIVE_ELSEWHERE);
    assert_eq!(e.data.unwrap(), json!({"slot": open.slot, "auto": true}));
    assert_eq!(
        env.slots
            .attach(&person.id, &open.slot, None)
            .unwrap_err()
            .code,
        codes::UNKNOWN_SLOT_OR_SESSION
    );
    assert!(env.slots.slot_ids(&person.id).is_empty());
    let listed = env
        .slots
        .list(&hae_protocol::wire::SessionListParams {
            cursor: None,
            limit: None,
            query: None,
        })
        .unwrap();
    assert!(listed.sessions.iter().all(|s| s.live_slot.is_none()));
}

/// Idle close on a paused clock: not before 10 minutes, then `session/closed { idle }`.
#[tokio::test]
async fn an_unwatched_slot_closes_after_ten_idle_minutes() {
    let env = env(vec![]);
    let mut a = connect(&env.slots, browser());
    let (open, _rx) = open(&env.slots, &a, new_session()).await;
    env.slots.detach(&a.id, &open.slot).unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(599)).await;
    env.slots.close_idle().await;
    assert_eq!(env.slots.slot_ids(&a.id), std::slice::from_ref(&open.slot));
    tokio::time::advance(Duration::from_secs(2)).await;
    env.slots.close_idle().await;
    assert!(env.slots.slot_ids(&a.id).is_empty());
    let closed = loop {
        if let Control::Closed(c) = a.control.recv().await.unwrap() {
            break c;
        }
    };
    assert_eq!(closed.reason, CloseReason::Idle);
    assert_eq!(closed.session_id, open.snapshot.session_id);
}
