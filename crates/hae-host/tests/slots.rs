//! UI3 slots through real engines: fan-out without waiting, replay and resync, prompts echoed,
//! asks answered once, the error codes of WIRE §7 and the idle close.

mod common;

use std::time::{Duration, Instant};

use common::*;
use hae_host::{ConnectionInfo, Control, Notice, SlotsConfig};
use hae_protocol::wire::{
    AttachResult, CloseReason, SessionListParams, SessionOpenParams, SessionQueueEditParams,
    SessionRenameParams, TeamExportParams, codes,
};
use hae_protocol::{AgentEvent, Message, Op, PermissionMode, PermissionReply, QueueChange};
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

fn steer(text: &str) -> Op {
    Op::Steer {
        text: text.into(),
        attachments: vec![hae_protocol::AttachRef::Url {
            url: "https://me:pw@example.org/x?token=SECRET".into(),
        }],
    }
}

/// 0.3.2 AT4 (§9.4, `[A16]`): the echo says the intent to every tab; `Steered` says it steered, takes
/// it off the waiting ones and leaves the queued prompt.
#[tokio::test]
async fn every_tab_hears_a_steer() {
    let stalled = Reply {
        events: vec![hae_provider::ProviderEvent::TextDelta("thinking".into())],
        stall: true,
        gate: None,
    };
    let env = env(vec![stalled, text(&["the parser"]), text(&["queued"])]);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, mut a_rx) = open(&env.slots, &a, new_session()).await;
    let (_, mut b_rx) = env.slots.attach(&b.id, &open.slot, None).unwrap();
    let op = |op: Op| env.slots.op(&a.id, &open.slot, op);
    op(input("everything")).await.unwrap();
    until(&mut a_rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    op(input("queued")).await.unwrap();
    op(steer("only the parser")).await.unwrap();
    for rx in [&mut a_rx, &mut b_rx] {
        let mut notices = until_finished(rx).await;
        let at = (notices.iter())
            .position(|n| matches!(n, Notice::Prompt { steer: true, .. }))
            .expect("the echo");
        let echo = notices.remove(at).notification(&open.slot).params;
        assert_eq!(echo["text"], "only the parser");
        assert_eq!(echo["steer"], true);
        assert!(echo.get("queued").is_none(), "{echo}");
        assert_eq!(echo["attachments"][0]["name"], "example.org");
        assert!(!echo.to_string().contains("SECRET"), "{echo}");
        let steered = |n: &Notice| {
            matches!(n, Notice::Event { event: AgentEvent::Steered { text, .. }, .. }
                if text == "only the parser")
        };
        assert_eq!(notices.iter().filter(|n| steered(n)).count(), 1);
    }
    // The next idle point: the turn's two messages are gone from the list with it.
    until_finished(&mut b_rx).await;
    let snapshot = env.slots.snapshot(&b.id, &open.slot).unwrap();
    assert!(snapshot.prompts.is_empty(), "{:?}", snapshot.prompts);
}

