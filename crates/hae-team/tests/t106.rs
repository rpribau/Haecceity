//! T106: one chat, one record (docs/bugs/T106-001.md); a rebuild announces no directive that was
//! withdrawn since (docs/bugs/T106-005.md).

mod common;

use common::*;
use hae_knowledge::{NodeKind, Relation, Store};
use hae_team::packet::Packet;
use hae_team::*;

/// A chat and its record after a review fix: same session, one more commit and file.
fn twice(m: &Machine) -> (Packet, Packet) {
    let first = m.packet("Fix the invoice export timeout", NOW + 3_600);
    let mut second = m.packet("Fix the invoice export timeout", NOW + 7_200);
    (second.commits).push("4a1d00000000000000000000000000000000abcd".into());
    second.notes.clear();
    (first, second)
}

/// The sessions with a live row, the records `works_on` counts, the live links of the card.
fn seen(m: &Machine, author: &Machine) -> (usize, u64, usize) {
    let sessions = kanban::nodes_of(&m.store, &[NodeKind::Session]).unwrap();
    let person = (m.store)
        .node(&build::person_key(&author.account))
        .unwrap()
        .unwrap();
    let count = (m.store.edges_of(person.id).unwrap().iter())
        .filter(|e| e.relation == Relation::WorksOn)
        .find_map(|e| e.extra.get("packets")?.as_u64())
        .unwrap_or(0);
    let links = m.store.card_links("card:github.com/acme/billing#42");
    (sessions.len(), count, links.unwrap().len())
}

fn withdraw(m: &Machine, id: &str, now: u64) -> Result<VerbOutcome> {
    run_verb(
        &m.team,
        &m.account,
        &Verb::Withdraw { packet: id.into() },
        now,
    )
}

/// Published again, a chat's earlier record goes in the same commit, for everybody.
#[test]
fn a_chat_published_again_has_one_record() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let (first, second) = twice(&alice);
    publish(&alice.team, &first, NOW + 3_600).unwrap();
    lead.sync(NOW + 3_700);
    let commits = || {
        git(&bare, &["rev-list", "--count", "main"])
            .trim()
            .parse::<u32>()
    };
    let before = commits().unwrap();
    publish(&alice.team, &second, NOW + 7_200).unwrap();
    assert_eq!(commits().unwrap(), before + 1, "one write");
    let withdrawn = git(&bare, &["show", "main:people/alice/withdrawn.jsonl"]);
    assert!(withdrawn.contains(&first.id) && !withdrawn.contains(&second.id));
    assert_eq!(withdrawn.lines().count(), 1);
    for m in [&lead, &alice] {
        for rebuilt in [false, true] {
            match rebuilt {
                true => rebuild(&m.team, &m.store, NOW + 7_400).unwrap(),
                false => m.sync(NOW + 7_300),
            };
            assert_eq!(seen(m, &alice), (1, 1, 1), "{} {rebuilt}", m.account);
            assert_eq!(build::published(&m.team, &alice.account), 1);
        }
        // what both said, and what the second adds, is there
        for key in [
            "file:github.com/acme/billing:crates/billing/src/timeout.rs",
            "commit:3f9c00000000000000000000000000000000abcd",
            "commit:4a1d00000000000000000000000000000000abcd",
        ] {
            let row = m.store.node(key).unwrap();
            assert!(row.is_some_and(|n| n.live()), "{key}");
        }
        // what only the first said is gone
        let topic = m.store.node("topic:invoice-csv-export").unwrap();
        let said = topic.map(|t| m.store.edges_of(t.id).unwrap().len());
        assert_eq!(said.unwrap_or(0), 0);
    }
    let err = withdraw(&alice, &first.id, NOW + 7_500).unwrap_err();
    assert!(err.to_string().contains(&second.id), "{err}");
    withdraw(&alice, &second.id, NOW + 7_600).unwrap();
    for m in [&lead, &alice] {
        m.sync(NOW + 7_700);
        assert_eq!(seen(m, &alice), (0, 0, 0), "{}", m.account);
        assert_eq!(build::published(&m.team, &alice.account), 0);
    }
}

/// The two records an older version left in the repository are one in every store: at the next
/// sync of a store that has both, for a new member, and after a rebuild. Withdrawing it names
/// both, so a reader that shows each loses each.
#[test]
fn the_duplicates_of_an_older_version_are_folded() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let (first, second) = twice(&alice);
    for p in [&first, &second] {
        let path = packet::packet_path("alice", p.built_at, &p.id);
        push_signed(&bare, tmp.path(), signed(&path, json(p), &key_of(&alice)));
        // each its own sync, as the store of prerelease-5 had them
        lead.sync(NOW + 8_000);
    }
    alice.sync(NOW + 8_000);
    assert_eq!(seen(&lead, &alice), (1, 1, 1), "one after the other");
    assert_eq!(seen(&alice, &alice), (1, 1, 1), "both at once");
    // a store an older build filled: it knows no replaced record and counted two
    lead.edit_state(|s| {
        s.rows = 1;
        s.records.clear();
        s.withdrawn.clear();
    });
    lead.sync(NOW + 8_100);
    assert_eq!(seen(&lead, &alice), (1, 1, 1), "an upgraded store");
    assert_eq!(build::published(&lead.team, &alice.account), 1);
    withdraw(&alice, &second.id, NOW + 8_200).unwrap();
    let withdrawn = git(&bare, &["show", "main:people/alice/withdrawn.jsonl"]);
    assert!(withdrawn.contains(&first.id) && withdrawn.contains(&second.id));
    lead.sync(NOW + 8_300);
    assert_eq!(seen(&lead, &alice), (0, 0, 0));
    rebuild(&lead.team, &lead.store, NOW + 8_400).unwrap();
    assert_eq!(seen(&lead, &alice), (0, 0, 0), "the older one stays gone");
}

