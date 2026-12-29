//! The proposer (docs/design/KNOWLEDGE-CORE-2.md §6.2, §12 row Proposer): a fixture team store
//! with 40 sessions and 8 cards; goldens of the top 3 with reasons; the floor; one vote per
//! voter; leave-one-out accuracy pinned; the proposer stays silent once a session is anchored.

use hae_knowledge::{
    Batch, Evidence, MemStore, NewEdge, NewNode, NodeKind, Origin, Relation, Store, Trust,
};
use hae_team::proposer::{self, Proposal};
use serde_json::json;

const REPO: &str = "repo:github.com/acme/billing";
const AT: u64 = 1_699_990_400;
const DAY: u64 = 86_400;

fn node(key: &str, kind: NodeKind, label: &str, extra: serde_json::Value) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "team".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: AT,
        extra,
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation, trust: Trust) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: if trust == Trust::Confirmed {
            Origin::User
        } else {
            Origin::Det
        },
        source: "team".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: AT,
        trust,
        author: (trust == Trust::Confirmed).then(|| "acct:github.com/alice".into()),
        packet: None,
        extra: json!({}),
    }
}

/// A team, one repository, a person working on it, and `cards` (number, title).
fn base(cards: &[(u64, &str)]) -> Batch {
    let mut b = Batch::default();
    b.nodes.push(node(
        "team:0123456789abcdef",
        NodeKind::Team,
        "acme",
        json!({}),
    ));
    b.nodes.push(node(
        "person:github.com/alice",
        NodeKind::Person,
        "Alice",
        json!({}),
    ));
    b.nodes
        .push(node(REPO, NodeKind::Repository, "acme/billing", json!({})));
    b.edges.push(edge(
        "person:github.com/alice",
        "team:0123456789abcdef",
        Relation::MemberOf,
        Trust::Structural,
    ));
    b.edges.push(edge(
        "person:github.com/alice",
        REPO,
        Relation::WorksOn,
        Trust::Structural,
    ));
    for (n, title) in cards {
        let card = format!("card:github.com/acme/billing#{n}");
        let issue = format!("issue:github.com/acme/billing#{n}");
        b.nodes.push(node(
            &card,
            NodeKind::Card,
            title,
            json!({"state": "open", "number": n}),
        ));
        b.nodes.push(node(
            &issue,
            NodeKind::Issue,
            title,
            json!({"state": "open", "number": n}),
        ));
        b.edges.push(edge(
            &issue,
            REPO,
            Relation::InRepository,
            Trust::Structural,
        ));
        b.edges
            .push(edge(&card, &issue, Relation::SameAs, Trust::Structural));
    }
    b
}

struct Ses<'a> {
    key: &'a str,
    title: &'a str,
    branch: Option<&'a str>,
    files: &'a [&'a str],
    symbols: &'a [&'a str],
    links: &'a [(u64, Trust)],
}

fn session(b: &mut Batch, s: &Ses<'_>, age_days: u64) {
    let mut n = node(
        s.key,
        NodeKind::Session,
        s.title,
        json!({"day": "2026-12-01"}),
    );
    n.valid_from = AT - age_days * DAY;
    n.author = Some("acct:github.com/alice".into());
    b.nodes.push(n);
    b.edges
        .push(edge(s.key, REPO, Relation::WorksOn, Trust::Structural));
    if let Some(branch) = s.branch {
        let key = format!("branch:github.com/acme/billing@{branch}");
        b.nodes
            .push(node(&key, NodeKind::Branch, branch, json!({})));
        b.edges
            .push(edge(&key, REPO, Relation::InRepository, Trust::Structural));
        b.edges
            .push(edge(s.key, &key, Relation::WorksOn, Trust::Structural));
    }
    for path in s.files {
        let key = format!("file:github.com/acme/billing/{path}");
        let mut f = node(
            &key,
            NodeKind::File,
            path.rsplit('/').next().unwrap(),
            json!({}),
        );
        f.evidence.path = Some((*path).into());
        b.nodes.push(f);
        b.edges
            .push(edge(s.key, &key, Relation::Touches, Trust::Structural));
    }
    for sym in s.symbols {
        let key = format!("sym:github.com/acme/billing/{sym}");
        b.nodes.push(node(&key, NodeKind::Symbol, sym, json!({})));
        b.edges
            .push(edge(s.key, &key, Relation::Touches, Trust::Structural));
    }
    for (card, trust) in s.links {
        b.edges.push(edge(
            s.key,
            &format!("card:github.com/acme/billing#{card}"),
            Relation::Links,
            *trust,
        ));
    }
}

