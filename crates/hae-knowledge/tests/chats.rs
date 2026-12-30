//! CHATS-IN-ONTOLOGY.md (CH1): the store's format 5 and the chat methods of the `Store` trait.
//! The migration from format 4 (a store turned back into the exact format-4 schema), its
//! failure, the re-read mark, the tombstone in `apply` in both stores, and `MemStore`'s
//! reference bodies of `made` and `forget_session`. Temp dirs only.

use hae_knowledge::*;
use serde_json::json;
use std::path::Path;
use tempfile::TempDir;

fn node(key: &str, kind: NodeKind, label: &str, evidence: Evidence, origin: Origin) -> NewNode {
    NewNode {
        key: key.into(),
        kind,
        label: label.into(),
        text: String::new(),
        origin,
        source: "test".into(),
        confidence: 1.0,
        evidence,
        valid_from: 1_766_200_000,
        extra: json!({}),
        trust: Trust::of(origin),
        author: None,
        packet: None,
    }
}

fn edge(
    src: &str,
    dst: &str,
    relation: Relation,
    evidence: Evidence,
    extra: serde_json::Value,
) -> NewEdge {
    NewEdge {
        src_key: src.into(),
        dst_key: dst.into(),
        relation,
        origin: if relation == Relation::Supports {
            Origin::Model
        } else {
            Origin::Det
        },
        source: "test".into(),
        confidence: 1.0,
        evidence,
        valid_from: 1,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra,
    }
}

fn ses(session: &str) -> Evidence {
    Evidence {
        session: Some(session.into()),
        ..Evidence::default()
    }
}

fn at_turn(session: &str, turn: u32) -> Evidence {
    Evidence {
        session: Some(session.into()),
        turn: Some(turn),
        ..Evidence::default()
    }
}

fn hunk(session: &str, turn: u32, path: &str, start: u32, end: u32) -> Evidence {
    Evidence {
        path: Some(path.into()),
        start: Some(start),
        end: Some(end),
        session: Some(session.into()),
        turn: Some(turn),
        ..Evidence::default()
    }
}

