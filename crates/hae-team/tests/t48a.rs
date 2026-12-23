//! T48A: the rules the T48 fixes made, from the allowed side (docs/design/notes/T48A.md):
//! authority over a record (its author or a lead, by a signed line), removals that change
//! nothing (rebuild included), windows dated by the commit graph (a fresh reader too), one owner
//! per packet id, and the daily cap by the day a packet arrived. `file://` repositories only.

mod common;

use common::*;
use hae_knowledge::{Node, Relation, Store, Trust};
use hae_team::cards::{CardLine, CardLineKind};
use hae_team::directive::{NewDirective, Priority};
use hae_team::roster::RosterVerb;
use hae_team::sign;
use hae_team::*;
use std::path::Path;

fn live(store: &dyn Store, key: &str) -> bool {
    store.node(key).unwrap().is_some_and(|n| n.live())
}

fn ses(p: &packet::Packet) -> String {
    format!("ses:{}", p.session.reference)
}

/// A member the lead vouched in the roster.
fn member(tmp: &Path, lead: &Machine, login: &str) -> Machine {
    let m = Machine::new(
        tmp,
        login,
        &lead.team.remote,
        &format!("acct:github.com/{login}"),
    );
    repo::join(&m.team, &m.account, login, NOW, None).unwrap();
    let lead_fp = lead.fingerprint();
    m.edit_state(|s| s.anchors.push(lead_fp));
    lead.verb(
        Verb::Roster(RosterVerb::Add {
            login: login.into(),
            key: m.fingerprint(),
        }),
        NOW,
    );
    m
}

/// `git rm` of `paths` and `git add` of `files` straight into the bare repository.
fn hand_commit(bare: &Path, tmp: &Path, remove: &[&str], add: &[(String, Vec<u8>)]) {
    let scratch = tmp.join(format!("hand-{}", std::fs::read_dir(tmp).unwrap().count()));
    git(
        tmp,
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            scratch.to_str().unwrap(),
        ],
    );
    if !remove.is_empty() {
        let mut args = vec!["rm", "-q", "--"];
        args.extend(remove);
        git(&scratch, &args);
    }
    for (path, bytes) in add {
        let full = scratch.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }
    git(&scratch, &["add", "-A"]);
    git(&scratch, &["commit", "-q", "-m", "hand commit"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
}

fn read_bare(bare: &Path, path: &str) -> Vec<u8> {
    let out = std::process::Command::new("git")
        .args(["show", &format!("main:{path}")])
        .current_dir(bare)
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
}

/// T48-009: a lead retracts a directive with a signed withdrawal; removing the file and
/// committing its old bytes again does not bring it back, nor does a rebuild.
#[test]
fn a_lead_withdraws_a_directive_for_good() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    lead.verb(
        Verb::Directive(NewDirective {
            title: "Billing code: no sleeps in tests".into(),
            body: "Use the fake clock.".into(),
            applies_to: vec!["team".into()],
            priority: Priority::Normal,
            valid_from: None,
            valid_to: None,
            supersedes: None,
        }),
        NOW + 60,
    );
    alice.sync(NOW + 120);
    let path = git(&bare, &["ls-tree", "-r", "--name-only", "main"])
        .lines()
        .find(|l| l.starts_with("team/directives/") && l.ends_with(".md"))
        .unwrap()
        .to_owned();
    let id = path
        .trim_start_matches("team/directives/")
        .trim_end_matches(".md")
        .to_owned();
    let key = format!("directive:{id}");
    assert!(live(&alice.store, &key));
    // A member may not withdraw it (the verb refuses; a hand-written line is ignored).
    assert!(
        run_verb(
            &alice.team,
            &alice.account,
            &Verb::Withdraw { packet: id.clone() },
            NOW + 130
        )
        .is_err()
    );
    lead.verb(Verb::Withdraw { packet: id.clone() }, NOW + 140);
    alice.sync(NOW + 150);
    assert!(
        !live(&alice.store, &key),
        "the lead's withdrawal retracts it"
    );
    // Removed by hand, then its old signed bytes committed again: still retracted.
    let (md, sig) = (
        read_bare(&bare, &path),
        read_bare(&bare, &format!("{path}.sig")),
    );
    let sig_path = format!("{path}.sig");
    hand_commit(&bare, tmp.path(), &[&path, &sig_path], &[]);
    hand_commit(
        &bare,
        tmp.path(),
        &[],
        &[(path.clone(), md), (sig_path, sig)],
    );
    alice.sync(NOW + 160);
    assert!(!live(&alice.store, &key), "a replay stays retracted");
    rebuild(&alice.team, &alice.store, NOW + 170).unwrap();
    assert!(!live(&alice.store, &key), "and after a rebuild");
}