struct Theme {
    number: u64,
    title: &'static str,
    slug: &'static str,
    files: [&'static str; 3],
    symbol: &'static str,
    words: &'static str,
}

const THEMES: [Theme; 8] = [
    Theme {
        number: 1,
        title: "Invoice export to CSV",
        slug: "invoice-export",
        files: [
            "crates/billing/src/export/csv.rs",
            "crates/billing/src/export/mod.rs",
            "crates/billing/src/export/writer.rs",
        ],
        symbol: "export_csv",
        words: "invoice csv export columns",
    },
    Theme {
        number: 2,
        title: "Export timeout on large accounts",
        slug: "export-timeout",
        files: [
            "crates/billing/src/net/retry.rs",
            "crates/billing/src/net/timeout.rs",
            "crates/billing/src/net/mod.rs",
        ],
        symbol: "retry_after",
        words: "timeout retry slow accounts",
    },
    Theme {
        number: 3,
        title: "Login tokens expire too early",
        slug: "login-tokens",
        files: [
            "crates/auth/src/login.rs",
            "crates/auth/src/token.rs",
            "crates/auth/src/session.rs",
        ],
        symbol: "Token::refresh",
        words: "login token expiry refresh",
    },
    Theme {
        number: 4,
        title: "Document the billing API",
        slug: "api-docs",
        files: [
            "docs/api/billing.md",
            "docs/api/errors.md",
            "docs/guide/start.md",
        ],
        symbol: "",
        words: "documentation guide endpoints",
    },
    Theme {
        number: 5,
        title: "Schema migration for discounts",
        slug: "discount-schema",
        files: [
            "crates/db/migrations/0042_discounts.sql",
            "crates/db/src/migrate.rs",
            "crates/db/src/schema.rs",
        ],
        symbol: "migrate",
        words: "migration schema discounts",
    },
    Theme {
        number: 6,
        title: "Sortable columns in the invoice table",
        slug: "table-sort",
        files: [
            "ui/src/table/Table.tsx",
            "ui/src/table/sort.ts",
            "ui/src/table/columns.ts",
        ],
        symbol: "SortKey",
        words: "table sorting columns header",
    },
    Theme {
        number: 7,
        title: "Release pipeline signs artifacts",
        slug: "release-sign",
        files: [
            ".github/workflows/release.yml",
            "scripts/release/sign.sh",
            "scripts/release/notes.sh",
        ],
        symbol: "",
        words: "release pipeline signing artifacts",
    },
    Theme {
        number: 8,
        title: "Metrics for export durations",
        slug: "export-metrics",
        files: [
            "crates/metrics/src/counter.rs",
            "crates/metrics/src/histogram.rs",
            "crates/metrics/src/registry.rs",
        ],
        symbol: "Histogram::observe",
        words: "metrics histogram durations",
    },
];

/// 40 sessions over 8 cards: per card three linked by their branch (structural), one confirmed
/// by a person, one without a link (the proposer's question); every session also touches the
/// shared `Cargo.toml`, and some touch a neighbour's file.
fn fixture() -> MemStore {
    let store = MemStore::new();
    let cards: Vec<(u64, &str)> = THEMES.iter().map(|t| (t.number, t.title)).collect();
    let mut b = base(&cards);
    let keys: Vec<String> = (0..40).map(|i| format!("ses:s:{i:02}")).collect();
    let titles: Vec<String> = (0..40)
        .map(|i| {
            let t = &THEMES[i / 5];
            let w: Vec<&str> = t.words.split(' ').collect();
            let o: Vec<&str> = THEMES[(i * 3 + 1) % 8].words.split(' ').collect();
            format!(
                "{} {} {}",
                w[i % w.len()],
                w[(i + 1) % w.len()],
                o[i % o.len()]
            )
        })
        .collect();
    let branches: Vec<String> = (0..40)
        .map(|i| {
            let t = &THEMES[i / 5];
            match i % 5 {
                0..=2 => format!("feat/{}-{}", t.number, t.slug),
                3 => format!("chore/{}", t.slug),
                _ => format!("wip-{}", t.slug),
            }
        })
        .collect();
    for i in 0..40 {
        let t = &THEMES[i / 5];
        let neighbour = &THEMES[(i / 5 + 1) % 8];
        let mut files = vec![t.files[i % 3], t.files[(i + 1) % 3], "Cargo.toml"];
        if i % 4 == 1 {
            files.push(neighbour.files[0]);
        }
        // noise: a third of the sessions also work in another card's folder
        let other = &THEMES[(i * 7 + 3) % 8];
        if i % 3 == 0 && other.number != t.number {
            files.extend([other.files[1], other.files[2]]);
        }
        let symbols: Vec<&str> = [t.symbol]
            .into_iter()
            .filter(|s| !s.is_empty() && i % 3 == 2)
            .collect();
        let links: Vec<(u64, Trust)> = match i % 5 {
            0..=2 => vec![(t.number, Trust::Structural)],
            3 => vec![(t.number, Trust::Confirmed)],
            _ => vec![],
        };
        session(
            &mut b,
            &Ses {
                key: &keys[i],
                title: &titles[i],
                branch: Some(&branches[i]),
                files: &files,
                symbols: &symbols,
                links: &links,
            },
            (40 - i as u64) % 20,
        );
    }
    store.apply(b, AT).unwrap();
    store
}

fn shown(p: &[Proposal]) -> String {
    p.iter()
        .map(|p| {
            format!(
                "{} share {:.2} score {:.2}: {}",
                p.card,
                p.share,
                p.score,
                p.reasons.join("; ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_unlinked_sessions_get_their_card_first() {
    let team = fixture();
    let mut out = String::new();
    for i in (4..40).step_by(5) {
        let key = format!("ses:s:{i:02}");
        let p = proposer::propose(&team, None, &key).unwrap();
        let want = format!("card:github.com/acme/billing#{}", THEMES[i / 5].number);
        assert_eq!(
            p.first().map(|p| p.card.as_str()),
            Some(want.as_str()),
            "{key}: {p:?}"
        );
        assert!(p.len() <= proposer::TOP);
        assert!(p.iter().all(|p| p.reasons.len() <= proposer::REASONS_MAX
            && p.share >= proposer::SHARE_MIN
            && p.score >= proposer::SCORE_MIN));
        out.push_str(&format!("{key}\n{}\n", shown(&p)));
    }
    insta::assert_snapshot!(out);
}

#[test]
fn an_anchored_session_gets_no_proposal() {
    let team = fixture();
    // structural (s:00) and confirmed (s:03) links: the proposer stops (audit F3)
    assert!(
        proposer::propose(&team, None, "ses:s:00")
            .unwrap()
            .is_empty()
    );
    assert!(
        proposer::propose(&team, None, "ses:s:03")
            .unwrap()
            .is_empty()
    );
    // an unknown session: nothing
    assert!(
        proposer::propose(&team, None, "ses:nope")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_floor_keeps_a_session_that_shares_nothing_distinctive_out() {
    let team = fixture();
    let mut b = Batch::default();
    session(
        &mut b,
        &Ses {
            key: "ses:s:lonely",
            title: "bump versions",
            branch: Some("chore-bump"),
            files: &["Cargo.toml"],
            symbols: &[],
            links: &[],
        },
        0,
    );
    team.apply(b, AT).unwrap();
    assert_eq!(proposer::propose(&team, None, "ses:s:lonely").unwrap(), []);
}

#[test]
fn one_voter_one_vote_and_proposals_weigh_a_fraction() {
    const SHARED: &[&str] = &["src/a/b/c.rs", "src/a/b/d.rs", "src/a/b/e.rs"];
    let score = |voter_links: &[(u64, Trust)], twice: bool| -> f32 {
        let team = MemStore::new();
        let mut b = base(&[(1, "Alpha"), (2, "Beta")]);
        session(
            &mut b,
            &Ses {
                key: "ses:s:me",
                title: "x",
                branch: None,
                files: SHARED,
                symbols: &["Alpha::run"],
                links: &[],
            },
            0,
        );
        session(
            &mut b,
            &Ses {
                key: "ses:s:v",
                title: "y",
                branch: None,
                files: SHARED,
                symbols: &["Alpha::run"],
                links: voter_links,
            },
            1,
        );
        // a second voter with nothing in common keeps the inverse frequency above zero
        session(
            &mut b,
            &Ses {
                key: "ses:s:w",
                title: "z",
                branch: None,
                files: &["other.rs"],
                symbols: &[],
                links: &[(2, Trust::Structural)],
            },
            1,
        );
        if twice {
            // the same voter restating its link in another packet (another evidence session)
            let mut e = edge(
                "ses:s:v",
                "card:github.com/acme/billing#1",
                Relation::Links,
                Trust::Structural,
            );
            e.evidence.session = Some("packet-2".into());
            b.edges.push(e);
        }
        team.apply(b, AT).unwrap();
        let s = hae_team::proposer::propose(&team, None, "ses:s:me").unwrap();
        s.iter()
            .find(|p| p.card.ends_with("#1"))
            .map_or(0.0, |p| p.score)
    };
    let one = score(&[(1, Trust::Structural)], false);
    assert!(one > 0.0);
    assert_eq!(
        score(&[(1, Trust::Structural)], true),
        one,
        "a voter votes once per card"
    );
    // splitting the vote over two cards halves what card 1 gets (before normalisation by size)
    let split = score(&[(1, Trust::Structural), (2, Trust::Structural)], false);
    assert!(split < one, "{split} < {one}");
    let proposed = score(&[(1, Trust::Proposed)], false);
    assert!(
        proposed < one,
        "a proposed link weighs a fraction: {proposed} < {one}"
    );
}

#[test]
fn a_named_number_and_title_words_count() {
    let team = MemStore::new();
    let mut b = base(&[(1, "Alpha"), (2, "Invoice rounding")]);
    session(
        &mut b,
        &Ses {
            key: "ses:s:me",
            title: "invoice rounding",
            branch: Some("fix-2"),
            files: &[],
            symbols: &[],
            links: &[],
        },
        0,
    );
    team.apply(b, AT).unwrap();
    let p = proposer::propose(&team, None, "ses:s:me").unwrap();
    assert_eq!(p.len(), 1, "{p:?}");
    assert_eq!(p[0].card, "card:github.com/acme/billing#2");
    assert_eq!(
        p[0].reasons,
        ["names #2", "title matches invoice, rounding"]
    );
}

/// T119-005: words of the issue's text are not said to be in its title.
#[test]
fn words_of_the_text_are_said_to_be_there() {
    let team = MemStore::new();
    let mut b = base(&[(1, "Alpha"), (2, "Scratch issue")]);
    for n in &mut b.nodes {
        if n.key == "card:github.com/acme/billing#2" {
            n.text = "each line of the report".into();
        }
    }
    session(
        &mut b,
        &Ses {
            key: "ses:s:me",
            title: "each line",
            branch: None,
            files: &[],
            symbols: &[],
            links: &[],
        },
        0,
    );
    team.apply(b, AT).unwrap();
    let p = proposer::propose(&team, None, "ses:s:me").unwrap();
    assert_eq!(p[0].reasons, ["text matches each, line"], "{p:?}");
}

#[test]
fn leave_one_out_accuracy_is_pinned() {
    let team = fixture();
    let e = proposer::evaluate(&team, AT).unwrap();
    assert_eq!(e.links, 32);
    assert_eq!(e.at, AT);
    assert!(!e.dropped);
    insta::assert_snapshot!(format!("top1 {:.3} top3 {:.3}", e.top1, e.top3));
    assert!(e.top1 >= 0.9, "{e:?}");
}

#[test]
fn triage_groups_the_unlinked_sessions_by_branch() {
    let team = fixture();
    let t = proposer::triage(&team, None, AT).unwrap();
    assert_eq!(t.scope, "team");
    assert_eq!(t.groups.len(), 8);
    for g in &t.groups {
        assert_eq!(g.repository, REPO);
        assert_eq!(g.sessions.len(), 1);
        assert!(g.branch.as_deref().unwrap().starts_with("wip-"));
        assert!(!g.proposals.is_empty() && g.proposals.len() <= 3);
        assert!(!g.proposals[0].title.is_empty());
    }
    // a member sees only their own sessions
    assert!(
        proposer::triage(&team, Some("acct:github.com/bob"), AT)
            .unwrap()
            .groups
            .is_empty()
    );
    assert_eq!(
        proposer::triage(&team, Some("acct:github.com/alice"), AT)
            .unwrap()
            .groups
            .len(),
        8
    );
    // proposals older than the expiry leave triage
    let later = AT + (proposer::EXPIRE_DAYS + 30) * DAY;
    assert!(
        proposer::triage(&team, None, later)
            .unwrap()
            .groups
            .is_empty()
    );
}

/// T98-005: a record carries no word of the chat, so where the team store has nothing to say
/// triage shows the card the record itself proposes.
#[test]
fn triage_falls_back_to_the_card_the_record_proposes() {
    let team = fixture();
    let mut b = Batch::default();
    session(
        &mut b,
        &Ses {
            key: "ses:s:lonely",
            title: "Work on chore-bump",
            branch: Some("chore-bump"),
            files: &["Cargo.toml"],
            symbols: &[],
            links: &[(3, Trust::Proposed)],
        },
        0,
    );
    team.apply(b, AT).unwrap();
    let t = proposer::triage(&team, None, AT).unwrap();
    let g = (t.groups.iter())
        .find(|g| g.branch.as_deref() == Some("chore-bump"))
        .unwrap();
    assert_eq!(g.proposals.len(), 1);
    assert_eq!(g.proposals[0].card, "card:github.com/acme/billing#3");
}
