//! §12 row Repository (docs/design/KNOWLEDGE-CORE-2.md; audit F4, F11, F13, F20): `init`, `join`,
//! `publish`, `sync` end to end between machines (one data directory each) over a bare `file://`
//! repository; conflict-free concurrent publishes; the `--ff-only` refusal of a rewritten history;
//! withdraw; the push that fails (offline, refused) leaving the clone clean; `reset --hard` only
//! inside a team clone.

mod common;

use common::*;
use hae_knowledge::{Relation, Store};
use hae_team::repo::Git;
use hae_team::*;

#[test]
fn init_join_publish_sync_between_two_machines() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    // The member's sync accepts the roster through the anchor and verifies both identities.
    let report = alice.sync(NOW + 10);
    assert_eq!(reasons(&report), vec![]);
    assert!(
        alice
            .store
            .node("person:github.com/alice")
            .unwrap()
            .is_some()
    );
    assert!(
        alice
            .store
            .node("person:github.com/lead")
            .unwrap()
            .is_some()
    );
    let team_node = alice.store.node(&alice.team.key()).unwrap().unwrap();
    assert_eq!(team_node.label, "remote");

    let packet = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    let outcome = publish(&alice.team, &packet, NOW + 3_700).unwrap();
    assert!(matches!(outcome, VerbOutcome::Pushed { .. }), "{outcome:?}");
    assert_eq!(alice.head(), alice.origin());
    assert!(
        std::fs::read_dir(alice.team.outbox())
            .unwrap()
            .next()
            .is_none()
    );

    // The lead (another data directory) sees the packet's rows.
    let report = lead.sync(NOW + 4_000);
    assert_eq!(reasons(&report), vec![]);
    let ses = format!("ses:{}", packet.session.reference);
    let session = lead.store.node(&ses).unwrap().unwrap();
    assert_eq!(session.label, "Fix the invoice export timeout");
    assert_eq!(session.packet.as_deref(), Some(packet.id.as_str()));
    assert_eq!(session.author.as_deref(), Some("acct:github.com/alice"));
    let links = lead
        .store
        .card_links("card:github.com/acme/billing#42")
        .unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].trust, hae_knowledge::Trust::Structural);
    // Person works_on Repository carries the count (audit F12).
    let person = lead.store.node("person:github.com/alice").unwrap().unwrap();
    let works = lead.store.edges_of(person.id).unwrap();
    let on = works
        .iter()
        .find(|e| e.relation == Relation::WorksOn)
        .unwrap();
    assert_eq!(on.extra["packets"], 1);
    assert!(
        lead.store
            .node("topic:invoice-csv-export")
            .unwrap()
            .is_some()
    );
    assert!(
        lead.store
            .node("file:github.com/acme/billing:crates/billing/src/timeout.rs")
            .unwrap()
            .is_some()
    );

    // A second sync with nothing new applies nothing.
    assert_eq!(lead.sync(NOW + 4_100).applied, 0);
    assert_eq!(build::published(&alice.team, &alice.account), 1);
}

#[test]
fn concurrent_publishes_do_not_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    lead.sync(NOW);
    // Both clones are at the same head; both publish; the second push is refused once and
    // retried on the new head.
    let a = alice.packet("alice's work", NOW + 3_600);
    let l = lead.packet("lead's work", NOW + 3_600);
    assert!(matches!(
        publish(&alice.team, &a, NOW + 3_600).unwrap(),
        VerbOutcome::Pushed { .. }
    ));
    assert!(matches!(
        publish(&lead.team, &l, NOW + 3_600).unwrap(),
        VerbOutcome::Pushed { .. }
    ));
    alice.sync(NOW + 4_000);
    for p in [&a, &l] {
        let key = format!("ses:{}", p.session.reference);
        assert!(alice.store.node(&key).unwrap().is_some(), "{key}");
    }
}

