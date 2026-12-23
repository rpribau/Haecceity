//! UID-W4: what the knowledge explorer needs from the store (docs/design/UI-DESIGN-2.md §9.8, rows
//! 1-8, 10, 11), each row on both stores over a copy of `tests/fixtures/proj`: the fixtures under
//! `examples:.`, the commits under `history:.`, document areas nested by folder, dependencies in
//! their own group after the structure, `sizes`/`links`/`within`, `more`, `first_seen_at` and the
//! adding session, label hints on collisions, binary and generated files out of `find`; and the
//! format 1 → 2 migration of the SQLite store (it loses nothing; a failed one leaves the file).

use hae_knowledge::*;
use pretty_assertions::assert_eq;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const MTIME: u64 = 1_700_000_000;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dst = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dst);
        } else {
            std::fs::copy(entry.path(), &dst).unwrap();
            touch(&dst);
        }
    }
}

fn touch(path: &Path) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(MTIME))
        .unwrap();
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    touch(&path);
}

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("proj");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/proj"),
        &root,
    );
    // The web package depends on the root one by name: a `depends_on` link.
    write(
        &root,
        "web/package.json",
        r#"{"name": "fixture-web", "dependencies": {"lodash": "^4", "fixture": "file:.."}}"#,
    );
    // A second crate declaring the root's `serde`: a shared dependency, no link between them.
    write(
        &root,
        "crates/zz/Cargo.toml",
        "[package]\nname = \"zz\"\n[dependencies]\nserde = \"1\"\n",
    );
    let root = root.canonicalize().unwrap();
    (tmp, root)
}

fn config(root: &Path) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: vec![
            Language::Rust,
            Language::TypeScript,
            Language::JavaScript,
            Language::Python,
            Language::Go,
            Language::Bash,
            Language::Markdown,
        ],
        exclude: Vec::new(),
        max_files: 20_000,
        max_file_bytes: 1024 * 1024,
        git: false,
        secrets: Vec::new(),
    }
}

/// Both stores, each built from the fixture at `MTIME` and holding one session that read
/// `src/lib.rs` at `MTIME + 100`.
fn stores(root: &Path) -> (Vec<Box<dyn Store>>, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let sqlite = SqliteStore::open(tmp.path(), root, MTIME).unwrap();
    let stores: Vec<Box<dyn Store>> = vec![Box::new(MemStore::new()), Box::new(sqlite)];
    for s in &stores {
        fill(&**s, root);
    }
    (stores, tmp)
}

fn fill(store: &dyn Store, root: &Path) {
    let built = store
        .apply(extract_project(&config(root), &[]).unwrap(), MTIME)
        .unwrap();
    assert_eq!(built.rejected_items, 0);
    for o in [
        Observation::SessionStarted {
            session: "s1".into(),
            title: None,
            project_root: root.display().to_string(),
            at: MTIME + 100,
        },
        Observation::TurnStarted {
            session: "s1".into(),
            turn: 1,
            prompt: "read the lib".into(),
            at: MTIME + 100,
        },
        Observation::Call {
            session: "s1".into(),
            turn: 1,
            step: 1,
            seq: 1,
            tool: "read".into(),
            class: "read".into(),
            paths: vec!["src/lib.rs".into()],
            changed: Vec::new(),
            refused: Vec::new(),
            programs: Vec::new(),
            command: None,
            exit: "code 0".into(),
            is_error: false,
            at: MTIME + 100,
            child: None,
        },
    ] {
        let mut b = observe(&o, &[]);
        // As the engine does: a call does not restate a `File` node the walk made.
        b.nodes
            .retain(|n| n.kind != NodeKind::File || store.node(&n.key).unwrap().is_none());
        store.apply(b, MTIME + 100).unwrap();
    }
}

fn open(store: &dyn Store, name: &str) -> Opened {
    let q = Query::Open {
        name: name.into(),
        limit: Some(30),
    };
    match store.answer(&q, &Seeds::default()).unwrap() {
        Answer::Opened(o) => o,
        other => panic!("{name}: {other:?}"),
    }
}

