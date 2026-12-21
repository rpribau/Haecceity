//! dev-SWIFT addition: code outside every package is on the map. Level 0 holds packages, and a
//! package used to exist only where a manifest is, so a project with no manifest (a Python
//! project with only `requirements.txt`, an Xcode project without `Package.swift`) showed only
//! its document areas. Now the project root is a package of its own (named after the folder)
//! for the code no manifest covers. Each test builds a project in a temporary directory with no
//! git, applies it to a `SqliteStore` and reads the map facts, the model block and `open`.

use hae_knowledge::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;

const MTIME: u64 = 1_700_000_000;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    let f = std::fs::File::options().write(true).open(&path).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(MTIME))
        .unwrap();
}

fn project(tmp: &TempDir, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = tmp.path().join(name);
    for (rel, text) in files {
        write(&root, rel, text);
    }
    root.canonicalize().unwrap()
}

fn config(root: &Path) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: vec![
            Language::Rust,
            Language::Python,
            Language::Bash,
            Language::Swift,
            Language::Markdown,
        ],
        exclude: Vec::new(),
        max_files: 20_000,
        max_file_bytes: 1024 * 1024,
        git: false,
        secrets: Vec::new(),
    }
}

fn build(root: &Path) -> (SqliteStore, TempDir) {
    let data = TempDir::new().unwrap();
    let store = SqliteStore::open(data.path(), root, 1).unwrap();
    let applied = store
        .apply(extract_project(&config(root), &[]).unwrap(), MTIME)
        .unwrap();
    assert_eq!(applied.rejected_items, 0, "{applied:?}");
    (store, data)
}

/// `(label, modules, symbols)` of every package on the map.
fn packages(store: &dyn Store) -> Vec<(String, u64, u64)> {
    (store.map_facts().unwrap().packages.iter())
        .map(|p| (p.item.label.clone(), p.modules, p.symbols))
        .collect()
}

/// What the root package contains (modules, packages), sorted.
fn contained(store: &dyn Store, name: &str) -> Vec<String> {
    let q: Query = serde_json::from_value(json!({"action": "open", "name": name})).unwrap();
    let Answer::Opened(o) = store.answer(&q, &Seeds::default()).unwrap() else {
        panic!("open {name}");
    };
    let mut keys: Vec<String> = (o.groups.iter())
        .filter(|g| g.relation == Relation::Contains && g.outgoing && g.kind.is_none())
        .flat_map(|g| g.nodes.iter().map(|n| n.key.clone()))
        .collect();
    keys.sort();
    keys
}

const PY: [(&str, &str); 10] = [
    ("requirements.txt", "requests>=2\n"),
    ("README.md", "# Weather\n\nFetch and parse.\n"),
    ("docs/usage.md", "# Usage\n\nRun `fetch`.\n"),
    ("weather/__init__.py", "from .fetch import fetch\n"),
    (
        "weather/fetch.py",
        "from .parse import parse\n\ndef fetch(url):\n    return parse(url)\n",
    ),
    (
        "weather/parse.py",
        "def parse(text):\n    return clean(text)\n\ndef clean(t):\n    return t\n",
    ),
    (
        "weather/store.py",
        "class Store:\n    def put(self, row):\n        pass\n",
    ),
    (
        "weather/cli.py",
        "from weather.fetch import fetch\n\ndef main():\n    fetch('x')\n",
    ),
    (
        "scripts/run.sh",
        "run_all() {\n  python -m weather.cli\n}\nrun_all\n",
    ),
    (
        "tests/test_parse.py",
        "from weather.parse import parse\n\ndef test_parse():\n    parse('a')\n",
    ),
];

/// The reported case: no manifest, no git. The code is on the map under the folder's name, in
/// the model's block, and `open` on the root lists its modules.
#[test]
fn a_project_without_a_manifest_is_on_the_map() {
    let tmp = TempDir::new().unwrap();
    let root = project(&tmp, "weather-app", &PY);
    let (s, _d) = build(&root);
    // ., docs, scripts, tests, weather; Python 7 symbols + Bash 1.
    assert_eq!(packages(&s), [("weather-app".to_owned(), 5, 8)]);
    let block = map_block(&s, 600).unwrap();
    assert!(
        block.contains("Packages: \"weather-app\" (5 modules, 8 symbols)"),
        "{block}"
    );
    assert!(block.contains("Docs: "), "{block}");
    assert_eq!(
        contained(&s, "pkg:."),
        [
            "mod:.",
            "mod:docs",
            "mod:scripts",
            "mod:tests",
            "mod:weather"
        ]
    );
    let pkg = s.node("pkg:.").unwrap().unwrap();
    assert_eq!(pkg.kind, NodeKind::Package);
    assert_eq!(pkg.evidence.path.as_deref(), Some("."));
}

