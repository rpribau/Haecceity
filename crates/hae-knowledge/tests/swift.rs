//! dev-SWIFT: Swift as the eighth language. `tests/fixtures/swiftpm` is a SwiftPM package with
//! invented names (a library target, an executable target at an explicit `path:`, a test target,
//! one external dependency, a protocol, an extension, an actor, nested types, a call across
//! files); the batch goes into a `SqliteStore` and is asked through `open`, `find`, `more` and
//! `path`. Every test works on a copy in a temporary directory with one fixed mtime.

use hae_knowledge::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tempfile::TempDir;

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
            set_mtime(&dst);
        }
    }
}

fn set_mtime(path: &Path) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(MTIME))
        .unwrap();
}

fn fixture() -> (TempDir, PathBuf) {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("lantern");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/swiftpm"),
        &root,
    );
    let root = root.canonicalize().unwrap();
    (tmp, root)
}

fn config(root: &Path) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: vec![Language::Swift, Language::Markdown],
        exclude: Vec::new(),
        max_files: 20_000,
        max_file_bytes: 1024 * 1024,
        git: false,
        secrets: Vec::new(),
    }
}

fn store(root: &Path) -> (SqliteStore, TempDir) {
    let dir = TempDir::new().unwrap();
    let store = SqliteStore::open(dir.path(), root, 1).unwrap();
    let batch = extract_project(&config(root), &[]).unwrap();
    let applied = store.apply(batch, MTIME).unwrap();
    assert_eq!(applied.rejected_items, 0, "{applied:?}");
    (store, dir)
}

fn ask(store: &dyn Store, q: Value) -> Answer {
    let q: Query = serde_json::from_value(q).unwrap();
    store.answer(&q, &Seeds::default()).unwrap()
}

fn opened(store: &dyn Store, name: &str) -> Opened {
    match ask(store, json!({"action": "open", "name": name})) {
        Answer::Opened(o) => o,
        other => panic!("{name}: {other:?}"),
    }
}

/// The keys of `o`'s group `relation`/`outgoing` (the dependency group when `dep`).
fn group(o: &Opened, relation: Relation, outgoing: bool, dep: bool) -> Vec<String> {
    let kind = dep.then_some(NodeKind::Dependency);
    let mut keys: Vec<String> = (o.groups.iter())
        .filter(|g| g.relation == relation && g.outgoing == outgoing && g.kind == kind)
        .flat_map(|g| g.nodes.iter().map(|n| n.key.clone()))
        .collect();
    keys.sort();
    keys
}

const FLAME: &str = "Sources/LanternCore/Flame.swift";
const KINDLING: &str = "Sources/LanternCore/Kindling.swift";