/// A file, a symbol in it, a commit that touches it, and two chats: `s1` (older) changed lines
/// 40-61 and 80 of the file in turn 3 and produced the commit; `s2` (newer) created it in turn
/// 1 and its turn touched the symbol. A model-made decision cites only `s1`'s turn; a note
/// records `s1`'s turn; another decision cites both chats.
fn chats() -> Batch {
    let file = "file:src/timeout.rs";
    let mut b = Batch {
        nodes: vec![
            node(
                file,
                NodeKind::File,
                "timeout.rs",
                Evidence {
                    path: Some("src/timeout.rs".into()),
                    ..Evidence::default()
                },
                Origin::Det,
            ),
            node(
                "sym:src/timeout.rs::retry",
                NodeKind::Symbol,
                "retry",
                Evidence {
                    path: Some("src/timeout.rs".into()),
                    start: Some(40),
                    end: Some(70),
                    ..Evidence::default()
                },
                Origin::Det,
            ),
            node(
                "commit:3f9c1a2",
                NodeKind::Commit,
                "3f9c1a2",
                Evidence::default(),
                Origin::Det,
            ),
            node(
                "conv:.",
                NodeKind::Conversations,
                "Conversations",
                Evidence::default(),
                Origin::Det,
            ),
            node(
                "decision:only-s1",
                NodeKind::Decision,
                "only s1",
                Evidence::default(),
                Origin::Model,
            ),
            node(
                "decision:both",
                NodeKind::Decision,
                "both",
                Evidence::default(),
                Origin::Model,
            ),
            node(
                "mem:note/019b",
                NodeKind::MemoryEntry,
                "Retry three times",
                Evidence::default(),
                Origin::User,
            ),
        ],
        edges: vec![edge(
            "commit:3f9c1a2",
            file,
            Relation::Touches,
            Evidence::default(),
            json!({}),
        )],
        ..Batch::default()
    };
    for (s, at) in [("s1", 1_766_100_000), ("s2", 1_766_200_000)] {
        let mut n = node(
            &format!("ses:{s}"),
            NodeKind::Session,
            &format!("chat {s}"),
            ses(s),
            Origin::Det,
        );
        n.valid_from = at;
        b.nodes.push(n);
        b.edges.push(edge(
            "conv:.",
            &format!("ses:{s}"),
            Relation::Contains,
            ses(s),
            json!({}),
        ));
    }
    b.nodes.push(node(
        "turn:s1/3",
        NodeKind::Turn,
        "fix it",
        at_turn("s1", 3),
        Origin::Det,
    ));
    b.nodes.push(node(
        "call:s1/3/7",
        NodeKind::Call,
        "edit",
        at_turn("s1", 3),
        Origin::Det,
    ));
    b.nodes.push(node(
        "turn:s2/1",
        NodeKind::Turn,
        "add it",
        at_turn("s2", 1),
        Origin::Det,
    ));
    b.nodes.push(node(
        "call:s2/1/1",
        NodeKind::Call,
        "write",
        at_turn("s2", 1),
        Origin::Det,
    ));
    b.nodes.push(node(
        "call:s2/1/2",
        NodeKind::Call,
        "read",
        at_turn("s2", 1),
        Origin::Det,
    ));
    let change = |kind: &str| json!({ CHANGE_KEY: kind });
    b.edges.extend([
        edge(
            "ses:s1",
            "turn:s1/3",
            Relation::Contains,
            at_turn("s1", 3),
            json!({}),
        ),
        edge(
            "turn:s1/3",
            "call:s1/3/7",
            Relation::Contains,
            at_turn("s1", 3),
            json!({}),
        ),
        edge(
            "call:s1/3/7",
            file,
            Relation::Touches,
            hunk("s1", 3, "src/timeout.rs", 40, 61),
            change("edited"),
        ),
        edge(
            "call:s1/3/7",
            file,
            Relation::Touches,
            hunk("s1", 3, "src/timeout.rs", 80, 80),
            change("edited"),
        ),
        edge(
            "ses:s1",
            "commit:3f9c1a2",
            Relation::Produced,
            ses("s1"),
            json!({"how": "made"}),
        ),
        edge(
            "ses:s2",
            "turn:s2/1",
            Relation::Contains,
            at_turn("s2", 1),
            json!({}),
        ),
        edge(
            "call:s2/1/1",
            file,
            Relation::Touches,
            hunk("s2", 1, "src/timeout.rs", 1, 90),
            change("created"),
        ),
        // A read is no change: it never makes the chat a maker of the file.
        edge(
            "call:s2/1/2",
            file,
            Relation::Touches,
            at_turn("s2", 1),
            json!({}),
        ),
        edge(
            "turn:s2/1",
            "sym:src/timeout.rs::retry",
            Relation::Touches,
            hunk("s2", 1, "src/timeout.rs", 41, 60),
            json!({}),
        ),
        edge(
            "decision:only-s1",
            "turn:s1/3",
            Relation::Supports,
            at_turn("s1", 3),
            json!({}),
        ),
        edge(
            "decision:both",
            "turn:s1/3",
            Relation::Supports,
            at_turn("s1", 3),
            json!({}),
        ),
        edge(
            "decision:both",
            "turn:s2/1",
            Relation::Supports,
            at_turn("s2", 1),
            json!({}),
        ),
        edge(
            "mem:note/019b",
            "turn:s1/3",
            Relation::Records,
            Evidence::default(),
            json!({}),
        ),
    ]);
    b
}

fn sqlite(dir: &Path) -> SqliteStore {
    SqliteStore::open(dir, Path::new("/proj"), 10).unwrap()
}