fn group_keys(o: &Opened, relation: Relation, outgoing: bool) -> Vec<String> {
    (o.groups.iter())
        .filter(|g| g.relation == relation && g.outgoing == outgoing)
        .flat_map(|g| g.nodes.iter().map(|n| n.key.clone()))
        .collect()
}

/// Rows 1 and 3: the fixture package and document area under `examples:.`, `docs/notes` inside
/// `docs`, the map block grouping the fixtures in one line inside its budget.
#[test]
fn fixtures_go_under_examples_and_document_areas_nest() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    for s in &stores {
        let s = &**s;
        let examples = open(s, "examples:.");
        assert_eq!(examples.node.kind, NodeKind::Examples);
        assert_eq!(examples.node.level, 0);
        let mut inside = group_keys(&examples, Relation::Contains, true);
        inside.sort();
        assert_eq!(
            inside,
            ["docarea:tests/fixtures/demo", "pkg:tests/fixtures/demo"]
        );
        assert_eq!(
            group_keys(&open(s, "docarea:docs"), Relation::Contains, true)
                .into_iter()
                .filter(|k| k.starts_with("docarea:"))
                .collect::<Vec<_>>(),
            ["docarea:docs/notes"]
        );
        // A top-level area has no area above it.
        assert!(open(s, "docarea:docs").parents.is_empty());
        let block = map_block(s, 600).unwrap();
        assert!(block.contains("\nFixtures and examples: 2 packages and document areas"));
        assert!(!block.contains("demo"), "{block}");
        assert!(block.len() <= 600 * 4);
    }
}

/// Row 3: the nesting is recomputed from the live areas on each walk: a folder between two areas
/// that gains a document takes the deeper one, and the old edge expires.
#[test]
fn nesting_follows_new_areas() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    write(&root, "docs/a/b/deep.md", "# Deep\n");
    for s in &stores {
        let s = &**s;
        let b = extract_project(&config(&root), &s.files().unwrap()).unwrap();
        s.apply(b, MTIME + 200).unwrap();
        assert!(
            group_keys(&open(s, "docarea:docs"), Relation::Contains, true)
                .contains(&"docarea:docs/a/b".to_owned())
        );
    }
    write(&root, "docs/a/mid.md", "# Mid\n");
    for s in &stores {
        let s = &**s;
        let b = extract_project(&config(&root), &s.files().unwrap()).unwrap();
        s.apply(b, MTIME + 300).unwrap();
        let parents: Vec<String> = (open(s, "docarea:docs/a/b").parents.iter())
            .map(|p| p.key.clone())
            .collect();
        assert_eq!(parents, ["docarea:docs/a"]);
        assert_eq!(
            s.overview().unwrap().within["docarea:docs/a"],
            "docarea:docs"
        );
    }
}

/// Row 4: a package's modules and files first, then its dependencies as one group.
#[test]
fn dependencies_come_after_the_structure() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    for s in &stores {
        let o = open(&**s, "pkg:web");
        let first: Vec<(Relation, bool, Option<NodeKind>)> = (o.groups.iter())
            .take(2)
            .map(|g| (g.relation, g.outgoing, g.kind))
            .collect();
        assert_eq!(
            first,
            [
                (Relation::Contains, true, None),
                (Relation::Contains, true, Some(NodeKind::Dependency)),
            ]
        );
        assert!(o.groups[0].nodes.iter().all(|n| n.kind == NodeKind::Module));
        let deps: Vec<&str> = o.groups[1].nodes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(deps.len(), 2);
        assert!(deps.contains(&"dep:npm:lodash"), "{deps:?}");
        // The parents are still only what contains the node (no dependency).
        assert!(o.parents.iter().all(|p| p.kind != NodeKind::Dependency));
        let text = query::for_model(&Answer::Opened(o), 6_000);
        assert!(text.contains("-contains-> (dependency) 2 of 2"), "{text}");
    }
}