/// T48-009: a packet removed by hand (no signature) stays, at the next sync and after a rebuild.
#[test]
fn an_unsigned_removal_changes_nothing_even_after_a_rebuild() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    assert!(live(&lead.store, &ses(&p)));
    let path = packet::packet_path("alice", p.built_at, &p.id);
    let sig = format!("{path}.sig");
    hand_commit(&bare, tmp.path(), &[&path, &sig], &[]);
    lead.sync(NOW + 5_000);
    assert!(live(&lead.store, &ses(&p)));
    rebuild(&lead.team, &lead.store, NOW + 6_000).unwrap();
    assert!(live(&lead.store, &ses(&p)), "rebuilt from the last version");
    // Alice's own signed withdrawal is what removes it.
    alice.verb(
        Verb::Withdraw {
            packet: p.id.clone(),
        },
        NOW + 7_000,
    );
    lead.sync(NOW + 8_000);
    assert!(!live(&lead.store, &ses(&p)));
}

/// T48-001: a member signs a packet of her own under another member's packet id: the id
/// belongs to the file introduced first, so hers is withheld and her withdrawal touches
/// nothing; the verb refuses an id that is not under the author's folder.
#[test]
fn a_packet_id_has_one_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let mallory = member(tmp.path(), &lead, "mallory");
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    assert!(
        run_verb(
            &mallory.team,
            &mallory.account,
            &Verb::Withdraw {
                packet: p.id.clone()
            },
            NOW + 4_100
        )
        .is_err(),
        "not one of her packets"
    );
    let mut copy = mallory.packet("mine", NOW + 3_600);
    copy.id = p.id.clone();
    publish(&mallory.team, &copy, NOW + 4_200).unwrap();
    mallory.verb(
        Verb::Withdraw {
            packet: p.id.clone(),
        },
        NOW + 4_300,
    );
    let report = lead.sync(NOW + 5_000);
    let path = packet::packet_path("mallory", copy.built_at, &copy.id);
    assert!(
        reasons(&report).contains(&(path, "packet id claimed by alice".into())),
        "{:?}",
        reasons(&report)
    );
    assert!(live(&lead.store, &ses(&p)), "alice's record stands");
    assert!(!live(&lead.store, &ses(&copy)));
}

/// T48-003, T48-005 for a reader who joins late: a key retired in the roster is dated by the
/// commit of the roster version that retired it, not by the head's roster (changed again
/// since), so a file it signed in between is withheld for a fresh reader too.
#[test]
fn a_fresh_reader_dates_a_retirement_by_the_history() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let before = alice.packet("before the loss", NOW + 3_600);
    publish(&alice.team, &before, NOW + 3_600).unwrap();
    lead.verb(
        Verb::Roster(RosterVerb::RetireKey {
            fingerprint: alice.fingerprint(),
        }),
        NOW + DAY,
    );
    // The thief, dated before the retirement; then the roster changes again.
    let stolen = alice.packet("the thief", NOW + 7_200);
    publish(&alice.team, &stolen, NOW + DAY + 60).unwrap();
    lead.verb(
        Verb::Roster(RosterVerb::Scope {
            entry: "github.com/acme".into(),
            add: true,
        }),
        NOW + DAY + 120,
    );
    let bob = Machine::new(tmp.path(), "bob", &lead.team.remote, "acct:github.com/bob");
    repo::join(&bob.team, &bob.account, "Bob", NOW, None).unwrap();
    let lead_fp = lead.fingerprint();
    bob.edit_state(|s| s.anchors.push(lead_fp));
    let report = bob.sync(NOW + 2 * DAY);
    assert!(live(&bob.store, &ses(&before)), "{:?}", reasons(&report));
    assert!(!live(&bob.store, &ses(&stolen)), "{:?}", reasons(&report));
    let path = packet::packet_path("alice", stolen.built_at, &stolen.id);
    assert!(
        reasons(&report)
            .iter()
            .any(|(f, why)| *f == path && why.contains("not valid")),
        "{:?}",
        reasons(&report)
    );
}