#[test]
fn made_reference_answers_by_word_and_by_line() {
    let store = MemStore::new();
    let applied = store.apply(chats(), 10).unwrap();
    assert_eq!(applied.rejected_items, 0, "{applied:?}");
    let m = store.made("src/timeout.rs", 5).unwrap();
    assert_eq!(m.subject.key, "file:src/timeout.rs");
    let order: Vec<&str> = m.chats.iter().map(|c| c.session.key.as_str()).collect();
    assert_eq!(order, ["ses:s2", "ses:s1"], "newest first");
    assert_eq!(m.chats[1].day, "2025-12-18");
    let s1 = &m.chats[1];
    assert_eq!(s1.turns.len(), 1);
    assert_eq!((s1.turns[0].turn, s1.turns[0].kind.as_str()), (3, "edited"));
    let lines: Vec<(u32, u32)> = s1.turns[0].hunks.iter().map(|h| (h.start, h.end)).collect();
    assert_eq!(lines, [(40, 61), (80, 80)]);
    assert_eq!(s1.commits.len(), 1);
    assert_eq!(
        (s1.commits[0].commit.key.as_str(), s1.commits[0].how),
        ("commit:3f9c1a2", How::Made)
    );
    assert_eq!(m.chats[0].turns[0].kind, "created");
    assert!(m.chats[0].commits.is_empty());
    assert_eq!(m.unknown, None);
    assert_eq!(
        store.made("src/timeout.rs", 1).unwrap().chats.len(),
        1,
        "the limit"
    );

    let m = store.made("sym:src/timeout.rs::retry", 5).unwrap();
    assert_eq!(m.chats.len(), 1);
    assert_eq!(m.chats[0].session.key, "ses:s2");
    assert_eq!(
        (
            m.chats[0].turns[0].hunks[0].start,
            m.chats[0].turns[0].hunks[0].end
        ),
        (41, 60)
    );

    let m = store.made("commit:3f9c1a2", 5).unwrap();
    assert_eq!(m.chats.len(), 1);
    assert_eq!(m.chats[0].commits[0].how, How::Made);

    // Unknown is a sentence, never an empty list alone.
    store
        .apply(
            Batch {
                nodes: vec![node(
                    "file:src/other.rs",
                    NodeKind::File,
                    "other.rs",
                    Evidence::default(),
                    Origin::Det,
                )],
                ..Batch::default()
            },
            11,
        )
        .unwrap();
    let m = store.made("file:src/other.rs", 5).unwrap();
    assert!(m.chats.is_empty());
    assert_eq!(m.unknown.as_deref(), Some(unknown::NO_CHAT));
    assert!(store.made("nothing-of-that-name", 5).is_err());
    // The same through `answer`.
    let a = store
        .answer(
            &Query::Made {
                name: "src/timeout.rs".into(),
                limit: None,
            },
            &Seeds::default(),
        )
        .unwrap();
    assert!(
        matches!(a, Answer::Made(ref m) if m.chats.len() == 2),
        "{a:?}"
    );
}

#[test]
fn forget_reference_deletes_the_chat_and_keeps_the_rest() {
    forget_deletes_the_chat_and_keeps_the_rest(&MemStore::new());
}

/// CH7: the store of record forgets exactly as the reference does.
#[test]
fn sqlite_forget_deletes_the_chat_and_keeps_the_rest() {
    let tmp = TempDir::new().unwrap();
    forget_deletes_the_chat_and_keeps_the_rest(&sqlite(tmp.path()));
}

fn forget_deletes_the_chat_and_keeps_the_rest(store: &dyn Store) {
    store.apply(chats(), 10).unwrap();
    store.mark_session("s1", 1, 1, 10).unwrap();
    store.add_budget("s1", 100).unwrap();
    let before = store.stats().unwrap();
    let f = store.forget_session("s1", 20).unwrap();
    assert_eq!(f.notes_unlinked, 1, "{f:?}");
    for gone in ["ses:s1", "turn:s1/3", "call:s1/3/7", "decision:only-s1"] {
        assert!(
            store.node(gone).unwrap().is_none(),
            "{gone} deleted, not expired"
        );
    }
    for kept in [
        "ses:s2",
        "turn:s2/1",
        "decision:both",
        "mem:note/019b",
        "file:src/timeout.rs",
    ] {
        assert!(
            store.node(kept).unwrap().is_some_and(|n| n.live()),
            "{kept} kept"
        );
    }
    let note = store.node("mem:note/019b").unwrap().unwrap();
    assert!(
        store.edges_of(note.id).unwrap().is_empty(),
        "the note lost its pointer"
    );
    let both = store.node("decision:both").unwrap().unwrap();
    assert_eq!(
        store.edges_of(both.id).unwrap().len(),
        1,
        "one supports edge left"
    );
    let after = store.stats().unwrap();
    assert_eq!(before.nodes - after.nodes, f.nodes);
    assert_eq!(store.session_seen("s1").unwrap(), None);
    assert_eq!(store.budget_used("s1").unwrap(), (0, 0));
    assert!(store.forgotten("s1").unwrap());
    assert!(!store.forgotten("s2").unwrap());
    let m = store.made("src/timeout.rs", 5).unwrap();
    assert_eq!(m.chats.len(), 1, "only s2 is left");
    // §9.4 step 5: a queued observation or a restored session file adds nothing back.
    let replay = observe(
        &Observation::TurnStarted {
            session: "s1".into(),
            turn: 3,
            prompt: "fix it".into(),
            at: 30,
        },
        &[],
    );
    let a = store.apply(replay, 30).unwrap();
    assert_eq!((a.inserted, a.updated), (0, 0), "{a:?}");
    assert!(a.rejected_items > 0);
    assert!(store.node("ses:s1").unwrap().is_none());
    // A batch that mixes chats (a backfill page) keeps the other chat's rows.
    let mut mixed = chats();
    mixed.session = None;
    store.apply(mixed, 31).unwrap();
    assert!(store.node("ses:s1").unwrap().is_none());
    assert!(store.node("turn:s1/3").unwrap().is_none());
    assert!(store.node("ses:s2").unwrap().is_some());
}

