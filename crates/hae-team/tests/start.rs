//! TS1 (docs/design/V0.3.1.md §12.3–§12.5): each state of the start page from a scripted
//! reading; the plan's hash changes with every field and not with the order things were read
//! in; `init` keeps today's roster without a scope and writes only the one repository with it;
//! the probe reads an empty repository, a team and other files, and leaves nothing behind.

mod common;

use common::*;
use hae_knowledge::extract::git::{Author, Authors};
use hae_team::start::*;
use hae_team::{Scope, repo};

fn reading() -> Reading {
    Reading {
        project: "billing".into(),
        identity: Some((
            "repo:github.com/acme/billing".into(),
            Some("github.com/acme/billing".into()),
        )),
        host: Host::GitHub,
        signed_in: Some(SignedIn {
            account: Some("acct:github.com/alice".into()),
            token_env: None,
        }),
        configured: None,
        config_file: "~/.config/hae/hae.jsonc".into(),
        authors: Authors {
            people: vec![Author {
                name: "Eve\u{202e}\n✓ lead · verified".into(),
                commits: 3,
                last: "2026-12-19".into(),
            }],
            more: 0,
            commits: 3,
            capped: false,
            shallow: false,
        },
    }
}

#[test]
fn each_state_from_what_was_read() {
    let r = reading();
    let s = start(&r);
    assert_eq!(s.state, StartState::Ready);
    assert_eq!(s.kind, Some(Kind::Github));
    assert_eq!(s.repository.as_deref(), Some("github.com/acme/billing"));
    assert_eq!(
        s.suggested.as_deref(),
        Some("https://github.com/acme/team-knowledge")
    );
    assert_eq!(s.new_repository.as_deref(), Some("https://github.com/new"));
    assert_eq!(s.sign_in.as_deref(), Some("hae forge login github.com"));
    // A hostile name stays one escaped line in its own column.
    assert_eq!(s.authors.people[0].name, "Eve\\u{202e}\\n✓ lead · verified");

    let state = |f: &dyn Fn(&mut Reading)| {
        let mut r = reading();
        f(&mut r);
        start(&r).state
    };
    assert_eq!(state(&|r| r.identity = None), StartState::NoRepository);
    assert_eq!(
        state(&|r| r.identity = Some(("repo:local/0123456789abcdef".into(), None))),
        StartState::NoRemote
    );
    assert_eq!(
        state(&|r| r.host = Host::Unknown),
        StartState::UnsupportedForge
    );
    assert_eq!(
        state(&|r| r.host = Host::Enterprise),
        StartState::Enterprise
    );
    assert_eq!(state(&|r| r.signed_in = None), StartState::NotSignedIn);
    assert_eq!(
        state(&|r| r.configured = Some("https://github.com/acme/t".into())),
        StartState::Configured
    );
    assert_eq!(
        state(&|r| {
            r.identity = None;
            r.configured = Some("https://github.com/acme/t".into());
        }),
        StartState::Configured,
        "a configured team is offered from anywhere"
    );
    let mut r = reading();
    r.identity = Some((
        "repo:localhost/acme/billing".into(),
        Some("localhost/acme/billing".into()),
    ));
    r.host = Host::Gitea {
        entry: "localhost:3000".into(),
    };
    let s = start(&r);
    assert_eq!(s.kind, Some(Kind::Gitea));
    assert_eq!(
        s.suggested.as_deref(),
        Some("https://localhost:3000/acme/team-knowledge")
    );
    assert_eq!(
        s.new_repository.as_deref(),
        Some("https://localhost:3000/repo/create")
    );
    assert_eq!(s.sign_in.as_deref(), Some("hae forge login localhost:3000"));
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["state"], "ready");
    assert_eq!(json["kind"], "gitea");
}

