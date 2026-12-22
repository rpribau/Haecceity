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

/// MC3: the pure half of the `catalog/add` gate (0.3.1 §4.5): each refusal, and the first that holds wins.
mod catalog_gate {
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Duration;

    use hae_host::ConnectionInfo;
    use hae_host::gate::{
        Served, catalog_add, catalog_error, catalog_fresh, catalog_local_name, catalog_read,
        catalog_remove, catalog_var_allowed, catalog_vars, names_clash,
    };
    use hae_protocol::wire::CatalogRefusal as R;
    use tokio::time::Instant;

    fn person() -> ConnectionInfo {
        super::browser()
    }

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn served(at: Instant) -> Served {
        Served {
            at,
            hash: "h1".into(),
            preview: Some((0, vars(&[("Authorization", "MCP_KEY")]))),
        }
    }

    #[test]
    fn every_add_refusal_and_their_order() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_millis(300);
        let s = served(t0);
        let v = vars(&[("Authorization", "MCP_KEY")]);
        let gate =
            |enabled,
             conn: &ConnectionInfo,
             served: Option<&Served>,
             remote,
             vars: &_,
             hash,
             now| { catalog_add(enabled, conn, served, remote, vars, hash, now) };
        assert_eq!(gate(true, &person(), Some(&s), 0, &v, "h1", later), Ok(()));
        // 1 before everything.
        assert_eq!(
            gate(false, &ConnectionInfo::default(), None, 0, &v, "h2", t0),
            Err(R::Disabled)
        );
        // 2: config_write's conditions, before the memory.
        for conn in [
            ConnectionInfo::default(),
            ConnectionInfo {
                paired: false,
                ..person()
            },
            ConnectionInfo {
                interactive: false,
                ..person()
            },
            ConnectionInfo {
                trust_screen: false,
                ..person()
            },
            ConnectionInfo {
                auto_respond: true,
                ..person()
            },
        ] {
            assert_eq!(
                gate(true, &conn, None, 0, &v, "h2", t0),
                Err(R::NotPaired),
                "{conn:?}"
            );
        }
        // 3: a get that showed this remote with these variables, before the clock.
        assert_eq!(
            gate(true, &person(), None, 0, &v, "h1", t0),
            Err(R::GetRequired)
        );
        let recipe_only = Served {
            preview: None,
            ..s.clone()
        };
        assert_eq!(
            gate(true, &person(), Some(&recipe_only), 0, &v, "h1", later),
            Err(R::GetRequired)
        );
        assert_eq!(
            gate(true, &person(), Some(&s), 1, &v, "h1", t0),
            Err(R::GetRequired),
            "another remote"
        );
        let other = vars(&[("Authorization", "MCP_OTHER")]);
        assert_eq!(
            gate(true, &person(), Some(&s), 0, &other, "h1", t0),
            Err(R::GetRequired),
            "other variables"
        );
        assert_eq!(
            gate(
                true,
                &person(),
                Some(&s),
                0,
                &v,
                "h2",
                t0 + Duration::from_millis(299)
            ),
            Err(R::TooSoon),
            "too soon comes before the hash"
        );
        // 4, first half: the hash the page sends.
        assert_eq!(
            gate(true, &person(), Some(&s), 0, &v, "h2", later),
            Err(R::StaleRecipe)
        );
        // 4, second half: the record fetched again.
        assert_eq!(catalog_fresh(&s, "h1"), Ok(()));
        assert_eq!(catalog_fresh(&s, "h3"), Err(R::StaleRecipe));
    }

    #[test]
    fn read_and_remove_need_a_paired_person() {
        assert_eq!(catalog_read(true, &person()), Ok(()));
        assert_eq!(catalog_read(false, &person()), Err(R::Disabled));
        assert_eq!(
            catalog_read(
                true,
                &ConnectionInfo {
                    interactive: true,
                    ..ConnectionInfo::default()
                }
            ),
            Err(R::NotPaired),
            "stdio"
        );
        assert_eq!(catalog_remove(true, &person()), Ok(()));
        assert_eq!(
            catalog_remove(false, &ConnectionInfo::default()),
            Err(R::Disabled)
        );
        assert_eq!(
            catalog_remove(
                true,
                &ConnectionInfo {
                    trust_screen: false,
                    ..person()
                }
            ),
            Err(R::NotPaired)
        );
    }

    #[test]
    fn names_and_variables() {
        let taken = |n: &str| n == "mine";
        assert_eq!(catalog_local_name("ok_name-2", taken), Ok(()));
        assert_eq!(catalog_local_name(&"a".repeat(32), taken), Ok(()));
        for bad in ["", "a b", "../x", "é", &"a".repeat(33)] {
            assert_eq!(catalog_local_name(bad, taken), Err(R::BadName), "{bad:?}");
        }
        assert_eq!(catalog_local_name("mine", taken), Err(R::NameTaken));
        // T54-008: by case, and by a `_` relation, in both directions; sharing letters is not a clash.
        for (a, b, clash) in [
            ("GitHub", "github", true),
            ("github_tools", "github", true),
            ("github", "github_tools", true),
            ("github-tools", "github", false),
            ("git_hub", "github", false),
        ] {
            assert_eq!(names_clash(a, b), clash, "{a} {b}");
            let clashes = |n: &str| names_clash(n, b);
            let want = if clash { Err(R::NameTaken) } else { Ok(()) };
            assert_eq!(catalog_local_name(a, clashes), want, "{a} beside {b}");
        }
        assert_eq!(
            catalog_local_name("../mine", taken),
            Err(R::BadName),
            "the name first"
        );

        let refused: BTreeSet<String> = ["NVIDIA_API_KEY", "TEAM_GIT_TOKEN"]
            .map(String::from)
            .into();
        let valid =
            |v: &str| v.bytes().all(|b| b.is_ascii_uppercase() || b == b'_') && !v.is_empty();
        assert!(catalog_var_allowed("MCP_KEY", &refused));
        for no in ["NVIDIA_API_KEY", "team_git_token", "HAE_CONFIG", "hae_x"] {
            assert!(!catalog_var_allowed(no, &refused), "{no}");
        }
        assert_eq!(
            catalog_vars(&vars(&[("A", "MCP_KEY"), ("B", "")]), &refused, valid),
            Ok(())
        );
        let (reason, why) =
            catalog_vars(&vars(&[("A", "NVIDIA_API_KEY")]), &refused, valid).unwrap_err();
        assert_eq!(reason, R::BadVariable);
        assert!(why.contains("NVIDIA_API_KEY"), "{why}");
        let (_, why) = catalog_vars(&vars(&[("A", "bad\u{1b}[31m")]), &refused, valid).unwrap_err();
        assert!(!why.contains('\u{1b}'), "escaped: {why}");
        let many: BTreeMap<String, String> = (0..17)
            .map(|i| (format!("H{i}"), "MCP_K".to_owned()))
            .collect();
        assert_eq!(
            catalog_vars(&many, &refused, valid).unwrap_err().0,
            R::BadVariable
        );

        let e = catalog_error(R::TooSoon, None);
        assert_eq!(e.code, -32021);
        assert_eq!(e.data, Some(serde_json::json!({"reason": "too_soon"})));
    }
}