/// The same tombstone rule in the store of record.
#[test]
fn sqlite_drops_what_a_forgotten_chat_would_add() {
    let tmp = TempDir::new().unwrap();
    let store = sqlite(tmp.path());
    // CH7: dropping a chat's rows (chats turned off) leaves no tombstone.
    assert_eq!(store.drop_session("s1", 20).unwrap().nodes, 0);
    assert!(!store.forgotten("s1").unwrap());
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    db.execute(
        "INSERT INTO forgotten (session_sha, at) VALUES (?1, 1)",
        [forgotten_sha("s1")],
    )
    .unwrap();
    drop(db);
    assert!(store.forgotten("s1").unwrap());
    let mut mixed = chats();
    mixed.session = None;
    let a = store.apply(mixed, 10).unwrap();
    assert!(a.rejected_items > 0, "{a:?}");
    assert!(store.node("ses:s1").unwrap().is_none());
    assert!(store.node("turn:s1/3").unwrap().is_none());
    assert!(store.node("ses:s2").unwrap().is_some());
    let own = observe(
        &Observation::SessionStarted {
            session: "s1".into(),
            title: None,
            project_root: "/proj".into(),
            at: 1,
        },
        &[],
    );
    store.apply(own, 11).unwrap();
    assert!(store.node("ses:s1").unwrap().is_none());
    // The store keeps a hash of the id, never the id.
    let bytes = std::fs::read(tmp.path().join("core.sqlite")).unwrap();
    let wal = std::fs::read(tmp.path().join("core.sqlite-wal")).unwrap_or_default();
    let needle = forgotten_sha("s1");
    assert!(
        bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
            || wal.windows(needle.len()).any(|w| w == needle.as_bytes())
    );
    // `made` in the store of record (CH3): the forgotten chat is not among the makers.
    let m = store.made("src/timeout.rs", 5).unwrap();
    let chats: Vec<&str> = m.chats.iter().map(|c| c.session.key.as_str()).collect();
    assert_eq!(chats, ["ses:s2"]);
}

/// `[A1]` The re-read mark, the same in both stores: `None` never read, `-1` until a build of
/// this format reads the chat, then its form; `mark_session` keeps it; `clear` drops it.
#[test]
fn the_form_mark_in_both_stores() {
    let tmp = TempDir::new().unwrap();
    let sql = sqlite(tmp.path());
    let mem = MemStore::new();
    for store in [&sql as &dyn Store, &mem] {
        assert_eq!(store.session_form("s1").unwrap(), None);
        store.mark_session_form("s1", form::LONG).unwrap();
        assert_eq!(
            store.session_form("s1").unwrap(),
            None,
            "no row: nothing happens"
        );
        store.mark_session("s1", 2, 3, 10).unwrap();
        assert_eq!(store.session_form("s1").unwrap(), Some(form::UNREAD));
        store.mark_session_form("s1", form::SHORT).unwrap();
        assert_eq!(store.session_form("s1").unwrap(), Some(form::SHORT));
        store.mark_session("s1", 3, 4, 11).unwrap();
        assert_eq!(store.session_seen("s1").unwrap(), Some((3, 4)));
        assert_eq!(
            store.session_form("s1").unwrap(),
            Some(form::SHORT),
            "kept by mark_session"
        );
        store.clear(false).unwrap();
        assert_eq!(store.session_form("s1").unwrap(), None);
    }
}

/// A store as the format-4 build left it: its schema exactly (no `form`, no `forgotten`, no
/// `edges_session`, no `secure-delete` in the search index's config), format 4.
fn to_format_4(dir: &Path) {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    db.execute_batch(
        "DROP TABLE forgotten; DROP INDEX edges_session; \
         ALTER TABLE sessions_seen DROP COLUMN form; \
         DELETE FROM nodes_fts_config WHERE k = 'secure-delete'; \
         UPDATE meta SET value = '4' WHERE key = 'format_version';",
    )
    .unwrap();
}