/// T48-010: after the reader's first sync, a packet counts on the day it arrived, whatever day
/// it states: two back-dated packets arriving the same day fill a cap of one.
#[test]
fn back_dated_packets_count_on_the_day_they_arrive() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    lead.edit_state(|s| s.max_packets_per_day = Some(1));
    lead.sync(NOW + 60);
    let a = alice.packet("ten days back", NOW - 10 * DAY);
    let b = alice.packet("twenty days back", NOW - 20 * DAY);
    publish(&alice.team, &a, NOW + DAY).unwrap();
    publish(&alice.team, &b, NOW + DAY).unwrap();
    let report = lead.sync(NOW + DAY + 60);
    let over = report
        .withheld
        .iter()
        .filter(|w| w.reason == "over the daily cap")
        .count();
    assert_eq!(over, 1, "{:?}", reasons(&report));
}

/// T48-006 from the allowed side: a lead confirms a link on a member's session (§8.1).
#[test]
fn a_lead_confirms_a_link_on_a_members_session() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, lead, alice) = team(tmp.path());
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.verb(
        Verb::Card(CardLine {
            v: FILE_VERSION,
            at: NOW + 3_800,
            kind: CardLineKind::Link,
            card: "card:github.com/acme/billing#7".into(),
            session: Some(p.session.reference.clone()),
            branch: None,
            lane: None,
            by: lead.account.clone(),
        }),
        NOW + 3_800,
    );
    lead.sync(NOW + 4_000);
    let session: Node = lead.store.node(&ses(&p)).unwrap().unwrap();
    let links = kanban::neighbours(&lead.store, &session, Relation::Links, true).unwrap();
    assert!(
        links
            .iter()
            .any(|(e, n)| n.key == "card:github.com/acme/billing#7"
                && e.trust == Trust::Confirmed
                && e.author.as_deref() == Some("acct:github.com/lead")),
        "{links:?}"
    );
}

// ---- T48-013, T48-014, T48-015: a record is its signed bytes; no unsigned commit moves it ----

/// A reader who joins now, anchored by the lead key it compared.
fn fresh(tmp: &Path, lead: &Machine, login: &str) -> Machine {
    let m = Machine::new(
        tmp,
        login,
        &lead.team.remote,
        &format!("acct:github.com/{login}"),
    );
    repo::join(&m.team, &m.account, login, NOW, None).unwrap();
    let lead_fp = lead.fingerprint();
    m.edit_state(|s| s.anchors.push(lead_fp));
    m
}

/// Unsigned: `git rm` of `paths`, commit, push; then the same bytes back, commit, push.
fn delete_and_readd(bare: &Path, tmp: &Path, paths: &[&str]) {
    let files: Vec<(String, Vec<u8>)> = (paths.iter())
        .map(|p| ((*p).to_owned(), read_bare(bare, p)))
        .collect();
    hand_commit(bare, tmp, paths, &[]);
    hand_commit(bare, tmp, &[], &files);
}

/// Unsigned: `git mv` of each (from, to), commit, push.
fn rename(bare: &Path, tmp: &Path, moves: &[(&str, &str)]) {
    let files: Vec<(String, Vec<u8>)> = (moves.iter())
        .map(|(from, to)| ((*to).to_owned(), read_bare(bare, from)))
        .collect();
    let from: Vec<&str> = moves.iter().map(|(f, _)| *f).collect();
    hand_commit(bare, tmp, &from, &files);
}

/// Unsigned: a branch forked at `base` with one commit per entry of `commits`, merged into
/// `main` (`--no-ff`) and pushed.
fn side_merge(bare: &Path, tmp: &Path, base: &str, commits: &[Vec<(String, Vec<u8>)>]) {
    let dir = tmp.join(format!("side-{}", std::fs::read_dir(tmp).unwrap().count()));
    git(
        tmp,
        &["clone", "-q", bare.to_str().unwrap(), dir.to_str().unwrap()],
    );
    git(&dir, &["checkout", "-q", "-b", "side", base]);
    for files in commits {
        for (path, bytes) in files {
            let full = dir.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, bytes).unwrap();
        }
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "side"]);
    }
    git(&dir, &["checkout", "-q", "main"]);
    // A rename on `main` must not move the branch's files (git's directory rename detection).
    let merge = [
        "-c",
        "merge.directoryRenames=false",
        "merge",
        "-q",
        "--no-ff",
        "--no-edit",
    ];
    git(&dir, &[&merge[..], &["side"]].concat());
    git(&dir, &["push", "-q", "origin", "HEAD:main"]);
}