/// Published twice before anything could be sent: the later one is sent, alone.
#[test]
fn a_chat_waiting_twice_is_sent_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, _, alice) = team(tmp.path());
    let (first, second) = twice(&alice);
    let away = tmp.path().join("away.git");
    std::fs::rename(&bare, &away).unwrap();
    for p in [&first, &second] {
        let sent = publish(&alice.team, p, NOW + 7_200).unwrap();
        assert!(matches!(sent, VerbOutcome::Queued { .. }), "{sent:?}");
    }
    let waiting = std::fs::read_dir(alice.team.outbox()).unwrap().count();
    assert_eq!(waiting, 1);
    std::fs::rename(&away, &bare).unwrap();
    flush_outbox(&alice.team, &key_of(&alice), NOW + 7_300).unwrap();
    let files = git(&bare, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(files.contains(&second.id) && !files.contains(&first.id));
}

/// T106-005: the directives a lead withdrew are read again by a rebuild and by a new member's
/// first sync; neither says they are new.
#[test]
fn a_withdrawn_directive_is_never_announced() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    for title in ["Ship it", "Test it"] {
        lead.verb(
            Verb::Directive(directive::NewDirective {
                title: title.into(),
                body: "Small changes.".into(),
                applies_to: vec!["team".into()],
                priority: Priority::Normal,
                valid_from: None,
                valid_to: None,
                supersedes: None,
            }),
            NOW + 10,
        );
    }
    lead.sync(NOW + 15);
    let first = kanban::nodes_of(&lead.store, &[NodeKind::Directive]).unwrap()[0].clone();
    withdraw(
        &lead,
        first.key.strip_prefix("directive:").unwrap(),
        NOW + 20,
    )
    .unwrap();
    assert_eq!(alice.sync(NOW + 30).new_directives, 1, "the live one");
    for m in [&lead, &alice] {
        m.sync(NOW + 30);
        let again = rebuild(&m.team, &m.store, NOW + 40).unwrap();
        assert_eq!(again.new_directives, 0, "{}", m.account);
    }
}

/// T106-006: a lead's word on a branch is about the chats triage had shown, not about one of the
/// same day published after it; a shown chat that is published again keeps the word.
#[test]
fn a_word_on_a_branch_is_about_the_chats_it_was_said_of() {
    const CARD: &str = "card:github.com/acme/billing#42";
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let on_main = |title: &str, at: u64| {
        let mut p = alice.packet(title, at);
        p.repository.branch = Some("main".into());
        p.cards.clear();
        publish(&alice.team, &p, at).unwrap();
        p
    };
    let shown = on_main("the export", NOW + 100);
    lead.sync(NOW + 110);
    let word = CardLine {
        v: 1,
        at: NOW + 120,
        kind: CardLineKind::Link,
        card: CARD.into(),
        session: None,
        branch: Some("github.com/acme/billing@main".into()),
        lane: None,
        by: lead.account.clone(),
    };
    lead.verb(Verb::Card(word), NOW + 120);
    // begun before the word was given, published after it: nobody had seen it
    on_main("the readme", NOW + 90);
    on_main("the export", NOW + 200);
    for rebuilt in [false, true] {
        match rebuilt {
            true => rebuild(&lead.team, &lead.store, NOW + 220).unwrap(),
            false => lead.sync(NOW + 210),
        };
        let linked: Vec<String> = (lead.store.card_links(CARD).unwrap().iter())
            .filter_map(|e| lead.store.node_by_id(e.src).unwrap())
            .filter(|n| n.kind == NodeKind::Session)
            .map(|n| n.key)
            .collect();
        assert_eq!(linked, [format!("ses:{}", shown.session.reference)]);
    }
}

/// T106-006: a team-only card is on no forge: it has no issue to be open.
#[test]
fn a_team_only_card_says_no_issue() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, _) = team(tmp.path());
    let id = "019b0000-0000-7000-8000-0000000000aa";
    let card = serde_json::from_value(serde_json::json!({
        "v": 1, "id": id, "title": "Rotate the on-call rota", "author": lead.account,
        "created": rfc3339(NOW), "state": "open", "repository": "repo:github.com/acme/billing",
    }));
    lead.verb(Verb::TeamCard(card.unwrap()), NOW);
    lead.sync(NOW + 1);
    let node = lead.store.node(&format!("card:{}/{id}", lead.team.hash));
    let line = kanban::state_line(&lead.store, &node.unwrap().unwrap(), 7, NOW + 2);
    let line = line.unwrap().unwrap();
    assert!(!line.contains("issue open"), "{line}");
    assert!(line.contains("the team's own card, no issue"), "{line}");
}

/// T106-006: a record is named by a decided card before a proposed one, and a proposal says so.
#[test]
fn a_proposed_card_reads_as_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, _, alice) = team(tmp.path());
    let mut p = alice.packet("the export", NOW);
    let decided = p.cards[0].clone();
    let mut proposed = decided.clone();
    proposed.key = "card:github.com/acme/billing#7".into();
    proposed.trust = hae_knowledge::Trust::Proposed;
    p.cards = vec![proposed.clone(), decided.clone()];
    assert_eq!(p.main_card(), Some(&decided));
    p.cards.pop();
    assert_eq!(p.main_card(), Some(&proposed));
    assert_eq!(
        views::card_text(&proposed.key, true),
        "card:github.com/acme/billing#7 (proposed, not confirmed)"
    );
    assert_eq!(views::card_text(&decided.key, false), decided.key);
}