/// Row 5: sizes per level-0 node, links between them by relation (and `depends_on` by name),
/// and which level-0 node holds which.
#[test]
fn overview_has_sizes_links_and_nesting() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    let mut seen: Vec<Overview> = Vec::new();
    for s in &stores {
        let o = s.overview().unwrap();
        let within: BTreeMap<&str, &str> = (o.within.iter())
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            within,
            BTreeMap::from([
                ("docarea:docs/notes", "docarea:docs"),
                ("docarea:tests/fixtures/demo", "examples:."),
                ("pkg:tests/fixtures/demo", "examples:."),
            ])
        );
        // The demo package: its module and two files (the README's document is its area's).
        assert_eq!(o.sizes["pkg:tests/fixtures/demo"], 3, "{:?}", o.sizes);
        assert!(o.sizes["examples:."] > o.sizes["pkg:tests/fixtures/demo"]);
        assert!(o.sizes["pkg:."] > 30, "{:?}", o.sizes);
        assert_eq!(o.sizes["conv:."], 3, "session, turn, call");
        let link = |from: &str, to: &str, relation: &str| {
            (o.links.iter())
                .find(|l| l.from == from && l.to == to && l.relation == relation)
                .map(|l| l.count)
        };
        assert_eq!(link("conv:.", "pkg:.", "touches"), Some(1));
        assert_eq!(link("pkg:web", "pkg:.", "depends_on"), Some(1));
        // Nothing links a node to itself or comes from a structure edge.
        assert!(o.links.iter().all(|l| l.from != l.to));
        assert!(o.links.iter().all(|l| l.relation != "contains"));
        // `serde` is declared by the root package and by `zz`: importing a shared dependency
        // is no link between the packages.
        assert!(
            o.links.iter().all(|l| l.relation != "imports"),
            "{:?}",
            o.links
        );
        seen.push(o);
    }
    assert_eq!(seen[0], seen[1], "both stores agree");
}

/// Row 6: `more` pages one group in `open`'s order, with the real total.
#[test]
fn more_pages_a_group() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    for s in &stores {
        let s = &**s;
        let all = open(s, "pkg:.").groups[0].clone();
        assert!(all.total >= 9, "{all:?}");
        let more = |offset: u32, limit: u32, kind: Option<NodeKind>| {
            let q = Query::More {
                name: "pkg:.".into(),
                relation: Relation::Contains,
                outgoing: true,
                kind,
                offset,
                limit: Some(limit),
            };
            match s.answer(&q, &Seeds::default()).unwrap() {
                Answer::More(m) => m,
                other => panic!("{other:?}"),
            }
        };
        let page = more(2, 3, None);
        assert_eq!((page.offset, page.group.total), (2, all.total));
        let keys: Vec<&str> = page.group.nodes.iter().map(|n| n.key.as_str()).collect();
        let expected: Vec<&str> = all.nodes[2..5].iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, expected);
        let deps = more(0, 32, Some(NodeKind::Dependency));
        assert_eq!(deps.group.nodes[0].key, "dep:cargo:serde");
        assert!(more(500, 5, None).group.nodes.is_empty());
        let none = Query::More {
            name: "nothing-is-called-this".into(),
            relation: Relation::Calls,
            outgoing: true,
            kind: None,
            offset: 0,
            limit: None,
        };
        assert!(matches!(
            s.answer(&none, &Seeds::default()).unwrap(),
            Answer::NotFound { .. }
        ));
    }
}

/// Row 8: `first_seen_at` is the first insert and stays; `observed_at` moves; a session's nodes
/// carry it; `Applied::added` lists new keys only.
#[test]
fn first_seen_and_the_adding_session() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    for s in &stores {
        let s = &**s;
        let again = extract_project(&config(&root), &[]).unwrap();
        let applied = s.apply(again, MTIME + 500).unwrap();
        assert!(applied.added.is_empty(), "{:?}", applied.added);
        let lib = s.node("file:src/lib.rs").unwrap().unwrap();
        assert_eq!((lib.first_seen_at, lib.observed_at), (MTIME, MTIME + 500));
        assert_eq!(lib.added_session, None, "read from the files");
        let call = s.node("call:s1/1/1").unwrap().unwrap();
        assert_eq!(call.first_seen_at, MTIME + 100);
        assert_eq!(call.added_session.as_deref(), Some("s1"));
        // A file a session wrote: re-extracted for that session.
        write(&root, "src/fresh.rs", "pub fn fresh() {}\n");
        let mut b = extract_files(
            &config(&root),
            &["src/fresh.rs".into()],
            &s.files().unwrap(),
        );
        b.session = Some("s2".into());
        let applied = s.apply(b, MTIME + 600).unwrap();
        assert!(
            applied
                .added
                .contains(&"sym:src/fresh.rs::fresh".to_owned())
        );
        assert!(!applied.added.contains(&"mod:src".to_owned()), "not new");
        let fresh = s.node("sym:src/fresh.rs::fresh").unwrap().unwrap();
        assert_eq!(fresh.added_session.as_deref(), Some("s2"));
        std::fs::remove_file(root.join("src/fresh.rs")).unwrap();
    }
}