fn scalar(dir: &Path, sql: &str) -> String {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    db.query_row(sql, [], |r| r.get::<_, rusqlite::types::Value>(0))
        .map(|v| match v {
            rusqlite::types::Value::Integer(i) => i.to_string(),
            rusqlite::types::Value::Text(t) => t,
            rusqlite::types::Value::Null => "null".into(),
            other => format!("{other:?}"),
        })
        .unwrap()
}

const SECURE_DELETE: &str = "SELECT v FROM nodes_fts_config WHERE k = 'secure-delete'";

#[test]
fn a_format_4_store_migrates_to_5_and_says_why_once() {
    let tmp = TempDir::new().unwrap();
    let store = sqlite(tmp.path());
    assert_eq!(store.take_upgrade_note(), None, "a new store says nothing");
    assert_eq!(scalar(tmp.path(), SECURE_DELETE), "1", "a new store has it");
    store.apply(chats(), 10).unwrap();
    store.mark_session("s1", 1, 2, 10).unwrap();
    store.mark_session("s2", 1, 0, 10).unwrap();
    store.mark_session_form("s2", form::SHORT).unwrap();
    drop(store);

    to_format_4(tmp.path());
    // A read refuses the older format with the reason, and changes nothing.
    match SqliteStore::open_read_only(tmp.path()) {
        Err(e) => assert!(e.to_string().contains("format 4"), "{e}"),
        Ok(_) => panic!("a format-4 store opened read-only"),
    }
    assert_eq!(
        scalar(
            tmp.path(),
            "SELECT value FROM meta WHERE key = 'format_version'"
        ),
        "4"
    );

    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 20).unwrap();
    let note = store.take_upgrade_note().expect("the line");
    assert_eq!(
        note,
        "knowledge store updated from format 4 to 5: this project's chats are read again on \
         this build (each turn in its place, and what it changed)"
    );
    assert_eq!(store.take_upgrade_note(), None, "once");
    assert_eq!(
        scalar(
            tmp.path(),
            "SELECT value FROM meta WHERE key = 'format_version'"
        ),
        "5"
    );
    // Every chat is read again by the next build: each row's mark is -1, the counts kept.
    for s in ["s1", "s2"] {
        assert_eq!(store.session_form(s).unwrap(), Some(form::UNREAD), "{s}");
    }
    assert_eq!(store.session_seen("s1").unwrap(), Some((1, 2)));
    assert_eq!(
        scalar(
            tmp.path(),
            "SELECT count(*) FROM sqlite_master WHERE name = 'edges_session'"
        ),
        "1"
    );
    assert_eq!(scalar(tmp.path(), "SELECT count(*) FROM forgotten"), "0");
    assert_eq!(scalar(tmp.path(), SECURE_DELETE), "1");
    // No row was rewritten: the chats' rows answer as before.
    assert!(store.node("turn:s1/3").unwrap().is_some_and(|n| n.live()));
    drop(store);
    // A second open of the format-5 file migrates nothing and says nothing.
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 30).unwrap();
    assert_eq!(store.take_upgrade_note(), None);
    assert!(SqliteStore::open_read_only(tmp.path()).unwrap().is_some());
}

#[test]
fn a_failed_4_to_5_migration_leaves_the_format_4_file() {
    let tmp = TempDir::new().unwrap();
    let store = sqlite(tmp.path());
    store.mark_session("s1", 1, 2, 10).unwrap();
    drop(store);
    to_format_4(tmp.path());
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    // Anything failing inside the step's transaction: a trigger refuses the version's update.
    db.execute_batch(
        "CREATE TRIGGER refuse BEFORE UPDATE ON meta BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    drop(db);
    match SqliteStore::open(tmp.path(), Path::new("/proj"), 20) {
        Err(KnowledgeError::Db { .. }) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("the migration cannot have succeeded"),
    }
    assert_eq!(
        scalar(
            tmp.path(),
            "SELECT value FROM meta WHERE key = 'format_version'"
        ),
        "4"
    );
    assert_eq!(
        scalar(
            tmp.path(),
            "SELECT count(*) FROM pragma_table_info('sessions_seen') WHERE name = 'form'"
        ),
        "0",
        "the ALTER rolled back"
    );
    assert_eq!(
        scalar(
            tmp.path(),
            "SELECT count(*) FROM sqlite_master WHERE name = 'forgotten'"
        ),
        "0"
    );
    let aside = (std::fs::read_dir(tmp.path()).unwrap().flatten())
        .any(|e| e.file_name().to_string_lossy().contains("corrupt"));
    assert!(!aside, "the same file, not set aside");
    let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
    db.execute_batch("DROP TRIGGER refuse").unwrap();
    drop(db);
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 21).unwrap();
    assert_eq!(store.session_form("s1").unwrap(), Some(form::UNREAD));
    assert!(store.take_upgrade_note().is_some());
}

