//! dev-LANG: C, C++ and C# in the knowledge core, tested the way `tests/swift.rs` tests Swift.
//! Three small projects with invented names under `tests/fixtures`: `cproj` (C, one
//! `CMakeLists.txt` with a library, a tool and a test), `cppproj` (C++, a `CMakeLists.txt` per
//! folder, a class declared in a `.h` and defined in a `.cpp`, a GoogleTest test) and `csproj`
//! (C#, a `.sln` with a library, an app and an xUnit test project). Each has a non-ASCII
//! identifier and a file that does not parse. The batch goes into a `SqliteStore` and is asked
//! through `open`, `find`, `more` and `path`. Every test works on a copy in a temporary
//! directory with one fixed mtime.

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

fn fixture(name: &str) -> (TempDir, PathBuf) {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("hearth");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
        &root,
    );
    let root = root.canonicalize().unwrap();
    (tmp, root)
}

fn config(root: &Path) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: vec![
            Language::C,
            Language::Cpp,
            Language::CSharp,
            Language::Markdown,
        ],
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

/// (key, symbol_kind) of every symbol, sorted, each checked to be in `language`.
fn symbols(batch: &Batch, language: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = (batch.nodes.iter())
        .filter(|n| n.kind == NodeKind::Symbol)
        .map(|n| {
            assert_eq!(n.extra["language"], language, "{}", n.key);
            let kind = n.extra["symbol_kind"].as_str().unwrap().to_owned();
            (n.key.clone(), kind)
        })
        .collect();
    out.sort();
    out
}