/// Row 10: two nodes of one list with the same label get their folder as a hint.
#[test]
fn same_labels_get_their_folder() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    for s in &stores {
        let q = Query::Find {
            text: "README".into(),
            kinds: vec![NodeKind::File],
            limit: None,
            scope: Default::default(),
        };
        let Answer::Found(f) = s.answer(&q, &Seeds::default()).unwrap() else {
            panic!("found");
        };
        let mut shown: Vec<Option<String>> = f.hits.iter().map(|n| n.display.clone()).collect();
        shown.sort();
        assert_eq!(
            shown,
            [
                Some("README.md (.)".to_owned()),
                Some("README.md (tests/fixtures/demo)".to_owned())
            ]
        );
        let text = query::for_human(&Answer::Found(f));
        assert!(text.contains("README.md (tests/fixtures/demo)"), "{text}");
    }
}

/// Row 11: binary and generated files are `File` nodes, out of `find` unless files are asked for.
#[test]
fn binary_and_generated_files_stay_out_of_find() {
    let (_tmp, root) = fixture();
    let (stores, _db) = stores(&root);
    for s in &stores {
        let s = &**s;
        let png = s.node("file:assets/guide.png").unwrap().unwrap();
        assert_eq!(png.extra["binary"], true);
        let min = s.node("file:web/guide.min.js").unwrap().unwrap();
        assert_eq!(min.extra["generated"], true);
        let find = |kinds: Vec<NodeKind>| {
            let q = Query::Find {
                text: "guide".into(),
                kinds,
                limit: Some(30),
                scope: Default::default(),
            };
            let Answer::Found(f) = s.answer(&q, &Seeds::default()).unwrap() else {
                panic!("found");
            };
            f.hits.into_iter().map(|n| n.key).collect::<Vec<_>>()
        };
        let hits = find(Vec::new());
        assert!(hits.contains(&"doc:docs/guide.md".to_owned()), "{hits:?}");
        assert!(
            !hits
                .iter()
                .any(|k| k == "file:assets/guide.png" || k == "file:web/guide.min.js")
        );
        // The symbol inside a generated file is still found; only the file is left out.
        assert!(
            hits.contains(&"sym:web/guide.min.js::guide".to_owned()),
            "{hits:?}"
        );
        let files = find(vec![NodeKind::File]);
        assert!(
            files.contains(&"file:assets/guide.png".to_owned()),
            "{files:?}"
        );
        assert!(files.contains(&"file:web/guide.min.js".to_owned()));
    }
}

// ---- format 1 → 2 ----------------------------------------------------------------------------

fn queries() -> Vec<Query> {
    let open = |name: &str| Query::Open {
        name: name.into(),
        limit: None,
    };
    vec![
        open("pkg:."),
        open("sym:src/lib.rs::Store"),
        open("turn:s1/1"),
        open("examples:."),
        Query::Find {
            text: "store open".into(),
            kinds: Vec::new(),
            limit: None,
            scope: Default::default(),
        },
        Query::Path {
            from: "call:s1/1/1".into(),
            to: "sym:src/lib.rs::Store".into(),
        },
        Query::Recent {
            name: "src/lib.rs".into(),
            limit: None,
        },
    ]
}

fn answers(store: &dyn Store) -> Vec<serde_json::Value> {
    (queries().iter())
        .map(|q| serde_json::to_value(store.answer(q, &Seeds::default()).unwrap()).unwrap())
        .collect()
}

fn sql(dir: &Path, text: &str) {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    db.execute_batch(text).unwrap();
}

