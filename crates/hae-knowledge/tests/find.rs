//! dev-FIND (docs/design/notes/FIND.md): `find` matches what people type. A part of a name finds
//! the whole (`host` → `HostService`), a word prefix of three or more characters finds the word
//! (`pars` → `parser`), ranked exact > part > prefix; Rust calls inside macro arguments are calls;
//! a store of the 0.3.0 format (3) is brought up to 4 cleanly.

use hae_knowledge::*;
use serde_json::json;
use std::path::Path;
use tempfile::TempDir;

fn symbol(key: &str, label: &str) -> NewNode {
    NewNode {
        key: key.into(),
        kind: NodeKind::Symbol,
        label: label.into(),
        text: String::new(),
        origin: Origin::Det,
        source: "tree-sitter".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: 1,
        extra: json!({}),
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn find(store: &dyn Store, text: &str) -> Vec<String> {
    match store
        .answer(
            &Query::Find {
                text: text.into(),
                kinds: Vec::new(),
                limit: Some(50),
                scope: Scope::Project,
            },
            &Seeds::default(),
        )
        .unwrap()
    {
        Answer::Found(f) => {
            // The score falls as the list goes down (the passes are bands of it).
            let scores: Vec<f32> = f.hits.iter().map(|h| h.score).collect();
            assert!(
                scores.windows(2).all(|w| w[0] >= w[1]),
                "{text}: {scores:?}"
            );
            f.hits.into_iter().map(|h| h.label).collect()
        }
        a => panic!("{text}: {a:?}"),
    }
}

/// Near-collisions: whole words, parts, prefixes and look-alikes that must not match.
const LABELS: &[&str] = &[
    "host",
    "HostService",
    "HOST_CONFIG",
    "hostname",
    "ghost",
    "localhost",
    "pars",
    "parser",
    "parse",
    "parseArgs",
    "sparse",
    "export",
    "export_csv",
    "exporter",
    "reexport",
    "HTTPServer",
    "http_server",
    "https_proxy",
];

fn ranking_store() -> (SqliteStore, TempDir) {
    let tmp = TempDir::new().unwrap();
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 1).unwrap();
    let batch = Batch {
        nodes: (LABELS.iter())
            .map(|l| symbol(&format!("sym:src/lib.rs::{l}"), l))
            .collect(),
        ..Batch::default()
    };
    store.apply(batch, 1).unwrap();
    (store, tmp)
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

#[test]
fn exact_then_part_then_prefix() {
    let (s, _tmp) = ranking_store();
    let host = find(&s, "host");
    assert_eq!(host[0], "host", "{host:?}");
    assert_eq!(sorted(host[1..3].to_vec()), ["HOST_CONFIG", "HostService"]);
    assert_eq!(host[3..], ["hostname"]);

    let pars = find(&s, "pars");
    assert_eq!(pars[0], "pars", "{pars:?}");
    assert_eq!(sorted(pars[1..].to_vec()), ["parse", "parseArgs", "parser"]);

    let export = find(&s, "export");
    assert_eq!(export, ["export", "export_csv", "exporter"]);

    let http = find(&s, "http");
    assert_eq!(sorted(http[..2].to_vec()), ["HTTPServer", "http_server"]);
    assert_eq!(http[2..], ["https_proxy"]);
    assert_eq!(
        sorted(find(&s, "server http")),
        ["HTTPServer", "http_server"]
    );

    // The whole name first, ahead of everything its words also match.
    assert_eq!(find(&s, "HostService")[0], "HostService");
    assert_eq!(find(&s, "parseargs"), ["parseArgs"]);
    // Two characters are no prefix; a part is never matched from the middle of a word.
    assert!(find(&s, "ho").is_empty());
    assert!(find(&s, "ost").is_empty());
    assert!(find(&s, "csv").contains(&"export_csv".to_owned()));
}

/// A name still resolves on whole words only, as in 0.3.0: `open` of a part or a prefix is not
/// a guess at the whole.
#[test]
fn a_name_resolves_on_whole_words_only() {
    let (s, _tmp) = ranking_store();
    let open = |name: &str| {
        s.answer(
            &Query::Open {
                name: name.into(),
                limit: None,
            },
            &Seeds::default(),
        )
        .unwrap()
    };
    assert!(matches!(open("HostService"), Answer::Opened(_)));
    assert!(matches!(open("hostna"), Answer::NotFound { .. }));
}

fn config(root: &Path, languages: Vec<Language>) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages,
        exclude: Vec::new(),
        max_files: 1_000,
        max_file_bytes: 1 << 20,
        git: false,
        secrets: Vec::new(),
    }
}

