//! TK6: the real team path (docs/design/KNOWLEDGE-CORE-2.md §3.5, §5.5, §7.1; audit F4): a
//! `RepoTeam` over a bare `file://` team repository, its `SqliteStore` and the GitHub adapter
//! against the loopback fake GitHub (`hae-fixture-forge`). Two data directories: the lead
//! (`bob`) and a member (`alice`). No real host, no model.

use std::path::Path;
use std::sync::Arc;

use hae_core::team::{RepoTeam, TeamStore};
use hae_fixture_forge::{ALICE_TOKEN, FakeForge};
use hae_forge::Forge;
use hae_knowledge::Store;
use hae_team::views::Lane;
use hae_team::{TeamPaths, Verb, roster};
use serde_json::json;

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn adapter(f: &FakeForge, data: &Path, token: &str) -> Arc<dyn Forge> {
    Arc::new(
        hae_forge::github::GitHub::new("github.com", Some(f.url()))
            .with_store(Some(data), Some(f.url()), None)
            .with_token(Some(token.to_owned())),
    )
}

fn open(data: &Path, remote: &str, forge: Arc<dyn Forge>) -> RepoTeam {
    let config = hae_config::TeamConfig {
        repository: Some(remote.to_owned()),
        ..Default::default()
    };
    RepoTeam::open(&config, data, None)
        .expect("joined")
        .with_forge(Some(forge))
}

struct World {
    _tmp: tempfile::TempDir,
    url: String,
    lead: TeamPaths,
    alice: TeamPaths,
    alice_data: std::path::PathBuf,
}

/// `bob` ran `init` and scoped `repo:github.com/acme/billing`; `alice` joined with no
/// `--lead-key`: only the forge can anchor the roster for her.
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("team.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", bare.display());
    let lead = TeamPaths::new(&tmp.path().join("bob"), &url);
    hae_team::repo::init(&lead, "acct:github.com/bob", now(), None).unwrap();
    hae_team::run_verb(
        &lead,
        "acct:github.com/bob",
        &Verb::Roster(roster::RosterVerb::Scope {
            entry: "repo:github.com/acme/billing".into(),
            add: true,
        }),
        now(),
    )
    .unwrap();
    let alice_data = tmp.path().join("alice");
    let alice = TeamPaths::new(&alice_data, &url);
    hae_team::repo::join(&alice, "acct:github.com/alice", "Alice", now(), None).unwrap();
    World {
        _tmp: tmp,
        url,
        lead,
        alice,
        alice_data,
    }
}

/// The lead's key fingerprint, as `hae team init` printed it.
fn fingerprint(team: &TeamPaths) -> String {
    hae_team::sign::fingerprint(
        &hae_team::sign::PublicKey::from_openssh(&public_line(team)).unwrap(),
    )
}

fn public_line(team: &TeamPaths) -> String {
    let key = hae_team::sign::load_key(&team.publish_key())
        .unwrap()
        .unwrap();
    key.public_key().to_openssh().unwrap()
}