/// R10 (§9.6): nothing is echoed and nothing is cut for a connection that is no person's.
#[tokio::test]
async fn a_steer_from_an_auto_slot_or_an_auto_responder_is_refused() {
    let env = env(vec![text(&["done"])]);
    let auto = ConnectionInfo {
        auto_respond: true,
        ..browser()
    };
    let stdio = ConnectionInfo {
        paired: false,
        ..browser()
    };
    // Each in a slot it opened itself: an auto slot, and an editor's.
    for info in [auto.clone(), stdio] {
        let c = connect(&env.slots, info);
        let (open, mut rx) = open(&env.slots, &c, new_session()).await;
        let refused = env.slots.op(&c.id, &open.slot, steer("x")).await;
        assert_eq!(refused.unwrap_err().code, codes::OP_NOT_ALLOWED);
        while let Ok(notice) = rx.try_recv() {
            assert!(!matches!(notice, Notice::Prompt { .. }), "{notice:?}");
        }
        env.slots.close(&c.id, &open.slot).await.unwrap();
    }
    // An auto-responder and a watcher in a person's slot.
    let a = connect(&env.slots, browser());
    let (open, _rx) = open(&env.slots, &a, new_session()).await;
    let watcher = ConnectionInfo {
        interactive: false,
        ..browser()
    };
    for info in [auto, watcher] {
        let c = connect(&env.slots, info);
        let _rx = env.slots.attach(&c.id, &open.slot, None).unwrap();
        let refused = env.slots.op(&c.id, &open.slot, steer("x")).await;
        assert_eq!(refused.unwrap_err().code, codes::OP_NOT_ALLOWED);
    }
    assert!(env.slots.op(&a.id, &open.slot, steer("x")).await.is_ok());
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

/// 0.3.2 B0 (V0.3.2-PART-B §4.1): a waiting prompt is changed by `session/queue_edit`, whose gate asks
/// for a person; the raw op would go around it.
#[tokio::test]
async fn a_raw_op_does_not_change_a_waiting_prompt() {
    let env = env(vec![text(&["ok"])]);
    let a = connect(&env.slots, browser());
    let (open, _rx) = open(&env.slots, &a, new_session()).await;
    let op = Op::ChangeQueued { nth: 1, text: None };
    let e = env.slots.op(&a.id, &open.slot, op).await.unwrap_err();
    assert_eq!(e.code, hae_protocol::wire::codes::OP_NOT_ALLOWED);
    assert!(e.message.contains("session/queue_edit"), "{}", e.message);
}

fn command(name: &str) -> Op {
    Op::Command {
        name: name.into(),
        args: String::new(),
    }
}

/// 0.3.2 RW2 (docs/design/REWIND.md §7): one tab goes back, and every tab has the shorter chat, also
/// one that opens after it.
#[tokio::test]
async fn every_tab_sees_the_chat_shorten() {
    let env = env(vec![text(&["one"]), text(&["two"])]);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, mut a_rx) = open(&env.slots, &a, new_session()).await;
    let (_, mut b_rx) = env.slots.attach(&b.id, &open.slot, None).unwrap();
    for prompt in ["first", "second"] {
        let op = env.slots.op(&a.id, &open.slot, input(prompt));
        op.await.unwrap();
        until_finished(&mut a_rx).await;
        until_finished(&mut b_rx).await;
    }
    let op = env.slots.op(&a.id, &open.slot, command("undo"));
    op.await.unwrap();
    let done = |e: &AgentEvent| matches!(e, AgentEvent::CommandReply { name, is_error: false, .. } if name == "undo");
    for rx in [&mut a_rx, &mut b_rx] {
        let notices = until(rx, done).await;
        let loaded = notices.iter().find_map(|n| match n {
            Notice::Event {
                event:
                    AgentEvent::SessionLoaded {
                        session_id,
                        messages,
                        went_back: Some(went),
                        ..
                    },
                ..
            } => Some((session_id.clone(), messages.len(), went.turn)),
            _ => None,
        });
        assert_eq!(loaded, Some((open.snapshot.session_id.clone(), 2, 2)));
    }
    let c = connect(&env.slots, browser());
    let (late, _rx) = env.slots.attach(&c.id, &open.slot, None).unwrap();
    let snapshot = snapshot_of(late);
    assert_eq!(snapshot.session_id, open.snapshot.session_id);
    assert_eq!(snapshot.history.len(), 2, "{:?}", snapshot.history);
}

/// 0.3.2 RW2 (R1): going back is a person's at the slot too, before the engine is asked.
#[tokio::test]
async fn an_unpaired_or_auto_connection_cannot_go_back() {
    let env = env(vec![]);
    let auto = ConnectionInfo {
        auto_respond: true,
        ..browser()
    };
    let unpaired = ConnectionInfo {
        paired: false,
        ..browser()
    };
    for info in [auto, unpaired] {
        let c = connect(&env.slots, info);
        let (open, _rx) = open(&env.slots, &c, new_session()).await;
        for name in ["undo", "redo", "retry", "rewind"] {
            let refused = env.slots.op(&c.id, &open.slot, command(name)).await;
            assert_eq!(refused.unwrap_err().code, codes::OP_NOT_ALLOWED, "/{name}");
        }
        env.slots.close(&c.id, &open.slot).await.unwrap();
    }
}

// ── PG1 (docs/design/V0.3.2-PART-B.md §4.1): withdraw and edit a queued prompt ──

/// A turn that runs until it is stopped or steered.
fn held() -> Reply {
    Reply {
        events: vec![hae_provider::ProviderEvent::TextDelta("thinking".into())],
        stall: true,
        gate: None,
    }
}

