//! LG1: Java, Kotlin, Ruby and PHP in the knowledge core, tested the way `tests/lang.rs` tests C, C++ and C#.
//! Four small projects with invented names under `tests/fixtures`: `javaproj` (Maven, a root and two
//! modules), `kotlinproj` (Gradle, the same), `rubyproj` (a gem with a `Rakefile`, a Minitest and an RSpec
//! file) and `phpproj` (Composer, PSR-4). Each has a non-ASCII identifier and a file that does not
//! parse. Every test works on a copy in a temporary directory.

use hae_knowledge::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const PROJECTS: [(&str, Language); 4] = [
    ("javaproj", Language::Java),
    ("kotlinproj", Language::Kotlin),
    ("rubyproj", Language::Ruby),
    ("phpproj", Language::Php),
];

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dst = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dst);
        } else {
            std::fs::copy(entry.path(), &dst).unwrap();
        }
    }
}

fn fixture(name: &str) -> (TempDir, PathBuf) {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("hearth");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    copy_dir(&fixtures.join(name), &root);
    let root = root.canonicalize().unwrap();
    (tmp, root)
}

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
}

fn config(root: &Path) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: PROJECTS.iter().map(|(_, l)| *l).collect(),
        exclude: Vec::new(),
        max_files: 20_000,
        max_file_bytes: 16 * 1024 * 1024,
        git: false,
        secrets: Vec::new(),
    }
}

fn build(root: &Path) -> Batch {
    extract_project(&config(root), &[]).unwrap()
}

/// `key  kind` of every symbol, sorted.
fn symbols(batch: &Batch) -> Vec<String> {
    let mut out: Vec<String> = (batch.nodes.iter())
        .filter(|n| n.kind == NodeKind::Symbol)
        .map(|n| format!("{}  {}", n.key, n.extra["symbol_kind"].as_str().unwrap()))
        .collect();
    out.sort();
    out
}

/// `from -> to` of every import edge of a file, sorted.
fn imports(batch: &Batch) -> Vec<String> {
    let mut out: Vec<String> = (batch.edges.iter())
        .filter(|e| e.relation == Relation::Imports && e.src_key.starts_with("file:"))
        .map(|e| format!("{} -> {}", &e.src_key[5..], e.dst_key))
        .collect();
    out.sort();
    out
}

fn package<'b>(batch: &'b Batch, key: &str) -> (&'b str, &'b str, &'b str) {
    let n = (batch.nodes.iter()).find(|n| n.key == key);
    let n = n.unwrap_or_else(|| panic!("no {key}"));
    (&n.label, &n.text, n.extra["ecosystem"].as_str().unwrap())
}

/// The keys the store links `key` to with `relation`.
fn linked(store: &dyn Store, key: &str, relation: Relation) -> Vec<String> {
    let q: Query = serde_json::from_value(json!({"action": "open", "name": key})).unwrap();
    let Answer::Opened(o) = store.answer(&q, &Seeds::default()).unwrap() else {
        panic!("{key}");
    };
    let mut keys: Vec<String> = (o.groups.iter())
        .filter(|g| g.relation == relation && g.outgoing)
        .flat_map(|g| g.nodes.iter().map(|n| n.key.clone()))
        .collect();
    keys.sort();
    keys
}

/// Names, kinds and the namespace each is under, per language; a file that does not parse is a
/// `File` node.
#[test]
fn symbols_of_a_small_project() {
    for (project, language) in PROJECTS {
        let (_t, root) = fixture(project);
        let batch = build(&root);
        let name = language.config_name();
        for n in (batch.nodes.iter()).filter(|n| n.kind == NodeKind::Symbol) {
            assert_eq!(n.extra["language"], name, "{}", n.key);
        }
        insta::assert_snapshot!(format!("symbols_{name}"), symbols(&batch).join("\n"));
        assert!(
            (batch.nodes.iter())
                .any(|n| n.kind == NodeKind::File && n.label.to_lowercase().starts_with("broken.")),
            "{name}"
        );
    }
}

