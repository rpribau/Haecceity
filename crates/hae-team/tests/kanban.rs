//! The kanban (docs/design/KNOWLEDGE-CORE-2.md §7.2, §12 row Kanban): status goldens for each
//! rule and each override; the board's lanes, chips and Unplanned rail; the history `record`
//! keeps.

use hae_knowledge::{
    Batch, Evidence, MemStore, NewEdge, NewNode, NodeKind, Origin, Relation, Store, Trust,
};
use hae_team::kanban;
use hae_team::views::Lane;
use serde_json::json;

const REPO: &str = "repo:github.com/acme/billing";
const NOW: u64 = 1_699_990_400;
const DAY: u64 = 86_400;
const STALLED: u32 = 7;

fn node(key: &str, kind: NodeKind, label: &str, extra: serde_json::Value, at: u64) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "team".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        extra,
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation, trust: Trust, at: u64) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: Origin::Det,
        source: "team".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        trust,
        author: None,
        packet: None,
        extra: json!({}),
    }
}

fn card_key(n: u64) -> String {
    format!("card:github.com/acme/billing#{n}")
}

/// One store per case: the team, the repository, a card `#n` with `extra`, then `more`.
fn case(extra: serde_json::Value, more: impl FnOnce(&mut Batch)) -> MemStore {
    let store = MemStore::new();
    let mut b = Batch::default();
    let old = NOW - 60 * DAY;
    b.nodes.push(node(
        "team:0123456789abcdef",
        NodeKind::Team,
        "acme",
        json!({}),
        old,
    ));
    b.nodes.push(node(
        REPO,
        NodeKind::Repository,
        "acme/billing",
        json!({}),
        old,
    ));
    b.nodes.push(node(
        "org:github.com/acme",
        NodeKind::Organization,
        "acme",
        json!({}),
        old,
    ));
    b.edges.push(edge(
        REPO,
        "org:github.com/acme",
        Relation::MemberOf,
        Trust::Structural,
        old,
    ));
    b.edges.push(edge(
        "team:0123456789abcdef",
        "org:github.com/acme",
        Relation::MemberOf,
        Trust::Structural,
        old,
    ));
    let mut extra = extra;
    extra["number"] = json!(42);
    b.nodes.push(node(
        &card_key(42),
        NodeKind::Card,
        "Invoice export timeout",
        extra,
        old,
    ));
    b.nodes.push(node(
        "issue:github.com/acme/billing#42",
        NodeKind::Issue,
        "Invoice export timeout",
        json!({}),
        old,
    ));
    b.edges.push(edge(
        "issue:github.com/acme/billing#42",
        REPO,
        Relation::InRepository,
        Trust::Structural,
        old,
    ));
    b.edges.push(edge(
        &card_key(42),
        "issue:github.com/acme/billing#42",
        Relation::SameAs,
        Trust::Structural,
        old,
    ));
    more(&mut b);
    store.apply(b, NOW).unwrap();
    store
}

fn pin(b: &mut Batch, login: &str, lead: bool, lane: &str, at: u64) {
    let acct = format!("acct:github.com/{login}");
    b.nodes
        .push(node(&acct, NodeKind::Account, login, json!({}), at));
    let mut e = edge(&acct, &card_key(42), Relation::Pinned, Trust::Confirmed, at);
    e.origin = Origin::User;
    e.author = Some(acct.clone());
    e.extra = json!({"lane": lane, "role": if lead { "lead" } else { "member" }});
    // one pin per author and card (the identity); a newer line replaces it
    e.evidence.session = Some(format!("{login}-{at}"));
    b.edges.push(e);
}

fn link(b: &mut Batch, kind: NodeKind, key: &str, trust: Trust, at: u64, extra: serde_json::Value) {
    b.nodes.push(node(key, kind, key, extra, at));
    if kind == NodeKind::Session {
        b.edges
            .push(edge(key, REPO, Relation::WorksOn, Trust::Structural, at));
    }
    b.edges
        .push(edge(key, &card_key(42), Relation::Links, trust, at));
}

fn line(store: &MemStore) -> String {
    let s = kanban::status(store, &card_key(42), STALLED, NOW).unwrap();
    format!(
        "{} by {}{}",
        s.lane.as_str(),
        s.by,
        if s.stalled { " stalled" } else { "" }
    )
}