fn files_of(bare: &Path, paths: &[&str]) -> Vec<(String, Vec<u8>)> {
    (paths.iter())
        .map(|p| ((*p).to_owned(), read_bare(bare, p)))
        .collect()
}

fn row_author(m: &Machine, key: &str) -> Option<String> {
    (m.store.node(key).unwrap())
        .filter(Node::live)
        .and_then(|n| n.author)
}

/// T48-007, T48-014: Alice's session row stays hers through a delete and re-add of her packet,
/// a rename, and a merge of a branch forked before it that re-adds her bytes, on the reader that
/// applied it and on one that joins after; Mallory's own bytes re-added on a branch forked
/// before Alice's packet move nothing on a reader that applied Alice's first.
#[test]
fn no_unsigned_commit_moves_a_session_row() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let mallory = member(tmp.path(), &lead, "mallory");
    let root = git(&bare, &["rev-parse", "main"]).trim().to_owned();
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    let mut q = mallory.packet("alice broke the export", NOW + 7_200);
    q.session.reference = p.session.reference.clone();
    publish(&mallory.team, &q, NOW + 7_200).unwrap();
    let path = packet::packet_path("alice", p.built_at, &p.id);
    let sig = format!("{path}.sig");
    let alice_acct = Some("acct:github.com/alice".to_owned());
    delete_and_readd(&bare, tmp.path(), &[&path, &sig]);
    lead.sync(NOW + 8_000);
    assert_eq!(row_author(&lead, &ses(&p)), alice_acct, "delete and re-add");
    let moved = format!("people/alice/{}/2020/01/{}.json", packet::PACKETS_DIR, p.id);
    let moved_sig = format!("{moved}.sig");
    rename(&bare, tmp.path(), &[(&path, &moved), (&sig, &moved_sig)]);
    lead.sync(NOW + 9_000);
    assert_eq!(row_author(&lead, &ses(&p)), alice_acct, "rename");
    let bytes = files_of(&bare, &[&moved, &moved_sig]);
    let at_old_path = vec![
        (path.clone(), bytes[0].1.clone()),
        (sig.clone(), bytes[1].1.clone()),
    ];
    side_merge(&bare, tmp.path(), &root, &[at_old_path]);
    lead.sync(NOW + 10_000);
    assert_eq!(row_author(&lead, &ses(&p)), alice_acct, "a merge");
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 11_000);
    assert_eq!(
        row_author(&bob, &ses(&p)),
        alice_acct,
        "a new reader: {:?}",
        reasons(&report)
    );
    // Mallory's own signed bytes, re-added on a branch forked before Alice's packet: the
    // readers that applied Alice's first keep her row (the parallel branch's order is git's
    // walk for a reader that saw neither, docs/design/notes/T48A.md Known limits).
    let qpath = packet::packet_path("mallory", q.built_at, &q.id);
    let qsig = format!("{qpath}.sig");
    side_merge(
        &bare,
        tmp.path(),
        &root,
        &[files_of(&bare, &[&qpath, &qsig])],
    );
    lead.sync(NOW + 12_000);
    bob.sync(NOW + 12_000);
    assert_eq!(row_author(&lead, &ses(&p)), alice_acct, "lead, parallel");
    assert_eq!(row_author(&bob, &ses(&p)), alice_acct, "bob, parallel");
    rebuild(&lead.team, &lead.store, NOW + 13_000).unwrap();
    assert_eq!(row_author(&lead, &ses(&p)), alice_acct, "after a rebuild");
}

