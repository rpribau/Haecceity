//! T133 (SEC-B, docs/design/V0.3.2-PART-B.md §10.5): the security round of part B, the probes of the
//! team crate. The exported board is a file that leaves the machine (TX1, `[B12]`): nothing of this
//! person's own machine may be in it, and a forge's or teammate's text is text. A work record (AR1,
//! `[B4]`) names commits by their id: what `team.redact` keeps out of it. Each probe in its own
//! temporary folder, with planted fake keys only; git through `common` on `file://` repositories.

mod common;

use common::*;
use hae_knowledge::{
    Batch, Evidence, MemStore, NewEdge, NewNode, NodeKind, Origin, Relation, Store, Trust,
};
use hae_team::export::{file_name, html};
use hae_team::packet::{Level, PacketInput, build};
use hae_team::views::{Board, BoardCard, BoardLane, Lane};
use hae_team::*;
use serde_json::{Value, json};

const REPO: &str = "repo:github.com/acme/billing";
const CARD: &str = "card:github.com/acme/billing#42";

fn node(key: &str, kind: NodeKind, label: &str, at: u64, extra: Value) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "forge".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        extra,
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation, by: &str, at: u64) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: Origin::Det,
        source: by.into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: at,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: json!({"by": by}),
    }
}

/// The `<section>` of `lane` in an exported page.
fn section<'p>(page: &'p str, lane: &str) -> &'p str {
    let start = page
        .find(&format!("<section aria-labelledby=\"l-{lane}\">"))
        .unwrap_or_else(|| panic!("no lane {lane}"));
    let rest = &page[start..];
    &rest[..rest.find("</section>").unwrap()]
}

/// T133-002: the lane of a card in the exported board is this machine's. A card nobody published
/// work for moves to Doing on this machine alone, by the person's own work that no record says yet
/// (`kanban::LOCAL`, T96-002); `hae team export` and the page's Export hand that lane, and the day it
/// came from, to people outside the team. §2.3: "everything of a person's own machine" is left out.
#[test]
fn t133_002_the_exported_lane_says_nothing_of_this_machines_own_work() {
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
    let polled = json!({"forge_polled_at": NOW});
    b.nodes.push(node(
        REPO,
        NodeKind::Repository,
        "github.com/acme/billing",
        NOW,
        polled,
    ));
    let issue = json!({"state": "open", "number": 42});
    b.nodes
        .push(node(CARD, NodeKind::Card, "Export times out", NOW, issue));
    let member = edge(REPO, &lead.team.key(), Relation::MemberOf, "forge", NOW);
    b.edges.push(member);
    b.edges
        .push(edge(CARD, REPO, Relation::InRepository, "forge", NOW));
    lead.store.apply(b, NOW + 20).unwrap();
    let before = kanban::board(&lead.store, None, 7, NOW + 40).unwrap();
    let shared = html(&before, "acme", Some(NOW), NOW + 40);
    assert!(
        section(&shared, "backlog").contains("#42"),
        "what the team's files say: {shared}"
    );

    // The person links a chat of theirs here: nothing is published.
    let local = edge(
        &lead.account,
        CARD,
        Relation::Links,
        kanban::LOCAL,
        NOW + 30,
    );
    let mut b = Batch::default();
    b.edges.push(local);
    lead.store.apply(b, NOW + 30).unwrap();
    let board = kanban::published_board(&lead.store, None, 7, NOW + 40).unwrap();
    let page = html(&board, "acme", Some(NOW), NOW + 40);
    assert!(
        section(&page, "backlog").contains("#42") && !section(&page, "doing").contains("#42"),
        "the exported lane is moved by work only this machine knows of:\n{}",
        section(&page, "doing")
    );
}