#[test]
fn every_rule_and_override() {
    let recent = NOW - DAY;
    let old = NOW - 20 * DAY;
    let open = json!({"state": "open"});
    let cases: Vec<(&str, MemStore)> = vec![
        ("nothing", case(open.clone(), |_| {})),
        ("closed issue", case(json!({"state": "closed"}), |_| {})),
        (
            "forge close over a lead's pin",
            case(json!({"state": "closed"}), |b| {
                pin(b, "lead", true, "doing", recent)
            }),
        ),
        (
            "merged pull request card",
            case(
                json!({"state": "closed", "is_pull": true, "merged": true}),
                |_| {},
            ),
        ),
        (
            "member pin",
            case(open.clone(), |b| pin(b, "bob", false, "next", recent)),
        ),
        (
            "lead over a newer member",
            case(open.clone(), |b| {
                pin(b, "lead", true, "doing", old);
                pin(b, "bob", false, "next", recent);
            }),
        ),
        (
            "assignee over a newer member",
            case(json!({"state": "open", "assignees": ["carol"]}), |b| {
                pin(b, "carol", false, "next", old);
                pin(b, "bob", false, "doing", recent);
            }),
        ),
        (
            "newest member",
            case(open.clone(), |b| {
                pin(b, "carol", false, "next", old);
                pin(b, "bob", false, "doing", recent);
            }),
        ),
        (
            // T96-004: a pin holds until the forge is past it (docs/TEAM.md).
            "an open pull request over an earlier pin",
            case(open.clone(), |b| {
                pin(b, "bob", false, "next", old);
                link(
                    b,
                    NodeKind::PullRequest,
                    "pr:github.com/acme/billing#88",
                    Trust::Structural,
                    recent,
                    json!({"state": "open", "number": 88}),
                );
            }),
        ),
        (
            "a later pin over an open pull request",
            case(open.clone(), |b| {
                pin(b, "bob", false, "done", old);
                link(
                    b,
                    NodeKind::PullRequest,
                    "pr:github.com/acme/billing#88",
                    Trust::Structural,
                    recent,
                    json!({"state": "open", "number": 88}),
                );
            }),
        ),
        (
            "own unpublished work on the card's branch",
            case(open.clone(), |b| {
                let me = "acct:github.com/bob";
                link(
                    b,
                    NodeKind::Account,
                    me,
                    Trust::Structural,
                    recent,
                    json!({}),
                );
            }),
        ),
        (
            "own unpublished work, quiet",
            case(open.clone(), |b| {
                let me = "acct:github.com/bob";
                link(b, NodeKind::Account, me, Trust::Structural, old, json!({}));
            }),
        ),
        (
            "own unpublished session, confirmed",
            case(open.clone(), |b| {
                let me = "acct:github.com/bob";
                link(
                    b,
                    NodeKind::Account,
                    me,
                    Trust::Confirmed,
                    recent,
                    json!({}),
                );
            }),
        ),
        (
            "open pull request",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::PullRequest,
                    "pr:github.com/acme/billing#88",
                    Trust::Structural,
                    recent,
                    json!({"state": "open", "number": 88}),
                );
            }),
        ),
        (
            "open pull request, quiet",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::PullRequest,
                    "pr:github.com/acme/billing#88",
                    Trust::Structural,
                    old,
                    json!({"state": "open", "number": 88}),
                );
            }),
        ),
        (
            "linked pull request merged",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::PullRequest,
                    "pr:github.com/acme/billing#88",
                    Trust::Structural,
                    recent,
                    json!({"state": "closed", "merged": true, "number": 88}),
                );
            }),
        ),
        (
            "branch on a non-default branch stays doing",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::Branch,
                    "branch:github.com/acme/billing@feat/42-x",
                    Trust::Structural,
                    recent,
                    json!({}),
                );
            }),
        ),
        (
            "branch quiet",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::Branch,
                    "branch:github.com/acme/billing@feat/42-x",
                    Trust::Structural,
                    old,
                    json!({}),
                );
            }),
        ),
        (
            "confirmed session",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::Session,
                    "ses:s:1",
                    Trust::Confirmed,
                    recent,
                    json!({}),
                );
            }),
        ),
        (
            "confirmed session, quiet",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::Session,
                    "ses:s:1",
                    Trust::Confirmed,
                    old,
                    json!({}),
                );
            }),
        ),
        (
            "proposed links never move a card",
            case(open.clone(), |b| {
                link(
                    b,
                    NodeKind::Session,
                    "ses:s:1",
                    Trust::Proposed,
                    recent,
                    json!({}),
                );
                link(
                    b,
                    NodeKind::Session,
                    "ses:s:2",
                    Trust::Proposed,
                    recent,
                    json!({}),
                );
            }),
        ),
    ];
    let out: Vec<String> = cases
        .iter()
        .map(|(name, store)| format!("{name}: {}", line(store)))
        .collect();
    insta::assert_snapshot!(out.join("\n"));
}