/// Route (a) of §3.5: the forge's signing-key list is cached and refreshed once, and only once,
/// after a signature fails against it (audit F4). The list alone does not anchor the first
/// roster (T48-002: every member's key is on the forge too): with a `file://` team repository
/// (no forge role to read) the person's compared fingerprint does.
#[tokio::test(flavor = "multi_thread")]
async fn the_forge_vouches_the_lead_key_after_one_forced_refresh() {
    let w = world();
    let f = FakeForge::start().await;
    let team = open(
        &w.alice_data,
        &w.url,
        adapter(&f, &w.alice_data, ALICE_TOKEN),
    );
    let report = tokio::task::spawn_blocking({
        let team = Arc::new(team);
        let t = team.clone();
        move || (t.sync(now()).unwrap(), team)
    })
    .await
    .unwrap();
    let (report, team) = report;
    assert!(
        report
            .withheld
            .iter()
            .any(|w| w.file == "team/roster.json" && w.reason.starts_with("unanchored")),
        "no forge key yet: {report:?}"
    );
    let asked = |f: &FakeForge| {
        f.seen()
            .iter()
            .filter(|s| s.uri.contains("/users/bob/ssh_signing_keys"))
            .count()
    };
    let first = asked(&f);
    assert!(first >= 1, "bob's signing keys asked");
    // bob adds his publishing key on the forge as a signing key; alice's cache still says none
    let line = public_line(&w.lead);
    f.with(|s| {
        s.signing_keys.insert(
            "bob".into(),
            vec![
                json!({"id": 9, "title": "hae", "created_at": "2026-12-18T00:00:00Z", "key": line}),
            ],
        );
    });
    let t = team.clone();
    let report = tokio::task::spawn_blocking(move || t.sync(now()).unwrap())
        .await
        .unwrap();
    assert!(
        report
            .withheld
            .iter()
            .any(|w| w.file == "team/roster.json" && w.reason.starts_with("unanchored")),
        "a forge-listed key alone anchors nothing: {report:?}"
    );
    let state = hae_team::state::State::load(&w.alice).unwrap();
    let fp = fingerprint(&w.lead);
    assert_eq!(state.forge_keys.get("bob"), Some(&vec![fp.clone()]));
    assert!(state.roster.is_none());
    let after = asked(&f);
    assert!(after > first, "refreshed");
    // alice compares the lead key and approves it (the `team_key` item): accepted
    team.approve_key(&fp);
    let t = team.clone();
    let report = tokio::task::spawn_blocking(move || t.sync(now()).unwrap())
        .await
        .unwrap();
    assert!(
        report.withheld.iter().all(|w| w.login != "team"),
        "accepted: {report:?}"
    );
    assert!(
        hae_team::state::State::load(&w.alice)
            .unwrap()
            .roster
            .is_some()
    );
    // the forced refresh is one more request for the failed login, not one per sync
    let after = asked(&f);
    let t = team.clone();
    tokio::task::spawn_blocking(move || t.sync(now()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        asked(&f),
        after,
        "verified: the cached list answers, no request"
    );
}

/// §7.1, §7.2: the scope's issues and pull requests become cards; a merged pull request that
/// closes an issue moves that card to Done on the next sync, an open one to Review.
#[tokio::test(flavor = "multi_thread")]
async fn the_forge_mirror_makes_cards_that_move() {
    let w = world();
    let f = FakeForge::start().await;
    f.with(|s| {
        for (login, team) in [("bob", &w.lead), ("alice", &w.alice)] {
            s.signing_keys.insert(
                login.into(),
                vec![
                    json!({"id": 9, "title": "s", "created_at": "2026-12-18T00:00:00Z",
                            "key": public_line(team)}),
                ],
            );
        }
    });
    let team = Arc::new(open(
        &w.alice_data,
        &w.url,
        adapter(&f, &w.alice_data, ALICE_TOKEN),
    ));
    // A `file://` team repository has no forge role: alice compared the lead key (T48-002).
    team.approve_key(&fingerprint(&w.lead));
    let sync = |team: &Arc<RepoTeam>| {
        let t = team.clone();
        async move {
            tokio::task::spawn_blocking(move || {
                let r = t.sync(now()).unwrap();
                hae_team::kanban::record(&*t.store(), 7, now()).unwrap();
                r
            })
            .await
            .unwrap()
        }
    };
    let report = sync(&team).await;
    assert_eq!(report.withheld, vec![], "{report:?}");
    let store = team.store();
    let card = |n: u64| {
        store
            .node(&format!("card:github.com/acme/billing#{n}"))
            .unwrap()
            .unwrap_or_else(|| panic!("card #{n}"))
    };
    assert_eq!(card(1).label, "Invoices round wrong");
    assert_eq!(card(1).extra["state"], "open");
    assert_eq!(card(1).extra["assignees"], json!(["alice"]));
    // PR #3 merged and closes #1: #1 is done by the forge
    let lane = |n: u64| {
        hae_team::kanban::status(
            &*store,
            &format!("card:github.com/acme/billing#{n}"),
            7,
            now(),
        )
        .unwrap()
        .lane
    };
    assert_eq!(lane(1), Lane::Done);
    assert_eq!(lane(3), Lane::Done);
    // PR #5 is open and resolves #4: review
    assert_eq!(lane(4), Lane::Review);
    assert_eq!(lane(2), Lane::Done, "closed issue");
    // the board reaches the repository with no packet yet
    let board =
        hae_team::kanban::board(&*store, Some("repo:github.com/acme/billing"), 7, now()).unwrap();
    // T96-003: the issues, each with its pull request as a chip; no card for the pull request
    let mut cards: Vec<(Option<u64>, &[u64])> = (board.lanes.iter().flat_map(|l| &l.cards))
        .map(|c| (c.number, c.pull_requests.as_slice()))
        .collect();
    cards.sort();
    let expected: [(Option<u64>, &[u64]); 4] = [
        (Some(1), &[3]),
        (Some(2), &[]),
        (Some(4), &[5]),
        (Some(7), &[3]),
    ];
    assert_eq!(cards, expected, "{board:?}");
    // PR #5 merges on the forge: #4 moves to done at the next sync
    f.with(|s| {
        let issues = s.issues.get_mut("acme/billing").unwrap();
        for i in issues.iter_mut() {
            if i["number"] == 5 {
                i["state"] = json!("closed");
                i["updated_at"] = json!(hae_forge::github::format_time(now()));
                i["pull_request"]["merged_at"] = json!("2026-12-18T12:00:00Z");
            }
        }
        let pr = s.pulls.get_mut(&("acme/billing".to_owned(), 5)).unwrap();
        pr["merged"] = json!(true);
        pr["merged_at"] = json!("2026-12-18T12:00:00Z");
    });
    sync(&team).await;
    assert_eq!(lane(4), Lane::Done);
    let history = card(4).extra["history"].clone();
    assert!(
        history.to_string().contains("closed on the forge"),
        "{history}"
    );
}

/// TKL: an organization in the roster's scope is listed from the forge at each sync, so a
/// repository created there later has its issues on the board with no manual step; an archived
/// one is not polled.
#[tokio::test(flavor = "multi_thread")]
async fn an_organization_in_scope_brings_its_new_repositories() {
    let w = world();
    hae_team::run_verb(
        &w.lead,
        "acct:github.com/bob",
        &Verb::Roster(roster::RosterVerb::Scope {
            entry: "github.com/acme".into(),
            add: true,
        }),
        now(),
    )
    .unwrap();
    let f = FakeForge::start().await;
    f.with(|s| {
        for (login, team) in [("bob", &w.lead), ("alice", &w.alice)] {
            s.signing_keys.insert(
                login.into(),
                vec![
                    json!({"id": 9, "title": "s", "created_at": "2026-12-18T00:00:00Z",
                            "key": public_line(team)}),
                ],
            );
        }
    });
    let team = Arc::new(open(
        &w.alice_data,
        &w.url,
        adapter(&f, &w.alice_data, ALICE_TOKEN),
    ));
    // A `file://` team repository has no forge role: alice compared the lead key (T48-002).
    team.approve_key(&fingerprint(&w.lead));
    let sync = |team: &Arc<RepoTeam>| {
        let t = team.clone();
        async move {
            tokio::task::spawn_blocking(move || t.sync(now()).unwrap())
                .await
                .unwrap()
        }
    };
    let report = sync(&team).await;
    assert_eq!(report.withheld, vec![], "{report:?}");
    let store = team.store();
    assert!(
        store
            .node("card:github.com/acme/billing#1")
            .unwrap()
            .is_some()
    );
    assert!(store.node("repo:github.com/acme/ledger").unwrap().is_none());
    // a new repository of acme, and an archived one, appear on the forge
    let updated = hae_forge::github::format_time(now());
    f.with(|s| {
        for (name, id, archived) in [("ledger", 901, false), ("old-ledger", 902, true)] {
            s.repos.insert(
                format!("acme/{name}"),
                json!({"id": id, "name": name, "full_name": format!("acme/{name}"),
                       "owner": {"login": "acme", "type": "Organization"},
                       "default_branch": "main", "has_issues": true, "archived": archived}),
            );
            s.issues.insert(
                format!("acme/{name}"),
                vec![json!({"number": 1, "title": format!("{name} first"), "body": "", "state": "open",
                            "labels": [], "assignees": [], "milestone": null, "updated_at": updated,
                            "html_url": format!("https://github.com/acme/{name}/issues/1"),
                            "user": {"login": "alice"}})],
            );
        }
    });
    sync(&team).await;
    let card = store
        .node("card:github.com/acme/ledger#1")
        .unwrap()
        .expect("the new repository's issue");
    assert_eq!(card.label, "ledger first");
    let board =
        hae_team::kanban::board(&*store, Some("repo:github.com/acme/ledger"), 7, now()).unwrap();
    assert_eq!(
        board.lanes.iter().map(|l| l.cards.len()).sum::<usize>(),
        1,
        "{board:?}"
    );
    assert!(
        store
            .node("card:github.com/acme/old-ledger#1")
            .unwrap()
            .is_none(),
        "an archived repository is not polled"
    );
    // the listing went through the organization endpoint, pages of 100
    assert!(
        f.seen()
            .iter()
            .any(|s| s.uri.starts_with("/orgs/acme/repos?") && s.uri.contains("per_page=100")),
        "{:?}",
        f.seen()
    );
}

/// §5.2: a packet published while the remote is unreachable waits in the outbox; the next sync
/// that reaches the remote pushes it.
#[tokio::test(flavor = "multi_thread")]
async fn an_offline_publish_goes_out_at_the_next_sync() {
    let w = world();
    let f = FakeForge::start().await;
    let team = Arc::new(open(
        &w.alice_data,
        &w.url,
        adapter(&f, &w.alice_data, ALICE_TOKEN),
    ));
    hae_team::run_verb(
        &w.lead,
        "acct:github.com/bob",
        &Verb::Roster(roster::RosterVerb::Add {
            login: "alice".into(),
            key: hae_team::sign::fingerprint(
                hae_team::sign::load_key(&w.alice.publish_key())
                    .unwrap()
                    .unwrap()
                    .public_key(),
            ),
        }),
        now(),
    )
    .unwrap();
    // the remote goes away
    let bare = w.url.strip_prefix("file://").unwrap().to_owned();
    let away = format!("{bare}.away");
    std::fs::rename(&bare, &away).unwrap();
    let packet = hae_team::Packet {
        v: 1,
        id: uuid_v7(),
        author: "acct:github.com/alice".into(),
        key: hae_team::sign::fingerprint(
            hae_team::sign::load_key(&w.alice.publish_key())
                .unwrap()
                .unwrap()
                .public_key(),
        ),
        level: hae_team::packet::Level::Work,
        built_at: now() - now() % 3_600,
        session: hae_team::packet::PacketSession {
            reference: "s:0123456789abcdef".into(),
            title: "offline work".into(),
            day: hae_team::day_of(now()),
            verdict: None,
        },
        repository: hae_team::packet::PacketRepository {
            key: "repo:github.com/acme/billing".into(),
            branch: Some("main".into()),
            base: None,
            head: None,
        },
        touched: vec![],
        commits: vec!["3f9c00000000000000000000000000000000abcd".into()],
        cards: vec![],
        concepts: vec![],
        notes: vec![],
    };
    let out = team.publish(&packet, now()).unwrap();
    assert!(
        matches!(out, hae_team::VerbOutcome::Queued { .. }),
        "{out:?}"
    );
    assert!(
        w.alice
            .outbox()
            .join(format!("{}.json", packet.id))
            .exists()
    );
    std::fs::rename(&away, &bare).unwrap();
    let t = team.clone();
    tokio::task::spawn_blocking(move || t.sync(now()).unwrap())
        .await
        .unwrap();
    assert!(
        !w.alice
            .outbox()
            .join(format!("{}.json", packet.id))
            .exists()
    );
    // the lead sees it
    let lead_store = hae_knowledge::MemStore::new();
    let report = hae_team::sync(&w.lead, &lead_store, now()).unwrap();
    assert!(report.withheld.is_empty(), "{report:?}");
    assert!(lead_store.node("ses:s:0123456789abcdef").unwrap().is_some());
}

fn uuid_v7() -> String {
    // A v7 id from the clock, as the builder makes (the team crate checks the version only).
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    format!(
        "{:08x}-{:04x}-7000-8000-{:012x}",
        ms >> 16,
        ms & 0xffff,
        std::process::id()
    )
}

/// §6.1 rule 1 (TK6): a session on a branch that names a card is linked to it, structural,
/// `by: branch`, with no question; the proposer then proposes nothing (audit F3) and the card
/// becomes this person's on `/knowledge me` once the packet is applied.
#[test]
fn a_branch_named_for_a_card_links_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("billing");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/billing.git",
        ],
    );
    git(&root, &["checkout", "-q", "-b", "feat/42-export-timeout"]);
    let project = hae_knowledge::MemStore::new();
    let team = hae_knowledge::MemStore::new();
    let mut b = hae_knowledge::Batch::default();
    b.nodes.push(hae_knowledge::NewNode {
        key: "ses:s1".into(),
        kind: hae_knowledge::NodeKind::Session,
        label: "export".into(),
        text: String::new(),
        origin: hae_knowledge::Origin::Det,
        source: "t".into(),
        confidence: 1.0,
        evidence: Default::default(),
        valid_from: 1,
        extra: json!({}),
        trust: hae_knowledge::Trust::Structural,
        author: None,
        packet: None,
    });
    project.apply(b, 1).unwrap();
    hae_core::team::branch_link(&project, &team, &root, "s1", 2);
    let links = project
        .card_links("card:github.com/acme/billing#42")
        .unwrap();
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!(links[0].trust, hae_knowledge::Trust::Structural);
    assert_eq!(links[0].extra["by"], "branch");
    let proposals = hae_team::proposer::propose(&project, Some(&team), "ses:s1").unwrap();
    assert!(proposals.is_empty(), "anchored: {proposals:?}");
    // `chore` names no card
    git(&root, &["checkout", "-q", "-b", "chore"]);
    let other = hae_knowledge::MemStore::new();
    hae_core::team::branch_link(&other, &team, &root, "s1", 3);
    assert!(
        other
            .card_links("card:github.com/acme/billing#42")
            .unwrap()
            .is_empty()
    );
    // T96-002: `hae team publish --session` links by the branch the session worked on, whatever
    // is checked out now
    let mut b = hae_knowledge::Batch::default();
    let row = |key: &str, kind| hae_knowledge::NewNode {
        key: key.into(),
        kind,
        label: key.into(),
        text: String::new(),
        origin: hae_knowledge::Origin::Det,
        source: "t".into(),
        confidence: 1.0,
        evidence: Default::default(),
        valid_from: 1,
        extra: json!({}),
        trust: hae_knowledge::Trust::Structural,
        author: None,
        packet: None,
    };
    let branch = "branch:github.com/acme/billing@feat/42-export-timeout";
    b.nodes
        .push(row("ses:s1", hae_knowledge::NodeKind::Session));
    b.nodes.push(row(branch, hae_knowledge::NodeKind::Branch));
    b.edges.push(hae_knowledge::NewEdge {
        src_key: "ses:s1".into(),
        dst_key: branch.into(),
        relation: hae_knowledge::Relation::WorksOn,
        origin: hae_knowledge::Origin::Det,
        source: "t".into(),
        confidence: 1.0,
        evidence: Default::default(),
        valid_from: 1,
        trust: hae_knowledge::Trust::Structural,
        author: None,
        packet: None,
        extra: json!({}),
    });
    other.apply(b, 3).unwrap();
    // T99-008: not a card the person unlinked from the session
    let paths = TeamPaths::new(tmp.path(), "https://github.com/acme/team.git");
    std::fs::create_dir_all(&paths.dir).unwrap();
    let engine = paths.dir.join("engine.json");
    let unlinked = json!({"unlinked": [["s1", "card:github.com/acme/billing#42"]]});
    std::fs::write(&engine, unlinked.to_string()).unwrap();
    hae_core::team::recorded_branch_link(&other, &team, &paths, "s1", 4);
    let links = other.card_links("card:github.com/acme/billing#42").unwrap();
    assert!(links.is_empty(), "{links:?}");
    std::fs::remove_file(&engine).unwrap();
    hae_core::team::recorded_branch_link(&other, &team, &paths, "s1", 4);
    let links = other.card_links("card:github.com/acme/billing#42").unwrap();
    assert_eq!(links.len(), 1, "{links:?}");
}