/// What a card's address may be: a link only to the card's own forge host, never with what an
/// address hides. A forge's or a teammate's text can hold any of these.
#[test]
fn t133_an_address_is_a_link_only_on_the_cards_own_host() {
    let card = |n: u64, url: &str| BoardCard {
        key: format!("{CARD}{n}"),
        title: format!("card {n}"),
        repository: Some(REPO.into()),
        number: Some(n),
        is_pull: false,
        url: Some(url.into()),
        state: "open".into(),
        lane: Lane::Backlog,
        status_by: "default".into(),
        since: None,
        stalled: false,
        pinned_open: false,
        assignees: Vec::new(),
        labels: Vec::new(),
        iteration: None,
        sessions: 0,
        maybe: 0,
        pull_requests: Vec::new(),
        history: Vec::new(),
        came_from: None,
    };
    let hostile = [
        "https://github.com.attacker.test/acme/billing/issues/1",
        "https://github.com@attacker.test/acme",
        "https://attacker.test\\@github.com/acme",
        "https://github.com\\.attacker.test/acme",
        "https://github.com:99999/acme",
        "https://github.com:x@attacker.test/",
        "https:///attacker.test/acme",
        "HTTPS://attacker.test/acme",
        "http://github.com/acme/billing/issues/1",
        "javascript:alert(document.domain)//https://github.com/",
        "data:text/html,<script>alert(1)</script>",
        "//attacker.test/acme",
        "https://github.com\t.attacker.test/",
        "https://xn--github-ozd.com/acme",
    ];
    let mut cards: Vec<BoardCard> = (hostile.iter().enumerate())
        .map(|(i, u)| card(i as u64 + 1, u))
        .collect();
    let token = "ghp_AbCdEf0123456789AbCdEf0123456789wxyz";
    cards.push(card(
        90,
        &format!("https://alice:{token}@github.com/acme/billing/issues/90?access_token={token}#x"),
    ));
    cards.push(card(91, "https://github.com:443/acme/billing/issues/91"));
    let board = Board {
        repository: Some(REPO.into()),
        cached_age: Some(60),
        lanes: (Lane::ALL.iter())
            .map(|lane| BoardLane {
                lane: *lane,
                cards: (cards.iter())
                    .filter(|c| c.lane == *lane)
                    .cloned()
                    .collect(),
            })
            .collect(),
        unplanned: Vec::new(),
    };
    let page = html(&board, "acme", Some(NOW), NOW);
    let hrefs: Vec<&str> = (page.split("href=\"").skip(1))
        .map(|h| h.split('"').next().unwrap())
        .collect();
    // `\` is read as `/`, as a browser reads it: `github.com\.attacker.test/…` is github.com's own page.
    for href in &hrefs {
        let host = href
            .strip_prefix("https://")
            .map(|r| r.split('/').next().unwrap());
        assert!(
            matches!(host, Some("github.com" | "github.com:443"))
                && !href.contains(['@', '?', '#']),
            "a link off the card's host: {href}"
        );
    }
    for own in [
        "https://github.com/acme/billing/issues/90",
        "https://github.com:443/acme/billing/issues/91",
    ] {
        assert!(hrefs.contains(&own), "{own} is not a link: {hrefs:?}");
    }
    assert!(
        !page.contains(token) && !page.contains("access_token"),
        "{page}"
    );
    // What is not a link is text: escaped, never markup.
    for bad in [
        "<script",
        "href=\"javascript",
        "href=\"data",
        "href=\"http:",
    ] {
        assert!(!page.contains(bad), "{bad:?} in {page}");
    }
}

/// A planted key in every field of a board that is text, and a team's name that tries to leave
/// its element: the page holds neither.
#[test]
fn t133_no_planted_key_and_no_markup_leaves_in_the_export() {
    let key = "nvapi-AbCdEf0123456789AbCdEf0123456789AbCdEf0123456789xyzw";
    let gh = "ghp_AbCdEf0123456789AbCdEf0123456789wxyz";
    let card = BoardCard {
        key: CARD.into(),
        title: format!("token {gh} in the title"),
        repository: Some(REPO.into()),
        number: Some(42),
        is_pull: false,
        url: Some("https://github.com/acme/billing/issues/42".into()),
        state: "open".into(),
        lane: Lane::Doing,
        status_by: format!("pin:acct:github.com/{key}"),
        since: Some(NOW),
        stalled: false,
        pinned_open: false,
        assignees: vec![format!("bob {key}")],
        labels: vec![
            format!("label {key}"),
            "</style><script>x()</script>".into(),
        ],
        iteration: None,
        sessions: 3,
        maybe: 1,
        pull_requests: vec![7],
        history: Vec::new(),
        came_from: None,
    };
    let board = Board {
        repository: Some(REPO.into()),
        cached_age: Some(60),
        lanes: (Lane::ALL.iter())
            .map(|lane| BoardLane {
                lane: *lane,
                cards: [card.clone()]
                    .into_iter()
                    .filter(|c| c.lane == *lane)
                    .collect(),
            })
            .collect(),
        unplanned: Vec::new(),
    };
    let team = format!("acme</title><base href=\"https://attacker.test/\">{key}");
    let page = html(&board, &team, Some(NOW), NOW);
    for secret in [key, gh] {
        assert!(!page.contains(secret), "{secret} in {page}");
    }
    for markup in ["<base", "<script", "</title><", "</style><"] {
        assert!(!page.contains(markup), "{markup:?} in {page}");
    }
    assert_eq!(page.matches("<title>").count(), 1, "{page}");
    // The name of the file a person saves: one plain word, whatever the lead called the team.
    let name = file_name(&format!("../../.ssh/{team}\u{202e}lmth.exe"), NOW);
    let word = (name.strip_prefix("hae-board-"))
        .and_then(|n| n.strip_suffix(".html"))
        .unwrap_or_else(|| panic!("{name}"));
    assert!(
        word.chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_'),
        "{name}"
    );
}

