//! T48 retest (after T48A/T48B): attacks on the structure of the fixes, each failing today and
//! ignored with its bug id (docs/bugs/T48-013.md …). `file://` bare repositories only.

mod common;

use common::*;
use hae_knowledge::{Node, Store};
use hae_team::directive::{NewDirective, Priority};
use hae_team::roster::RosterVerb;
use hae_team::*;
use std::path::Path;

fn live(store: &dyn Store, key: &str) -> bool {
    store.node(key).unwrap().is_some_and(|n| n.live())
}

fn ses(p: &packet::Packet) -> String {
    format!("ses:{}", p.session.reference)
}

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

fn scratch(bare: &Path, tmp: &Path) -> std::path::PathBuf {
    let dir = tmp.join(format!("hand-{}", std::fs::read_dir(tmp).unwrap().count()));
    git(
        tmp,
        &["clone", "-q", bare.to_str().unwrap(), dir.to_str().unwrap()],
    );
    dir
}

/// Unsigned: `git rm` of `path`, commit, the same bytes back, commit, push. The bytes at the
/// head are unchanged; only the commit that last introduced them moves.
fn recommit(bare: &Path, tmp: &Path, path: &str) {
    let dir = scratch(bare, tmp);
    git(&dir, &["rm", "-q", "--", path]);
    git(&dir, &["commit", "-q", "-m", "tidy"]);
    git(&dir, &["checkout", "HEAD~1", "--", path]);
    git(&dir, &["commit", "-q", "-m", "tidy back"]);
    git(&dir, &["push", "-q", "origin", "HEAD:main"]);
}

/// Unsigned: overwrite `path` with `bytes`, commit, push.
fn overwrite(bare: &Path, tmp: &Path, path: &str, bytes: &[u8]) {
    let dir = scratch(bare, tmp);
    std::fs::write(dir.join(path), bytes).unwrap();
    git(&dir, &["commit", "-q", "-am", "fix formatting"]);
    git(&dir, &["push", "-q", "origin", "HEAD:main"]);
}

fn directive_path(bare: &Path) -> String {
    git(bare, &["ls-tree", "-r", "--name-only", "main"])
        .lines()
        .find(|l| l.starts_with("team/directives/") && l.ends_with(".md"))
        .expect("a directive")
        .to_owned()
}

fn id_of(path: &str) -> String {
    path.trim_start_matches("team/directives/")
        .trim_end_matches(".md")
        .to_owned()
}

fn new_directive(title: &str) -> Verb {
    Verb::Directive(NewDirective {
        title: title.into(),
        body: "Use the fake clock.".into(),
        applies_to: vec!["team".into()],
        priority: Priority::Normal,
        valid_from: None,
        valid_to: None,
        supersedes: None,
    })
}

/// T48-013: an unsigned overwrite of a lead's `withdrawn.jsonl` (any member, `git commit -a`)
/// leaves the head's version unsigned; a reader who joins after it, or any reader after
/// `hae team rebuild`, reads only that version, so the lead's retraction is lost and the
/// withdrawn directive is back in the agent's block. T48A: "a withdrawn record never comes back".
#[test]
fn t48_013_an_unsigned_overwrite_brings_a_withdrawn_directive_back() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    lead.verb(new_directive("Billing code: no sleeps in tests"), NOW + 60);
    let id = id_of(&directive_path(&bare));
    lead.verb(Verb::Withdraw { packet: id.clone() }, NOW + 120);
    alice.sync(NOW + 180);
    let key = format!("directive:{id}");
    assert!(!live(&alice.store, &key), "retracted");
    overwrite(&bare, tmp.path(), "people/lead/withdrawn.jsonl", b"\n");
    alice.sync(NOW + 240);
    rebuild(&alice.team, &alice.store, NOW + 300).unwrap();
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 360);
    assert!(
        !live(&alice.store, &key) && !live(&bob.store, &key),
        "a withdrawn directive is live again (alice after a rebuild: {}, bob: {}): {:?}",
        live(&alice.store, &key),
        live(&bob.store, &key),
        reasons(&report)
    );
}