fn change(slot: &str, seq: u64, text: Option<&str>) -> SessionQueueEditParams {
    SessionQueueEditParams {
        slot: slot.into(),
        seq,
        text: text.map(str::to_owned),
    }
}

/// The next answer about a waiting prompt: the prompt's own `seq` and what became of it.
async fn changed(rx: &mut tokio::sync::mpsc::Receiver<Notice>) -> (u64, QueueChange) {
    loop {
        match next(rx).await {
            Notice::QueueChanged { prompt, change, .. } => return (prompt, change),
            // The engine's own number reaches no tab.
            Notice::Event {
                event: event @ AgentEvent::QueueChanged { .. },
                ..
            } => panic!("{event:?}"),
            _ => {}
        }
    }
}

fn rows(env: &Env, conn: &str, slot: &str) -> Vec<(u64, String)> {
    let snapshot = env.slots.snapshot(conn, slot).unwrap();
    (snapshot.prompts.into_iter())
        .map(|p| (p.seq, p.text))
        .collect()
}

/// What the engine ran: the person's messages of the chat, once nothing runs or waits.
async fn ran(env: &Env, conn: &str, slot: &str) -> Vec<String> {
    let done = async {
        loop {
            let s = env.slots.snapshot(conn, slot).unwrap();
            if !s.busy && s.prompts.is_empty() {
                return s.history;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let history = tokio::time::timeout(Duration::from_secs(20), done).await;
    (history.expect("the queue ran within 20 s").into_iter())
        .filter_map(|m| match m {
            Message::User { content, .. } => Some(content),
            _ => None,
        })
        .collect()
}

/// Every `Op::UserInput` the host sends passes the one place that counts, in the order the engine gets
/// them: two tabs that send at once, a steer and a command between them. Each change hits its own row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hosts_count_is_the_engines_number() {
    const EACH: usize = 12;
    let mut replies = vec![held(), held()];
    replies.extend((0..2 * EACH).map(|_| text(&["ok"])));
    let env = env(replies);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    let slot = open.slot.as_str();
    let _b_rx = env.slots.attach(&b.id, slot, None).unwrap();
    env.slots.op(&a.id, slot, input("first")).await.unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    let send = async |conn: &str, tab: &str| {
        for i in 0..EACH {
            let op = input(&format!("{tab}{i}"));
            env.slots.op(conn, slot, op).await.unwrap();
            if i == EACH / 2 && tab == "a" {
                env.slots.op(conn, slot, steer("steered")).await.unwrap();
                env.slots.op(conn, slot, command("status")).await.unwrap();
            }
        }
    };
    tokio::join!(send(&a.id, "a"), send(&b.id, "b"));
    until(&mut rx, |e| matches!(e, AgentEvent::Steered { .. })).await;
    // The step that took the steer has the second endless answer: an `Interrupt` before that would leave it to a queued prompt.
    until(&mut rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    // The one that runs and the steer it took are no waiting rows.
    let waiting: Vec<(u64, String)> = (rows(&env, &b.id, slot).into_iter())
        .filter(|(_, text)| text != "first" && text != "steered")
        .collect();
    assert_eq!(waiting.len(), 2 * EACH);
    let mut expected = Vec::new();
    for (i, (seq, text)) in waiting.iter().enumerate() {
        let new = (i % 2 == 0).then(|| format!("{text} changed"));
        let p = change(slot, *seq, new.as_deref());
        env.slots.queue_edit(&b.id, p).await.unwrap();
        let (prompt, became) = changed(&mut rx).await;
        assert_eq!(prompt, *seq);
        match new {
            Some(new) => {
                assert_eq!(became, QueueChange::Edited);
                expected.push(new);
            }
            None => assert_eq!(became, QueueChange::Withdrawn),
        }
    }
    env.slots.op(&a.id, slot, Op::Interrupt).await.unwrap();
    let ran = ran(&env, &a.id, slot).await;
    let queued: Vec<&String> = ran.iter().filter(|t| t.ends_with("changed")).collect();
    assert_eq!(queued, expected.iter().collect::<Vec<_>>());
    assert!(
        !waiting.iter().any(|(_, text)| ran.contains(text)),
        "{ran:?}"
    );
}

#[tokio::test]
async fn the_count_starts_again_with_a_new_engine() {
    let env = env(vec![text(&["1"]), text(&["2"]), held(), text(&["3"])]);
    let a = connect(&env.slots, browser());
    let (first, mut rx) = open(&env.slots, &a, new_session()).await;
    for prompt in ["one", "two"] {
        let op = env.slots.op(&a.id, &first.slot, input(prompt));
        op.await.unwrap();
        until_finished(&mut rx).await;
    }
    env.slots.close(&a.id, &first.slot).await.unwrap();
    let again = SessionOpenParams {
        resume: Some(first.snapshot.session_id.clone()),
        latest: None,
        mode: None,
    };
    let (open, mut rx) = open(&env.slots, &a, again).await;
    assert!(!open.attached);
    let op = |op: Op| env.slots.op(&a.id, &open.slot, op);
    op(input("three")).await.unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    op(input("four")).await.unwrap();
    let (seq, _) = rows(&env, &a.id, &open.slot).pop().unwrap();
    let p = change(&open.slot, seq, Some("four, changed"));
    env.slots.queue_edit(&a.id, p).await.unwrap();
    assert_eq!(changed(&mut rx).await, (seq, QueueChange::Edited));
    op(Op::Interrupt).await.unwrap();
    let ran = ran(&env, &a.id, &open.slot).await;
    assert_eq!(ran, ["one", "two", "three", "four, changed"]);
}

/// Two rows of one text: the one named goes, in every tab, and a changed one changes in every tab.
#[tokio::test]
async fn every_tab_sees_the_row_go_or_change() {
    let env = env(vec![held(), text(&["ok"])]);
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, mut a_rx) = open(&env.slots, &a, new_session()).await;
    let (_, mut b_rx) = env.slots.attach(&b.id, &open.slot, None).unwrap();
    let op = |op: Op| env.slots.op(&a.id, &open.slot, op);
    op(input("run")).await.unwrap();
    until(&mut a_rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    op(input("same")).await.unwrap();
    op(input("same")).await.unwrap();
    let waiting = rows(&env, &a.id, &open.slot);
    let (first, second) = (waiting[1].0, waiting[2].0);
    for p in [
        change(&open.slot, second, Some("<b>other</b>")),
        change(&open.slot, first, None),
    ] {
        env.slots.queue_edit(&b.id, p).await.unwrap();
    }
    for rx in [&mut a_rx, &mut b_rx] {
        let mut told = Vec::new();
        while told.len() < 2 {
            let notice = next(rx).await;
            if matches!(notice, Notice::QueueChanged { .. }) {
                told.push((notice.seq(), notice.notification(&open.slot)));
            }
        }
        assert!(
            told.iter()
                .all(|(_, n)| n.method == "session/queue_changed")
        );
        assert_eq!(
            told[0].1.params,
            json!({"slot": open.slot, "seq": told[0].0, "prompt": second,
                "change": "edited", "text": "<b>other</b>"})
        );
        assert_eq!(
            told[1].1.params,
            json!({"slot": open.slot, "seq": told[1].0, "prompt": first, "change": "withdrawn"})
        );
        assert!(second < told[0].0 && told[0].0 < told[1].0);
    }
    op(Op::Interrupt).await.unwrap();
    assert_eq!(ran(&env, &a.id, &open.slot).await, ["run", "<b>other</b>"]);
}

#[tokio::test]
async fn the_snapshot_of_a_late_tab_has_the_edited_text() {
    let env = env(vec![held()]);
    let a = connect(&env.slots, browser());
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    let op = |op: Op| env.slots.op(&a.id, &open.slot, op);
    op(input("run")).await.unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    op(input("goes")).await.unwrap();
    op(input("stays")).await.unwrap();
    let waiting = rows(&env, &a.id, &open.slot);
    for (row, text) in [(1, None), (2, Some("stays, changed"))] {
        let p = change(&open.slot, waiting[row].0, text);
        env.slots.queue_edit(&a.id, p).await.unwrap();
        changed(&mut rx).await;
    }
    let late = connect(&env.slots, browser());
    let (answer, _rx) = env.slots.attach(&late.id, &open.slot, None).unwrap();
    let snapshot = snapshot_of(answer);
    let prompts: Vec<(u64, &str)> = (snapshot.prompts.iter())
        .map(|p| (p.seq, p.text.as_str()))
        .collect();
    assert_eq!(
        prompts,
        [(waiting[0].0, "run"), (waiting[2].0, "stays, changed")]
    );
    assert!(snapshot.seq > waiting[2].0, "the changes are numbered too");
}

/// Who may, what is refused at once, and that nothing changes then.
#[tokio::test]
async fn an_unpaired_or_auto_connection_cannot_change_the_queue() {
    let env = env(vec![held()]);
    let a = connect(&env.slots, browser());
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    let op = |op: Op| env.slots.op(&a.id, &open.slot, op);
    op(input("run")).await.unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    op(input("waits")).await.unwrap();
    let before = rows(&env, &a.id, &open.slot);
    let (running, waiting) = (before[0].0, before[1].0);
    let auto = ConnectionInfo {
        auto_respond: true,
        ..browser()
    };
    let stdio = ConnectionInfo {
        paired: false,
        ..browser()
    };
    let watcher = ConnectionInfo {
        interactive: false,
        ..browser()
    };
    for info in [auto.clone(), stdio.clone(), watcher] {
        let c = connect(&env.slots, info);
        let _rx = env.slots.attach(&c.id, &open.slot, None).unwrap();
        for text in [None, Some("x")] {
            let refused = env
                .slots
                .queue_edit(&c.id, change(&open.slot, waiting, text));
            assert_eq!(refused.await.unwrap_err().code, codes::OP_NOT_ALLOWED);
        }
    }
    // Each in a slot it opened itself, where nothing it sends is a person's.
    for info in [auto, stdio] {
        let c = connect(&env.slots, info);
        let (own, _rx) = common::open(&env.slots, &c, new_session()).await;
        let refused = env.slots.queue_edit(&c.id, change(&own.slot, 1, None));
        assert_eq!(refused.await.unwrap_err().code, codes::OP_NOT_ALLOWED);
        env.slots.close(&c.id, &own.slot).await.unwrap();
    }
    let stranger = connect(&env.slots, browser());
    for (conn, seq, text, code) in [
        // A person's tab, not attached to the chat.
        (&stranger, waiting, None, codes::UNKNOWN_SLOT_OR_SESSION),
        (&a, waiting, Some(" \n"), codes::INVALID_PARAMS),
        (&a, running, None, codes::ALREADY_ANSWERED),
        (&a, 9_999, Some("x"), codes::ALREADY_ANSWERED),
    ] {
        let refused = env
            .slots
            .queue_edit(&conn.id, change(&open.slot, seq, text));
        assert_eq!(refused.await.unwrap_err().code, code, "{seq} {text:?}");
    }
    assert_eq!(rows(&env, &a.id, &open.slot), before);
}

fn title(id: &str, title: &str) -> SessionRenameParams {
    SessionRenameParams {
        id: id.into(),
        title: title.into(),
    }
}

/// The chat's title in `session/list`.
fn listed(env: &Env, id: &str) -> Option<String> {
    let rows = env.slots.list(&SessionListParams::default()).unwrap();
    let row = rows.sessions.into_iter().find(|s| s.id == id);
    row.expect("the chat is in the list").title
}

fn file(env: &Env, id: &str) -> std::path::PathBuf {
    env.slots.host().store().dir.join(format!("{id}.json"))
}

fn saved(env: &Env, id: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(file(env, id)).unwrap()).unwrap()
}

/// A chat with one turn that no engine has: its id.
async fn closed(env: &Env, c: &Client) -> String {
    let (open, mut rx) = open(&env.slots, c, new_session()).await;
    let op = env.slots.op(&c.id, &open.slot, input("hi"));
    op.await.unwrap();
    until_finished(&mut rx).await;
    env.slots.close(&c.id, &open.slot).await.unwrap();
    open.snapshot.session_id
}

/// Waits until the chat's file says `want`.
async fn file_says(env: &Env, id: &str, want: &str) {
    let done = async {
        while saved(env, id)["title"] != want {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let within = tokio::time::timeout(Duration::from_secs(10), done).await;
    within.unwrap_or_else(|_| panic!("the file never said {want}"));
}

/// The engine saves it, after the turn that runs; every tab hears of it at once, and no tab that comes
/// later sees the old one, whichever way it was given.
#[tokio::test]
async fn renaming_a_live_chat_goes_through_its_engine() {
    let env = env(vec![text(&["ok"]), held()]);
    let a = connect(&env.slots, browser());
    let mut b = connect(&env.slots, browser());
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    let id = open.snapshot.session_id.clone();
    let op = |op: Op| env.slots.op(&a.id, &open.slot, op);
    op(input("hi")).await.unwrap();
    until_finished(&mut rx).await;
    op(input("go on")).await.unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::TextDelta { .. })).await;
    while b.control.try_recv().is_ok() {}
    // Not attached to it: any chat of the project.
    let renamed = env.slots.rename(&b.id, title(&id, " While it\nruns "));
    renamed.await.unwrap();
    assert_eq!(b.control.try_recv().unwrap(), Control::SessionsChanged);
    let snapshot = || env.slots.snapshot(&a.id, &open.slot).unwrap();
    assert_eq!(snapshot().title.as_deref(), Some("While it runs"));
    assert_eq!(listed(&env, &id).as_deref(), Some("While it runs"));
    assert_eq!(saved(&env, &id)["title"], "hi", "the engine saves it");
    op(Op::Interrupt).await.unwrap();
    until_finished(&mut rx).await;
    assert_eq!(snapshot().title.as_deref(), Some("While it runs"));
    file_says(&env, &id, "While it runs").await;
    // The header's own op and the command are later, so they stand.
    let given = Op::SetTitle {
        title: "From the header".into(),
    };
    op(given).await.unwrap();
    assert_eq!(listed(&env, &id).as_deref(), Some("From the header"));
    let command = Op::Command {
        name: "rename".into(),
        args: "By command".into(),
    };
    op(command).await.unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::CommandReply { .. })).await;
    assert_eq!(snapshot().title.as_deref(), Some("By command"));
    assert_eq!(listed(&env, &id).as_deref(), Some("By command"));
    file_says(&env, &id, "By command").await;
}