/// CH7 (§9.4, `[A22]`): after `forget_session` no byte of the store's file or its log holds the
/// chat's id, a planted phrase or a planted single word (lower-cased, as the index keeps words),
/// although the turn was written, restated and indexed several times first; another chat's words
/// stay findable.
#[test]
fn sqlite_forget_leaves_no_word_of_the_chat_in_the_file() {
    let tmp = TempDir::new().unwrap();
    let store = sqlite(tmp.path());
    let id = "ses_forget_9f3kq";
    let turn = |text: &str, session: &str| Batch {
        nodes: vec![
            node(
                &format!("ses:{session}"),
                NodeKind::Session,
                "Fix the export",
                ses(session),
                Origin::Det,
            ),
            NewNode {
                text: text.into(),
                ..node(
                    &format!("turn:{session}/1"),
                    NodeKind::Turn,
                    "why does it time out",
                    at_turn(session, 1),
                    Origin::Det,
                )
            },
        ],
        edges: vec![edge(
            &format!("ses:{session}"),
            &format!("turn:{session}/1"),
            Relation::Contains,
            at_turn(session, 1),
            json!({}),
        )],
        ..Batch::default()
    };
    for (n, extra) in ["", " and more", " and more again"].iter().enumerate() {
        let text = format!("retry with the Plantedphrase of the invoice Zqxwordalpha{extra}");
        store.apply(turn(&text, id), 10 + n as u64).unwrap();
    }
    store
        .apply(turn("keep Otherchatword here", "ses_other"), 20)
        .unwrap();
    store.mark_session(id, 1, 1, 20).unwrap();
    let f = store.forget_session(id, 30).unwrap();
    assert!(f.nodes >= 2, "{f:?}");
    for file in ["core.sqlite", "core.sqlite-wal"] {
        let bytes = std::fs::read(tmp.path().join(file)).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes).to_lowercase();
        for planted in [id, "plantedphrase of the invoice", "zqxwordalpha"] {
            assert!(!text.contains(planted), "{planted} in {file}");
        }
    }
    let found = store
        .answer(
            &Query::Find {
                text: "Otherchatword".into(),
                kinds: Vec::new(),
                limit: None,
                scope: Scope::Project,
            },
            &Seeds::default(),
        )
        .unwrap();
    assert!(format!("{found:?}").contains("ses_other"), "{found:?}");
    let gone = store
        .answer(
            &Query::Find {
                text: "Zqxwordalpha".into(),
                kinds: Vec::new(),
                limit: None,
                scope: Scope::Project,
            },
            &Seeds::default(),
        )
        .unwrap();
    assert!(!format!("{gone:?}").contains(id), "{gone:?}");
}

// ---- Going back in a chat (REWIND.md §6.4, RW3) ----

/// Turn `n` of `session`: a prompt and an answer that hold `word`, an edit of `path` with a page, a
/// verdict and a subagent.
fn said_turn(session: &str, n: u32, path: &str, word: &str) -> Vec<Observation> {
    let session = || session.to_owned();
    let call = json!({
        "observation": "call", "session": session(), "turn": n, "step": 1, "seq": n * 10,
        "tool": "edit", "class": "change", "paths": [path], "changed": [], "refused": [],
        "programs": [], "command": format!("echo {word}"), "exit": "", "is_error": false,
        "at": 100, "child": null,
    });
    vec![
        Observation::TurnStarted {
            session: session(),
            turn: n,
            prompt: format!("please {word} it"),
            at: 100,
        },
        serde_json::from_value(call).unwrap(),
        Observation::Change {
            session: session(),
            turn: n,
            seq: n * 10,
            path: path.into(),
            kind: ChangeKind::Edited,
            hunks: vec![],
            blob: None,
            bytes: None,
            at: 100,
        },
        Observation::Child {
            session: session(),
            turn: n,
            seq: n * 10,
            child: format!("{}_kid{n}", session()),
            agent: "explore".into(),
            task: format!("map the {word}"),
            at: 100,
        },
        Observation::Head {
            session: session(),
            turn: n,
            made: vec![format!("{n:040}")],
            at: 100,
        },
        Observation::Verdict {
            session: session(),
            turn: n,
            class: "green".into(),
            summary: format!("the {word} holds"),
            at: 100,
        },
        Observation::TurnFinished {
            session: session(),
            turn: n,
            end: "completed".into(),
            answer: format!("did the {word}"),
            at: 100,
            prompt: format!("please {word} it"),
        },
    ]
}