/// T48-013, the other direction: an unsigned overwrite of a lead's directive file retracts it
/// for a reader who joins after it (and after a rebuild), as the removal did before T48A.
#[test]
fn t48_013_an_unsigned_overwrite_retracts_a_directive_for_a_new_reader() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, _alice) = team(tmp.path());
    lead.verb(new_directive("Billing code: no sleeps in tests"), NOW + 60);
    let path = directive_path(&bare);
    let key = format!("directive:{}", id_of(&path));
    overwrite(&bare, tmp.path(), &path, b"x");
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 120);
    assert!(
        live(&bob.store, &key),
        "an unsigned overwrite retracted the lead's directive: {:?}",
        reasons(&report)
    );
}

/// T48-014: the commit a file "was introduced at" is the newest commit that wrote its bytes
/// (`History::introduced`), and a `git rm` plus a restore of the same bytes is unsigned. Mallory
/// publishes a packet naming Alice's `session.ref` (withheld: Alice's row came first), then
/// re-commits Alice's `.sig` unchanged: Alice's packet is now "introduced later", the retried
/// packet of Mallory's wins, and Alice's row is expired and becomes Mallory's, on a reader who
/// had applied Alice's first.
#[test]
fn t48_014_a_recommitted_signature_hands_a_session_row_to_another_member() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let mallory = member(tmp.path(), &lead, "mallory");
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    let mut q = mallory.packet("alice broke the export", NOW + 7_200);
    q.session.reference = p.session.reference.clone();
    publish(&mallory.team, &q, NOW + 7_200).unwrap();
    let report = lead.sync(NOW + 8_000);
    assert!(
        reasons(&report)
            .iter()
            .any(|(_, why)| why.starts_with("session claimed")),
        "{:?}",
        reasons(&report)
    );
    let sig = format!("{}.sig", packet::packet_path("alice", p.built_at, &p.id));
    recommit(&bare, tmp.path(), &sig);
    lead.sync(NOW + 9_000);
    let row: Option<Node> = lead.store.node(&ses(&p)).unwrap().filter(Node::live);
    let (author, label) = row.map(|r| (r.author, r.label)).unzip();
    assert_eq!(
        author.flatten().as_deref(),
        Some("acct:github.com/alice"),
        "alice's session row went to another member after an unsigned re-commit: {label:?}"
    );
}

/// T48-014, the packet id: Mallory signs a packet of her own under Alice's id (withheld,
/// "claimed by alice"), re-commits Alice's `.sig` unchanged, and withdraws "her" packet: the
/// withdrawal expires every row carrying the id, Alice's record included, for good.
#[test]
fn t48_014_a_recommitted_signature_lets_a_member_withdraw_anothers_packet() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let mallory = member(tmp.path(), &lead, "mallory");
    let p = alice.packet("Fix the invoice export timeout", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.sync(NOW + 4_000);
    let mut copy = mallory.packet("mine", NOW + 3_600);
    copy.id = p.id.clone();
    publish(&mallory.team, &copy, NOW + 4_200).unwrap();
    let sig = format!("{}.sig", packet::packet_path("alice", p.built_at, &p.id));
    recommit(&bare, tmp.path(), &sig);
    lead.sync(NOW + 4_500);
    assert!(
        live(&lead.store, &ses(&p)),
        "still alice's before the withdrawal"
    );
    mallory.verb(
        Verb::Withdraw {
            packet: p.id.clone(),
        },
        NOW + 4_600,
    );
    let report = lead.sync(NOW + 5_000);
    assert!(
        live(&lead.store, &ses(&p)),
        "alice's record was withdrawn by mallory: {:?}",
        reasons(&report)
    );
}