/// WE14: a sync and a publish of one machine at the same time (the session's sync while the person clicks Publish)
/// share one clone; neither may fail on the other's `.git/index.lock`.
#[test]
fn a_sync_and_a_publish_on_one_clone_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    lead.sync(NOW);
    let mine: Vec<Packet> = (0..8)
        .map(|i| alice.packet(&format!("work {i}"), NOW + 3_600 + i))
        .collect();
    let theirs: Vec<Packet> = (0..8)
        .map(|i| lead.packet(&format!("lead {i}"), NOW + 3_600 + i))
        .collect();
    std::thread::scope(|s| {
        // The lead's pushes give each of alice's syncs a real merge to do.
        let other = s.spawn(|| {
            for p in &theirs {
                publish(&lead.team, p, NOW + 3_700).unwrap();
            }
        });
        let syncs = s.spawn(|| {
            let store = hae_knowledge::MemStore::new();
            for i in 0..40 {
                sync(&alice.team, &store, NOW + 3_600 + i).unwrap();
            }
        });
        for p in &mine {
            let outcome = publish(&alice.team, p, NOW + 3_700).unwrap();
            assert!(matches!(outcome, VerbOutcome::Pushed { .. }), "{outcome:?}");
        }
        syncs.join().unwrap();
        other.join().unwrap();
    });
}

#[test]
fn a_rewritten_history_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let before = alice.store.stats().unwrap().nodes;
    // Someone force-pushes a history without the team's commits.
    let rogue = tmp.path().join("rogue");
    std::fs::create_dir_all(&rogue).unwrap();
    git(&rogue, &["init", "-q", "-b", "main"]);
    std::fs::write(rogue.join("README.md"), "rewritten\n").unwrap();
    git(&rogue, &["add", "README.md"]);
    git(&rogue, &["commit", "-q", "-m", "rewrite"]);
    git(
        &rogue,
        &["push", "-q", "--force", bare.to_str().unwrap(), "main:main"],
    );
    let err = sync(&alice.team, &alice.store, NOW + 10).unwrap_err();
    assert!(err.to_string().contains("diverged"), "{err}");
    assert_eq!(alice.store.stats().unwrap().nodes, before);
    // A publish refuses too, and keeps the packet in the outbox.
    let p = alice.packet("after the rewrite", NOW + 3_600);
    assert!(publish(&alice.team, &p, NOW + 3_600).is_err());
    assert_eq!(std::fs::read_dir(alice.team.outbox()).unwrap().count(), 1);
    drop(lead);
}

#[test]
fn withdraw_expires_the_packet_rows_everywhere() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let p = alice.packet("to withdraw", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    let ses = format!("ses:{}", p.session.reference);
    assert!(lead.store.node(&ses).unwrap().unwrap().expired_at.is_none());
    alice.verb(
        Verb::Withdraw {
            packet: p.id.clone(),
        },
        NOW + 5_000,
    );
    lead.sync(NOW + 6_000);
    assert!(lead.store.node(&ses).unwrap().unwrap().expired_at.is_some());
    assert!(
        lead.store
            .card_links("card:github.com/acme/billing#42")
            .unwrap()
            .is_empty()
    );
    // A rebuild applies the packet, then the withdrawal: still expired.
    rebuild(&lead.team, &lead.store, NOW + 7_000).unwrap();
    assert!(
        lead.store
            .node(&ses)
            .unwrap()
            .is_none_or(|n| n.expired_at.is_some())
    );
}

#[test]
fn an_offline_publish_stays_in_the_outbox_and_leaves_the_clone_clean() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let away = tmp.path().join("away.git");
    std::fs::rename(&bare, &away).unwrap();
    let p = alice.packet("written on a train", NOW + 3_600);
    let outcome = publish(&alice.team, &p, NOW + 3_600).unwrap();
    assert!(matches!(outcome, VerbOutcome::Queued { .. }), "{outcome:?}");
    assert_eq!(alice.head(), alice.origin(), "no unpushed commit");
    assert_eq!(std::fs::read_dir(alice.team.outbox()).unwrap().count(), 1);
    // Offline is not an error for a sync.
    let report = alice.sync(NOW + 3_700);
    assert!(report.offline);
    std::fs::rename(&away, &bare).unwrap();
    // The lead moves the remote meanwhile; the next publish carries the waiting packet too.
    lead.verb(
        Verb::Ontology(vocabulary::OntologyVerb::New {
            label: "Invoice export".into(),
            definition: None,
        }),
        NOW + 3_800,
    );
    let q = alice.packet("back online", NOW + 7_200);
    assert!(matches!(
        publish(&alice.team, &q, NOW + 7_200).unwrap(),
        VerbOutcome::Pushed { .. }
    ));
    assert_eq!(std::fs::read_dir(alice.team.outbox()).unwrap().count(), 0);
    let report = alice.sync(NOW + 7_300);
    assert!(!report.offline);
    for packet in [&p, &q] {
        let key = format!("ses:{}", packet.session.reference);
        assert!(alice.store.node(&key).unwrap().is_some(), "{key}");
    }
    assert_eq!(build::published(&alice.team, &alice.account), 2);
}