/// An Xcode project (no `Package.swift`) falls under the same rule.
#[test]
fn an_xcode_project_without_package_swift_is_on_the_map() {
    let tmp = TempDir::new().unwrap();
    let root = project(
        &tmp,
        "Tidepool",
        &[
            ("Tidepool.xcodeproj/project.pbxproj", "// !$*UTF8*$!\n{}\n"),
            (
                "Tidepool/TidepoolApp.swift",
                "import SwiftUI\n\n@main\nstruct TidepoolApp: App {\n    var body: some Scene { WindowGroup { ContentView() } }\n}\n",
            ),
            (
                "Tidepool/ContentView.swift",
                "import SwiftUI\n\nstruct ContentView: View {\n    var body: some View { Text(greeting()) }\n}\n\nfunc greeting() -> String { \"hi\" }\n",
            ),
        ],
    );
    let (s, _d) = build(&root);
    // TidepoolApp, ContentView, greeting (`body` is an instance property, a field).
    assert_eq!(packages(&s), [("Tidepool".to_owned(), 2, 3)]);
    assert_eq!(
        contained(&s, "pkg:."),
        ["mod:Tidepool", "mod:Tidepool.xcodeproj"]
    );
}

/// Manifests for part of the tree: the root package holds only the code no manifest covers; the
/// manifest's package is as before.
#[test]
fn a_mixed_project_gets_the_root_only_for_uncovered_code() {
    let tmp = TempDir::new().unwrap();
    let root = project(
        &tmp,
        "mixed",
        &[
            ("lib/Cargo.toml", "[package]\nname = \"core-lib\"\n"),
            ("lib/src/lib.rs", "pub fn core() {}\n"),
            ("tools/gen.py", "def gen():\n    pass\n"),
            ("docs/a.md", "# A\n"),
        ],
    );
    let (s, _d) = build(&root);
    assert_eq!(
        packages(&s),
        // Equal symbols: by key, `pkg:.` first.
        [("mixed".to_owned(), 2, 1), ("core-lib".to_owned(), 2, 1)]
    );
    assert_eq!(contained(&s, "pkg:."), ["mod:docs", "mod:tools"]);
    assert_eq!(contained(&s, "pkg:lib"), ["mod:lib", "mod:lib/src"]);

    // A Cargo workspace root with scripts beside its members: the workspace manifest is the
    // root package (its evidence), holding only the scripts' module.
    let root = project(
        &tmp,
        "ws",
        &[
            ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
            ("a/Cargo.toml", "[package]\nname = \"a\"\n"),
            ("a/src/lib.rs", "pub fn a() {}\n"),
            ("scripts/check.sh", "check() { :; }\n"),
        ],
    );
    let (s, _d) = build(&root);
    // The root folder (its `Cargo.toml`) is outside the members too.
    assert_eq!(contained(&s, "pkg:."), ["mod:.", "mod:scripts"]);
    let pkg = s.node("pkg:.").unwrap().unwrap();
    assert_eq!(pkg.label, "ws");
    assert_eq!(pkg.evidence.path.as_deref(), Some("Cargo.toml"));
}

/// A project fully covered by manifests is unchanged: no root package, whether the root has a
/// manifest without a package (a workspace) or none at all. (The `tests/fixtures/proj` goldens
/// in `extract.rs` and `query.rs` are the other proof: they did not change.)
#[test]
fn a_fully_covered_project_is_unchanged() {
    let tmp = TempDir::new().unwrap();
    for (name, files) in [
        (
            "ws",
            vec![
                ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
                ("a/Cargo.toml", "[package]\nname = \"a\"\n"),
                ("a/src/lib.rs", "pub fn a() {}\n"),
                ("README.md", "# ws\n"),
            ],
        ),
        (
            "bare",
            vec![
                ("a/Cargo.toml", "[package]\nname = \"a\"\n"),
                ("a/src/lib.rs", "pub fn a() {}\n"),
                ("docs/x.md", "# x\n"),
            ],
        ),
    ] {
        let root = project(&tmp, name, &files);
        let batch = extract_project(&config(&root), &[]).unwrap();
        assert!(
            !batch.nodes.iter().any(|n| n.key == "pkg:."),
            "{name}: no root package"
        );
        let (s, _d) = build(&root);
        assert_eq!(packages(&s), [("a".to_owned(), 2, 1)], "{name}");
    }
}

/// The root package follows the code: it appears on the next build of a store made before the
/// fix (a plain rebuild of the same files is enough) and expires when no code is left outside a
/// package.
#[test]
fn the_root_package_follows_the_code() {
    let tmp = TempDir::new().unwrap();
    let root = project(&tmp, "weather-app", &PY);
    let (s, _d) = build(&root);
    assert!(
        s.node("pkg:.")
            .unwrap()
            .is_some_and(|n| n.valid_to.is_none())
    );
    // A manifest now covers everything: the root package with no manifest expires.
    write(&root, "pyproject.toml", "[project]\nname = \"weather\"\n");
    let batch = extract_project(&config(&root), &s.files().unwrap()).unwrap();
    s.apply(batch, MTIME + 10).unwrap();
    let pkg = s.node("pkg:.").unwrap().unwrap();
    assert_eq!(pkg.label, "weather");
    assert_eq!(pkg.evidence.path.as_deref(), Some("pyproject.toml"));
    std::fs::remove_file(root.join("pyproject.toml")).unwrap();
    for (rel, _) in PY
        .iter()
        .filter(|(p, _)| p.ends_with(".py") || p.ends_with(".sh"))
    {
        std::fs::remove_file(root.join(rel)).unwrap();
    }
    let batch = extract_project(&config(&root), &s.files().unwrap()).unwrap();
    s.apply(batch, MTIME + 20).unwrap();
    assert!(
        s.node("pkg:.")
            .unwrap()
            .is_none_or(|n| n.valid_to.is_some())
    );
    assert!(packages(&s).is_empty());
}