/// Item 1: types, nested types, methods under their type, `init`, the extension's method under
/// the type it extends, the actor, the protocol and its requirement, top-level and `static`
/// `let`s; a stored instance property is a field, not a symbol.
#[test]
fn symbols_and_their_kinds() {
    let (_t, root) = fixture();
    let batch = extract_project(&config(&root), &[]).unwrap();
    let mut symbols: Vec<(String, String)> = (batch.nodes.iter())
        .filter(|n| n.kind == NodeKind::Symbol && !n.key.starts_with("sym:Package.swift"))
        .map(|n| {
            assert_eq!(n.extra["language"], "swift");
            let kind = n.extra["symbol_kind"].as_str().unwrap().to_owned();
            (n.key.clone(), kind)
        })
        .collect();
    symbols.sort();
    let want = [
        (format!("sym:{FLAME}::Burnable"), "protocol"),
        (format!("sym:{FLAME}::Burnable::burn"), "method"),
        (format!("sym:{FLAME}::Flame"), "struct"),
        (format!("sym:{FLAME}::Flame::Spark"), "struct"),
        (format!("sym:{FLAME}::Flame::Spark::Hue"), "enum"),
        (format!("sym:{FLAME}::Flame::Spark::glow"), "method"),
        (format!("sym:{FLAME}::Flame::burn"), "method"),
        (format!("sym:{FLAME}::Flame::init"), "method"),
        (format!("sym:{FLAME}::Flame::pilot"), "const"),
        (format!("sym:{FLAME}::defaultHeat"), "const"),
        (format!("sym:{KINDLING}::Flame::flicker"), "method"),
        (format!("sym:{KINDLING}::Keeper"), "actor"),
        (format!("sym:{KINDLING}::Keeper::tend"), "method"),
        (format!("sym:{KINDLING}::kindle"), "function"),
        (
            "sym:Tests/LanternCoreTests/FlameTests.swift::FlameTests".into(),
            "class",
        ),
        (
            "sym:Tests/LanternCoreTests/FlameTests.swift::FlameTests::testBurnDoubles".into(),
            "method",
        ),
        ("sym:Tools/lantern/main.swift::light".into(), "function"),
    ]
    .map(|(k, v)| (k, v.to_owned()));
    assert_eq!(symbols, want);

    let (s, _d) = store(&root);
    // `open` a symbol: its file is its parent, its line span is the evidence.
    let flicker = opened(&s, &format!("sym:{KINDLING}::Flame::flicker"));
    assert_eq!(flicker.node.label, "flicker");
    assert_eq!(
        (flicker.node.evidence.start, flicker.node.evidence.end),
        (Some(6), Some(8))
    );
    assert_eq!(flicker.node.evidence.path.as_deref(), Some(KINDLING));
    assert!(
        (flicker.groups.iter()).any(|g| g.relation == Relation::Defines
            && !g.outgoing
            && g.nodes.iter().any(|n| n.key == format!("file:{KINDLING}"))),
        "{:?}",
        flicker.groups
    );
    // `find` reaches the actor and the extension's method by name.
    for (text, key) in [
        ("Keeper", format!("sym:{KINDLING}::Keeper")),
        ("flicker", format!("sym:{KINDLING}::Flame::flicker")),
        ("Hue", format!("sym:{FLAME}::Flame::Spark::Hue")),
    ] {
        let Answer::Found(f) = ask(&s, json!({"action": "find", "text": text})) else {
            panic!("{text}");
        };
        assert_eq!(
            f.hits.first().map(|h| h.key.as_str()),
            Some(key.as_str()),
            "{text}"
        );
    }
    // `more` pages a file's definitions.
    let Answer::More(m) = ask(
        &s,
        json!({"action": "more", "name": format!("file:{FLAME}"), "relation": "defines"}),
    ) else {
        panic!("more");
    };
    assert_eq!(m.group.total, 10);
}

/// Item 2: calls by name, resolved within the file or the target (a call across two files of
/// one target resolves; a call into another target does not, the documented limit), and
/// `import` as the imports edge to a target of the same package or to the dependency.
#[test]
fn calls_and_imports() {
    let (_t, root) = fixture();
    let (s, _d) = store(&root);
    let burn = opened(&s, &format!("sym:{FLAME}::Flame::burn"));
    assert_eq!(
        group(&burn, Relation::Calls, true, false),
        [format!("sym:{KINDLING}::kindle")]
    );
    let flicker = opened(&s, &format!("sym:{KINDLING}::Flame::flicker"));
    let calls = group(&flicker, Relation::Calls, true, false);
    // `burn()` in the extension: the protocol's and the struct's `burn`, both in the target.
    assert_eq!(
        calls,
        [
            format!("sym:{FLAME}::Burnable::burn"),
            format!("sym:{FLAME}::Flame::burn")
        ]
    );
    let light = opened(&s, "sym:Tools/lantern/main.swift::light");
    assert!(group(&light, Relation::Calls, true, false).is_empty());

    let main = opened(&s, "file:Tools/lantern/main.swift");
    assert_eq!(
        group(&main, Relation::Imports, true, false),
        ["pkg:Sources/LanternCore"]
    );
    let flame = opened(&s, &format!("file:{FLAME}"));
    // `import Wick` through `.product(name: "Wick", package: "swift-wick")`; `Foundation` is
    // not declared, so no edge.
    assert_eq!(
        group(&flame, Relation::Imports, true, false),
        ["dep:swift:swift-wick"]
    );
    let tests = opened(&s, "file:Tests/LanternCoreTests/FlameTests.swift");
    assert_eq!(
        group(&tests, Relation::Imports, true, false),
        ["pkg:Sources/LanternCore"]
    );
    // `path`: from the executable's function to the library's type, through the import.
    let Answer::Path(p) = ask(
        &s,
        json!({"action": "path", "from": "sym:Tools/lantern/main.swift::light",
               "to": format!("sym:{FLAME}::Flame")}),
    ) else {
        panic!("path");
    };
    let hops: Vec<&str> = p.hops.iter().map(|h| h.0.key.as_str()).collect();
    assert!(hops.contains(&"pkg:Sources/LanternCore"), "{hops:?}");
    assert_eq!(hops.last(), Some(&format!("sym:{FLAME}::Flame").as_str()));
}