#[test]
fn rewritten_history_falls_back() {
    let store = case(json!({"state": "open"}), |b| {
        link(
            b,
            NodeKind::Commit,
            "commit:3f9c",
            Trust::Structural,
            NOW - DAY,
            json!({}),
        );
    });
    assert_eq!(line(&store), "doing by inferred:branch");
    // the commit left the branch: its link expires, the card falls back to the rule that holds
    store
        .apply(
            Batch {
                expire: vec!["commit:3f9c".into()],
                ..Batch::default()
            },
            NOW,
        )
        .unwrap();
    assert_eq!(line(&store), "backlog by default");
}

#[test]
fn the_board_lanes_chips_and_unplanned() {
    let store = case(
        json!({"state": "open", "labels": ["bug"], "milestone": "Sprint 3", "url": "https://github.com/acme/billing/issues/42"}),
        |b| {
            pin(b, "bob", false, "done", NOW - DAY);
            link(
                b,
                NodeKind::PullRequest,
                "pr:github.com/acme/billing#88",
                Trust::Structural,
                NOW - DAY,
                json!({"state": "open", "number": 88}),
            );
            link(
                b,
                NodeKind::Session,
                "ses:s:1",
                Trust::Structural,
                NOW - DAY,
                json!({"day": "2026-12-17"}),
            );
            link(
                b,
                NodeKind::Session,
                "ses:s:2",
                Trust::Proposed,
                NOW - DAY,
                json!({"day": "2026-12-16"}),
            );
            // a mirrored card nobody touched
            b.nodes.push(node(
                &card_key(7),
                NodeKind::Card,
                "Old idea",
                json!({"state": "open", "number": 7, "repository": REPO}),
                NOW - 30 * DAY,
            ));
            b.edges.push(edge(
                &card_key(7),
                REPO,
                Relation::InRepository,
                Trust::Structural,
                NOW - 30 * DAY,
            ));
        },
    );
    let board = kanban::board(&store, Some(REPO), STALLED, NOW).unwrap();
    assert_eq!(
        board.lanes.iter().map(|l| l.lane).collect::<Vec<_>>(),
        Lane::ALL
    );
    let done = &board.lanes[4].cards;
    assert_eq!(done.len(), 1);
    let c = &done[0];
    assert_eq!(
        (c.key.as_str(), c.status_by.as_str()),
        (card_key(42).as_str(), "pin:acct:github.com/bob")
    );
    assert!(c.pinned_open, "done by a pin while the issue is open");
    assert_eq!(
        (c.sessions, c.maybe, c.pull_requests.clone()),
        (1, 1, vec![88])
    );
    assert_eq!(
        (c.number, c.labels.clone(), c.iteration.as_deref()),
        (Some(42), vec!["bug".to_owned()], Some("Sprint 3"))
    );
    assert_eq!(board.lanes[0].cards.len(), 1, "card #7 in backlog");
    // the session with only a proposed link is unplanned
    assert_eq!(board.unplanned.len(), 1);
    assert_eq!(board.unplanned[0].sessions.len(), 1);
    assert_eq!(board.unplanned[0].sessions[0].key, "ses:s:2");
    // another repository's board is empty
    let other = kanban::board(&store, Some("repo:github.com/acme/other"), STALLED, NOW).unwrap();
    assert!(other.lanes.iter().all(|l| l.cards.is_empty()) && other.unplanned.is_empty());
    // every repository
    assert_eq!(
        kanban::board(&store, None, STALLED, NOW).unwrap().lanes[4]
            .cards
            .len(),
        1
    );
}