#[tokio::test]
async fn renaming_a_closed_chat_rewrites_only_its_title() {
    let env = env(vec![text(&["ok"])]);
    let mut a = connect(&env.slots, browser());
    let id = closed(&env, &a).await;
    // A key a later build wrote stays too.
    let mut before = saved(&env, &id);
    before["later"] = json!({"kept": [1, 2.5]});
    std::fs::write(file(&env, &id), before.to_string()).unwrap();
    while a.control.try_recv().is_ok() {}
    let renamed = env.slots.rename(&a.id, title(&id, "Export: three tries"));
    renamed.await.unwrap();
    assert_eq!(a.control.try_recv().unwrap(), Control::SessionsChanged);
    before["title"] = "Export: three tries".into();
    assert_eq!(saved(&env, &id), before);
    assert_eq!(listed(&env, &id).as_deref(), Some("Export: three tries"));
    let folder = std::fs::read_dir(&env.slots.host().store().dir).unwrap();
    let names: Vec<_> = folder.map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [format!("{id}.json").as_str()], "nothing is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(file(&env, &id)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }
    // An empty one takes the title away, as the wire says.
    let cleared = env.slots.rename(&a.id, title(&id, " "));
    cleared.await.unwrap();
    assert_eq!(listed(&env, &id), None);
    // What a rename that was cut off left goes with the chat.
    let store = env.slots.host().store();
    std::fs::write(store.dir.join(format!(".{id}.json.71.tmp")), "words").unwrap();
    assert!(store.delete(&id).unwrap());
    assert_eq!(std::fs::read_dir(&store.dir).unwrap().count(), 0);
}