fn build(store: &SqliteStore, cfg: &ExtractConfig) -> Applied {
    store
        .apply(extract_project(cfg, &store.files().unwrap()).unwrap(), 10)
        .unwrap()
}

/// The smthz case: a Swift class `HostService` is found by `host`.
#[test]
fn a_swift_host_service_is_found_by_host() {
    let project = TempDir::new().unwrap();
    let dir = project.path().join("Sources/App");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("HostService.swift"),
        "final class HostService {\n    func start() {}\n}\n",
    )
    .unwrap();
    let root = project.path().canonicalize().unwrap();
    let tmp = TempDir::new().unwrap();
    let store = SqliteStore::open(tmp.path(), &root, 1).unwrap();
    build(&store, &config(&root, vec![Language::Swift]));
    let hits = find(&store, "host");
    assert!(hits.iter().any(|h| h == "HostService"), "{hits:?}");
    // Its file too: an ordinary file is found (`IS 1` in the hidden-file test, FIND.md).
    assert!(hits.iter().any(|h| h == "HostService.swift"), "{hits:?}");
    let hits = find(&store, "service");
    assert!(hits.iter().any(|h| h == "HostService"), "{hits:?}");
}

/// T52-001's class of bug: multi-byte and caseless names and queries never panic, and their
/// parts are found.
#[test]
fn non_ascii_names_do_not_panic() {
    let tmp = TempDir::new().unwrap();
    let store = SqliteStore::open(tmp.path(), Path::new("/proj"), 1).unwrap();
    let labels = [
        "ÜberCafé_größe",
        "日本語Parser",
        "ｈｏｓｔService",
        "naïveBayes",
        "e\u{301}clairCake",
        "🦀crab_rust",
        "İstanbulHost",
        "ǅungla",
        "ﬁleOpen",
        "Ωmega9Δelta",
    ];
    let batch = Batch {
        nodes: (labels.iter().enumerate())
            .map(|(i, l)| symbol(&format!("sym:src/u.rs::n{i}"), l))
            .collect(),
        ..Batch::default()
    };
    store.apply(batch, 1).unwrap();
    for q in [
        "über",
        "cafe",
        "größe",
        "日本語",
        "日本",
        "ｈｏｓｔ",
        "naive",
        "bayes",
        "eclair",
        "cake",
        "🦀",
        "crab",
        "i̇stanbul",
        "host",
        "ǆ",
        "ﬁ",
        "file",
        "ωmega",
        "δelta",
        "9",
        "ü",
        "é",
        "\u{301}",
        "\u{0}",
        "ꙮ",
    ] {
        find(&store, q);
    }
    assert!(find(&store, "größe").contains(&"ÜberCafé_größe".to_owned()));
    assert!(find(&store, "cafe").contains(&"ÜberCafé_größe".to_owned()));
    assert!(find(&store, "bayes").contains(&"naïveBayes".to_owned()));
    assert!(find(&store, "crab").contains(&"🦀crab_rust".to_owned()));
    assert!(find(&store, "pars").contains(&"日本語Parser".to_owned()));
    assert!(find(&store, "host").contains(&"İstanbulHost".to_owned()));
}

const LIB_RS: &str = r#"pub struct HostService;

pub fn open(x: u32) -> u32 {
    x
}

pub fn show() {
    println!("{}", open(1));
}
"#;

/// The FTS table and triggers exactly as 0.3.0 (format 3) wrote them.
const FORMAT_3_FTS: &str = r#"
CREATE VIRTUAL TABLE nodes_fts USING fts5(
  label, text, key UNINDEXED, content='nodes', content_rowid='id',
  tokenize = "unicode61 remove_diacritics 2 tokenchars '_'"
);
CREATE TRIGGER nodes_ai AFTER INSERT ON nodes BEGIN
  INSERT INTO nodes_fts(rowid, label, text, key) VALUES (new.id, new.label, new.text, new.key); END;
CREATE TRIGGER nodes_ad AFTER DELETE ON nodes BEGIN
  INSERT INTO nodes_fts(nodes_fts, rowid, label, text, key) VALUES ('delete', old.id, old.label, old.text, old.key); END;