/// Calls and type names resolve within the file, then the package, through the store.
#[test]
fn calls_and_types_are_linked() {
    let java = "sym:core/src/main/java/org/hearth/core";
    let kotlin = "sym:core/src/main/kotlin/org/lantern/core";
    for (project, from, calls, types) in [
        (
            "javaproj",
            format!("{java}/Flame.java::org.hearth.core::Flame::burn"),
            vec![
                format!("{java}/Flame.java::org.hearth.core::Flame::avivarÑ"),
                format!("{java}/fuel/Kindling.java::org.hearth.core.fuel::Kindling"),
                format!("{java}/fuel/Kindling.java::org.hearth.core.fuel::Kindling::Kindling"),
                format!("{java}/fuel/Kindling.java::org.hearth.core.fuel::Kindling::light"),
            ],
            format!("{java}/fuel/Kindling.java::org.hearth.core.fuel::Kindling"),
        ),
        (
            "kotlinproj",
            format!("{kotlin}/Flame.kt::org.lantern.core::kindle"),
            vec![
                format!("{kotlin}/fuel/Kindling.kt::org.lantern.core.fuel::Kindling::light"),
                format!("{kotlin}/fuel/Kindling.kt::org.lantern.core.fuel::Kindling::warm"),
            ],
            format!("{kotlin}/fuel/Kindling.kt::org.lantern.core.fuel::Kindling"),
        ),
        (
            "rubyproj",
            "sym:lib/ember/flame.rb::Ember::Flame::burn".into(),
            vec![
                // By its last name: every `light` of the package.
                "sym:lib/ember.rb::Ember::light".into(),
                "sym:lib/ember/flame.rb::Ember::Flame::kindle".into(),
                "sym:lib/ember/kindling.rb::Ember::Kindling".into(),
                "sym:lib/ember/kindling.rb::Ember::Kindling::light".into(),
            ],
            "sym:lib/ember/kindling.rb::Ember::Kindling".into(),
        ),
        (
            "phpproj",
            r"sym:src/Flame.php::Acme\Candle::Flame::burn".into(),
            vec![
                r"sym:src/Flame.php::Acme\Candle::Flame::cost".into(),
                r"sym:src/Flame.php::Acme\Candle::Glows::glow".into(),
                r"sym:src/Fuel/Kindling.php::Acme\Candle\Fuel::Kindling::light".into(),
                r"sym:src/helpers.php::Acme\Candle::avivar_ñ".into(),
            ],
            String::new(),
        ),
    ] {
        let (_t, root) = fixture(project);
        let dir = TempDir::new().unwrap();
        let store = SqliteStore::open(dir.path(), &root, 1).unwrap();
        let applied = store.apply(build(&root), 1).unwrap();
        assert_eq!(applied.rejected_items, 0, "{applied:?}");
        assert_eq!(linked(&store, &from, Relation::Calls), calls, "{project}");
        if !types.is_empty() {
            let found = linked(&store, &from, Relation::References);
            assert!(found.contains(&types), "{project}: {found:?}");
        }
    }
}

/// An import is an edge to the project file it names; a library's, a whole package's (`a.b.*`) and
/// a PHP function's are none. The per-file update finds the same ones as the walk.
#[test]
fn an_import_of_a_project_file_is_an_edge() {
    let java = "core/src/main/java/org/hearth/core";
    let kotlin = "core/src/main/kotlin/org/lantern/core";
    let expected = [
        vec![
            format!("app/src/main/java/org/hearth/app/Main.java -> file:{java}/Flame.java"),
            format!("app/src/main/java/org/hearth/app/Main.java -> file:{java}/fuel/Kindling.java"),
            format!("{java}/Flame.java -> file:{java}/fuel/Kindling.java"),
        ],
        vec![
            format!("app/src/main/kotlin/Main.kt -> file:{kotlin}/Flame.kt"),
            format!("app/src/main/kotlin/Main.kt -> file:{kotlin}/fuel/Kindling.kt"),
            format!("{kotlin}/Flame.kt -> file:{kotlin}/fuel/Kindling.kt"),
        ],
        vec![
            "Rakefile -> file:lib/ember.rb".into(),
            "lib/ember.rb -> file:lib/ember/flame.rb".into(),
            "lib/ember/flame.rb -> file:lib/ember/kindling.rb".into(),
            "spec/flame_spec.rb -> file:lib/ember.rb".into(),
            "test/flame_test.rb -> file:lib/ember.rb".into(),
        ],
        vec![
            "public/index.php -> file:src/helpers.php".into(),
            "src/Flame.php -> file:src/Fuel/Kindling.php".into(),
            "src/Flame.php -> file:src/helpers.php".into(),
            "tests/FlameTest.php -> file:src/Flame.php".into(),
            "tests/FlameTest.php -> file:src/Fuel/Kindling.php".into(),
        ],
    ];
    for ((project, _), expected) in PROJECTS.into_iter().zip(expected) {
        let (_t, root) = fixture(project);
        let batch = build(&root);
        assert_eq!(imports(&batch), expected, "{project}");
        let known = batch.replaces_files;
        // A build file is a walk of the whole project, not of itself.
        let is_code = |p: &str| !p.contains(".gradle") && p != "Gemfile";
        for file in (known.iter()).filter(|f| f.language.is_some() && is_code(&f.path)) {
            // Changed on disk, so the update reads it again.
            let text = std::fs::read_to_string(root.join(&file.path)).unwrap();
            write(&root, &file.path, &format!("{text}\n"));
            let after = extract_files(&config(&root), std::slice::from_ref(&file.path), &known);
            let own: Vec<&String> = (expected.iter())
                .filter(|e| e.starts_with(&format!("{} ->", file.path)))
                .collect();
            let found = imports(&after);
            assert_eq!(found.iter().collect::<Vec<_>>(), own, "{}", file.path);
        }
    }
}

