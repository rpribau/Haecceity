//! T100: what a published record leaves in a reader's store (docs/bugs/T100-*.md).

mod common;

use common::*;
use hae_knowledge::{How, NodeKind, Relation, Store};
use hae_team::*;

/// The keys `session` reaches over `relation`.
fn reached(m: &Machine, session: &str, relation: Relation) -> Vec<String> {
    let ses = m.store.node(session).unwrap().unwrap();
    let mut out: Vec<String> = kanban::neighbours(&m.store, &ses, relation, true)
        .unwrap()
        .into_iter()
        .map(|(_, n)| n.key)
        .collect();
    out.sort();
    out
}

/// T100-001, T100-002, T100-007: a record's session has its commits, its symbols and the commit
/// it ended at; a store an older build filled gets them at the next sync, once, with nothing new
/// in the team's repository.
#[test]
fn a_session_has_the_commits_and_symbols_of_its_record() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let mut p = alice.packet("work", NOW + 3_600);
    p.repository.head = Some("3f9c00000000000000000000000000000000abcd".into());
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 3_700);
    let session = format!("ses:{}", p.session.reference);
    let commit = "commit:3f9c00000000000000000000000000000000abcd";
    let all = |m: &Machine| {
        assert_eq!(reached(m, &session, Relation::Produced), [commit]);
        assert_eq!(
            reached(m, &session, Relation::Touches),
            [
                "file:github.com/acme/billing:crates/billing/src/timeout.rs",
                "sym:github.com/acme/billing:crates/billing/src/timeout.rs::retry_after"
            ]
        );
        let ses = m.store.node(&session).unwrap().unwrap();
        assert_eq!(ses.kind, NodeKind::Session);
        assert_eq!(ses.extra["head"], &commit[7..]);
        let how = &kanban::neighbours(&m.store, &ses, Relation::Produced, true).unwrap()[0].0;
        assert_eq!(how.extra["how"], How::Listed.as_str());
    };
    all(&lead);

    // The same store as an older build left it.
    let ses = lead.store.node(&session).unwrap().unwrap();
    for e in lead.store.edges_of(ses.id).unwrap() {
        let to = lead.store.node_by_id(e.dst).unwrap().unwrap();
        if e.relation == Relation::Produced || to.kind == NodeKind::Symbol {
            lead.store.unlink(e.id, NOW + 3_750).unwrap();
        }
    }
    assert!(reached(&lead, &session, Relation::Produced).is_empty());
    let count = lead.state().packets_per_day;
    lead.edit_state(|s| s.rows = 0);
    assert!(lead.sync(NOW + 3_800).withheld.is_empty());
    all(&lead);
    let state = lead.state();
    assert_eq!((state.rows > 0, state.packets_per_day), (true, count));
    assert_eq!(lead.sync(NOW + 3_900).applied, 0, "once");
}

/// T100-004: a session whose link its person took back does not hold the card in Doing.
#[test]
fn a_link_taken_back_does_not_hold_the_card() {
    use hae_knowledge::{Batch, Evidence, MemStore, NewEdge, NewNode, Origin, Trust};
    let lane = |extra: serde_json::Value| {
        let node = |key: &str, kind| NewNode {
            key: key.into(),
            kind,
            label: key.into(),
            text: String::new(),
            origin: Origin::Det,
            source: "team".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: NOW,
            extra: serde_json::json!({"state": "open"}),
            trust: Trust::Structural,
            author: None,
            packet: None,
        };
        let card = "card:git.lab/shop/orders#7";
        let store = MemStore::new();
        let link = NewEdge {
            src_key: "ses:s:1".into(),
            dst_key: card.into(),
            relation: Relation::Links,
            origin: Origin::User,
            source: "team".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: NOW,
            trust: Trust::Confirmed,
            author: None,
            packet: None,
            extra,
        };
        let batch = Batch {
            nodes: vec![
                node(card, NodeKind::Card),
                node("ses:s:1", NodeKind::Session),
            ],
            edges: vec![link],
            ..Batch::default()
        };
        store.apply(batch, NOW).unwrap();
        let card = store.node(card).unwrap().unwrap();
        kanban::state_line(&store, &card, 7, NOW).unwrap().unwrap()
    };
    assert!(lane(serde_json::json!({})).starts_with("lane doing"));
    assert!(lane(serde_json::json!({"unlinked": true})).starts_with("lane backlog"));
}