/// T48-014, a window: a packet Alice's old key signed before her rotation is withheld (`key not
/// valid at the file's time`) once any member re-commits its `.sig`, for a reader who joins
/// after it and after a rebuild.
#[test]
fn t48_014_a_recommitted_signature_moves_a_record_out_of_its_keys_window() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let p = alice.packet("before the rotation", NOW + 3_600);
    publish(&alice.team, &p, NOW + 3_600).unwrap();
    lead.verb(
        Verb::Roster(RosterVerb::RetireKey {
            fingerprint: alice.fingerprint(),
        }),
        NOW + DAY,
    );
    let sig = format!("{}.sig", packet::packet_path("alice", p.built_at, &p.id));
    recommit(&bare, tmp.path(), &sig);
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 2 * DAY);
    assert!(
        live(&bob.store, &ses(&p)),
        "a record signed inside its key's window was withheld: {:?}",
        reasons(&report)
    );
}

/// T48-015: `cards/<id>.json` is "one author each" (KNOWLEDGE-CORE-2 §7.1, the repository
/// layout), but the reader takes whatever signed version is at the head: any member overwrites
/// Alice's team card with one of her own (her key, her account as `author`) and owns it: title,
/// body, author, and then her withdrawal expires it.
#[test]
fn t48_015_a_member_takes_over_a_team_card() {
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
    lead.sync(NOW + 60);
    let key = format!("card:{}/{id}", lead.team.hash);
    let author = |m: &Machine| {
        m.store
            .node(&key)
            .unwrap()
            .filter(Node::live)
            .and_then(|n| n.author)
    };
    assert_eq!(author(&lead).as_deref(), Some("acct:github.com/alice"));
    let mut theirs = card.clone();
    theirs.title = "Won't fix".into();
    theirs.author = mallory.account.clone();
    push_signed(
        &bare,
        tmp.path(),
        signed(&path, json(&theirs), &key_of(&mallory)),
    );
    lead.sync(NOW + 120);
    assert_eq!(
        author(&lead).as_deref(),
        Some("acct:github.com/alice"),
        "another member's signed overwrite took alice's team card"
    );
}

// ---- Second retest (after T48A pass 2): the parallel-branch residual, docs/bugs/T48-019.md ----

fn read_main(bare: &Path, path: &str) -> Vec<u8> {
    let out = std::process::Command::new("git")
        .args(["show", &format!("main:{path}")])
        .current_dir(bare)
        .output()
        .unwrap();
    assert!(out.status.success(), "{path}");
    out.stdout
}

/// Unsigned: one commit of `files` on a branch forked at `base`, merged with `main` and pushed
/// as `main`. `branch_first`: the branch is the merge's first parent (`git merge origin/main`
/// from the branch, then a fast-forward push), which puts its commit before everything `main`
/// gained since `base` in git's `--topo-order` walk; else `main` is the first parent.
fn merge_from(
    bare: &Path,
    tmp: &Path,
    base: &str,
    files: &[(String, Vec<u8>)],
    branch_first: bool,
) {
    let dir = scratch(bare, tmp);
    git(&dir, &["checkout", "-q", "-b", "side", base]);
    for (path, bytes) in files {
        let full = dir.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "side"]);
    let merge = [
        "-c",
        "merge.directoryRenames=false",
        "merge",
        "-q",
        "--no-ff",
        "--no-edit",
    ];
    if branch_first {
        git(&dir, &[&merge[..], &["origin/main"]].concat());
    } else {
        git(&dir, &["checkout", "-q", "main"]);
        git(&dir, &[&merge[..], &["side"]].concat());
    }
    git(&dir, &["push", "-q", "origin", "HEAD:main"]);
}

