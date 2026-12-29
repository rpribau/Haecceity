//! AT3b (docs/design/ATTACH-STEER-IMAGES.md §6.3, `[A22]`): `files_under` and `folder_facts`, the
//! store of record against `MemStore`, the reference.

use hae_knowledge::*;
use serde_json::json;
use std::time::{Duration, Instant};

fn node(key: &str, kind: NodeKind, label: &str, path: Option<&str>, line: u32) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "test".into(),
        confidence: 1.0,
        evidence: Evidence {
            path: path.map(Into::into),
            start: Some(line),
            ..Evidence::default()
        },
        valid_from: 1,
        extra: json!({ "ecosystem": "rust" }),
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation, at: u64, chat: Option<&str>) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: Origin::Det,
        source: "test".into(),
        confidence: 1.0,
        evidence: Evidence {
            session: chat.map(Into::into),
            ..Evidence::default()
        },
        valid_from: at,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: json!({}),
    }
}

const DAY: u64 = 86_400;

fn batch() -> Batch {
    let mut b = Batch::default();
    // `a-b` and `a0` sort around `a/`: neither is below `a`.
    let paths = [
        "a-b/x.rs",
        "a/README.md",
        "a/deep/GUIDE.md",
        "a/one.rs",
        "a/two.rs",
        "a0.rs",
    ];
    for p in paths {
        b.seen_files.push(FileSeen {
            path: p.into(),
            sha256: "0".into(),
            bytes: p.len() as u64,
            mtime: 1,
            language: None,
        });
        b.nodes
            .push(node(&format!("file:{p}"), NodeKind::File, p, Some(p), 1));
    }
    for (key, label) in [
        ("pkg:a", "alpha"),
        ("pkg:a/deep", "deep"),
        ("pkg:a-b", "no"),
    ] {
        b.nodes.push(node(key, NodeKind::Package, label, None, 1));
    }
    for (path, title) in [("a/README.md", "Alpha"), ("a/deep/GUIDE.md", "Guide")] {
        b.nodes.push(node(
            &format!("doc:{path}"),
            NodeKind::Document,
            title,
            Some(path),
            1,
        ));
        for (i, h) in [title, "Setup", "Use", "More"].iter().enumerate() {
            let key = format!("head:{path}#{h}");
            b.nodes.push(node(
                &key,
                NodeKind::Heading,
                h,
                Some(path),
                i as u32 * 10 + 1,
            ));
        }
    }
    for i in 0..7u64 {
        let c = format!("commit:{i}");
        b.nodes
            .push(node(&c, NodeKind::Commit, &format!("change {i}"), None, 1));
        b.edges
            .push(edge(&c, "file:a/one.rs", Relation::Touches, i * DAY, None));
    }
    b.edges.push(edge(
        "commit:6",
        "file:a/two.rs",
        Relation::Touches,
        6 * DAY,
        None,
    ));
    b.edges.push(edge(
        "commit:0",
        "file:a0.rs",
        Relation::Touches,
        90 * DAY,
        None,
    ));
    // A chat's change on day 9, twice; and a read on day 20, which is no change.
    for (call, at, change) in [
        ("1", 9 * DAY, true),
        ("2", 9 * DAY + 5, true),
        ("3", 20 * DAY, false),
    ] {
        let key = format!("call:s/{call}");
        b.nodes.push(node(&key, NodeKind::Call, "edit", None, 1));
        let mut e = edge(&key, "file:a/two.rs", Relation::Touches, at, Some("s"));
        if change {
            e.extra = json!({ CHANGE_KEY: "edited" });
        }
        b.edges.push(e);
    }
    b.sort();
    b
}

fn told(store: &dyn Store, dir: &str) -> serde_json::Value {
    let f = store
        .folder_facts(dir, Instant::now() + Duration::from_secs(60))
        .unwrap()
        .unwrap();
    json!({
        "files": store.files_under(dir).unwrap(),
        "packages": f.packages.iter().map(|n| &n.key).collect::<Vec<_>>(),
        "connected": f.connected.iter().map(|(n, k)| (&n.key, k)).collect::<Vec<_>>(),
        "headings": f.headings.iter().map(|n| &n.key).collect::<Vec<_>>(),
        "changes": f.changes.iter()
            .map(|c| (c.at, c.commit.as_ref().map(|n| &n.label))).collect::<Vec<_>>(),
    })
}

#[test]
fn both_stores_say_the_same_of_a_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let sql = SqliteStore::open(tmp.path(), tmp.path(), 1).unwrap();
    sql.apply(batch(), 1).unwrap();
    let mem = MemStore::new();
    mem.apply(batch(), 1).unwrap();
    for dir in ["", "a", "a/deep", "none"] {
        assert_eq!(told(&sql, dir), told(&mem, dir), "{dir:?}");
    }
    assert_eq!(
        told(&sql, "a"),
        json!({
            "files": [["a/README.md", 11], ["a/deep/GUIDE.md", 15], ["a/one.rs", 8], ["a/two.rs", 8]],
            "packages": ["pkg:a", "pkg:a/deep"],
            "connected": [["file:a/one.rs", 7], ["file:a/two.rs", 4], ["file:a/README.md", 0],
                          ["file:a/deep/GUIDE.md", 0]],
            // The title is not repeated, and one document gives two headings at most.
            "headings": ["head:a/README.md#Setup", "head:a/README.md#Use",
                         "head:a/deep/GUIDE.md#Setup", "head:a/deep/GUIDE.md#Use"],
            // One line for the chat's day, none for its read; five in all.
            "changes": [[9 * DAY + 5, null], [6 * DAY, "change 6"], [5 * DAY, "change 5"],
                        [4 * DAY, "change 4"], [3 * DAY, "change 3"]],
        })
    );
    let past = Instant::now();
    assert!(sql.folder_facts("a", past).unwrap().is_none());
    assert!(mem.folder_facts("a", past).unwrap().is_none());
}

/// Both read the last commit while another connection holds the write lock, and the store file's
/// writer is not waited for.
#[test]
fn a_folder_is_read_while_a_write_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let sql = SqliteStore::open(tmp.path(), tmp.path(), 1).unwrap();
    sql.apply(batch(), 1).unwrap();
    let before = told(&sql, "a");
    let writer = rusqlite::Connection::open(sql.path().unwrap()).unwrap();
    writer
        .execute_batch("BEGIN IMMEDIATE; DELETE FROM files;")
        .unwrap();
    let started = Instant::now();
    assert_eq!(told(&sql, "a"), before);
    assert!(started.elapsed() < Duration::from_secs(2));
    writer.execute_batch("ROLLBACK").unwrap();
}
