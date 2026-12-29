//! T102: a withdrawn card stays gone, a rebuild announces nothing old, and a card pinned to done
//! is not proposed (docs/bugs/T102-007.md, T102-010.md).

mod common;

use common::*;
use hae_knowledge::{NodeKind, Store};
use hae_team::views::Lane;
use hae_team::*;

const ID: &str = "019b0000-0000-7000-8000-0000000000aa";

fn put_card(m: &Machine, at: u64) -> String {
    let card = serde_json::from_value(serde_json::json!({
        "v": 1, "id": ID, "title": "Rotate the on-call rota", "author": m.account,
        "created": rfc3339(at), "state": "open", "repository": "repo:github.com/acme/billing",
    }));
    m.verb(Verb::TeamCard(card.unwrap()), at);
    m.sync(at + 1);
    format!("card:{}/{ID}", m.team.hash)
}

fn pin(m: &Machine, card: &str, lane: &str, at: u64) {
    let line = CardLine {
        v: 1,
        at,
        kind: CardLineKind::Pin,
        card: card.into(),
        session: None,
        branch: None,
        lane: Some(lane.into()),
        by: m.account.clone(),
    };
    m.verb(Verb::Card(line), at);
}

/// The titles on `m`'s board.
fn board(m: &Machine) -> Vec<String> {
    let board = kanban::board(&m.store, None, 7, NOW + 500).unwrap();
    (board.lanes.into_iter())
        .flat_map(|l| l.cards)
        .map(|c| c.title)
        .collect()
}

/// T102-007: the pin's line still names the withdrawn card, and wrote its row again.
#[test]
fn a_withdrawn_card_with_a_pin_does_not_come_back() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let card = put_card(&alice, NOW + 10);
    pin(&alice, &card, "doing", NOW + 20);
    lead.sync(NOW + 30);
    for m in [&alice, &lead] {
        m.sync(NOW + 30);
        assert_eq!(board(m), ["Rotate the on-call rota"]);
    }
    alice.verb(Verb::Withdraw { packet: ID.into() }, NOW + 40);
    alice.sync(NOW + 50);
    assert_eq!(board(&alice), [""; 0]);
    // the next card write of the same person applies their whole file again
    pin(&alice, "card:github.com/acme/billing#7", "next", NOW + 60);
    for m in [&alice, &lead] {
        m.sync(NOW + 70);
        assert_eq!(
            board(m),
            ["card:github.com/acme/billing#7"],
            "{}",
            m.account
        );
        rebuild(&m.team, &m.store, NOW + 80).unwrap();
        assert_eq!(
            board(m),
            ["card:github.com/acme/billing#7"],
            "{}",
            m.account
        );
    }
    assert!(kanban::pins(&lead.store, &card).unwrap().is_empty());
}

/// T102-010: a rebuild applies every directive again; none of them is new.
#[test]
fn a_rebuild_announces_no_old_directive() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let new = |title: &str| {
        Verb::Directive(directive::NewDirective {
            title: title.into(),
            body: "Small changes.".into(),
            applies_to: vec!["team".into()],
            priority: Priority::Normal,
            valid_from: None,
            valid_to: None,
            supersedes: None,
        })
    };
    lead.verb(new("Ship it"), NOW + 10);
    assert_eq!(alice.sync(NOW + 20).new_directives, 1);
    let again = rebuild(&alice.team, &alice.store, NOW + 30).unwrap();
    assert_eq!(again.new_directives, 0);
    assert_eq!(
        kanban::nodes_of(&alice.store, &[NodeKind::Directive])
            .unwrap()
            .len(),
        1
    );
    // one that came since is
    lead.verb(new("Test it"), NOW + 40);
    assert_eq!(alice.sync(NOW + 50).new_directives, 1);
}

/// T102-012: a team-only card has no forge to close it; its pin says it is done.
#[test]
fn a_card_pinned_to_done_is_not_proposed() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let p = alice.packet("rotate the on-call rota", NOW + 5);
    let session = format!("ses:{}", p.session.reference);
    let mut unlinked = p.clone();
    unlinked.cards.clear();
    publish(&alice.team, &unlinked, NOW + 5).unwrap();
    let card = put_card(&alice, NOW + 10);
    lead.sync(NOW + 20);
    let proposed = || -> Vec<String> {
        (proposer::propose(&lead.store, None, &session)
            .unwrap()
            .into_iter())
        .map(|p| p.card)
        .collect()
    };
    assert_eq!(proposed(), std::slice::from_ref(&card));
    pin(&alice, &card, "done", NOW + 30);
    lead.sync(NOW + 40);
    assert_eq!(
        kanban::status(&lead.store, &card, 7, NOW + 50)
            .unwrap()
            .lane,
        Lane::Done
    );
    assert_eq!(proposed(), [""; 0]);
    assert!(lead.store.node(&card).unwrap().unwrap().live());
}

/// T119-004: the card's key, the form `hae` shows, withdraws it.
#[test]
fn a_card_is_withdrawn_by_its_key() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, _, alice) = team(tmp.path());
    let card = put_card(&alice, NOW + 10);
    alice.verb(Verb::Withdraw { packet: card }, NOW + 40);
    alice.sync(NOW + 50);
    assert_eq!(board(&alice), [""; 0]);
}