/// T48-001, T48-014: a copy of Alice's packet id under Mallory's folder stays withheld, and her
/// withdrawal touches nothing, through a delete and re-add, a rename and a side-branch merge of
/// Alice's bytes, and the same bytes signed again by Mallory's key; for a new reader too.
#[test]
fn no_unsigned_commit_moves_a_packet_id() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let mallory = member(tmp.path(), &lead, "mallory");
    let root = git(&bare, &["rev-parse", "main"]).trim().to_owned();
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    let mut copy = mallory.packet("mine", NOW + 3_600);
    copy.id = p.id.clone();
    publish(&mallory.team, &copy, NOW + 4_200).unwrap();
    let path = packet::packet_path("alice", p.built_at, &p.id);
    let sig = format!("{path}.sig");
    delete_and_readd(&bare, tmp.path(), &[&path, &sig]);
    let moved = format!("people/alice/{}/2020/01/{}.json", packet::PACKETS_DIR, p.id);
    let moved_sig = format!("{moved}.sig");
    rename(&bare, tmp.path(), &[(&path, &moved), (&sig, &moved_sig)]);
    let back = files_of(&bare, &[&moved, &moved_sig]);
    side_merge(
        &bare,
        tmp.path(),
        &root,
        &[vec![
            (path.clone(), back[0].1.clone()),
            (sig.clone(), back[1].1.clone()),
        ]],
    );
    // The same bytes signed by a second key: Mallory's signature over Alice's packet.
    let theirs = sign::sign(&key_of(&mallory), &back[0].1).unwrap();
    hand_commit(
        &bare,
        tmp.path(),
        &[],
        &[(moved_sig.clone(), theirs.into_bytes())],
    );
    mallory.verb(
        Verb::Withdraw {
            packet: p.id.clone(),
        },
        NOW + 4_600,
    );
    lead.sync(NOW + 5_000);
    assert!(live(&lead.store, &ses(&p)), "alice's record stands");
    assert!(!live(&lead.store, &ses(&copy)));
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 6_000);
    assert!(live(&bob.store, &ses(&p)), "{:?}", reasons(&report));
    assert!(!live(&bob.store, &ses(&copy)), "{:?}", reasons(&report));
    let cpath = packet::packet_path("mallory", copy.built_at, &copy.id);
    assert!(
        reasons(&report).contains(&(cpath, "packet id claimed by alice".into())),
        "{:?}",
        reasons(&report)
    );
    // Alice's own withdrawal still works on the record.
    alice.verb(
        Verb::Withdraw {
            packet: p.id.clone(),
        },
        NOW + 7_000,
    );
    bob.sync(NOW + 8_000);
    assert!(!live(&bob.store, &ses(&p)));
}

/// T48-005, T48-014: a key's window is dated by where the signatures first are. Alice's packet
/// signed before her key's retirement stays inside it after a delete and re-add, a rename, and a
/// merge that re-adds it from a branch forked earlier; a packet the retired key signed, put on a
/// branch forked before the retirement (with the retiring roster re-added after it there) and
/// merged after, stays outside, for the reader that saw the retirement and for a new one.
#[test]
fn a_window_is_dated_by_the_signatures_not_by_their_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let root = git(&bare, &["rev-parse", "main"]).trim().to_owned();
    let p = alice.packet("before the loss", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    let before = git(&bare, &["rev-parse", "main"]).trim().to_owned();
    lead.verb(
        Verb::Roster(RosterVerb::RetireKey {
            fingerprint: alice.fingerprint(),
        }),
        NOW + DAY,
    );
    lead.sync(NOW + DAY + 10);
    let path = packet::packet_path("alice", p.built_at, &p.id);
    let sig = format!("{path}.sig");
    delete_and_readd(&bare, tmp.path(), &[&path, &sig]);
    let moved = format!("people/alice/{}/2020/01/{}.json", packet::PACKETS_DIR, p.id);
    let moved_sig = format!("{moved}.sig");
    rename(&bare, tmp.path(), &[(&path, &moved), (&sig, &moved_sig)]);
    side_merge(
        &bare,
        tmp.path(),
        &root,
        &[files_of(&bare, &[&moved, &moved_sig])],
    );
    // The thief, on a branch forked before the retirement; then the retiring roster's bytes.
    let t = alice.packet("the thief", NOW + 7_200);
    let tpath = packet::packet_path("alice", t.built_at, &t.id);
    let roster = files_of(&bare, &["team/roster.json", "team/roster.json.sig"]);
    side_merge(
        &bare,
        tmp.path(),
        &before,
        &[signed(&tpath, json(&t), &key_of(&alice)), roster],
    );
    lead.sync(NOW + DAY + 60);
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 2 * DAY);
    for (who, m) in [("lead", &lead), ("bob", &bob)] {
        assert!(live(&m.store, &ses(&p)), "{who}: {:?}", reasons(&report));
        assert!(!live(&m.store, &ses(&t)), "{who}: {:?}", reasons(&report));
    }
}