fn want(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn find_first(s: &dyn Store, text: &str) -> Option<String> {
    let Answer::Found(f) = ask(s, json!({"action": "find", "text": text})) else {
        panic!("{text}");
    };
    f.hits.first().map(|h| h.key.clone())
}

const EMBER_H: &str = "include/ember.h";
const EMBER_C: &str = "src/ember.c";

/// C: functions and their prototypes, the struct, typedef, enum and union, the function-like
/// macro (the object-like `EMBER_LIMIT` is not a symbol), a non-ASCII name; a file that does not
/// parse is a `File` node.
#[test]
fn c_symbols_and_their_kinds() {
    let (_t, root) = fixture("cproj");
    let batch = extract_project(&config(&root), &[]).unwrap();
    let h = |n: &str| format!("sym:{EMBER_H}::{n}");
    let c = |n: &str| format!("sym:{EMBER_C}::{n}");
    let expected: Vec<(String, &str)> = vec![
        (h("EMBER_MAX"), "macro"),
        (h("brasa_ñ"), "function"),
        (h("ember"), "struct"),
        (h("ember_burn"), "function"),
        (h("ember_t"), "type"),
        (h("glow"), "enum"),
        (h("spark"), "union"),
        (c("brasa_ñ"), "function"),
        (c("ember_burn"), "function"),
        (c("ember_stoke"), "function"),
        ("sym:tests/test_ember.c::test_burns".into(), "function"),
        ("sym:tools/main.c::main".into(), "function"),
    ];
    let expected: Vec<(&str, &str)> = expected.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    assert_eq!(symbols(&batch, "c"), want(&expected));
    assert!(batch.nodes.iter().any(|n| n.key == "file:src/broken.c"));
    let header = batch
        .nodes
        .iter()
        .find(|n| n.key == format!("file:{EMBER_H}"));
    assert_eq!(header.unwrap().extra["language"], "c");

    let (s, _d) = store(&root);
    let burn = opened(&s, &c("ember_burn"));
    assert_eq!(burn.node.label, "ember_burn");
    assert_eq!(
        (burn.node.evidence.start, burn.node.evidence.end),
        (Some(6), Some(8))
    );
    assert_eq!(burn.node.evidence.path.as_deref(), Some(EMBER_C));
    assert!(
        (burn.groups.iter()).any(|g| g.relation == Relation::Defines
            && !g.outgoing
            && g.nodes.iter().any(|n| n.key == format!("file:{EMBER_C}"))),
        "{:?}",
        burn.groups
    );
    assert_eq!(find_first(&s, "ember_stoke"), Some(c("ember_stoke")));
    assert_eq!(find_first(&s, "EMBER_MAX"), Some(h("EMBER_MAX")));
    let Answer::More(m) = ask(
        &s,
        json!({"action": "more", "name": format!("file:{EMBER_H}"), "relation": "defines"}),
    ) else {
        panic!("more");
    };
    assert_eq!(m.group.total, 7);
}

/// C: calls resolve within the file, then the package (the macro and the prototype in the
/// header); a definition links to its prototype; `#include` is an imports edge to the project
/// header (beside the file, under an ancestor's `include/`, or by a relative path), a system
/// header is none.
#[test]
fn c_calls_includes_and_prototypes() {
    let (_t, root) = fixture("cproj");
    let (s, _d) = store(&root);
    let burn = opened(&s, &format!("sym:{EMBER_C}::ember_burn"));
    assert_eq!(
        group(&burn, Relation::Calls, true, false),
        [
            format!("sym:{EMBER_H}::EMBER_MAX"),
            format!("sym:{EMBER_C}::ember_stoke")
        ]
    );
    assert_eq!(
        group(&burn, Relation::References, true, false),
        [
            format!("sym:{EMBER_H}::ember_burn"),
            format!("sym:{EMBER_H}::ember_t")
        ]
    );
    let non_ascii = opened(&s, &format!("sym:{EMBER_C}::brasa_ñ"));
    assert_eq!(
        group(&non_ascii, Relation::References, true, false),
        [format!("sym:{EMBER_H}::brasa_ñ")]
    );
    let main = opened(&s, "sym:tools/main.c::main");
    assert_eq!(
        group(&main, Relation::Calls, true, false),
        [
            format!("sym:{EMBER_H}::ember_burn"),
            format!("sym:{EMBER_C}::ember_burn")
        ]
    );
    for file in [EMBER_C, "tools/main.c", "tests/test_ember.c"] {
        let f = opened(&s, &format!("file:{file}"));
        assert_eq!(
            group(&f, Relation::Imports, true, false),
            [format!("file:{EMBER_H}")],
            "{file}"
        );
    }
    let Answer::Path(p) = ask(
        &s,
        json!({"action": "path", "from": "sym:tools/main.c::main",
               "to": format!("sym:{EMBER_C}::ember_stoke")}),
    ) else {
        panic!("path");
    };
    let hops: Vec<&str> = p.hops.iter().map(|h| h.0.key.as_str()).collect();
    assert_eq!(
        hops.last(),
        Some(&format!("sym:{EMBER_C}::ember_stoke").as_str())
    );
}

/// C: `CMakeLists.txt` is the manifest: `project()` names the package, its text lists the
/// targets and marks the one `add_test` runs.
#[test]
fn c_the_manifest() {
    let (_t, root) = fixture("cproj");
    let (s, _d) = store(&root);
    let pkg = opened(&s, "pkg:.");
    assert_eq!(pkg.node.label, "Ember");
    assert_eq!(pkg.node.extra["ecosystem"], "cmake");
    assert_eq!(
        pkg.node.text,
        "CMake: add_library ember, add_executable ember_cli, add_executable ember_tests (test)"
    );
    assert_eq!(
        group(&pkg, Relation::Contains, true, false),
        ["mod:.", "mod:include", "mod:src", "mod:tests", "mod:tools"]
    );
    let Answer::Found(f) = ask(&s, json!({"action": "find", "text": "Ember"})) else {
        panic!("find");
    };
    assert!((f.hits.iter()).any(|h| h.key == "pkg:."), "{:?}", f.hits);
}

const FLAME_H: &str = "core/flame.h";
const FLAME_CPP: &str = "core/flame.cpp";

/// C++: namespaces qualify, the class's members declared in the header are methods, each
/// out-of-class definition (`Flame::burn`, `Flame::Spark::glow`) gets the same qualified name in
/// the `.cpp`; `using X =` is a type, `enum class` an enum; a `TEST(Suite, Name)` is the test
/// `Suite.Name`; the `.h` is C++ (the project has no C source).
#[test]
fn cpp_symbols_and_their_kinds() {
    let (_t, root) = fixture("cppproj");
    let batch = extract_project(&config(&root), &[]).unwrap();
    let h = |n: &str| format!("sym:{FLAME_H}::{n}");
    let c = |n: &str| format!("sym:{FLAME_CPP}::{n}");
    let expected: Vec<(String, &str)> = vec![
        ("sym:app/main.cpp::main".into(), "function"),
        (c("lantern"), "namespace"),
        (c("lantern::Flame::Flame"), "method"),
        (c("lantern::Flame::Spark::glow"), "method"),
        (c("lantern::Flame::burn"), "method"),
        (c("lantern::Flame::count"), "method"),
        (c("lantern::avivar_ñ"), "function"),
        (c("lantern::kindle"), "function"),
        (h("lantern"), "namespace"),
        (h("lantern::Flame"), "class"),
        (h("lantern::Flame::Flame"), "method"),
        (h("lantern::Flame::Spark"), "struct"),
        (h("lantern::Flame::Spark::glow"), "method"),
        (h("lantern::Flame::burn"), "method"),
        (h("lantern::Flame::count"), "method"),
        (h("lantern::Heat"), "type"),
        (h("lantern::Hue"), "enum"),
        (h("lantern::avivar_ñ"), "function"),
        (h("lantern::kindle"), "function"),
        ("sym:tests/flame_test.cpp::FlameTest.Burns".into(), "test"),
    ];
    let expected: Vec<(&str, &str)> = expected.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    assert_eq!(symbols(&batch, "cpp"), want(&expected));
    assert!(batch.nodes.iter().any(|n| n.key == "file:core/broken.cpp"));

    let (s, _d) = store(&root);
    let burn = opened(&s, &c("lantern::Flame::burn"));
    assert_eq!(
        (burn.node.evidence.start, burn.node.evidence.end),
        (Some(7), Some(9))
    );
    assert_eq!(find_first(&s, "Spark"), Some(h("lantern::Flame::Spark")));
    assert_eq!(
        find_first(&s, "FlameTest.Burns"),
        Some("sym:tests/flame_test.cpp::FlameTest.Burns".into())
    );
    let Answer::More(m) = ask(
        &s,
        json!({"action": "more", "name": format!("file:{FLAME_H}"), "relation": "defines"}),
    ) else {
        panic!("more");
    };
    assert_eq!(m.group.total, 11);
}

/// C++: each definition in the `.cpp` references the declaration of the same qualified name in
/// the header it includes; calls resolve within the file; a call into another `CMakeLists.txt`
/// package does not resolve (the "within a file or a package" limit); includes are imports.
#[test]
fn cpp_declarations_calls_and_includes() {
    let (_t, root) = fixture("cppproj");
    let (s, _d) = store(&root);
    for q in [
        "lantern::Flame::Flame",
        "lantern::Flame::burn",
        "lantern::Flame::count",
        "lantern::Flame::Spark::glow",
        "lantern::kindle",
        "lantern::avivar_ñ",
    ] {
        let def = opened(&s, &format!("sym:{FLAME_CPP}::{q}"));
        assert_eq!(
            group(&def, Relation::References, true, false),
            [format!("sym:{FLAME_H}::{q}")],
            "{q}"
        );
        let decl = opened(&s, &format!("sym:{FLAME_H}::{q}"));
        assert_eq!(
            group(&decl, Relation::References, false, false),
            [format!("sym:{FLAME_CPP}::{q}")],
            "{q}"
        );
    }
    let burn = opened(&s, &format!("sym:{FLAME_CPP}::lantern::Flame::burn"));
    assert_eq!(
        group(&burn, Relation::Calls, true, false),
        [format!("sym:{FLAME_CPP}::lantern::kindle")]
    );
    let main = opened(&s, "sym:app/main.cpp::main");
    assert!(group(&main, Relation::Calls, true, false).is_empty());
    for file in [FLAME_CPP, "app/main.cpp", "tests/flame_test.cpp"] {
        let f = opened(&s, &format!("file:{file}"));
        assert_eq!(
            group(&f, Relation::Imports, true, false),
            [format!("file:{FLAME_H}")],
            "{file}"
        );
    }
    let Answer::Path(p) = ask(
        &s,
        json!({"action": "path", "from": "sym:app/main.cpp::main",
               "to": format!("sym:{FLAME_H}::lantern::Flame")}),
    ) else {
        panic!("path");
    };
    let hops: Vec<&str> = p.hops.iter().map(|h| h.0.key.as_str()).collect();
    assert!(
        hops.contains(&format!("file:{FLAME_H}").as_str()),
        "{hops:?}"
    );
}

/// C++: a `CMakeLists.txt` per folder is a package per folder, named by its target when it has
/// no `project()`.
#[test]
fn cpp_the_manifests() {
    let (_t, root) = fixture("cppproj");
    let (s, _d) = store(&root);
    let pkg = opened(&s, "pkg:.");
    assert_eq!(pkg.node.label, "Lantern");
    assert_eq!(pkg.node.text, "CMake: add_executable flame_test (test)");
    assert_eq!(
        group(&pkg, Relation::Contains, true, false),
        ["mod:.", "mod:tests"]
    );
    let core = opened(&s, "pkg:core");
    assert_eq!(core.node.label, "lantern_core");
    assert_eq!(core.node.text, "CMake: add_library lantern_core");
    assert_eq!(group(&core, Relation::Contains, true, false), ["mod:core"]);
    let app = opened(&s, "pkg:app");
    assert_eq!(app.node.label, "lantern_app");
    assert_eq!(app.node.extra["ecosystem"], "cmake");
}

const FLAME_CS: &str = "src/Hearth.Core/Flame.cs";
const KINDLING_CS: &str = "src/Hearth.Core/Kindling.cs";

/// C#: file-scoped and block namespaces qualify; class, interface, record, struct and enum;
/// methods, the constructor (named after its type), the property; a non-ASCII method name.
#[test]
fn csharp_symbols_and_their_kinds() {
    let (_t, root) = fixture("csproj");
    let batch = extract_project(&config(&root), &[]).unwrap();
    let f = |n: &str| format!("sym:{FLAME_CS}::Hearth.Core::{n}");
    let k = |n: &str| format!("sym:{KINDLING_CS}::Hearth.Core::{n}");
    let p = |n: &str| format!("sym:src/Hearth.App/Program.cs::Hearth.App{n}");
    let t = |n: &str| format!("sym:tests/Hearth.Tests/FlameTests.cs::Hearth.Tests{n}");
    let expected: Vec<(String, &str)> = vec![
        (p(""), "namespace"),
        (p("::Program"), "class"),
        (p("::Program::Light"), "method"),
        (p("::Program::Main"), "method"),
        (format!("sym:{FLAME_CS}::Hearth.Core"), "namespace"),
        (f("Flame"), "class"),
        (f("Flame::Burn"), "method"),
        (f("Flame::Flame"), "method"),
        (f("Flame::Glow"), "enum"),
        (f("Flame::Heat"), "property"),
        (f("Flame::Spark"), "record"),
        (f("IBurnable"), "interface"),
        (f("IBurnable::Burn"), "method"),
        (format!("sym:{KINDLING_CS}::Hearth.Core"), "namespace"),
        (k("Kindling"), "class"),
        (k("Kindling::Ember"), "struct"),
        (k("Kindling::Kindle"), "method"),
        (k("Kindling::Señal"), "method"),
        (t(""), "namespace"),
        (t("::FlameTests"), "class"),
        (t("::FlameTests::BurnsHot"), "method"),
    ];
    let expected: Vec<(&str, &str)> = expected.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    assert_eq!(symbols(&batch, "csharp"), want(&expected));
    assert!(
        batch
            .nodes
            .iter()
            .any(|n| n.key == "file:src/Hearth.Core/Broken.cs")
    );

    let (s, _d) = store(&root);
    let burn = opened(&s, &f("Flame::Burn"));
    assert_eq!(
        (burn.node.evidence.start, burn.node.evidence.end),
        (Some(17), Some(20))
    );
    assert_eq!(find_first(&s, "Señal"), Some(k("Kindling::Señal")));
    // Since dev-FIND, `find` returns ordinary files too: `Kindling.cs` may rank first.
    let Answer::Found(found) = ask(&s, json!({"action": "find", "text": "Kindling"})) else {
        panic!("find");
    };
    assert!(
        (found.hits.iter()).any(|h| h.key == k("Kindling")),
        "{:?}",
        found.hits
    );
    let Answer::More(m) = ask(
        &s,
        json!({"action": "more", "name": format!("file:{FLAME_CS}"), "relation": "defines"}),
    ) else {
        panic!("more");
    };
    assert_eq!(m.group.total, 9);
}

/// C#: calls resolve within the file or the project (`Burn` → `Kindling.Kindle` in another file
/// of `Hearth.Core`), not into another project; `using` points at the project whose root
/// namespace holds it, else a NuGet package of the file's project; `System` is none.
#[test]
fn csharp_calls_and_usings() {
    let (_t, root) = fixture("csproj");
    let (s, _d) = store(&root);
    let burn = opened(&s, &format!("sym:{FLAME_CS}::Hearth.Core::Flame::Burn"));
    assert_eq!(
        group(&burn, Relation::Calls, true, false),
        [format!("sym:{KINDLING_CS}::Hearth.Core::Kindling::Kindle")]
    );
    let kindle = opened(
        &s,
        &format!("sym:{KINDLING_CS}::Hearth.Core::Kindling::Kindle"),
    );
    assert_eq!(
        group(&kindle, Relation::Calls, true, false),
        [format!("sym:{KINDLING_CS}::Hearth.Core::Kindling::Señal")]
    );
    // By name: the type `Flame` and its constructor, also named `Flame` (the note's limit).
    assert_eq!(
        group(&kindle, Relation::References, true, false),
        [
            format!("sym:{FLAME_CS}::Hearth.Core::Flame"),
            format!("sym:{FLAME_CS}::Hearth.Core::Flame::Flame")
        ]
    );
    let main = opened(
        &s,
        "sym:src/Hearth.App/Program.cs::Hearth.App::Program::Main",
    );
    assert_eq!(
        group(&main, Relation::Calls, true, false),
        ["sym:src/Hearth.App/Program.cs::Hearth.App::Program::Light"]
    );
    let program = opened(&s, "file:src/Hearth.App/Program.cs");
    assert_eq!(
        group(&program, Relation::Imports, true, false),
        ["pkg:src/Hearth.Core"]
    );
    let flame = opened(&s, &format!("file:{FLAME_CS}"));
    assert_eq!(
        group(&flame, Relation::Imports, true, false),
        ["dep:nuget:Newtonsoft.Json"]
    );
    // `using Xunit` finds the package `xunit` (namespaces and package names differ in case).
    let tests = opened(&s, "file:tests/Hearth.Tests/FlameTests.cs");
    assert_eq!(
        group(&tests, Relation::Imports, true, false),
        ["dep:nuget:xunit", "pkg:src/Hearth.Core"]
    );
}

/// C#: the `.sln` is the root package and contains the projects it lists; each `.csproj` is a
/// package with its NuGet dependencies and its `ProjectReference`s as imports; the test project
/// says so.
#[test]
fn csharp_the_manifests() {
    let (_t, root) = fixture("csproj");
    let (s, _d) = store(&root);
    let sln = opened(&s, "pkg:.");
    assert_eq!(sln.node.label, "Hearth");
    assert_eq!(sln.node.extra["ecosystem"], "nuget");
    assert_eq!(
        group(&sln, Relation::Contains, true, false),
        [
            "mod:.",
            "pkg:src/Hearth.App",
            "pkg:src/Hearth.Core",
            "pkg:tests/Hearth.Tests"
        ]
    );
    let core = opened(&s, "pkg:src/Hearth.Core");
    assert_eq!(core.node.label, "Hearth.Core");
    assert_eq!(core.node.text, "C# project (Library)");
    assert_eq!(
        group(&core, Relation::Contains, true, true),
        ["dep:nuget:Newtonsoft.Json"]
    );
    assert_eq!(opened(&s, "dep:nuget:Newtonsoft.Json").node.text, "13.0.3");
    assert_eq!(
        group(&core, Relation::Imports, false, false),
        [
            "file:src/Hearth.App/Program.cs",
            "file:tests/Hearth.Tests/FlameTests.cs",
            "pkg:src/Hearth.App",
            "pkg:tests/Hearth.Tests"
        ]
    );
    let app = opened(&s, "pkg:src/Hearth.App");
    assert_eq!(app.node.text, "C# project (Exe)");
    let tests = opened(&s, "pkg:tests/Hearth.Tests");
    assert_eq!(tests.node.text, "C# project (test)");
    let Answer::Path(p) = ask(
        &s,
        json!({"action": "path", "from": "pkg:src/Hearth.App", "to": "dep:nuget:Newtonsoft.Json"}),
    ) else {
        panic!("path");
    };
    let hops: Vec<&str> = p.hops.iter().map(|h| h.0.key.as_str()).collect();
    assert_eq!(hops, ["pkg:src/Hearth.Core", "dep:nuget:Newtonsoft.Json"]);
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
}

/// A `.h` follows the files that include it: in a project with C and C++ sources, a header a
/// C++ file includes is C++, the others C; the per-file update keeps what the walk decided.
#[test]
fn headers_follow_their_includers() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    write(
        &root,
        "c/a.c",
        "#include \"y.h\"\nint a(void) { return 0; }\n",
    );
    write(&root, "c/y.h", "int a(void);\n");
    write(&root, "cpp/b.cpp", "#include <shared/x.h>\nvoid b() {}\n");
    write(
        &root,
        "include/shared/x.h",
        "namespace s { class X { void f(); }; }\n",
    );
    write(&root, "z.h", "int z;\n");
    let batch = extract_project(&config(&root), &[]).unwrap();
    let lang = |key: &str| {
        let n = batch.nodes.iter().find(|n| n.key == key).unwrap();
        n.extra["language"].as_str().unwrap().to_owned()
    };
    assert_eq!(lang("file:include/shared/x.h"), "cpp");
    assert_eq!(lang("file:c/y.h"), "c");
    assert_eq!(lang("file:z.h"), "c");
    assert!(
        batch
            .nodes
            .iter()
            .any(|n| n.key == "sym:include/shared/x.h::s::X::f")
    );
    let after = extract_files(
        &config(&root),
        &["include/shared/x.h".into(), "z.h".into()],
        &batch.replaces_files,
    );
    let langs: Vec<(&str, Option<&str>)> = (after.seen_files.iter())
        .chain(&after.replaces_files)
        .map(|f| (f.path.as_str(), f.language.as_deref()))
        .collect();
    assert!(
        langs.contains(&("include/shared/x.h", Some("cpp"))),
        "{langs:?}"
    );
    assert!(langs.contains(&("z.h", Some("c"))), "{langs:?}");
    assert!(after.replaces_files.is_empty(), "unchanged: {langs:?}");
    // Only C++ enabled: a C header is read as C++ rather than not at all.
    let mut cfg = config(&root);
    cfg.languages = vec![Language::Cpp];
    let only = extract_project(&cfg, &[]).unwrap();
    let y = only.nodes.iter().find(|n| n.key == "file:c/y.h").unwrap();
    assert_eq!(y.extra["language"], "cpp");
}

