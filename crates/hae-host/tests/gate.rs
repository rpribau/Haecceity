//! UI3 trust gate through real engines (WIRE §4.2, trust design §8, audit A5): every -32020
//! reason, the log entry, and the fan-out of a passed decision to every live slot a person
//! drives. A project hook is the pending trust item.

mod common;

use std::time::Duration;

use common::*;
use hae_host::{ConnectionInfo, SlotsConfig, TrustLogEntry};
use hae_protocol::wire::codes;
use hae_protocol::{AgentEvent, Op, TrustDecision, TrustKind, TrustStatus};

const HOOK: &str = r#"{"hooks": {"fmt": {"event": "turn_end", "command": "echo fmt"}}}"#;

fn decide(kind: TrustKind, id: &str, hash: &str) -> Op {
    Op::TrustDecide {
        kind,
        id: id.into(),
        hash: hash.into(),
        decision: TrustDecision::Session,
    }
}

fn reason(e: &hae_protocol::wire::RpcError) -> String {
    assert_eq!(e.code, codes::TRUST_DECISION_REFUSED, "{e:?}");
    e.data.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Waits until the slot's state shows a pending trust item and returns its kind, id and hash.
async fn pending_item(env: &Env, conn: &str, slot: &str) -> (TrustKind, String, String) {
    for _ in 0..200 {
        let snapshot = env.slots.snapshot(conn, slot).unwrap();
        if let Some(e) = snapshot
            .trust
            .iter()
            .find(|e| e.status == TrustStatus::Pending)
        {
            return (e.item.kind(), e.item.id.clone(), e.hash.clone());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no pending trust item");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_refusal_then_a_decision_fans_out_to_both_slots() {
    let env = env_with(vec![], Some(HOOK), SlotsConfig::default());
    let person = connect(&env.slots, browser());
    let other = connect(&env.slots, browser());
    let unpaired = connect(
        &env.slots,
        ConnectionInfo {
            paired: false,
            ..browser()
        },
    );
    let no_screen = connect(
        &env.slots,
        ConnectionInfo {
            trust_screen: false,
            ..browser()
        },
    );
    let (first, mut rx1) = open(&env.slots, &person, new_session()).await;
    let (second, mut rx2) = open(&env.slots, &other, new_session()).await;
    let (kind, id, hash) = pending_item(&env, &person.id, &first.slot).await;
    pending_item(&env, &other.id, &second.slot).await;
    let mut keep = Vec::new();
    for c in [&unpaired, &no_screen] {
        keep.push(env.slots.attach(&c.id, &first.slot, None).unwrap());
        env.slots.trust_list(&c.id, &first.slot).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(
        reason(
            &env.slots
                .op(&unpaired.id, &first.slot, decide(kind, &id, &hash))
                .await
                .unwrap_err()
        ),
        "not_paired"
    );
    assert_eq!(
        reason(
            &env.slots
                .op(&no_screen.id, &first.slot, decide(kind, &id, &hash))
                .await
                .unwrap_err()
        ),
        "no_trust_capability"
    );
    assert_eq!(
        reason(
            &env.slots
                .op(&person.id, &first.slot, decide(kind, &id, &hash))
                .await
                .unwrap_err()
        ),
        "trust_list_required"
    );
    env.slots.trust_list(&person.id, &first.slot).unwrap();
    assert_eq!(
        reason(
            &env.slots
                .op(&person.id, &first.slot, decide(kind, &id, &hash))
                .await
                .unwrap_err()
        ),
        "too_soon"
    );
    tokio::time::sleep(Duration::from_millis(320)).await;
    let wrong = env
        .slots
        .op(&person.id, &first.slot, decide(kind, &id, "0000"))
        .await
        .unwrap_err();
    assert_eq!(reason(&wrong), "stale_hash");
    // A listing for one slot does not cover another.
    let _keep = env.slots.attach(&person.id, &second.slot, None).unwrap();
    let e = env
        .slots
        .op(&person.id, &second.slot, decide(kind, &id, &hash))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "trust_list_required");
    assert!(
        env.slots.trust_log().is_empty(),
        "no refusal is logged as a decision"
    );

    // T44-004, owner's decision 2026-12-19 (UI-DECISIONS D3): only Remember and Forget, which
    // change the project's store, fan out; this row decided with Session before. Session staying
    // in its slot is `tests/t44.rs` `run_in_this_session_stays_in_this_session`.
    env.slots
        .op(
            &person.id,
            &first.slot,
            Op::TrustDecide {
                kind,
                id: id.clone(),
                hash: hash.clone(),
                decision: TrustDecision::Remember,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        env.slots.trust_log(),
        [TrustLogEntry {
            connection_id: person.id.clone(),
            kind,
            id: id.clone(),
            decision: TrustDecision::Remember,
        }]
    );
    for rx in [&mut rx1, &mut rx2] {
        until(
            rx,
            |e| matches!(e, AgentEvent::TrustResolved { id: got, .. } if *got == id),
        )
        .await;
    }
}

/// A newer `TrustState` after the listing makes the decision stale, even with the same hash:
/// tab A lists, tab B decides (the state changes), A's decision on its old view is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_trust_state_makes_the_listing_stale() {
    let env = env_with(vec![], Some(HOOK), SlotsConfig::default());
    let a = connect(&env.slots, browser());
    let b = connect(&env.slots, browser());
    let (open, mut rx) = open(&env.slots, &a, new_session()).await;
    let _keep = env.slots.attach(&b.id, &open.slot, None).unwrap();
    let (kind, id, hash) = pending_item(&env, &a.id, &open.slot).await;
    env.slots.trust_list(&a.id, &open.slot).unwrap();
    env.slots.trust_list(&b.id, &open.slot).unwrap();
    tokio::time::sleep(Duration::from_millis(320)).await;
    env.slots
        .op(&b.id, &open.slot, decide(kind, &id, &hash))
        .await
        .unwrap();
    until(&mut rx, |e| matches!(e, AgentEvent::TrustResolved { .. })).await;
    until(&mut rx, |e| matches!(e, AgentEvent::TrustState { .. })).await;
    let e = env
        .slots
        .op(&a.id, &open.slot, decide(kind, &id, &hash))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "stale_hash");
}

/// An auto-responding connection never decides trust and its slot never receives a fanned-out
/// decision (its engine has no trust screen and refuses one anyway).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_slots_approve_nothing() {
    let env = env_with(vec![], Some(HOOK), SlotsConfig::default());
    let auto = connect(
        &env.slots,
        ConnectionInfo {
            auto_respond: true,
            ..ConnectionInfo::default()
        },
    );
    let (open, _rx) = open(&env.slots, &auto, new_session()).await;
    env.slots.trust_list(&auto.id, &open.slot).unwrap();
    tokio::time::sleep(Duration::from_millis(320)).await;
    let e = env
        .slots
        .op(
            &auto.id,
            &open.slot,
            decide(TrustKind::Hook, "fmt", "anything"),
        )
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "not_paired");
}