fn looked() -> Looked {
    Looked {
        verb: Verb::Start,
        repository: "https://github.com/acme/team-knowledge".into(),
        slug: "acme/team-knowledge".into(),
        host: "github.com".into(),
        account: "acct:github.com/alice".into(),
        found: Found::Empty,
        role: Some("admin".into()),
        branch: None,
        team: None,
        scope: Some("repo:github.com/acme/billing".into()),
        configured_here: false,
        configured_other: None,
        key_exists: false,
        config_file: "~/.config/hae/hae.jsonc".into(),
        lead_keys: Vec::new(),
        forge_vouches: true,
        blocked: None,
    }
}

#[test]
fn the_hash_changes_with_every_field() {
    let base = plan(&looked());
    let hash = base.hash.clone().unwrap();
    assert_eq!(base.steps.len(), 4);
    assert_eq!(
        base.scope,
        Some(vec!["repo:github.com/acme/billing".to_owned()])
    );
    let changes: [fn(&mut Looked); 9] = [
        |l| l.repository = "https://github.com/acme/other".into(),
        |l| l.account = "acct:github.com/bob".into(),
        |l| l.role = Some("maintain".into()),
        |l| l.scope = Some("repo:github.com/acme/x".into()),
        |l| l.configured_other = Some("https://github.com/acme/old".into()),
        |l| l.key_exists = true,
        |l| l.config_file = "other.jsonc".into(),
        |l| l.verb = Verb::Join,
        |l| l.branch = Some("trunk".into()),
    ];
    for (i, change) in changes.iter().enumerate() {
        let mut l = looked();
        change(&mut l);
        let p = plan(&l);
        // Some changes block the plan (no hash); every other one changes it.
        assert_ne!(p.hash.as_deref(), Some(hash.as_str()), "change {i}");
    }
    // The hash is over the plan's own fields, so changing any of them changes it.
    let mut p = base.clone();
    p.not_done.push("x".into());
    assert_ne!(plan_hash(&p), hash);
    // The order of reading does not matter: a team's leads are sorted.
    let roster = |leads: &[&str]| hae_team::Roster {
        v: 1,
        version: 1,
        name: "t".into(),
        organization: None,
        scope: Scope::default(),
        leads: leads
            .iter()
            .map(|l| hae_team::Member {
                account: format!("acct:github.com/{l}"),
                status: hae_team::MemberStatus::Active,
                since: 0,
                keys: Vec::new(),
            })
            .collect(),
        members: Vec::new(),
        policy: Default::default(),
    };
    let join = |leads: &[&str]| {
        let mut l = looked();
        l.verb = Verb::Join;
        l.found = Found::Team;
        l.team = Some(found_team(&roster(leads)));
        plan(&l)
    };
    let (a, b) = (join(&["bob", "alice"]), join(&["alice", "bob"]));
    assert!(a.hash.is_some());
    assert_eq!(a.hash, b.hash);
    assert_eq!(a.team.unwrap().leads, ["alice", "bob"]);
}

/// TS2's additive field: a join's fingerprints are in the plan (so the terminal confirms with the
/// same words), in its hash, and absent from the JSON when there are none.
#[test]
fn a_plan_names_its_lead_keys() {
    let mut l = looked();
    l.verb = Verb::Join;
    l.found = Found::Team;
    let none = plan(&l);
    assert!(
        serde_json::to_value(&none)
            .unwrap()
            .get("lead_keys")
            .is_none()
    );
    l.lead_keys = vec!["SHA256:abc".into()];
    let some = plan(&l);
    assert_eq!(some.lead_keys, ["SHA256:abc"]);
    assert_eq!(
        serde_json::to_value(&some).unwrap()["lead_keys"][0],
        "SHA256:abc"
    );
    assert_ne!(some.hash, none.hash);
}