/// Item 3: `Package.swift` as the manifest: the package, its targets as packages at their
/// directories (default layout and an explicit `path:`), the targets' dependencies, the
/// external dependency with its version text; a computed URL is skipped.
#[test]
fn the_manifest() {
    let (_t, root) = fixture();
    let (s, _d) = store(&root);
    let pkg = opened(&s, "pkg:.");
    assert_eq!(pkg.node.label, "Lantern");
    assert_eq!(pkg.node.extra["ecosystem"], "swift");
    assert_eq!(
        group(&pkg, Relation::Contains, true, false),
        [
            "mod:.",
            "pkg:Sources/LanternCore",
            "pkg:Tests/LanternCoreTests",
            "pkg:Tools/lantern"
        ]
    );
    assert_eq!(
        group(&pkg, Relation::Contains, true, true),
        ["dep:swift:swift-wick"]
    );
    let Answer::More(m) = ask(
        &s,
        json!({"action": "more", "name": "pkg:.", "relation": "contains", "kind": "dependency"}),
    ) else {
        panic!("more");
    };
    assert_eq!(m.group.total, 1);
    let wick = opened(&s, "dep:swift:swift-wick");
    assert_eq!(wick.node.text, "from: \"2.1.0\"");

    let core = opened(&s, "pkg:Sources/LanternCore");
    assert_eq!(core.node.label, "LanternCore");
    assert_eq!(
        group(&core, Relation::Contains, true, false),
        ["mod:Sources/LanternCore"]
    );
    assert_eq!(
        group(&core, Relation::Contains, true, true),
        ["dep:swift:swift-wick"]
    );
    assert_eq!(
        group(&core, Relation::Imports, false, false),
        [
            "file:Tests/LanternCoreTests/FlameTests.swift",
            "file:Tools/lantern/main.swift",
            "pkg:Tests/LanternCoreTests",
            "pkg:Tools/lantern"
        ]
    );
    let cli = opened(&s, "pkg:Tools/lantern");
    assert_eq!(cli.node.text, "SwiftPM .executableTarget");
    assert_eq!(
        group(&cli, Relation::Contains, true, false),
        ["mod:Tools/lantern"]
    );
    let Answer::Found(f) = ask(&s, json!({"action": "find", "text": "LanternCoreTests"})) else {
        panic!("find");
    };
    assert!(
        (f.hits.iter()).any(|h| h.key == "pkg:Tests/LanternCoreTests"),
        "{:?}",
        f.hits
    );
    let Answer::Path(p) = ask(
        &s,
        json!({"action": "path", "from": "pkg:Tools/lantern", "to": "dep:swift:swift-wick"}),
    ) else {
        panic!("path");
    };
    // The executable has no product of its own: the way is through the root package.
    let hops: Vec<&str> = p.hops.iter().map(|h| h.0.key.as_str()).collect();
    assert_eq!(hops, ["pkg:.", "dep:swift:swift-wick"]);
    let Answer::Path(p) = ask(
        &s,
        json!({"action": "path", "from": "pkg:Tools/lantern", "to": "LanternCore"}),
    ) else {
        panic!("path");
    };
    assert_eq!(p.hops.len(), 1, "the target dependency: {:?}", p.hops);
    assert_eq!(p.hops[0].1, Relation::Imports);
    // The computed `.package(url: "…\(wickVersion)…")` is not a dependency.
    assert!(matches!(
        ask(&s, json!({"action": "open", "name": "dep:swift:computed"})),
        Answer::NotFound { .. }
    ));
}