fn feed(store: &dyn Store, os: &[Observation]) {
    for o in os {
        store.apply(observe(o, &[]), 100).unwrap();
    }
}

fn is_live(store: &dyn Store, key: &str) -> bool {
    store.node(key).unwrap().is_some_and(|n| n.live())
}

/// The same check of both stores; the SQLite one in a folder that lives as long as the check.
fn in_both(check: impl Fn(&dyn Store)) {
    check(&MemStore::new());
    let tmp = TempDir::new().unwrap();
    check(&sqlite(tmp.path()));
}

/// Three turns of a chat, `s1_x` beside it (its id starts the same), and a model's two decisions.
fn three_turns(store: &dyn Store) {
    for id in ["s1", "s1_x"] {
        let started = Observation::SessionStarted {
            session: id.into(),
            title: None,
            project_root: "/p".into(),
            at: 100,
        };
        feed(store, &[started]);
    }
    feed(store, &said_turn("s1", 1, "src/a.rs", "firstword"));
    feed(store, &said_turn("s1", 2, "src/b.rs", "secondword"));
    feed(store, &said_turn("s1", 3, "src/c.rs", "thirdword"));
    feed(store, &said_turn("s1_x", 3, "src/c.rs", "otherword"));
    let mut b = Batch::default();
    for (key, n) in [("decision:kept", 1), ("decision:left", 3)] {
        let evidence = at_turn("s1", n);
        b.nodes.push(node(
            key,
            NodeKind::Decision,
            key,
            evidence.clone(),
            Origin::Model,
        ));
        for to in ["span:src/a.rs:1-2".to_owned(), format!("turn:s1/{n}")] {
            b.edges.push(edge(
                key,
                &to,
                Relation::Supports,
                evidence.clone(),
                json!({}),
            ));
        }
    }
    b.nodes.push(node(
        "span:src/a.rs:1-2",
        NodeKind::Span,
        "src/a.rs:1",
        Evidence::default(),
        Origin::Model,
    ));
    store.apply(b, 100).unwrap();
}

#[test]
fn drop_turns_deletes_the_turn_its_calls_and_its_verdict_in_both_stores() {
    in_both(|store| {
        three_turns(store);
        store.mark_session("s1", 3, 9, 100).unwrap();
        let note = Observation::Note {
            id: "n1".into(),
            text: "Retry three times".into(),
            session: Some("s1".into()),
            turn: Some(3),
            suggested_by: None,
            card: Some("card:t/1".into()),
            at: 100,
        };
        let mut b = observe(&note, &[]);
        b.nodes.push(node(
            "card:t/1",
            NodeKind::Card,
            "Retry",
            Evidence::default(),
            Origin::Det,
        ));
        store.apply(b, 100).unwrap();
        assert!(store.drop_turns("s1", &[2, 3], 4).unwrap() > 0);
        let third = format!("{:040}", 3);
        for n in [2, 3] {
            for gone in [
                format!("turn:s1/{n}"),
                format!("call:s1/{n}/{}", n * 10),
                format!("verdict:s1/{n}"),
                format!("ses:s1_kid{n}"),
            ] {
                assert!(store.node(&gone).unwrap().is_none(), "{gone} stayed");
            }
        }
        assert!(store.node("decision:left").unwrap().is_none());
        for kept in [
            "ses:s1",
            "turn:s1/1",
            "call:s1/1/10",
            "verdict:s1/1",
            "ses:s1_kid1",
            "decision:kept",
            "span:src/a.rs:1-2",
            "turn:s1_x/3",
            "call:s1_x/3/30",
            "ses:s1_x_kid3",
            "file:src/c.rs",
            "mem:note/n1",
        ] {
            assert!(is_live(store, kept), "{kept} went");
        }
        // The commits the turns made are the other chat's only; the first turn's stays.
        let ses = store.node("ses:s1").unwrap().unwrap().id;
        let produced: Vec<i64> = (store.edges_of(ses).unwrap().iter())
            .filter(|e| e.relation == Relation::Produced)
            .map(|e| e.dst)
            .collect();
        let first = store.node(&format!("commit:{:040}", 1)).unwrap().unwrap();
        assert_eq!(produced, [first.id]);
        assert!(is_live(store, &format!("commit:{third}")), "git's own");
        // The note keeps its text, its chat and its card, and names no turn.
        let note = store.node("mem:note/n1").unwrap().unwrap();
        assert_eq!(note.text, "Retry three times");
        assert_eq!(note.evidence.session.as_deref(), Some("s1"));
        assert_eq!(note.evidence.turn, None);
        let links = store.edges_of(note.id).unwrap();
        assert_eq!(links.len(), 1, "{links:?}");
        assert_eq!(
            (links[0].relation, links[0].evidence.turn),
            (Relation::Links, None)
        );
        // Twice is once.
        assert_eq!(store.drop_turns("s1", &[2, 3], 4).unwrap(), 0);
        assert_eq!(store.session_seen("s1").unwrap(), Some((3, 9)));
    });
}