/// T48-002: the first roster's lead comes from the forge role on the team repository (§8.1:
/// `admin` and `maintain` are leads), not from the roster file.
#[tokio::test(flavor = "multi_thread")]
async fn the_forge_names_the_team_repositorys_leads() {
    let f = FakeForge::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let forge = adapter(&f, tmp.path(), ALICE_TOKEN);
    let slug = hae_forge::RepoSlug::parse("github.com/acme/billing").unwrap();
    let logins = ["alice", "bob", "carol", "dave", "nobody"]
        .map(str::to_owned)
        .into();
    let leads = tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        hae_core::team_forge::leads(&*forge, &rt, &slug, &logins)
    })
    .await
    .unwrap();
    assert_eq!(leads, Some(vec!["alice".to_owned(), "carol".to_owned()]));
}

/// GT4 (§3.7 item 1): a Gitea answers 403 when a member asks for another person's role. That is
/// "the forge does not say": the login is not vouched by the forge, the other logins still are,
/// and the roster and the compared fingerprint decide. Through the real Gitea adapter against the
/// fake Gitea (plain loopback HTTP).
#[tokio::test(flavor = "multi_thread")]
async fn a_role_a_gitea_will_not_tell_leaves_the_roster_to_decide() {
    use hae_fixture_forge::{GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN};
    let f = FakeForge::start_gitea().await;
    let tmp = tempfile::tempdir().unwrap();
    let gitea = |token: &str| -> Arc<dyn Forge> {
        Arc::new(
            hae_forge::gitea::Gitea::new("git.home.arpa", Some(format!("{}/api/v1", f.url())))
                .with_store(Some(tmp.path()), Some(f.url()), None)
                .with_token(Some(token.to_owned())),
        )
    };
    let leads = |forge: Arc<dyn Forge>| async move {
        let slug = hae_forge::RepoSlug::parse("git.home.arpa/acme/billing").unwrap();
        let logins = ["alice", "bob"].map(str::to_owned).into();
        tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Handle::current();
            hae_core::team_forge::leads(&*forge, &rt, &slug, &logins)
        })
        .await
        .unwrap()
    };
    // bob, a member, may not read alice's role: no lead from the forge, and still an answer.
    assert_eq!(leads(gitea(GITEA_BOB_TOKEN)).await, Some(vec![]));
    assert!(
        f.seen()
            .iter()
            .any(|s| s.uri.contains("/collaborators/alice/permission") && s.status == 403),
        "{:?}",
        f.seen()
    );
    // alice, an admin, reads both.
    assert_eq!(
        leads(gitea(GITEA_ALICE_TOKEN)).await,
        Some(vec!["alice".to_owned()])
    );

    // A sync with that forge: the lead key through the compared fingerprint, the member's key
    // through the roster; a file signed by the lead's key under the member's folder is withheld.
    let w = world();
    let team = Arc::new(open(&w.alice_data, &w.url, gitea(GITEA_BOB_TOKEN)));
    team.approve_key(&fingerprint(&w.lead));
    let member_fp = fingerprint(&w.alice);
    hae_team::run_verb(
        &w.lead,
        "acct:github.com/bob",
        &Verb::Roster(roster::RosterVerb::Add {
            login: "alice".into(),
            key: member_fp,
        }),
        now(),
    )
    .unwrap();
    let t = team.clone();
    let report = tokio::task::spawn_blocking(move || t.sync(now()).unwrap())
        .await
        .unwrap();
    assert_eq!(report.withheld, vec![], "{report:?}");
    let state = hae_team::state::State::load(&w.alice).unwrap();
    assert!(state.roster.is_some() && state.forge_leads.is_empty());

    let bytes = b"{\"v\":1}\n".to_vec();
    let lead_key = hae_team::sign::load_key(&w.lead.publish_key())
        .unwrap()
        .unwrap();
    let sig = hae_team::sign::sign(&lead_key, &bytes).unwrap();
    let scratch = w._tmp.path().join("scratch");
    git(
        w._tmp.path(),
        &["clone", "-q", &w.url, scratch.to_str().unwrap()],
    );
    std::fs::create_dir_all(scratch.join("people/alice")).unwrap();
    std::fs::write(scratch.join("people/alice/identity.json"), &bytes).unwrap();
    std::fs::write(scratch.join("people/alice/identity.json.sig"), sig).unwrap();
    git(&scratch, &["add", "-A"]);
    git(
        &scratch,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.org",
            "commit",
            "-q",
            "-m",
            "x",
        ],
    );
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
    let t = team.clone();
    let report = tokio::task::spawn_blocking(move || t.sync(now()).unwrap())
        .await
        .unwrap();
    assert!(
        report
            .withheld
            .iter()
            .any(|w| w.file == "people/alice/identity.json"),
        "bob's key under alice's folder: {report:?}"
    );
}