/// A store built before Swift was a language has its `.swift` files with no language; the next
/// plain build re-extracts them although their size and time are unchanged.
#[test]
fn a_store_from_before_swift_picks_it_up() {
    let (_t, root) = fixture();
    let mut cfg = config(&root);
    cfg.languages = vec![Language::Markdown];
    let before = extract_project(&cfg, &[]).unwrap();
    assert!(!before.nodes.iter().any(|n| n.kind == NodeKind::Symbol));
    let known = before.replaces_files.clone();
    let after = extract_project(&config(&root), &known).unwrap();
    assert!(after.seen_files.is_empty(), "{:?}", after.seen_files);
    assert_eq!(after.replaces_files.len(), known.len());
    assert!((after.nodes.iter()).any(|n| n.key == format!("sym:{KINDLING}::Keeper")));
    // And a second build with the same languages skips them again.
    let again = extract_project(&config(&root), &after.replaces_files).unwrap();
    assert!(
        (again.seen_files.iter()).any(|f| f.path == FLAME),
        "{:?}",
        again.seen_files
    );
}

/// Item 5: hostile Swift. A file that does not parse is still a `File` node; deep nesting and a
/// megabyte on one line finish within the parse deadline's reach and do not overflow the stack.
#[test]
fn hostile_swift_files() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let write = |rel: &str, text: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
    };
    write("broken.swift", "func {{{ class ) let = struct <<< \u{7f}");
    let deep = 100_000;
    write(
        "deep.swift",
        &format!("let x = {}1{}\n", "(".repeat(deep), ")".repeat(deep)),
    );
    write(
        "braces.swift",
        &format!("func f() {}{}\n", "{".repeat(deep), "}".repeat(deep)),
    );
    let line: String = std::iter::once("let y = 0".to_owned())
        .chain((0..100_000).map(|i| format!(" + g{i}()")))
        .collect();
    assert!(line.len() > 1_000_000 - 100_000);
    write("line.swift", &line);
    write(
        "Package.swift",
        &format!(
            "let package = Package(name: {}\"p\"{})\n",
            "[".repeat(deep),
            "]".repeat(deep)
        ),
    );
    let mut cfg = config(root);
    cfg.max_file_bytes = 2 * 1024 * 1024;
    let start = Instant::now();
    let batch = extract_project(&cfg, &[]).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    for f in ["broken", "deep", "braces", "line", "Package"] {
        let key = format!("file:{f}.swift");
        assert!(
            batch.nodes.iter().any(|n| n.key == key),
            "{key} is a File node"
        );
    }
    let line = batch
        .nodes
        .iter()
        .find(|n| n.key == "file:line.swift")
        .unwrap();
    assert!(
        line.extra.get("timeout").is_some()
            || batch.nodes.iter().any(|n| n.key == "sym:line.swift::y"),
        "{line:?}"
    );
}

/// Conditional compilation is not evaluated: every `#if` branch is read as written (the note's
/// limit), so both functions are symbols.
#[test]
fn every_if_branch_is_read() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Platform.swift");
    std::fs::write(
        &path,
        "#if os(macOS)\nfunc macOnly() {}\n#else\nfunc elsewhere() {}\n#endif\n",
    )
    .unwrap();
    let batch = extract_project(&config(tmp.path()), &[]).unwrap();
    let symbols: Vec<&str> = (batch.nodes.iter())
        .filter(|n| n.kind == NodeKind::Symbol)
        .map(|n| n.key.as_str())
        .collect();
    assert_eq!(
        symbols,
        [
            "sym:Platform.swift::elsewhere",
            "sym:Platform.swift::macOnly"
        ]
    );
}