/// T48-009, T48-013: a lead's withdrawals are the union of every signed version of the file: a
/// replay of an older signed version, a truncation and the same bytes signed by another key
/// lose none, at the next sync, after a rebuild and for a new reader.
#[test]
fn no_unsigned_commit_loses_a_withdrawal() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let mallory = member(tmp.path(), &lead, "mallory");
    let directive = |title: &str| {
        Verb::Directive(NewDirective {
            title: title.into(),
            body: "Use the fake clock.".into(),
            applies_to: vec!["team".into()],
            priority: Priority::Normal,
            valid_from: None,
            valid_to: None,
            supersedes: None,
        })
    };
    let ids = |bare: &Path| -> Vec<String> {
        git(bare, &["ls-tree", "-r", "--name-only", "main"])
            .lines()
            .filter_map(|l| l.strip_prefix("team/directives/")?.strip_suffix(".md"))
            .map(str::to_owned)
            .collect()
    };
    lead.verb(directive("Billing code: no sleeps in tests"), NOW + 60);
    let first = ids(&bare)[0].clone();
    lead.verb(
        Verb::Withdraw {
            packet: first.clone(),
        },
        NOW + 70,
    );
    let older = files_of(
        &bare,
        &[
            "people/lead/withdrawn.jsonl",
            "people/lead/withdrawn.jsonl.sig",
        ],
    );
    lead.verb(directive("Billing code: no network in tests"), NOW + 80);
    let second = (ids(&bare).into_iter()).find(|i| *i != first).unwrap();
    lead.verb(
        Verb::Withdraw {
            packet: second.clone(),
        },
        NOW + 90,
    );
    alice.sync(NOW + 100);
    let gone = |m: &Machine| {
        [&first, &second]
            .iter()
            .all(|id| !live(&m.store, &format!("directive:{id}")))
    };
    assert!(gone(&alice));
    // A replay of the older signed version (its later line lost), then the bytes signed again
    // by Mallory's key, then a truncation.
    hand_commit(&bare, tmp.path(), &[], &older);
    alice.sync(NOW + 110);
    assert!(gone(&alice), "replay");
    let bytes = read_bare(&bare, "people/lead/withdrawn.jsonl");
    let theirs = sign::sign(&key_of(&mallory), &bytes).unwrap();
    hand_commit(
        &bare,
        tmp.path(),
        &[],
        &[(
            "people/lead/withdrawn.jsonl.sig".into(),
            theirs.into_bytes(),
        )],
    );
    hand_commit(
        &bare,
        tmp.path(),
        &[],
        &[("people/lead/withdrawn.jsonl".into(), b"\n".to_vec())],
    );
    alice.sync(NOW + 120);
    assert!(gone(&alice), "truncated");
    rebuild(&alice.team, &alice.store, NOW + 130).unwrap();
    assert!(gone(&alice), "after a rebuild");
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 140);
    assert!(gone(&bob), "a new reader: {:?}", reasons(&report));
}

/// T48-010, T48-014: a packet counts toward the daily cap on the day the reader's head first held
/// its signature: a delete and re-add and a rename on a later day do not count it again, after a
/// rebuild either.
#[test]
fn a_recommit_does_not_count_a_packet_again() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    lead.edit_state(|s| s.max_packets_per_day = Some(1));
    lead.sync(NOW + 60);
    let a = alice.packet("day one", NOW + 3_600);
    publish(&alice.team, &a, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    let path = packet::packet_path("alice", a.built_at, &a.id);
    let sig = format!("{path}.sig");
    delete_and_readd(&bare, tmp.path(), &[&path, &sig]);
    let moved = format!("people/alice/{}/2020/01/{}.json", packet::PACKETS_DIR, a.id);
    rename(
        &bare,
        tmp.path(),
        &[(&path, &moved), (&sig, &format!("{moved}.sig"))],
    );
    let b = alice.packet("day two", NOW + DAY + 3_600);
    publish(&alice.team, &b, NOW + DAY + 3_600).unwrap();
    let report = lead.sync(NOW + DAY + 4_000);
    assert!(live(&lead.store, &ses(&b)), "{:?}", reasons(&report));
    let report = rebuild(&lead.team, &lead.store, NOW + DAY + 5_000).unwrap();
    assert!(
        live(&lead.store, &ses(&a)) && live(&lead.store, &ses(&b)),
        "{:?}",
        reasons(&report)
    );
}