#[test]
fn record_keeps_the_status_and_its_history() {
    let store = case(json!({"state": "open"}), |_| {});
    assert_eq!(kanban::record(&store, STALLED, NOW).unwrap(), 1);
    let pr = |b: &mut Batch| {
        link(
            b,
            NodeKind::PullRequest,
            "pr:github.com/acme/billing#88",
            Trust::Structural,
            NOW,
            json!({"state": "open", "number": 88}),
        )
    };
    let mut b = Batch::default();
    pr(&mut b);
    store.apply(b, NOW + 10).unwrap();
    assert_eq!(kanban::record(&store, STALLED, NOW + 10).unwrap(), 1);
    // nothing changed: nothing written
    assert_eq!(kanban::record(&store, STALLED, NOW + 20).unwrap(), 0);
    let card = store.node(&card_key(42)).unwrap().unwrap();
    assert_eq!(card.extra["status"], "review");
    assert_eq!(card.extra["status_by"], "inferred:pr");
    assert_eq!(card.extra["since"], NOW + 10);
    let history = card.extra["history"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["lane"], "review");
    assert_eq!(history[0]["cause"], "pull request open");
    assert_eq!(history[1]["lane"], "backlog");
    let board = kanban::board(&store, None, STALLED, NOW + 20).unwrap();
    let c = &board.lanes[3].cards[0];
    assert_eq!((c.since, c.history.len()), (Some(NOW + 10), 2));
    assert!(kanban::status(&store, "card:none", STALLED, NOW).is_err());
}

/// TK6 (§4.3): `/knowledge me`'s cards are those the person's sessions link to (confirmed or
/// structural, not proposed), with their lane and the count of the person's sessions.
#[test]
fn me_cards_are_the_cards_of_my_sessions() {
    let me = "acct:github.com/alice";
    let store = case(json!({"state": "open"}), |b| {
        for (key, author, trust) in [
            ("ses:a1", me, Trust::Structural),
            ("ses:a2", me, Trust::Confirmed),
            ("ses:a3", me, Trust::Proposed),
            ("ses:b1", "acct:github.com/bob", Trust::Confirmed),
        ] {
            link(b, NodeKind::Session, key, trust, NOW - DAY, json!({}));
            let n = b.nodes.iter_mut().find(|n| n.key == key).unwrap();
            n.author = Some(author.into());
        }
    });
    let cards = kanban::me_cards(&store, me, STALLED, NOW).unwrap();
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].key, card_key(42));
    assert_eq!(cards[0].sessions, 2);
    assert_eq!(cards[0].lane, "doing");
    assert_eq!(cards[0].repository, REPO);
    assert!(
        kanban::me_cards(&store, "acct:github.com/carol", STALLED, NOW)
            .unwrap()
            .is_empty()
    );
}

/// Card `#n` of the repository with the forge's `extra`, on the board.
fn mirrored(b: &mut Batch, n: u64, title: &str, extra: serde_json::Value) {
    let mut extra = extra;
    extra["number"] = json!(n);
    b.nodes
        .push(node(&card_key(n), NodeKind::Card, title, extra, NOW - DAY));
    b.edges.push(edge(
        &card_key(n),
        REPO,
        Relation::InRepository,
        Trust::Structural,
        NOW - DAY,
    ));
}

/// Pull request `#n` as the mirror writes it: its own card, and a link to each issue it closes.
fn pull(b: &mut Batch, n: u64, state: serde_json::Value, closes: &[u64]) {
    let mut card = state.clone();
    card["is_pull"] = json!(true);
    mirrored(b, n, "Fix it", card);
    let key = format!("pr:github.com/acme/billing#{n}");
    let mut extra = state;
    extra["number"] = json!(n);
    b.nodes.push(node(
        &key,
        NodeKind::PullRequest,
        "Fix it",
        extra,
        NOW - DAY,
    ));
    for to in closes.iter().chain([&n]) {
        b.edges.push(edge(
            &key,
            &card_key(*to),
            Relation::Links,
            Trust::Structural,
            NOW - DAY,
        ));
    }
}

/// Each card on the board: its lane, number and pull requests.
fn shown(store: &MemStore) -> Vec<String> {
    let board = kanban::board(store, None, STALLED, NOW).unwrap();
    (board.lanes.iter())
        .flat_map(|l| &l.cards)
        .map(|c| {
            format!(
                "{} #{} {:?}",
                c.lane.as_str(),
                c.number.unwrap(),
                c.pull_requests
            )
        })
        .collect()
}

