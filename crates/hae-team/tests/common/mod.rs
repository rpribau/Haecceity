//! Fixtures for the team tests: a bare `file://` repository in a temp dir (git on `PATH`, as the
//! knowledge crate's git tests do) and "machines" (one data directory each). No network.
#![allow(dead_code)]

use hae_knowledge::MemStore;
use hae_team::packet::*;
use hae_team::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 2025-12-18T10:00:00Z.
pub const NOW: u64 = 1_700_042_400;
pub const DAY: u64 = 86_400;

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A bare repository with `main` as its default branch.
pub fn bare(tmp: &Path) -> (PathBuf, String) {
    let dir = tmp.join("remote.git");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "--bare", "-q", "-b", "main"]);
    let url = format!("file://{}", dir.display());
    (dir, url)
}

pub struct Machine {
    pub data: PathBuf,
    pub team: TeamPaths,
    pub account: String,
    pub store: MemStore,
}

impl Machine {
    pub fn new(tmp: &Path, name: &str, remote: &str, account: &str) -> Self {
        let data = tmp.join(name);
        std::fs::create_dir_all(&data).unwrap();
        Self {
            team: TeamPaths::new(&data, remote),
            data,
            account: account.into(),
            store: MemStore::new(),
        }
    }

    pub fn fingerprint(&self) -> String {
        let key = sign::load_key(&self.team.publish_key()).unwrap().unwrap();
        sign::fingerprint(key.public_key())
    }

    pub fn state(&self) -> state::State {
        state::State::load(&self.team).unwrap()
    }

    pub fn edit_state(&self, f: impl FnOnce(&mut state::State)) {
        let mut s = self.state();
        f(&mut s);
        s.save(&self.team).unwrap();
    }

    pub fn sync(&self, now: u64) -> SyncReport {
        sync(&self.team, &self.store, now).unwrap()
    }

    pub fn verb(&self, verb: Verb, now: u64) -> VerbOutcome {
        run_verb(&self.team, &self.account, &verb, now).unwrap()
    }

    pub fn head(&self) -> String {
        git(&self.team.clone_dir(), &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    }

    pub fn origin(&self) -> String {
        git(&self.team.clone_dir(), &["rev-parse", "origin/main"])
            .trim()
            .to_owned()
    }

    /// A packet of this machine (built by hand: the builder has its own tests).
    pub fn packet(&self, title: &str, built_at: u64) -> Packet {
        Packet {
            v: 1,
            id: uuid::Uuid::now_v7().to_string(),
            author: self.account.clone(),
            key: self.fingerprint(),
            level: Level::Work,
            built_at,
            session: PacketSession {
                reference: session_ref(&self.team.hash, title),
                title: title.into(),
                day: day_of(built_at),
                verdict: Some("checked".into()),
            },
            repository: PacketRepository {
                key: "repo:github.com/acme/billing".into(),
                branch: Some("feat/42-export-timeout".into()),
                base: Some("main".into()),
                head: None,
            },
            touched: vec![Touched {
                path: "crates/billing/src/timeout.rs".into(),
                change: Change::Edited,
                symbols: vec!["retry_after".into()],
                more_symbols: 0,
            }],
            commits: vec!["3f9c00000000000000000000000000000000abcd".into()],
            cards: vec![PacketCard {
                key: "card:github.com/acme/billing#42".into(),
                trust: hae_knowledge::Trust::Structural,
                by: "branch".into(),
            }],
            concepts: vec![],
            notes: vec![Note {
                kind: "topic".into(),
                label: "invoice csv export".into(),
                trust: hae_knowledge::Trust::Proposed,
                text: None,
                evidence: vec![],
            }],
        }
    }
}

/// A lead who ran `init`, and a member who joined with the lead key anchored and whom the lead
/// vouched in the roster; both synced.
pub fn team(tmp: &Path) -> (PathBuf, Machine, Machine) {
    let (dir, url) = bare(tmp);
    let lead = Machine::new(tmp, "lead", &url, "acct:github.com/lead");
    repo::init(&lead.team, &lead.account, NOW, None).unwrap();
    let alice = Machine::new(tmp, "alice", &url, "acct:github.com/alice");
    repo::join(&alice.team, &alice.account, "Alice", NOW, None).unwrap();
    let lead_fp = lead.fingerprint();
    alice.edit_state(|s| s.anchors.push(lead_fp));
    let outcome = lead.verb(
        Verb::Roster(roster::RosterVerb::Add {
            login: "alice".into(),
            key: alice.fingerprint(),
        }),
        NOW,
    );
    assert!(matches!(outcome, VerbOutcome::Pushed { .. }), "{outcome:?}");
    (dir, lead, alice)
}

pub fn reasons(report: &SyncReport) -> Vec<(String, String)> {
    report
        .withheld
        .iter()
        .map(|w| (w.file.clone(), w.reason.clone()))
        .collect()
}

/// Commit `files` (path, bytes) straight into the bare repository from a scratch clone, as a
/// hand edit or a hostile member would.
pub fn push_files(bare: &Path, tmp: &Path, files: &[(&str, Vec<u8>)]) {
    let n = std::fs::read_dir(tmp).unwrap().count();
    let scratch = tmp.join(format!("scratch-{n}"));
    git(
        tmp,
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            scratch.to_str().unwrap(),
        ],
    );
    for (path, bytes) in files {
        let full = scratch.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }
    git(&scratch, &["add", "-A"]);
    git(&scratch, &["commit", "-q", "-m", "hand edit"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
}

/// A file and its signature by `key`.
pub fn signed(path: &str, bytes: Vec<u8>, key: &sign::PrivateKey) -> Vec<(String, Vec<u8>)> {
    let sig = sign::sign(key, &bytes).unwrap();
    vec![
        (path.to_owned(), bytes),
        (format!("{path}.sig"), sig.into_bytes()),
    ]
}

pub fn push_signed(bare: &Path, tmp: &Path, files: Vec<(String, Vec<u8>)>) {
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    push_files(bare, tmp, &refs);
}

pub fn json(value: &impl serde::Serialize) -> Vec<u8> {
    let mut b = serde_json::to_vec_pretty(value).unwrap();
    b.push(b'\n');
    b
}

pub fn key_of(m: &Machine) -> sign::PrivateKey {
    sign::load_key(&m.team.publish_key()).unwrap().unwrap()
}