/// T48-015: a team card belongs to its creator (the author of its first verified version) and
/// the leads: a lead's signed edit stands, another member's version is withheld whatever author
/// it names, her withdrawal touches nothing, the creator's own withdrawal ends it.
#[test]
fn a_team_card_belongs_to_its_creator_and_the_leads() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let mallory = member(tmp.path(), &lead, "mallory");
    let id = "0193f000-0000-7000-8000-00000000c0de".to_owned();
    let card = CardFile {
        v: FILE_VERSION,
        id: id.clone(),
        title: "Rotate the billing keys".into(),
        body: String::new(),
        author: alice.account.clone(),
        created: "2025-12-18T10:00:00Z".into(),
        state: "open".into(),
        repository: None,
        labels: vec![],
        assignees: vec![],
        from_session: None,
    };
    let path = format!("cards/{id}.json");
    push_signed(
        &bare,
        tmp.path(),
        signed(&path, json(&card), &key_of(&alice)),
    );
    let mut edited = card.clone();
    edited.state = "closed".into();
    push_signed(
        &bare,
        tmp.path(),
        signed(&path, json(&edited), &key_of(&lead)),
    );
    let key = format!("card:{}/{id}", lead.team.hash);
    let state = |m: &Machine| {
        (m.store.node(&key).unwrap())
            .filter(Node::live)
            .map(|n| (n.author, n.extra["state"].as_str().map(str::to_owned)))
    };
    let alices = Some((Some(alice.account.clone()), Some("closed".to_owned())));
    lead.sync(NOW + 60);
    assert_eq!(state(&lead), alices, "a lead's edit stands");
    // Mallory's version, naming herself and then Alice as the author.
    let mut theirs = card.clone();
    theirs.author = mallory.account.clone();
    push_signed(
        &bare,
        tmp.path(),
        signed(&path, json(&theirs), &key_of(&mallory)),
    );
    let report = lead.sync(NOW + 120);
    assert!(
        reasons(&report).contains(&(path.clone(), "card claimed by acct:github.com/alice".into())),
        "{:?}",
        reasons(&report)
    );
    let mut forged = edited.clone();
    forged.title = "Won't fix".into();
    push_signed(
        &bare,
        tmp.path(),
        signed(&path, json(&forged), &key_of(&mallory)),
    );
    mallory.verb(Verb::Withdraw { packet: id.clone() }, NOW + 130);
    lead.sync(NOW + 180);
    let bob = fresh(tmp.path(), &lead, "bob");
    bob.sync(NOW + 190);
    for m in [&lead, &bob] {
        assert_eq!(state(m), alices);
        let title = m.store.node(&key).unwrap().map(|n| n.label);
        assert_eq!(title.as_deref(), Some("Rotate the billing keys"));
    }
    alice.verb(Verb::Withdraw { packet: id.clone() }, NOW + 200);
    lead.sync(NOW + 240);
    assert_eq!(state(&lead), None, "the creator withdraws it");
}

/// T48-019 (made visible, not decided): a merge commit in the team history is recorded in the
/// state, and so shown by `/team status` and the Team place; a linear history is not.
#[test]
fn a_merge_in_the_team_history_is_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let root = git(&bare, &["rev-parse", "main"]).trim().to_owned();
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    assert!(!lead.state().merged, "a linear history");
    side_merge(
        &bare,
        tmp.path(),
        &root,
        &[vec![("notes.md".into(), b"x".to_vec())]],
    );
    lead.sync(NOW + 5_000);
    assert!(lead.state().merged);
    let bob = fresh(tmp.path(), &lead, "bob");
    bob.sync(NOW + 6_000);
    assert!(bob.state().merged, "a new reader too");
}