#[test]
fn drop_turns_leaves_no_tombstone_and_the_number_can_be_stored_again() {
    in_both(|store| {
        three_turns(store);
        store.drop_turns("s1", &[3], 4).unwrap();
        assert!(!store.forgotten("s1").unwrap());
        feed(store, &said_turn("s1", 3, "src/d.rs", "newword"));
        let turn = store.node("turn:s1/3").unwrap().unwrap();
        assert!(turn.live() && turn.text.contains("newword"), "{turn:?}");
        assert!(is_live(store, "call:s1/3/30") && is_live(store, "verdict:s1/3"));
        let made = store.made("src/c.rs", 5).unwrap();
        assert_eq!(made.chats.len(), 1, "only s1_x changed it: {made:?}");
    });
}

#[test]
fn drop_turns_takes_the_msg_rows_from_the_cut_on() {
    in_both(|store| {
        three_turns(store);
        let mut b = Batch::default();
        for n in [3, 4, 11] {
            let evidence = Evidence {
                message: Some(n),
                ..at_turn("s1", 1)
            };
            let key = format!("msg:s1/{n}");
            b.nodes.push(node(
                &key,
                NodeKind::Message,
                "a message",
                evidence,
                Origin::Det,
            ));
        }
        // No turn is named: a message past the cut is enough.
        b.nodes.push(node(
            "fact:late",
            NodeKind::Fact,
            "late",
            Evidence {
                message: Some(4),
                ..ses("s1")
            },
            Origin::Det,
        ));
        store.apply(b, 100).unwrap();
        store.drop_turns("s1", &[], 4).unwrap();
        for gone in ["msg:s1/4", "msg:s1/11", "fact:late"] {
            assert!(store.node(gone).unwrap().is_none(), "{gone} stayed");
        }
        for kept in ["msg:s1/3", "turn:s1/3"] {
            assert!(is_live(store, kept), "{kept} went");
        }
    });
}

#[test]
fn drop_turns_leaves_no_said_text_in_the_search_index() {
    let tmp = TempDir::new().unwrap();
    let store = sqlite(tmp.path());
    three_turns(&store);
    let held = |word: &str| -> bool {
        // The index's own pages, not what a query lets through.
        let c = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
        let mut rows = c.prepare("SELECT block FROM nodes_fts_data").unwrap();
        let blocks: Vec<Vec<u8>> = (rows.query_map([], |r| r.get(0)).unwrap())
            .collect::<Result<_, _>>()
            .unwrap();
        blocks
            .iter()
            .any(|b| b.windows(word.len()).any(|w| w == word.as_bytes()))
    };
    // The index keeps a word after the letters it shares with the one before it.
    assert!(held("rdword") && held("ondword"));
    store.drop_turns("s1", &[3], 4).unwrap();
    assert!(!held("rdword"), "the index still holds the word");
    assert!(held("ondword"));
    let found = store
        .answer(
            &Query::Find {
                text: "thirdword".into(),
                kinds: Vec::new(),
                limit: None,
                scope: Scope::Project,
            },
            &Seeds::default(),
        )
        .unwrap();
    assert!(!format!("{found:?}").contains("s1/3"), "{found:?}");
}