/// A C, C++ or C# project without any manifest still gets its root package.
#[test]
fn no_manifest_is_a_root_package() {
    for (file, text) in [
        ("main.c", "int main(void) { return 0; }\n"),
        ("main.cpp", "int main() { return 0; }\n"),
        ("Program.cs", "class P { static void Main() {} }\n"),
    ] {
        let tmp = TempDir::new().unwrap();
        write(tmp.path(), file, text);
        let batch = extract_project(&config(tmp.path()), &[]).unwrap();
        let packages: Vec<&str> = (batch.nodes.iter())
            .filter(|n| n.kind == NodeKind::Package)
            .map(|n| n.key.as_str())
            .collect();
        assert_eq!(packages, ["pkg:."], "{file}");
        // A root Makefile is that package too.
        write(tmp.path(), "Makefile", "all:\n\tcc main.c\n");
        let batch = extract_project(&config(tmp.path()), &[]).unwrap();
        let pkg = batch.nodes.iter().find(|n| n.key == "pkg:.").unwrap();
        assert_eq!(pkg.extra["ecosystem"], "make", "{file}");
    }
}

/// A store built before these languages has their files with no language; the next plain build
/// re-extracts them although their size and time are unchanged.
#[test]
fn a_store_from_before_picks_them_up() {
    for name in ["cproj", "cppproj", "csproj"] {
        let (_t, root) = fixture(name);
        let mut cfg = config(&root);
        cfg.languages = vec![Language::Markdown];
        let before = extract_project(&cfg, &[]).unwrap();
        assert!(!before.nodes.iter().any(|n| n.kind == NodeKind::Symbol));
        let known = before.replaces_files.clone();
        let after = extract_project(&config(&root), &known).unwrap();
        assert!(
            after.nodes.iter().any(|n| n.kind == NodeKind::Symbol),
            "{name}"
        );
        let again = extract_project(&config(&root), &after.replaces_files).unwrap();
        assert!(
            !again.seen_files.is_empty() && !again.nodes.iter().any(|n| n.kind == NodeKind::Symbol),
            "{name}: unchanged files are skipped"
        );
    }
}