#[tokio::test]
async fn an_unpaired_or_auto_connection_cannot_rename() {
    let env = env(vec![text(&["ok"])]);
    let a = connect(&env.slots, browser());
    let id = closed(&env, &a).await;
    let before = std::fs::read(file(&env, &id)).unwrap();
    let auto = ConnectionInfo {
        auto_respond: true,
        ..browser()
    };
    let stdio = ConnectionInfo {
        paired: false,
        ..browser()
    };
    let watcher = ConnectionInfo {
        interactive: false,
        ..browser()
    };
    let refused = async |conn: &str, id: &str| {
        let e = env.slots.rename(conn, title(id, "x")).await.unwrap_err();
        assert_eq!(e.code, codes::OP_NOT_ALLOWED);
    };
    for info in [auto.clone(), stdio, watcher] {
        let c = connect(&env.slots, info);
        refused(&c.id, &id).await;
        // It does not learn which chats there are.
        refused(&c.id, "ses_none").await;
    }
    assert_eq!(std::fs::read(file(&env, &id)).unwrap(), before);
    // A chat live in an auto slot is its owner's alone, and its owner is no person.
    let owner = connect(&env.slots, auto);
    let (own, _rx) = open(&env.slots, &owner, new_session()).await;
    for conn in [&owner.id, &a.id] {
        refused(conn, &own.snapshot.session_id).await;
    }
}