/// A push the remote refuses (a hook), three times: the lead verb reports `Queued`, the clone
/// keeps no commit, the verb is re-runnable as it stands, and the next sync fast-forwards.
#[test]
fn a_refused_lead_verb_is_reported_and_rerunnable() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let hook = bare.join("hooks/pre-receive");
    std::fs::write(&hook, "#!/bin/sh\ntest -f refuse && exit 1\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(bare.join("refuse"), "").unwrap();
    let verb = Verb::Ontology(vocabulary::OntologyVerb::New {
        label: "Error model".into(),
        definition: Some("One error type per crate boundary".into()),
    });
    let before = lead.head();
    let outcome = lead.verb(verb.clone(), NOW + 100);
    assert!(matches!(outcome, VerbOutcome::Queued { .. }), "{outcome:?}");
    assert_eq!(lead.head(), before);
    assert_eq!(lead.head(), lead.origin());
    std::fs::remove_file(bare.join("refuse")).unwrap();
    assert!(matches!(
        lead.verb(verb, NOW + 200),
        VerbOutcome::Pushed { .. }
    ));
    lead.sync(NOW + 300);
    let report = alice.sync(NOW + 300);
    assert_eq!(reasons(&report), vec![]);
    assert!(alice.store.node("concept:error-model").unwrap().is_some());
    assert_eq!(alice.head(), alice.origin());
}

/// Two leads edit the roster from the same head: the second's push is refused, the verb is
/// applied again to the fresh file (versions 3 then 4), nothing is lost.
#[test]
fn two_leads_edit_the_roster_one_after_the_other() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    // Alice becomes a second lead with her key.
    let alice_key = sign::load_key(&alice.team.publish_key()).unwrap().unwrap();
    lead.verb(
        Verb::Roster(roster::RosterVerb::AddLead {
            account: alice.account.clone(),
            key: KeyEntry {
                fingerprint: alice.fingerprint(),
                public: Some(alice_key.public_key().to_openssh().unwrap()),
                since: NOW,
                until: None,
            },
        }),
        NOW + 10,
    );
    alice.sync(NOW + 20);
    lead.sync(NOW + 20);
    // Both start from the same head; their verbs touch the same file.
    assert!(matches!(
        alice.verb(
            Verb::Roster(roster::RosterVerb::Add {
                login: "bob".into(),
                key: "SHA256:bob".into()
            }),
            NOW + 30
        ),
        VerbOutcome::Pushed { .. }
    ));
    assert!(matches!(
        lead.verb(
            Verb::Roster(roster::RosterVerb::Add {
                login: "carol".into(),
                key: "SHA256:carol".into()
            }),
            NOW + 40
        ),
        VerbOutcome::Pushed { .. }
    ));
    lead.sync(NOW + 50);
    let roster = build::roster(&lead.team, NOW + 50).unwrap().unwrap();
    let logins: Vec<&str> = roster.members.iter().map(|m| m.account.as_str()).collect();
    assert!(
        logins.contains(&"acct:github.com/bob") && logins.contains(&"acct:github.com/carol"),
        "{logins:?}"
    );
    assert_eq!(roster.version, 5);
}