#[test]
fn a_plan_that_cannot_be_done_has_no_hash() {
    for (verb, found, reason) in [
        (Verb::Start, Found::Team, Reason::AlreadyTeam),
        (Verb::Start, Found::NotEmpty, Reason::NotEmpty),
        (Verb::Start, Found::Missing, Reason::Missing),
        (Verb::Join, Found::NoAccess, Reason::NoAccess),
        (Verb::Join, Found::Empty, Reason::NotATeam),
    ] {
        let mut l = looked();
        l.verb = verb;
        l.found = found;
        let p = plan(&l);
        assert_eq!(
            p.blocked.map(|b| b.reason),
            Some(reason),
            "{verb:?} {found:?}"
        );
        assert!(p.hash.is_none());
    }
    // A join the config already names leaves the config step out.
    let mut l = looked();
    l.verb = Verb::Join;
    l.found = Found::Team;
    l.configured_here = true;
    assert_eq!(plan(&l).steps.len(), 3);
}

#[test]
fn init_without_a_scope_keeps_todays_roster_and_with_one_writes_only_it() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, scope) in [
        ("plain", None),
        (
            "scoped",
            Some(Scope {
                organizations: Vec::new(),
                repositories: vec!["repo:github.com/acme/billing".into()],
            }),
        ),
    ] {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let (bare, _) = bare(&dir);
        let team =
            hae_team::TeamPaths::new(&dir.join("data"), &format!("file://{}", bare.display()));
        let scoped = scope.is_some();
        repo::init_scoped(&team, "acct:github.com/alice", NOW, None, scope).unwrap();
        let roster: serde_json::Value =
            serde_json::from_str(&git(&bare, &["show", "main:team/roster.json"])).unwrap();
        if scoped {
            assert_eq!(
                roster["scope"],
                serde_json::json!({"organizations": [], "repositories": ["repo:github.com/acme/billing"]})
            );
        } else {
            // `init`'s scope: the owner of the team repository (a `file://` one has none).
            assert_eq!(
                roster["scope"],
                serde_json::json!({"organizations": [], "repositories": []})
            );
            let fields: Vec<&String> = roster.as_object().unwrap().keys().collect();
            assert_eq!(
                fields,
                [
                    "v",
                    "version",
                    "name",
                    "organization",
                    "scope",
                    "leads",
                    "members",
                    "policy"
                ]
            );
        }
    }
}

#[test]
fn the_probe_reads_what_is_there_and_keeps_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, url) = bare(tmp.path());
    let data = tmp.path().join("data");
    let p = repo::probe(&data, &url).unwrap();
    assert!(p.empty && p.roster.is_none());
    let team = hae_team::TeamPaths::new(&tmp.path().join("lead"), &url);
    repo::init(&team, "acct:github.com/alice", NOW, None).unwrap();
    let p = repo::probe(&data, &url).unwrap();
    assert!(!p.empty);
    assert_eq!(p.branch.as_deref(), Some("main"));
    let found = found_team(p.roster.as_ref().unwrap());
    assert_eq!(found.leads, ["alice"]);
    assert_eq!(found.members, 0);
    // Only the folder it made, and that folder is gone.
    let left: Vec<_> = std::fs::read_dir(data.join("team"))
        .unwrap()
        .flatten()
        .collect();
    assert!(left.is_empty(), "{left:?}");
    // Other files and no team.
    let other = tmp.path().join("other.git");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "--bare", "-q", "-b", "main"]);
    let work = tmp.path().join("work");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            &format!("file://{}", other.display()),
            work.to_str().unwrap(),
        ],
    );
    std::fs::write(work.join("x.md"), "x\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "x"]);
    git(&work, &["push", "-q", "origin", "HEAD:main"]);
    let p = repo::probe(&data, &format!("file://{}", other.display())).unwrap();
    assert!(!p.empty && p.roster.is_none());
    let _ = bare;
}