/// The two forms of a PHP or Ruby path that must not leave the project or be guessed.
#[test]
fn an_import_out_of_the_project_is_none() {
    let tmp = TempDir::new().unwrap();
    write(
        tmp.path(),
        "a/x.php",
        "<?php\nrequire __DIR__ . '/y.php';\nrequire '/y.php';\nrequire $f;\nrequire __DIR__ . '/../../y.php';\nuse Up\\..\\Down;\n",
    );
    write(
        tmp.path(),
        "a/x.rb",
        "require_relative \"../../y\"\nrequire \"#{dir}/y\"\nrequire \"../y\"\n",
    );
    write(tmp.path(), "y.php", "<?php\n");
    write(tmp.path(), "y.rb", "\n");
    assert_eq!(imports(&build(tmp.path())), Vec::<String>::new());
}

#[test]
fn a_test_is_a_test() {
    let expected: [&[&str]; 4] = [
        &["burnsHot"],
        &["burns hot", "glows"],
        &["burns", "it is hot", "test_burns"],
        &["it_is_hot", "testBurns"],
    ];
    for ((project, _), expected) in PROJECTS.into_iter().zip(expected) {
        let (_t, root) = fixture(project);
        let batch = build(&root);
        let mut tests: Vec<&str> = (batch.nodes.iter())
            .filter(|n| n.kind == NodeKind::Symbol && n.extra["symbol_kind"] == "test")
            .map(|n| n.label.as_str())
            .collect();
        tests.sort_unstable();
        assert_eq!(tests, expected, "{project}");
    }
}

/// The build files name the packages and list their modules; nothing of them is run.
#[test]
fn the_build_files_are_packages() {
    let contains = |batch: &Batch, key: &str| -> Vec<String> {
        let mut out: Vec<String> = (batch.edges.iter())
            .filter(|e| e.src_key == key && e.dst_key.starts_with("pkg:"))
            .map(|e| e.dst_key.clone())
            .collect();
        out.sort();
        out
    };
    let (_t, root) = fixture("javaproj");
    let batch = build(&root);
    assert_eq!(
        package(&batch, "pkg:."),
        ("hearth", "Maven: core, app", "maven")
    );
    assert_eq!(
        package(&batch, "pkg:core"),
        ("hearth-core", "Maven", "maven")
    );
    assert_eq!(contains(&batch, "pkg:."), ["pkg:app", "pkg:core"]);
    let (_t, root) = fixture("kotlinproj");
    let batch = build(&root);
    assert_eq!(
        package(&batch, "pkg:."),
        ("lantern", "Gradle: core, app", "gradle")
    );
    assert_eq!(package(&batch, "pkg:core"), ("core", "Gradle", "gradle"));
    assert_eq!(contains(&batch, "pkg:."), ["pkg:app", "pkg:core"]);
    let (_t, root) = fixture("rubyproj");
    let batch = build(&root);
    assert_eq!(package(&batch, "pkg:."), ("ember", "Ruby gem", "rubygems"));
    let (_t, root) = fixture("phpproj");
    let batch = build(&root);
    let candle = ("acme/candle", "Candles and their wicks", "composer");
    assert_eq!(package(&batch, "pkg:."), candle);
}