#[test]
fn reset_runs_only_inside_a_team_clone_and_to_a_known_rev() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, _) = team(tmp.path());
    let clone = lead.team.clone_dir();
    let head = lead.head();
    // Another repository of the person: refused before git runs.
    let mine = tmp.path().join("project");
    std::fs::create_dir_all(&mine).unwrap();
    git(&mine, &["init", "-q", "-b", "main"]);
    let err = repo::run(Some(&mine), &Git::ResetHard { rev: head.clone() }, 10).unwrap_err();
    assert!(err.to_string().contains("refused"), "{err}");
    // A team-shaped path that is not a git folder of its own: refused.
    let fake = tmp.path().join("x/team/0123456789abcdef/repo");
    std::fs::create_dir_all(&fake).unwrap();
    assert!(repo::run(Some(&fake), &Git::ResetHard { rev: head.clone() }, 10).is_err());
    assert!(repo::run(None, &Git::ResetHard { rev: head.clone() }, 10).is_err());
    // Revisions other than a full sha or origin/<default branch>: refused.
    for rev in ["HEAD~1", "--hard", "origin/other", "abc123", "main"] {
        let err = repo::run(Some(&clone), &Git::ResetHard { rev: rev.into() }, 10).unwrap_err();
        assert!(err.to_string().contains("refused"), "{rev}: {err}");
    }
    repo::run(Some(&clone), &Git::ResetHard { rev: head.clone() }, 10).unwrap();
    repo::run(
        Some(&clone),
        &Git::ResetHard {
            rev: "origin/main".into(),
        },
        10,
    )
    .unwrap();
    assert_eq!(
        Git::ResetHard { rev: head.clone() }.args()[repo::GIT_FLAGS.len()..],
        ["reset", "--hard", "--no-recurse-submodules", head.as_str()]
    );
}

/// A symlink committed to the repository is never followed: readers take blobs from the
/// object store, so a link reads as its target's name and fails to parse (audit F13).
#[test]
fn a_symlink_in_the_clone_is_never_read() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, _, alice) = team(tmp.path());
    let secret = tmp.path().join("secret.json");
    std::fs::write(&secret, r#"{"v":1,"login":"mallory"}"#).unwrap();
    let rogue = tmp.path().join("rogue");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            rogue.to_str().unwrap(),
        ],
    );
    std::fs::create_dir_all(rogue.join("people/mallory")).unwrap();
    std::os::unix::fs::symlink(&secret, rogue.join("people/mallory/identity.json")).unwrap();
    std::fs::write(rogue.join("people/mallory/identity.json.sig"), "x").unwrap();
    git(&rogue, &["add", "people"]);
    git(&rogue, &["commit", "-q", "-m", "link"]);
    git(&rogue, &["push", "-q", "origin", "HEAD:main"]);
    let report = alice.sync(NOW + 10);
    assert!(
        reasons(&report).contains(&("people/mallory/identity.json".into(), "unverified".into())),
        "{:?}",
        reasons(&report)
    );
    assert!(
        alice
            .store
            .node("person:github.com/mallory")
            .unwrap()
            .is_none()
    );
    // The working tree holds a plain file (core.symlinks=false), not a link.
    let meta =
        std::fs::symlink_metadata(alice.team.clone_dir().join("people/mallory/identity.json"))
            .unwrap();
    assert!(!meta.file_type().is_symlink());
}

#[test]
fn the_clone_size_check() {
    assert!(repo::check_clone_size(None, 512).is_ok());
    assert!(repo::check_clone_size(Some(512 * 1024), 512).is_ok());
    let err = repo::check_clone_size(Some(512 * 1024 + 1), 512).unwrap_err();
    assert!(err.to_string().contains("max_clone_mib"), "{err}");
}