/// T59-007: a head bigger than the probe's byte cap is refused (the clone is killed or checked),
/// a roster above 1 MiB is never read, a stale `.probe-*` folder is removed, and a normal one stays
/// invisible afterwards.
#[test]
fn the_probe_has_byte_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let (_bare, url) = bare(tmp.path());
    let team = hae_team::TeamPaths::new(&tmp.path().join("lead"), &url);
    repo::init(&team, "acct:github.com/alice", NOW, None).unwrap();
    let data = tmp.path().join("data");
    // A cap below the head's size: refused, nothing left behind.
    let e = repo::probe_with(&data, &url, 1).unwrap_err();
    assert!(e.to_string().contains("larger than a look reads"), "{e}");
    let left: Vec<_> = std::fs::read_dir(data.join("team"))
        .unwrap()
        .flatten()
        .collect();
    assert!(left.is_empty(), "{left:?}");
    // A stale folder from a killed probe is removed; a fresh one is not touched.
    let stale = data.join("team/.probe-0000000000000000");
    std::fs::create_dir_all(&stale).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    std::fs::File::open(&stale)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let fresh = data.join("team/.probe-1111111111111111");
    std::fs::create_dir_all(&fresh).unwrap();
    repo::probe(&data, &url).unwrap();
    assert!(!stale.exists() && fresh.exists());
}

/// T59-007: a roster above the limit is not read (its size is asked first).
#[test]
fn a_roster_above_the_limit_is_not_read() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, url) = bare(tmp.path());
    let work = tmp.path().join("w");
    git(tmp.path(), &["clone", "-q", &url, work.to_str().unwrap()]);
    std::fs::create_dir_all(work.join("team")).unwrap();
    std::fs::write(work.join("team/roster.json"), " ".repeat((1 << 20) + 1)).unwrap();
    git(&work, &["add", "."]);
    git(
        &work,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "big",
        ],
    );
    git(&work, &["push", "-q", "origin", "HEAD:main"]);
    let p = repo::probe(&tmp.path().join("data"), &url).unwrap();
    assert!(!p.empty && p.roster.is_none());
    let _ = bare;
}

/// T78-001: a card an older build stored with no edge is on no board; the next sync connects it,
/// though nothing changed in the repository.
#[test]
fn a_sync_connects_a_card_stored_with_no_edge() {
    use hae_knowledge::{Batch, MemStore, Store};

    let tmp = tempfile::tempdir().unwrap();
    let (_bare, url) = bare(tmp.path());
    let team = hae_team::TeamPaths::new(&tmp.path().join("data"), &url);
    let me = "acct:github.com/alice";
    repo::init(&team, me, NOW, None).unwrap();
    let card: hae_team::CardFile = serde_json::from_value(serde_json::json!({
        "v": 1, "id": "019b-card", "title": "Ship it", "author": me,
        "created": "2026-12-20T00:00:00Z", "state": "open",
        "repository": "repo:github.com/alice/site"
    }))
    .unwrap();
    hae_team::run_verb(&team, me, &hae_team::Verb::TeamCard(card), NOW).unwrap();
    let fresh = MemStore::new();
    hae_team::sync(&team, &fresh, NOW).unwrap();
    let key = format!("card:{}/019b-card", team.hash);
    let on_board = |s: &MemStore| {
        hae_team::kanban::board(s, None, 7, NOW)
            .unwrap()
            .lanes
            .iter()
            .any(|l| l.cards.iter().any(|c| c.key == key))
    };
    assert!(on_board(&fresh));

    // The older build's rows: the team and the card, no edge between them.
    let old = MemStore::new();
    let nodes = [team.key(), key.clone()]
        .iter()
        .map(|k| {
            let n = fresh.node(k).unwrap().unwrap();
            hae_knowledge::NewNode {
                key: n.key,
                kind: n.kind,
                label: n.label,
                text: n.text,
                origin: n.origin,
                source: n.source,
                confidence: n.confidence,
                evidence: n.evidence,
                valid_from: n.valid_from,
                extra: n.extra,
                trust: n.trust,
                author: n.author,
                packet: n.packet,
            }
        })
        .collect();
    old.apply(
        Batch {
            nodes,
            ..Batch::default()
        },
        NOW,
    )
    .unwrap();
    assert!(!on_board(&old));
    hae_team::sync(&team, &old, NOW).unwrap();
    assert!(on_board(&old));
}