/// T48-019 (a): "a replay of an older signed version changes nothing" holds on a linear history
/// only. On one with merges, any member re-commits the NEWER signed version (the lead's close of
/// Alice's team card, bytes and signature as they are) on a branch forked before the older one
/// and merges it as the first parent: for a reader that clones after it, the newer record's
/// first commit is now the older one's predecessor in git's walk, so the older record stands
/// (the card is open again). No key, no signature; the head's bytes do not change.
#[test]
#[ignore = "T48-019"]
fn t48_019_a_merge_rolls_a_lead_edit_back_for_a_new_reader() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let _mallory = member(tmp.path(), &lead, "mallory");
    let root = git(&bare, &["rev-parse", "main"]).trim().to_owned();
    let id = "0193f000-0000-7000-8000-00000000c0df".to_owned();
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
    let mut closed = card.clone();
    closed.state = "closed".into();
    push_signed(
        &bare,
        tmp.path(),
        signed(&path, json(&closed), &key_of(&lead)),
    );
    let key = format!("card:{}/{id}", lead.team.hash);
    let state = |m: &Machine| {
        (m.store.node(&key).unwrap())
            .filter(Node::live)
            .and_then(|n| n.extra["state"].as_str().map(str::to_owned))
    };
    lead.sync(NOW + 60);
    assert_eq!(state(&lead).as_deref(), Some("closed"));
    // Mallory: the lead's own bytes and signature, on a branch forked before Alice's card.
    let sig = format!("{path}.sig");
    let newer = vec![
        (path.clone(), read_main(&bare, &path)),
        (sig.clone(), read_main(&bare, &sig)),
    ];
    merge_from(&bare, tmp.path(), &root, &newer, true);
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + 120);
    assert_eq!(
        state(&bob).as_deref(),
        Some("closed"),
        "a new reader stands at the older version: {:?}",
        reasons(&report)
    );
}

/// T48-019 (b): windows fail closed (T48A deviation 8), so the same unsigned merge ENDS honest
/// records: the retiring roster's bytes re-committed on a branch forked before a directive the
/// first lead signed while its key was live withhold that directive (`key not valid at the
/// file's time`) for every reader that clones after the merge and for any reader that rebuilds.
/// No signed act can reopen it; only rewriting the history removes the merge.
#[test]
#[ignore = "T48-019"]
fn t48_019_a_merge_ends_a_retired_leads_directive_for_new_readers_and_rebuilds() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, lead, alice) = team(tmp.path());
    let lead2 = Machine::new(
        tmp.path(),
        "lead2",
        &lead.team.remote,
        "acct:github.com/lead2",
    );
    repo::join(&lead2.team, &lead2.account, "Lead Two", NOW, None).unwrap();
    let k2 = key_of(&lead2);
    lead.verb(
        Verb::Roster(RosterVerb::AddLead {
            account: lead2.account.clone(),
            key: KeyEntry {
                fingerprint: lead2.fingerprint(),
                public: Some(k2.public_key().to_openssh().unwrap()),
                since: NOW,
                until: None,
            },
        }),
        NOW + 60,
    );
    let root = git(&bare, &["rev-parse", "main"]).trim().to_owned();
    lead.verb(
        new_directive("Billing code: no sleeps in tests"),
        NOW + 3_600,
    );
    let key = format!("directive:{}", id_of(&directive_path(&bare)));
    lead2.verb(
        Verb::Roster(RosterVerb::RetireKey {
            fingerprint: lead.fingerprint(),
        }),
        NOW + DAY,
    );
    alice.sync(NOW + DAY + 10);
    assert!(live(&alice.store, &key), "signed while the key was live");
    // Alice is an ordinary member: the retiring roster as it is, on a branch forked earlier.
    let roster = ["team/roster.json", "team/roster.json.sig"]
        .map(|p| (p.to_owned(), read_main(&bare, p)))
        .to_vec();
    merge_from(&bare, tmp.path(), &root, &roster, false);
    alice.sync(NOW + DAY + 20);
    assert!(live(&alice.store, &key), "the reader that applied it");
    let bob = fresh(tmp.path(), &lead, "bob");
    let report = bob.sync(NOW + DAY + 30);
    let rebuilt = rebuild(&alice.team, &alice.store, NOW + DAY + 40).unwrap();
    assert!(
        live(&bob.store, &key) && live(&alice.store, &key),
        "an unsigned merge ended the directive (new reader: {}, after a rebuild: {}): {:?} {:?}",
        live(&bob.store, &key),
        live(&alice.store, &key),
        reasons(&report),
        reasons(&rebuilt)
    );
}