/// With the language off its files are `File` nodes and nothing more; turned on again, a plain
/// build reads them although they did not change.
#[test]
fn turning_the_language_off_leaves_files_only() {
    for (project, language) in PROJECTS {
        let (_t, root) = fixture(project);
        let on = build(&root);
        let mut cfg = config(&root);
        cfg.languages.retain(|l| *l != language);
        let off = extract_project(&cfg, &on.replaces_files).unwrap();
        assert_eq!(symbols(&off), Vec::<String>::new(), "{project}");
        assert_eq!(imports(&off), Vec::<String>::new(), "{project}");
        let files = |b: &Batch| b.replaces_files.iter().chain(&b.seen_files).count();
        assert_eq!(files(&off), files(&on), "{project}");
        let again = extract_project(&config(&root), &off.replaces_files).unwrap();
        assert_eq!(symbols(&again), symbols(&on), "{project}");
    }
}

/// 8 MB of source misses the 250 ms deadline: a `File` node marked `timeout`, no symbols.
#[test]
fn a_file_that_does_not_parse_in_time_is_a_file_node() {
    for (ext, open, member, close) in [
        ("java", "class A {\n", "void f() { g(1, 2, 3); }\n", "}\n"),
        ("kt", "class A {\n", "fun f() { g(1, 2, 3) }\n", "}\n"),
        ("rb", "class A\n", "def f() g(1, 2, 3) end\n", "end\n"),
        (
            "php",
            "<?php\nclass A {\n",
            "function f() { g(1, 2, 3); }\n",
            "}\n",
        ),
    ] {
        let tmp = TempDir::new().unwrap();
        let body = member.repeat(8_000_000 / member.len());
        write(
            tmp.path(),
            &format!("big.{ext}"),
            &format!("{open}{body}{close}"),
        );
        let batch = build(tmp.path());
        let key = format!("file:big.{ext}");
        let file = batch.nodes.iter().find(|n| n.key == key).unwrap();
        assert_eq!(file.extra["timeout"], true, "{ext}");
        assert_eq!(symbols(&batch), Vec::<String>::new(), "{ext}");
    }
}

/// Junk, deep nesting and long lines in each language and build file: every one is a `File` node,
/// nothing panics, and the build ends.
#[test]
fn hostile_files() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let deep = 100_000;
    let mut files = Vec::new();
    let mut add = |rel: String, text: String| {
        write(root, &rel, &text);
        files.push(rel);
    };
    for ext in ["java", "kt", "rb", "php"] {
        let start = if ext == "php" { "<?php " } else { "" };
        let junk =
            "package namespace ; import use class { def fun ((( @ #[ <<< \u{7f} \" require ' }";
        add(format!("junk.{ext}"), format!("{start}{junk}"));
        let nest =
            |a: &str, b: &str| format!("{start}x = {}1{};\n", a.repeat(deep), b.repeat(deep));
        add(format!("parens.{ext}"), nest("(", ")"));
        add(format!("braces.{ext}"), nest("{ ", " }"));
        add(
            format!("chain.{ext}"),
            format!("{start}x{}", ".a()".repeat(deep)),
        );
        add(
            format!("scopes.{ext}"),
            format!("{start}{}", "A::".repeat(deep)),
        );
        add(
            format!("dots.{ext}"),
            format!("import {}b\n", "a.".repeat(deep)),
        );
    }
    for (name, unit) in [
        ("pom.xml", "<module><!--<parent>"),
        ("m/pom.xml", "<module>a</module>"),
        ("settings.gradle", "include '\n include \""),
        ("s/settings.gradle.kts", "include(\":a:b\",\n"),
        ("build.gradle", "/*"),
        ("Gemfile", "require \""),
        ("x.gemspec", "a.name = \"\n"),
        ("composer.json", "{\"autoload\":"),
    ] {
        add(name.to_owned(), unit.repeat(deep));
    }
    let folders: Vec<String> = (0..deep).map(|i| format!("\"f{i}\"")).collect();
    let psr4 = format!(
        "{{\"autoload\":{{\"psr-4\":{{\"A\\\\\":[{}]}}}}}}",
        folders.join(",")
    );
    add("p/composer.json".into(), psr4);
    let uses: String = (0..20_000).map(|i| format!("use A\\B{i};\n")).collect();
    add("p/uses.php".into(), format!("<?php\n{uses}"));
    let start = Instant::now();
    let batch = build(root);
    let took = start.elapsed();
    assert!(took < Duration::from_secs(60), "{took:?}");
    for f in files {
        let key = format!("file:{f}");
        assert!(batch.nodes.iter().any(|n| n.key == key), "{key}");
    }
}
