//! T96: pins that rank and can be taken back, a rebuild that keeps what the forge said, and one
//! writer of a clone across processes.

mod common;

use common::*;
use hae_knowledge::{Batch, Evidence, NewEdge, NewNode, NodeKind, Origin, Relation, Store, Trust};
use hae_team::views::Lane;
use hae_team::*;
use serde_json::{Value, json};

const REPO: &str = "repo:github.com/acme/billing";
const CARD: &str = "card:github.com/acme/billing#42";

fn line(who: &Machine, kind: CardLineKind, lane: Option<&str>, at: u64) -> Verb {
    Verb::Card(CardLine {
        v: 1,
        at,
        kind,
        card: CARD.into(),
        session: None,
        branch: None,
        lane: lane.map(str::to_owned),
        by: who.account.clone(),
    })
}

fn standing(m: &Machine) -> Vec<(Lane, String)> {
    kanban::pins(&m.store, CARD).unwrap()
}

/// T96-004, through signed lines: a lead's pin beats a newer one of a member (the role was never
/// written on the pin, so it did not), and a pin can be taken back.
#[test]
fn a_leads_pin_ranks_and_a_pin_is_taken_back() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let (a, l) = (alice.account.clone(), lead.account.clone());
    lead.verb(
        line(&lead, CardLineKind::Pin, Some("doing"), NOW + 10),
        NOW + 10,
    );
    alice.verb(
        line(&alice, CardLineKind::Pin, Some("next"), NOW + 20),
        NOW + 20,
    );
    alice.sync(NOW + 30);
    assert_eq!(
        standing(&alice),
        [(Lane::Doing, l.clone()), (Lane::Next, a.clone())]
    );
    // a member's unpin takes back their own only
    alice.verb(line(&alice, CardLineKind::Unpin, None, NOW + 40), NOW + 40);
    alice.sync(NOW + 50);
    assert_eq!(standing(&alice), [(Lane::Doing, l)]);
    // a lead's takes back every pin made until then, and none made after
    alice.verb(
        line(&alice, CardLineKind::Pin, Some("next"), NOW + 60),
        NOW + 60,
    );
    lead.verb(line(&lead, CardLineKind::Unpin, None, NOW + 70), NOW + 70);
    alice.sync(NOW + 80);
    assert_eq!(standing(&alice), []);
    alice.verb(
        line(&alice, CardLineKind::Pin, Some("review"), NOW + 90),
        NOW + 90,
    );
    alice.sync(NOW + 100);
    assert_eq!(standing(&alice), [(Lane::Review, a)]);
}

fn node(key: &str, kind: NodeKind, label: &str, extra: Value) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "forge".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: NOW,
        extra,
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation, by: &str) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: Origin::Det,
        source: by.into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: NOW,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: json!({"by": by}),
    }
}

/// T96-006 (and T96-007's lost card): a rebuild keeps the forge's cards, titles, states and lane
/// history, the time of the last poll, and this person's own work, for the scope's repositories.
#[test]
fn a_rebuild_keeps_what_the_forge_said() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, _) = team(tmp.path());
    lead.verb(
        Verb::Roster(roster::RosterVerb::Scope {
            entry: "github.com/acme".into(),
            add: true,
        }),
        NOW + 5,
    );
    lead.sync(NOW + 10);
    let mut b = Batch::default();
    for (repo, n, title) in [
        ("acme/billing", 42, "Export times out"),
        ("other/x", 1, "Not ours"),
    ] {
        let id = format!("github.com/{repo}");
        let (repo, card) = (format!("repo:{id}"), format!("card:{id}#{n}"));
        b.nodes.push(node(
            &repo,
            NodeKind::Repository,
            &id,
            json!({"forge_polled_at": NOW}),
        ));
        b.nodes.push(node(
            &card,
            NodeKind::Card,
            title,
            json!({"state": "open", "number": n, "history": [{"lane": "next", "cause": "x", "at": 1}]}),
        ));
        b.edges
            .push(edge(&repo, &lead.team.key(), Relation::MemberOf, "forge"));
        b.edges
            .push(edge(&card, &repo, Relation::InRepository, "forge"));
    }
    let pr = "pr:github.com/acme/billing#50";
    b.nodes.push(node(
        pr,
        NodeKind::PullRequest,
        "Fix",
        json!({"state": "open", "number": 50}),
    ));
    b.edges.push(edge(pr, CARD, Relation::Links, "forge"));
    b.edges
        .push(edge(&lead.account, CARD, Relation::Links, kanban::LOCAL));
    lead.store.apply(b, NOW + 20).unwrap();
    lead.verb(
        line(&lead, CardLineKind::Pin, Some("done"), NOW + 30),
        NOW + 30,
    );

    rebuild(&lead.team, &lead.store, NOW + 40).unwrap();
    let board = kanban::board(&lead.store, None, 7, NOW + 40).unwrap();
    let cards: Vec<_> = board.lanes.iter().flat_map(|l| &l.cards).collect();
    let [card] = cards.as_slice() else {
        panic!("one card, of the scope: {cards:?}")
    };
    assert_eq!(
        (card.key.as_str(), card.title.as_str(), card.lane),
        (CARD, "Export times out", Lane::Done)
    );
    assert_eq!((&card.pull_requests, card.history.len()), (&vec![50], 1));
    let repo = lead.store.node(REPO).unwrap().unwrap();
    assert_eq!(repo.extra["forge_polled_at"], NOW);
    let links = lead.store.card_links(CARD).unwrap();
    assert_eq!(
        links.len(),
        2,
        "the pull request and the own work: {links:?}"
    );
}

/// T96-007: another process's sync or write of the same clone is waited for. Unlocked, its
/// `reset --hard` after a refused push took back the commit this one had just pushed, and
/// `apply_written` found nothing new: "pushed", and no card.
#[test]
fn a_write_waits_for_another_processs_clone() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, _) = team(tmp.path());
    lead.sync(NOW + 5);
    // A lock taken through another open file is another process's, as the system sees it.
    let other = std::fs::File::create(lead.team.dir.join("clone.lock")).unwrap();
    other.lock().unwrap();
    std::thread::scope(|s| {
        let write = s.spawn(|| {
            lead.verb(
                line(&lead, CardLineKind::Pin, Some("next"), NOW + 10),
                NOW + 10,
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(!write.is_finished(), "the write did not wait");
        other.unlock().unwrap();
        assert!(matches!(write.join().unwrap(), VerbOutcome::Pushed { .. }));
    });
    apply_written(&lead.team, &lead.store, NOW + 20).unwrap();
    assert_eq!(standing(&lead), [(Lane::Next, lead.account.clone())]);
}