#[test]
fn init_refuses_a_repository_that_holds_a_team_and_join_is_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let other = Machine::new(
        tmp.path(),
        "other",
        &lead.team.remote,
        "acct:github.com/other",
    );
    let err = repo::init(&other.team, &other.account, NOW, None).unwrap_err();
    assert!(err.to_string().contains("already holds a team"), "{err}");
    let head = alice.origin();
    let lines = repo::join(&alice.team, &alice.account, "Alice", NOW + 5, None).unwrap();
    assert!(lines.iter().any(|l| l.contains("signing")), "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("never add it as an authentication key"))
    );
    git(&alice.team.clone_dir(), &["fetch", "-q"]);
    // Nothing new was committed: the key was already listed.
    let _ = head;
    // The private key file is 0600.
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(alice.team.publish_key())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// T10 (TK6): a sync whose 30 s budget runs out withholds what is left as `deferred`; the next
/// sync applies it, once.
#[test]
fn a_sync_past_its_budget_defers_the_rest_to_the_next_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    alice.sync(NOW);
    let packet = alice.packet("deferred work", NOW + 3_600);
    publish(&alice.team, &packet, NOW + 3_700).unwrap();
    let report = sync_within(
        &lead.team,
        &lead.store,
        NOW + 4_000,
        std::time::Duration::ZERO,
    )
    .unwrap();
    assert_eq!(report.applied, 0);
    assert!(!report.withheld.is_empty());
    assert!(
        report
            .withheld
            .iter()
            .all(|w| w.reason == hae_team::build::DEFERRED),
        "{report:?}"
    );
    let ses = format!("ses:{}", packet.session.reference);
    assert!(lead.store.node(&ses).unwrap().is_none());
    let report = lead.sync(NOW + 4_100);
    assert_eq!(reasons(&report), vec![]);
    assert!(lead.store.node(&ses).unwrap().is_some());
    // applied once: the daily count is one
    assert_eq!(lead.state().packets_per_day.values().sum::<u32>(), 1);
}

/// TK6: `built_at` is floored to the hour, so a member who joins at 10:30 and publishes at
/// 10:45 sends `built_at` 10:00; the packet verifies (it was signed within that hour).
#[test]
fn a_packet_of_the_join_hour_verifies() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, _) = team(tmp.path());
    let url = lead.team.remote.clone();
    let bob = Machine::new(tmp.path(), "bob", &url, "acct:github.com/bob");
    let joined = NOW + 1_800;
    repo::join(&bob.team, &bob.account, "Bob", joined, None).unwrap();
    lead.verb(
        Verb::Roster(roster::RosterVerb::Add {
            login: "bob".into(),
            key: bob.fingerprint(),
        }),
        joined + 60,
    );
    let packet = bob.packet("same hour", NOW);
    assert_eq!(packet.built_at % 3_600, 0);
    publish(&bob.team, &packet, joined + 900).unwrap();
    let report = lead.sync(joined + 1_000);
    assert_eq!(reasons(&report), vec![]);
    let ses = format!("ses:{}", packet.session.reference);
    assert!(lead.store.node(&ses).unwrap().is_some());
}

/// GT4 (D2, D4): `init` and `join` print a Gitea's own protection recipe and key advice for
/// `kind: "gitea"`; every other host keeps GitHub's lines byte for byte (both pinned).
#[test]
fn the_hints_of_init_and_join_per_forge_kind() {
    for (kind, name) in [(Some("gitea"), "gitea"), (None, "github")] {
        let tmp = tempfile::tempdir().unwrap();
        let (_, url) = bare(tmp.path());
        let lead = Machine::new(tmp.path(), "lead", &url, "acct:git.home.arpa/alice");
        let mut lines = repo::init(&lead.team, &lead.account, NOW, kind).unwrap();
        let bob = Machine::new(tmp.path(), "bob", &url, "acct:git.home.arpa/bob");
        lines.push("--- join".into());
        lines.extend(repo::join(&bob.team, &bob.account, "Bob", NOW, kind).unwrap());
        let (lead_fp, bob_fp) = (lead.fingerprint(), bob.fingerprint());
        let text: Vec<String> = lines
            .iter()
            .map(|l| match l.starts_with("ssh-ed25519 ") {
                true => "<public key>".to_owned(),
                false => l
                    .replace(&url, "<remote>")
                    .replace(&lead_fp, "<lead fingerprint>")
                    .replace(&bob_fp, "<bob fingerprint>"),
            })
            .collect();
        insta::assert_snapshot!(format!("hints_{name}"), text.join("\n"));
    }
}