/// One chat that made one commit, which changed `.env.local` only (a path of the default
/// `team.redact`), on `repo:github.com/acme/billing`.
fn redacted_commit() -> (MemStore, String) {
    let store = MemStore::new();
    let start = NOW - 3_000;
    let sha = "c".repeat(40);
    let mut b = Batch::default();
    let quiet = || json!({});
    b.nodes.push(node(
        "ses:s1",
        NodeKind::Session,
        "rotate the local key",
        start,
        quiet(),
    ));
    b.nodes.push(node(
        "turn:s1/1",
        NodeKind::Turn,
        "rotate",
        start + 10,
        quiet(),
    ));
    let change = json!({"call_class": "change"});
    b.nodes.push(node(
        "call:s1/1/1",
        NodeKind::Call,
        "edit",
        start + 20,
        change,
    ));
    for path in [".env.local", "src/key.rs"] {
        let file = format!("file:{path}");
        b.nodes
            .push(node(&file, NodeKind::File, path, start, quiet()));
    }
    b.nodes.push(node(
        REPO,
        NodeKind::Repository,
        "acme/billing",
        start,
        quiet(),
    ));
    let commit = format!("commit:{sha}");
    b.nodes.push(node(
        &commit,
        NodeKind::Commit,
        "rotate",
        start + 700,
        quiet(),
    ));
    for (s, d, r) in [
        ("ses:s1", "turn:s1/1", Relation::Contains),
        ("turn:s1/1", "call:s1/1/1", Relation::Contains),
        ("call:s1/1/1", "file:.env.local", Relation::Touches),
        ("call:s1/1/1", "file:src/key.rs", Relation::Touches),
        ("ses:s1", REPO, Relation::WorksOn),
        (commit.as_str(), "file:.env.local", Relation::Touches),
        ("ses:s1", commit.as_str(), Relation::Produced),
    ] {
        b.edges.push(edge(s, d, r, "test", start));
    }
    store.apply(b, NOW).unwrap();
    (store, sha)
}

/// T133-003: `team.redact` is documented to remove its paths from a record's `touched` and `commits`
/// (`PacketInput::redact`); only `touched` is filtered (AR1's remark). A commit a chat made that
/// changed nothing but a redacted file still goes by its id, so a teammate who can read the
/// repository is pointed at the change of the file the person keeps out.
#[test]
fn t133_003_a_commit_of_redacted_files_only_is_not_named_in_the_record() {
    let (store, sha) = redacted_commit();
    let scope = Scope {
        organizations: vec!["github.com/acme".into()],
        repositories: vec![],
    };
    let redact = hae_config::TeamConfig::default().redact;
    let input = PacketInput {
        session: "s1",
        team_hash: "0123456789abcdef",
        author: "acct:github.com/alice",
        key_fingerprint: "SHA256:alice",
        level: Level::Work,
        redact: &redact,
        redact_labels: &[],
        secrets: &[],
        vocabulary: None,
        scope: &scope,
        ended: None,
        now: NOW,
    };
    let packet = build(&store, &input).expect("the chat has a record");
    assert!(
        packet.touched.iter().all(|t| t.path != ".env.local"),
        "the path is kept out: {:?}",
        packet.touched
    );
    assert!(
        !packet.commits.contains(&sha),
        "the record names a commit whose only change is a redacted file: {:?}",
        packet.commits
    );
}