CREATE TRIGGER nodes_au AFTER UPDATE OF label, text, key ON nodes BEGIN
  INSERT INTO nodes_fts(nodes_fts, rowid, label, text, key) VALUES ('delete', old.id, old.label, old.text, old.key);
  INSERT INTO nodes_fts(rowid, label, text, key) VALUES (new.id, new.label, new.text, new.key); END;
INSERT INTO nodes_fts(nodes_fts) VALUES ('rebuild');
"#;

/// A store as 0.3.0 left it: its schema (no `parts`, the old FTS table), format 3, and no
/// `calls` edge or ref from a macro's arguments (0.3.0 did not read them).
fn to_format_3(dir: &Path) {
    let db = rusqlite::Connection::open(dir.join("core.sqlite")).unwrap();
    db.execute_batch(
        "DROP TRIGGER nodes_ai; DROP TRIGGER nodes_ad; DROP TRIGGER nodes_au; DROP TABLE nodes_fts; \
         ALTER TABLE nodes DROP COLUMN parts;",
    )
    .unwrap();
    db.execute_batch(FORMAT_3_FTS).unwrap();
    db.execute_batch(
        "DELETE FROM edges WHERE relation = 'calls'; DELETE FROM symbol_refs WHERE name = 'open'; \
         UPDATE meta SET value = '3' WHERE key = 'format_version';",
    )
    .unwrap();
}

fn calls_open(store: &SqliteStore) -> bool {
    let show = store.node("sym:src/lib.rs::show").unwrap().unwrap();
    let open = store.node("sym:src/lib.rs::open").unwrap().unwrap();
    (store.edges_of(show.id).unwrap().iter())
        .any(|e| e.src == show.id && e.dst == open.id && e.relation == Relation::Calls)
}

#[test]
fn a_format_3_store_rebuilds_itself_on_the_next_build() {
    let project = TempDir::new().unwrap();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    std::fs::write(project.path().join("src/lib.rs"), LIB_RS).unwrap();
    let root = project.path().canonicalize().unwrap();
    let cfg = config(&root, vec![Language::Rust]);
    let tmp = TempDir::new().unwrap();
    let store = SqliteStore::open(tmp.path(), &root, 1).unwrap();
    build(&store, &cfg);
    // This build reads the call inside `println!`.
    assert!(calls_open(&store));
    assert_eq!(store.take_upgrade_note(), None, "a new store says nothing");
    drop(store);

    to_format_3(tmp.path());
    // A read refuses the older format with a reason, and changes nothing.
    match SqliteStore::open_read_only(tmp.path()) {
        Err(e) => assert!(e.to_string().contains("format 3"), "{e}"),
        Ok(_) => panic!("a format-3 store opened read-only"),
    }
    let store = SqliteStore::open(tmp.path(), &root, 20).unwrap();
    // The line saying why, once.
    let note = store.take_upgrade_note().expect("a note");
    assert!(note.contains("from format 3 to 5"), "{note}");
    // 0.3.1's second step (CHATS-IN-ONTOLOGY.md §10.2) says its reason in the same one line.
    assert!(note.contains("chats are read again"), "{note}");
    assert!(!note.contains('\n'), "one line: {note}");
    assert_eq!(store.take_upgrade_note(), None);
    // The search index is rebuilt at once: every live node is in it, with its name parts.
    assert_eq!(find(&store, "host"), ["HostService"]);
    let n = |sql: &str| -> i64 {
        let db = rusqlite::Connection::open(tmp.path().join("core.sqlite")).unwrap();
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    assert_eq!(
        n("SELECT count(*) FROM nodes_fts"),
        n("SELECT count(*) FROM nodes")
    );
    // The next build reads the Rust file again (nothing changed on disk): the macro's call is
    // back, so no caller is stale; the build after it reads nothing again.
    assert!(!calls_open(&store));
    let applied = build(&store, &cfg);
    assert!(applied.updated > 0, "{applied:?}");
    assert!(calls_open(&store));
    let again = extract_project(&cfg, &store.files().unwrap()).unwrap();
    assert!(
        again.replaces_files.is_empty(),
        "{:?}",
        again.replaces_files
    );
    drop(store);
    // A second open of the updated file migrates nothing and says nothing.
    let store = SqliteStore::open(tmp.path(), &root, 30).unwrap();
    assert_eq!(store.take_upgrade_note(), None);
    assert_eq!(find(&store, "host"), ["HostService"]);
}