/// Hostile input in each language and build file: a file that does not parse, 100 000 nested
/// parentheses and braces, a megabyte on one line, a `CMakeLists.txt` with 100 000 open
/// parentheses, a `.csproj` and `.sln` of junk. Every one is a `File` node, nothing panics, the
/// build finishes.
#[test]
fn hostile_files() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let deep = 100_000;
    for ext in ["c", "cpp", "cs", "h"] {
        write(
            root,
            &format!("broken.{ext}"),
            "int f( {{{ class ) namespace = struct <<< \u{7f} #include \"",
        );
        write(
            root,
            &format!("parens.{ext}"),
            &format!("int x = {}1{};\n", "(".repeat(deep), ")".repeat(deep)),
        );
        write(
            root,
            &format!("braces.{ext}"),
            &format!("void f() {}{}\n", "{".repeat(deep), "}".repeat(deep)),
        );
        let line: String = std::iter::once("int y = 0".to_owned())
            .chain((0..100_000).map(|i| format!(" + g{i}()")))
            .collect();
        write(root, &format!("line.{ext}"), &line);
    }
    write(
        root,
        "CMakeLists.txt",
        &format!("project({}\n", "(".repeat(deep)),
    );
    write(root, "sub/CMakeLists.txt", &")".repeat(deep));
    write(
        root,
        "Junk.csproj",
        &"<PackageReference Include=".repeat(10_000),
    );
    write(
        root,
        "Junk.sln",
        &"Project(\"{x}\") = \"a\", ".repeat(10_000),
    );
    write(root, "meson.build", "project(");
    let mut cfg = config(root);
    cfg.max_file_bytes = 2 * 1024 * 1024;
    let start = Instant::now();
    let batch = extract_project(&cfg, &[]).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(30),
        "{:?}",
        start.elapsed()
    );
    for ext in ["c", "cpp", "cs", "h"] {
        for f in ["broken", "parens", "braces", "line"] {
            let key = format!("file:{f}.{ext}");
            assert!(
                batch.nodes.iter().any(|n| n.key == key),
                "{key} is a File node"
            );
        }
    }
    for f in [
        "CMakeLists.txt",
        "sub/CMakeLists.txt",
        "Junk.csproj",
        "Junk.sln",
        "meson.build",
    ] {
        let key = format!("file:{f}");
        assert!(
            batch.nodes.iter().any(|n| n.key == key),
            "{key} is a File node"
        );
    }
}
