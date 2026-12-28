//! TK6 measurements (docs/design/notes/TK6.md "Measurements"): not run by the gate. Run with
//! `cargo test --release -p hae-team --test measure -- --ignored --nocapture`.
//! Twenty members publish N packets (1 000, then 10 000) of a realistic shape into a bare
//! `file://` repository; a fresh machine syncs them into a `SqliteStore`. Printed: the build time
//! of one packet, the sync time, the team store's size and rows, the clone's size, with and
//! without the detail rows (retention, audit F12).

mod common;

use std::time::Instant;

use common::*;
use hae_knowledge::{SqliteStore, Store};

use hae_team::packet::*;
use hae_team::*;

const MEMBERS: usize = 20;

fn packet(m: &Machine, login: usize, j: usize, base: u64) -> Packet {
    let repo = ["billing", "ledger", "web", "infra"][j % 4];
    let built_at = base + (j as u64 / 4) * DAY + 3_600 * (j as u64 % 4);
    let touched = (0..5)
        .map(|k| Touched {
            path: format!("src/m{}/f{}.rs", (j * 7 + k) % 40, (j * 13 + k * 3) % 50),
            change: if k == 0 { Change::Edited } else { Change::Read },
            symbols: if k == 0 {
                vec![format!("f{}", j % 300), format!("g{}", j % 170)]
            } else {
                vec![]
            },
            more_symbols: 0,
        })
        .collect();
    Packet {
        v: 1,
        id: format!("019b{login:04x}-{:04x}-7000-8000-{:012x}", j % 0xffff, j),
        author: m.account.clone(),
        key: m.fingerprint(),
        level: Level::Work,
        built_at: built_at - built_at % 3_600,
        session: PacketSession {
            reference: format!("s:{login:04x}{j:012x}"),
            title: format!("Work item {j} of member {login}"),
            day: day_of(built_at),
            verdict: Some("checked".into()),
        },
        repository: PacketRepository {
            key: format!("repo:github.com/acme/{repo}"),
            branch: Some(format!("feat/{}-work", j % 200)),
            base: Some("main".into()),
            head: None,
        },
        touched,
        commits: (0..2)
            .map(|c| format!("{:040x}", (login * 1_000_000 + j * 10 + c) as u128))
            .collect(),
        cards: vec![PacketCard {
            key: format!("card:github.com/acme/{repo}#{}", j % 200),
            trust: hae_knowledge::Trust::Structural,
            by: "branch".into(),
        }],
        concepts: vec![],
        notes: vec![
            Note {
                kind: "topic".into(),
                label: format!("topic {}", j % 50),
                trust: hae_knowledge::Trust::Proposed,
                text: None,
                evidence: vec![],
            },
            Note {
                kind: "decision".into(),
                label: format!("decision {login}/{j}"),
                trust: hae_knowledge::Trust::Proposed,
                text: None,
                evidence: vec![],
            },
        ],
    }
}

fn dir_kib(dir: &std::path::Path) -> u64 {
    fn walk(p: &std::path::Path) -> u64 {
        std::fs::read_dir(p).map_or(0, |d| {
            d.flatten()
                .map(|e| match e.metadata() {
                    Ok(m) if m.is_dir() => walk(&e.path()),
                    Ok(m) => m.len(),
                    Err(_) => 0,
                })
                .sum()
        })
    }
    walk(dir) / 1024
}

fn run(n: usize, detail: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, url) = bare(tmp.path());
    let lead = Machine::new(tmp.path(), "lead", &url, "acct:github.com/lead");
    repo::init(&lead.team, &lead.account, NOW, None).unwrap();
    let members: Vec<Machine> = (0..MEMBERS)
        .map(|i| {
            let m = Machine::new(
                tmp.path(),
                &format!("m{i}"),
                &url,
                &format!("acct:github.com/m{i}"),
            );
            repo::join(&m.team, &m.account, &format!("M{i}"), NOW, None).unwrap();
            lead.verb(
                Verb::Roster(roster::RosterVerb::Add {
                    login: format!("m{i}"),
                    key: m.fingerprint(),
                }),
                NOW,
            );
            m
        })
        .collect();
    let base = NOW + 60;
    let mut files = Vec::new();
    for j in 0..n {
        let i = j % MEMBERS;
        let p = packet(&members[i], i, j / MEMBERS, base);
        let path = packet_path(&format!("m{i}"), p.built_at, &p.id);
        files.extend(signed(&path, json(&p), &key_of(&members[i])));
    }
    let t = Instant::now();
    push_signed(&bare, tmp.path(), files);
    let pushed = t.elapsed();
    let reader = Machine::new(tmp.path(), "reader", &url, "acct:github.com/reader");
    repo::join(&reader.team, &reader.account, "R", NOW, None).unwrap();
    reader.edit_state(|s| {
        s.anchors.push(lead.fingerprint());
        s.detail_days = Some(if detail { 100_000 } else { 0 });
        s.max_packets_per_day = Some(1_000);
    });
    let store_dir = tmp.path().join("reader-store");
    let store = SqliteStore::open(&store_dir, &reader.team.clone_dir(), NOW).unwrap();
    let now = base + (n / MEMBERS) as u64 / 4 * DAY + DAY;
    let t = Instant::now();
    let report = sync_within(
        &reader.team,
        &store,
        now,
        std::time::Duration::from_secs(3_600),
    )
    .unwrap();
    let synced = t.elapsed();
    let stats = store.stats().unwrap();
    let withheld = report.withheld.len();
    // an incremental sync with nothing new
    let t = Instant::now();
    sync(&reader.team, &store, now + 60).unwrap();
    let idle = t.elapsed();
    println!(
        "n={n} detail={detail} applied={} withheld={withheld} push={:.1}s sync={:.1}s idle_sync={:.2}s \
         nodes={} edges={} store_kib={} clone_kib={} nodes_per_1000={:.0}",
        report.applied,
        pushed.as_secs_f64(),
        synced.as_secs_f64(),
        idle.as_secs_f64(),
        stats.nodes,
        stats.edges,
        stats.bytes_on_disk / 1024,
        dir_kib(&reader.team.clone_dir().join(".git")),
        stats.nodes as f64 * 1000.0 / n as f64,
    );
}

#[test]
#[ignore = "a measurement, not a check: see the module doc"]
fn measure() {
    let sizes: Vec<usize> = std::env::var("TK6_SIZES").map_or(vec![1_000, 10_000], |s| {
        s.split(",").map(|n| n.parse().unwrap()).collect()
    });
    for n in sizes {
        run(n, true);
        run(n, false);
    }
}