// ── TX1 (docs/design/V0.3.2-PART-B.md §2): the team's board as a file ──

#[tokio::test]
async fn an_unpaired_or_auto_connection_cannot_export() {
    let env = env(Vec::new());
    let auto = ConnectionInfo {
        auto_respond: true,
        ..browser()
    };
    let stdio = ConnectionInfo {
        paired: false,
        ..browser()
    };
    let watcher = ConnectionInfo {
        interactive: false,
        ..browser()
    };
    let all = TeamExportParams::default;
    for info in [auto, stdio, watcher] {
        let c = connect(&env.slots, info);
        let e = env.slots.team_export(&c.id, all()).await.unwrap_err();
        assert_eq!(e.code, codes::OP_NOT_ALLOWED);
    }
    // A page a person drives passes the gate; there is no team here.
    let page = connect(&env.slots, browser());
    let e = env.slots.team_export(&page.id, all()).await.unwrap_err();
    assert!(e.message.contains("no team yet"), "{e:?}");
}

/// The page gets the file's name and text; the store is read and nothing else is written or made.
#[tokio::test]
async fn a_page_gets_the_board_and_the_host_writes_no_file() {
    use hae_knowledge::{Batch, NewEdge, NewNode, NodeKind, Relation, Store};
    let remote = "https://git.example.com/acme/team-knowledge.git";
    let env = env_global(
        Vec::new(),
        None,
        SlotsConfig::default(),
        &json!({"learn": {"ledger": false}, "team": {"repository": remote}}).to_string(),
    );
    let page = connect(&env.slots, browser());
    let data = env.dir.path().join("data");
    let e = env.slots.team_export(&page.id, TeamExportParams::default());
    assert!(e.await.unwrap_err().message.contains("nothing of the team"));
    assert!(!data.join("team").exists());
    let team = hae_team::TeamPaths::new(&data, remote);
    let store = hae_knowledge::SqliteStore::open(&team.store_dir(), &team.dir, 1).unwrap();
    let node = |key: &str, kind, extra| NewNode {
        key: key.into(),
        kind,
        label: "Retry <b>twice</b>".into(),
        text: String::new(),
        origin: hae_knowledge::Origin::Det,
        source: "team".into(),
        confidence: 1.0,
        evidence: hae_knowledge::Evidence::default(),
        valid_from: 1,
        extra,
        trust: hae_knowledge::Trust::Structural,
        author: None,
        packet: None,
    };
    let edge = |src: &str, dst: &str, relation| NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: hae_knowledge::Origin::Det,
        source: "team".into(),
        confidence: 1.0,
        evidence: hae_knowledge::Evidence::default(),
        valid_from: 1,
        trust: hae_knowledge::Trust::Structural,
        author: None,
        packet: None,
        extra: json!({}),
    };
    let mut batch = Batch::default();
    let none = || json!({});
    batch.nodes.push(node(&team.key(), NodeKind::Team, none()));
    for name in ["tamarind", "other"] {
        let id = format!("git.example.com/acme/{name}");
        let (repo, card) = (format!("repo:{id}"), format!("card:{id}#7"));
        batch.nodes.push(node(&repo, NodeKind::Repository, none()));
        batch
            .nodes
            .push(node(&card, NodeKind::Card, json!({"number": 7})));
        batch
            .edges
            .push(edge(&repo, &team.key(), Relation::MemberOf));
        batch.edges.push(edge(&card, &repo, Relation::InRepository));
    }
    store.apply(batch, 1).unwrap();
    drop(store);
    let all = env.slots.team_export(&page.id, TeamExportParams::default());
    let all = all.await.unwrap();
    assert!(all.name.starts_with("hae-board-team-knowledge-") && all.name.ends_with(".html"));
    assert!(all.html.contains("acme/tamarind#7") && all.html.contains("acme/other#7"));
    assert!(all.html.contains("Retry &lt;b&gt;twice&lt;/b&gt;"));
    for named in ["repo:git.example.com/acme/tamarind", "tamarind"] {
        let one = TeamExportParams {
            repository: Some(named.into()),
        };
        let one = env.slots.team_export(&page.id, one).await.unwrap().html;
        assert!(one.contains("The board of acme/tamarind") && !one.contains("other"));
    }
    let gone = TeamExportParams {
        repository: Some("nowhere".into()),
    };
    assert!(env.slots.team_export(&page.id, gone).await.is_err());
    let html = |dir: &std::path::Path| {
        (std::fs::read_dir(dir).unwrap())
            .any(|f| f.unwrap().path().extension().is_some_and(|e| e == "html"))
    };
    assert!(!html(&data) && !html(&env.dir.path().join("project")));
}