fn format(dir: &Path) -> String {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    db.query_row(
        "SELECT value FROM meta WHERE key = 'format_version'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// A current store with the same rows taken back to format 1's shape (format 3's columns and
/// indexes and format 2's two node columns dropped, the version 1), as a 0.3.0-alpha build left it.
fn format_1_store(root: &Path) -> (tempfile::TempDir, Vec<serde_json::Value>, Stats) {
    let tmp = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(tmp.path(), root, MTIME).unwrap();
    fill(&store, root);
    let before = answers(&store);
    let stats = store.stats().unwrap();
    drop(store);
    sql(
        tmp.path(),
        "DROP INDEX nodes_author; DROP INDEX nodes_packet; DROP INDEX edges_trust; \
         DROP INDEX edges_packet; \
         ALTER TABLE nodes DROP COLUMN trust; ALTER TABLE nodes DROP COLUMN author; \
         ALTER TABLE nodes DROP COLUMN packet; ALTER TABLE edges DROP COLUMN trust; \
         ALTER TABLE edges DROP COLUMN author; ALTER TABLE edges DROP COLUMN packet; \
         ALTER TABLE edges DROP COLUMN extra; \
         ALTER TABLE nodes DROP COLUMN first_seen_at; ALTER TABLE nodes DROP COLUMN added_session; \
         UPDATE meta SET value = '1' WHERE key = 'format_version';",
    );
    (tmp, before, stats)
}

#[test]
fn a_format_1_store_migrates_and_answers_the_same() {
    let (_tmp, root) = fixture();
    let (db, before, stats) = format_1_store(&root);
    assert_eq!(format(db.path()), "1");
    let store = SqliteStore::open(db.path(), &root, MTIME + 1).unwrap();
    // 1 → 2 → 3 → 4 in one transaction (TK0, KNOWLEDGE-CORE-2.md §3.4; FIND.md).
    assert_eq!(format(db.path()), "5");
    // Every node, edge and file is there; every query answers as before (`first_seen_at` is
    // `observed_at`, the adding session the session evidence: what this store had written).
    let after = store.stats().unwrap();
    assert_eq!(
        (after.nodes, after.edges, after.files, after.sessions),
        (stats.nodes, stats.edges, stats.files, stats.sessions)
    );
    assert_eq!(answers(&store), before);
    // It keeps working as a format-3 store.
    let b = extract_project(&config(&root), &store.files().unwrap()).unwrap();
    store.apply(b, MTIME + 2).unwrap();
    drop(store);
    let again = SqliteStore::open(db.path(), &root, MTIME + 3).unwrap();
    assert_eq!(again.stats().unwrap().nodes, stats.nodes);
}

#[test]
fn a_failed_migration_leaves_the_format_1_file() {
    let (_tmp, root) = fixture();
    let (db, before, _) = format_1_store(&root);
    // Anything that fails inside the migration's transaction: here a trigger refuses its update.
    sql(
        db.path(),
        "CREATE TRIGGER refuse BEFORE UPDATE ON nodes BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    );
    match SqliteStore::open(db.path(), &root, MTIME + 1) {
        Err(KnowledgeError::Db { .. }) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("the migration cannot have succeeded"),
    }
    assert_eq!(format(db.path()), "1");
    let conn = rusqlite::Connection::open(db.path().join("core.sqlite")).unwrap();
    let columns: i64 = conn
        .query_row(
            "SELECT count(*) FROM pragma_table_info('nodes') \
             WHERE name IN ('first_seen_at', 'added_session', 'trust', 'author', 'packet')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(columns, 0, "the ALTERs were rolled back");
    // No file was set aside: the store is the same file.
    let aside = std::fs::read_dir(db.path())
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().contains("corrupt"));
    assert!(!aside);
    // With the obstacle gone it migrates and answers as before.
    conn.execute_batch("DROP TRIGGER refuse").unwrap();
    drop(conn);
    let store = SqliteStore::open(db.path(), &root, MTIME + 2).unwrap();
    assert_eq!(answers(&store), before);
}

// ---- format 2 → 3 (TK6: upgrade safety) -----------------------------------------------------

/// A current store with the same rows taken back to format 2's shape (format 3's columns and
/// indexes dropped, the version 2), as 0.3.0-alpha before the team layer left it.
fn format_2_store(root: &Path) -> (tempfile::TempDir, Vec<serde_json::Value>, Stats) {
    let tmp = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(tmp.path(), root, MTIME).unwrap();
    fill(&store, root);
    let before = answers(&store);
    let stats = store.stats().unwrap();
    drop(store);
    sql(
        tmp.path(),
        "DROP INDEX nodes_author; DROP INDEX nodes_packet; DROP INDEX edges_trust; \
         DROP INDEX edges_packet; \
         ALTER TABLE nodes DROP COLUMN trust; ALTER TABLE nodes DROP COLUMN author; \
         ALTER TABLE nodes DROP COLUMN packet; ALTER TABLE edges DROP COLUMN trust; \
         ALTER TABLE edges DROP COLUMN author; ALTER TABLE edges DROP COLUMN packet; \
         ALTER TABLE edges DROP COLUMN extra; \
         UPDATE meta SET value = '2' WHERE key = 'format_version';",
    );
    (tmp, before, stats)
}

#[test]
fn a_format_2_store_migrates_once_and_answers_the_same() {
    let (_tmp, root) = fixture();
    let (db, before, stats) = format_2_store(&root);
    assert_eq!(format(db.path()), "2");
    let store = SqliteStore::open(db.path(), &root, MTIME + 1).unwrap();
    assert_eq!(format(db.path()), "5");
    let after = store.stats().unwrap();
    assert_eq!(
        (after.nodes, after.edges, after.files, after.sessions),
        (stats.nodes, stats.edges, stats.files, stats.sessions)
    );
    assert_eq!(answers(&store), before);
    drop(store);
    // Once: a trust the store holds after the migration is not recomputed at the next open.
    sql(
        db.path(),
        "UPDATE nodes SET trust = 'confirmed' WHERE key = 'sym:src/lib.rs::Store'",
    );
    let again = SqliteStore::open(db.path(), &root, MTIME + 2).unwrap();
    assert_eq!(
        again.node("sym:src/lib.rs::Store").unwrap().unwrap().trust,
        Trust::Confirmed,
        "the migration did not run twice"
    );
    let b = extract_project(&config(&root), &again.files().unwrap()).unwrap();
    again.apply(b, MTIME + 3).unwrap();
}

/// A migration interrupted halfway (the process dies with some `ALTER`s done and nothing
/// committed) leaves a file that opens: the half is never seen, the next open migrates whole.
#[test]
fn an_interrupted_migration_leaves_the_file_usable() {
    let (_tmp, root) = fixture();
    let (db, before, _) = format_2_store(&root);
    // The process dies mid-migration: a child (this test binary) aborts inside the transaction.
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "dies_inside_a_migration",
            "--ignored",
            "--nocapture",
        ])
        .env("KC_DIES_IN", db.path().join("core.sqlite"))
        .status()
        .unwrap();
    assert!(!status.success(), "the child aborted");
    assert_eq!(format(db.path()), "2");
    let store = SqliteStore::open(db.path(), &root, MTIME + 1).unwrap();
    assert_eq!(format(db.path()), "5");
    assert_eq!(answers(&store), before);
    assert_eq!(
        store.node("sym:src/lib.rs::Store").unwrap().unwrap().trust,
        Trust::Structural,
        "the half-done update was never seen"
    );
}

/// The child of [`an_interrupted_migration_leaves_the_file_usable`]: half a migration, then the
/// process aborts (no COMMIT, no ROLLBACK, no close).
#[test]
#[ignore = "run by an_interrupted_migration_leaves_the_file_usable as a child process"]
fn dies_inside_a_migration() {
    let Ok(path) = std::env::var("KC_DIES_IN") else {
        return;
    };
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "BEGIN IMMEDIATE; \
         ALTER TABLE nodes ADD COLUMN trust TEXT NOT NULL DEFAULT 'structural'; \
         ALTER TABLE nodes ADD COLUMN author TEXT; \
         UPDATE nodes SET trust = 'proposed';",
    )
    .unwrap();
    std::process::abort();
}