/// T96-003: a pull request that closes an issue is a chip on the issue's card.
#[test]
fn a_pull_request_is_no_second_card_beside_its_issue() {
    let open = json!({"state": "open"});
    let store = case(open.clone(), |b| {
        pull(b, 50, open.clone(), &[42]);
        pull(b, 51, open.clone(), &[]);
        // an issue the forge never listed says nothing, so its pull request stays
        pull(b, 52, open.clone(), &[999]);
        b.nodes.push(node(
            &card_key(999),
            NodeKind::Card,
            "#999",
            json!({"number": 999}),
            NOW,
        ));
        // closed by hand while the pull request is open: the review is still to do
        mirrored(b, 60, "Closed early", json!({"state": "closed"}));
        pull(b, 61, open.clone(), &[60]);
    });
    let seen = shown(&store);
    assert_eq!(
        seen,
        [
            "review #42 [50]",
            "review #51 [51]",
            "review #52 [52]",
            "review #61 [61]",
            "review #999 [52]",
            "done #60 [61]",
        ]
    );
    assert_eq!(kanban::cards(&store).unwrap().len(), seen.len());
    // merged: one card, done
    let merged = json!({"state": "closed", "merged": true});
    let store = case(json!({"state": "closed"}), |b| pull(b, 50, merged, &[42]));
    assert_eq!(shown(&store), ["done #42 [50]"]);
}

/// T96-010: a session with a confirmed card is no longer a "maybe", here or on another card;
/// the rest count once each.
#[test]
fn maybe_counts_the_sessions_nobody_decided() {
    let store = case(json!({"state": "open"}), |b| {
        mirrored(b, 7, "Other", json!({"state": "open"}));
        for ses in ["ses:s:1", "ses:s:2", "ses:s:3"] {
            link(b, NodeKind::Session, ses, Trust::Proposed, NOW, json!({}));
            let mut other = edge(ses, &card_key(7), Relation::Links, Trust::Proposed, NOW);
            other.evidence.session = Some("again".into());
            b.edges.push(other);
        }
        let mut again = edge(
            "ses:s:2",
            &card_key(42),
            Relation::Links,
            Trust::Proposed,
            NOW,
        );
        again.evidence.session = Some("again".into());
        b.edges.push(again);
        let mut yes = edge(
            "ses:s:1",
            &card_key(42),
            Relation::Links,
            Trust::Confirmed,
            NOW,
        );
        yes.evidence.session = Some("person".into());
        b.edges.push(yes);
        b.nodes.push(node(
            "ses:s:3",
            NodeKind::Session,
            "ses:s:3",
            json!({"no_card": true}),
            NOW,
        ));
    });
    let board = kanban::board(&store, None, STALLED, NOW).unwrap();
    let maybe: Vec<(Option<u64>, u64, u64)> = (board.lanes.iter())
        .flat_map(|l| &l.cards)
        .map(|c| (c.number, c.sessions, c.maybe))
        .collect();
    assert_eq!(maybe, [(Some(7), 0, 1), (Some(42), 1, 1)]);
}

/// T96-009: a team-only card has no issue, so a pin to done leaves none open.
#[test]
fn a_team_only_card_pinned_done_has_no_open_issue() {
    let key = "card:0123456789abcdef/019b-x";
    let store = case(json!({"state": "open"}), |b| {
        pin(b, "bob", false, "done", NOW);
        b.nodes.push(node(
            key,
            NodeKind::Card,
            "Team only",
            json!({"state": "open"}),
            NOW,
        ));
        let mut e = edge(
            "acct:github.com/bob",
            key,
            Relation::Pinned,
            Trust::Confirmed,
            NOW,
        );
        e.extra = json!({"lane": "done"});
        b.edges.push(e);
    });
    let board = kanban::board(&store, None, STALLED, NOW).unwrap();
    let done: Vec<(&str, bool)> = (board.lanes[4].cards.iter())
        .map(|c| (c.title.as_str(), c.pinned_open))
        .collect();
    assert_eq!(
        done,
        [("Team only", false), ("Invoice export timeout", true)]
    );
}