#[tokio::test]
async fn an_id_that_is_no_session_of_this_project_is_refused() {
    let env = env(vec![text(&["ok"])]);
    let a = connect(&env.slots, browser());
    let id = closed(&env, &a).await;
    let store = env.slots.host().store().clone();
    let other = hae_core::Session {
        id: "ses_other".into(),
        project: Some(env.dir.path().join("elsewhere")),
        ..store.load(&id).unwrap()
    };
    store.save(&other).unwrap();
    // A file that says it is another chat, and a link to one that is a chat.
    std::fs::copy(file(&env, &id), file(&env, "ses_copy")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(file(&env, &id), file(&env, "ses_link")).unwrap();
    let whole = |id: &str| std::fs::read(file(&env, id)).unwrap();
    let before = [&id, "ses_other", "ses_copy"].map(whole);
    for bad in [
        "ses_none",
        "ses_other",
        "ses_copy",
        "ses_link",
        "../ses_other",
        &format!("../sessions/{id}"),
        "/etc/passwd",
        "",
    ] {
        let e = env.slots.rename(&a.id, title(bad, "x")).await.unwrap_err();
        assert_eq!(e.code, codes::UNKNOWN_SLOT_OR_SESSION, "{bad}: {e:?}");
    }
    assert_eq!([&id, "ses_other", "ses_copy"].map(whole), before);
}

#[tokio::test]
async fn a_title_is_one_clean_line() {
    let env = env(vec![text(&["ok"])]);
    let a = connect(&env.slots, browser());
    let id = closed(&env, &a).await;
    for (given, kept) in [
        ("  two\n lines\tand \u{2028} more ", "two lines and more"),
        ("bell\u{7} and \u{1b}[31mred", "bell and [31mred"),
        (&"é".repeat(150), &"é".repeat(100)),
    ] {
        env.slots.rename(&a.id, title(&id, given)).await.unwrap();
        assert_eq!(saved(&env, &id)["title"], kept);
    }
}

/// `[B8]`: nobody locks a session file. Another program saves a turn between the host's read and its
/// write.
#[tokio::test]
async fn a_chat_saved_meanwhile_by_another_program_loses_no_turn() {
    let env = env(vec![text(&["ok"])]);
    let a = connect(&env.slots, browser());
    let id = closed(&env, &a).await;
    let store = env.slots.host().store().clone();
    let project = env.slots.host().project_root().to_owned();
    let turns = || store.load(&id).unwrap().messages.len();
    let one_more = || {
        let mut theirs = store.load(&id).unwrap();
        theirs.messages.push(theirs.messages[0].clone());
        store.save(&theirs).unwrap();
    };
    let had = turns();
    let mut reads = 0;
    let once = store.retitle_with(&project, &id, "Mine", || {
        reads += 1;
        if reads == 1 {
            one_more();
        }
    });
    once.unwrap();
    assert_eq!((reads, turns()), (2, had + 1));
    assert_eq!(listed(&env, &id).as_deref(), Some("Mine"));
    // It never stops: three tries, their turns, and the words.
    let mut reads = 0;
    let busy = store.retitle_with(&project, &id, "Again", || {
        reads += 1;
        one_more();
    });
    assert_eq!(
        busy.unwrap_err().to_string(),
        "the chat is being written by another program: rename it there"
    );
    assert_eq!((reads, turns()), (3, had + 4));
    assert_eq!(listed(&env, &id).as_deref(), Some("Mine"));
    // The same size within one tick of the clock is another file still.
    let same = store.retitle_with(&project, &id, "Kept", || {
        let theirs = store.load(&id).unwrap();
        store.save(&theirs).unwrap();
    });
    assert!(cfg!(not(unix)) || same.is_err());
}
