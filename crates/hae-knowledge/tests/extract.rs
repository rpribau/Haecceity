//! KC2: the deterministic extractors (docs/design/KNOWLEDGE-CORE.md §3.1, §10 rows Extractors and
//! Git). Every test works on a copy of `tests/fixtures/proj` in a temporary directory (outside
//! any git repository, F13) whose files get one fixed mtime, so the goldens are stable.

use hae_knowledge::{
    Batch, ExtractConfig, FileSeen, Language, MemStore, NodeKind, Relation, Store, extract_files,
    extract_memory, extract_project,
};
use pretty_assertions::assert_eq;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MTIME: u64 = 1_700_000_000;
const SECRET: &str = "nvapi-PLANTED-SECRET";

fn set_mtime(path: &Path, secs: u64) {
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dst = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dst);
        } else {
            std::fs::copy(entry.path(), &dst).unwrap();
            set_mtime(&dst, MTIME);
        }
    }
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    set_mtime(&path, MTIME);
}

/// The fixture in `<tmp>/proj`, plus what the walk must never see: an ignored directory, an
/// ignored extension, `target/`, `node_modules/`, a hidden directory, an excluded directory.
fn fixture() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("proj");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/proj"),
        &root,
    );
    write(&root, "ignored/hidden.rs", "fn ignored_fn() {}\n");
    write(&root, "app.log", "log line\n");
    write(&root, "target/debug/build.rs", "fn built() {}\n");
    write(
        &root,
        "node_modules/left-pad/index.js",
        "function pad() {}\n",
    );
    write(&root, ".hidden/secret.rs", "fn hidden_fn() {}\n");
    write(&root, "vendor/lib.rs", "fn vendored() {}\n");
    let root = root.canonicalize().unwrap();
    (tmp, root)
}

fn config(root: &Path) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: vec![
            Language::Rust,
            Language::TypeScript,
            Language::Tsx,
            Language::JavaScript,
            Language::Python,
            Language::Go,
            Language::Bash,
            Language::Markdown,
        ],
        exclude: vec!["vendor/**".into()],
        max_files: 20_000,
        max_file_bytes: 1024 * 1024,
        git: false,
        secrets: vec![SECRET.into()],
    }
}

fn keys(batch: &Batch, kind: NodeKind) -> Vec<String> {
    (batch.nodes.iter())
        .filter(|n| n.kind == kind)
        .map(|n| n.key.clone())
        .collect()
}

fn node<'a>(batch: &'a Batch, key: &str) -> &'a hae_knowledge::NewNode {
    (batch.nodes.iter())
        .find(|n| n.key == key)
        .unwrap_or_else(|| panic!("no node {key}"))
}

fn has_edge(batch: &Batch, src: &str, relation: Relation, dst: &str) -> bool {
    (batch.edges.iter()).any(|e| e.src_key == src && e.relation == relation && e.dst_key == dst)
}

#[test]
fn fixture_golden() {
    let (_tmp, root) = fixture();
    let batch = extract_project(&config(&root), &[]).unwrap();
    let mut sorted = batch.clone();
    sorted.sort();
    assert_eq!(sorted, batch, "the batch leaves sorted");
    insta::assert_json_snapshot!("fixture_batch", batch);
}

#[test]
fn walk_skips_what_it_must() {
    let (_tmp, root) = fixture();
    let batch = extract_project(&config(&root), &[]).unwrap();
    let json = serde_json::to_string(&batch).unwrap();
    for absent in [
        "ignored/",
        "app.log",
        "target/",
        "node_modules",
        ".hidden",
        "vendor/lib.rs",
        "ignored_fn",
        "hidden_fn",
        "vendored",
        SECRET,
    ] {
        assert!(!json.contains(absent), "{absent} leaked into the batch");
    }
    let cfg = config(&root);
    for refused in [
        "ignored/hidden.rs",
        "app.log",
        "target/debug/build.rs",
        "node_modules/left-pad/index.js",
        ".hidden/secret.rs",
        "vendor/lib.rs",
        "../outside.rs",
        "/etc/hosts",
        "",
    ] {
        assert!(!cfg.accepts(refused), "accepts {refused:?}");
    }
    for accepted in [
        "src/lib.rs",
        "docs/guide.md",
        "src/new_file.rs",
        "web/app.ts",
    ] {
        assert!(cfg.accepts(accepted), "refuses {accepted:?}");
    }
    let absolute = root.join("src/lib.rs");
    assert!(cfg.accepts(absolute.to_str().unwrap()));
    // Every walked file is accepted, so the engine and the walk agree (F10).
    for f in &batch.replaces_files {
        assert!(cfg.accepts(&f.path), "walked but refused: {}", f.path);
    }
}

#[test]
fn symbols_per_language() {
    let (_tmp, root) = fixture();
    let batch = extract_project(&config(&root), &[]).unwrap();
    let mut lines: Vec<String> = Vec::new();
    for n in batch.nodes.iter().filter(|n| n.kind == NodeKind::Symbol) {
        lines.push(format!(
            "{} {} {} {}-{} | {}",
            n.extra["language"].as_str().unwrap(),
            n.key,
            n.extra["symbol_kind"].as_str().unwrap(),
            n.evidence.start.unwrap(),
            n.evidence.end.unwrap(),
            n.text,
        ));
    }
    for r in &batch.refs {
        lines.push(format!(
            "ref {} -{}-> {} @{}",
            r.src_key,
            r.relation.as_str(),
            r.name,
            r.start
        ));
    }
    for e in batch
        .edges
        .iter()
        .filter(|e| e.relation == Relation::Imports)
    {
        lines.push(format!("import {} -> {}", e.src_key, e.dst_key));
    }
    insta::assert_snapshot!("fixture_symbols", lines.join("\n"));
}

#[test]
fn batch_resolves_in_a_mem_store() {
    let (_tmp, root) = fixture();
    let batch = extract_project(&config(&root), &[]).unwrap();
    let store = MemStore::new();
    let applied = store.apply(batch, MTIME).unwrap();
    assert_eq!(applied.rejected_items, 0, "every edge's ends exist");
    assert!(applied.resolved_refs > 0);
    let targets = |key: &str, relation: Relation| -> Vec<(String, f32)> {
        let id = store.node(key).unwrap().unwrap().id;
        let mut out: Vec<(String, f32)> = (store.edges_of(id).unwrap().into_iter())
            .filter(|e| e.src == id && e.relation == relation)
            .map(|e| {
                let n = store.node_by_id(e.dst).unwrap().unwrap();
                (n.key, e.confidence)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    };
    assert_eq!(
        targets("sym:src/lib.rs::Store::open", Relation::Calls),
        [
            ("sym:src/lib.rs::helper".to_owned(), 1.0),
            ("sym:src/util.rs::clean".to_owned(), 0.7),
        ]
    );
    assert_eq!(
        targets("sym:src/net/mod.rs::fetch", Relation::Calls),
        [
            ("sym:src/lib.rs::Store::open".to_owned(), 0.7),
            ("sym:src/util.rs::clean".to_owned(), 0.7),
        ]
    );
    assert_eq!(
        targets("head:docs/guide.md#install", Relation::References),
        [
            ("file:src/lib.rs".to_owned(), 1.0),
            ("sym:src/lib.rs::Store".to_owned(), 0.7),
            ("sym:src/lib.rs::Store::open".to_owned(), 0.7),
        ]
    );
    assert_eq!(
        targets("head:docs/guide.md#details", Relation::References),
        [("sym:src/util.rs::clean".to_owned(), 0.7)]
    );
    let facts = store.map_facts().unwrap();
    let packages: Vec<(String, u64, u64)> = (facts.packages.iter())
        .map(|p| (p.item.label.clone(), p.modules, p.symbols))
        .collect();
    assert_eq!(
        packages,
        [
            // ., assets, docs, docs/notes, go, py/tool, scripts, src, src/net; 19 symbols over
            // Rust, Python, Go, Bash (the `demo` fixture package is under Fixtures and examples)
            ("fixture".to_owned(), 9, 19),
            ("fixture-web".to_owned(), 1, 7)
        ]
    );
    let docs: Vec<(String, u64)> = (facts.doc_areas.iter())
        .map(|d| (d.item.key.clone(), d.documents))
        .collect();
    // The nested `docs/notes` is still listed; the fixture's `tests/fixtures/demo` is counted.
    assert_eq!(
        docs,
        [
            ("docarea:docs".to_owned(), 2),
            ("docarea:.".to_owned(), 1),
            ("docarea:docs/notes".to_owned(), 1)
        ]
    );
    assert_eq!(facts.examples, 2);
}

/// Two refs of one source on one line (`foo(bar())`, or a Markdown line naming two symbols) must
/// both resolve. `MemStore::resolve_ref` in the base (KC0b) expired every `resolve` edge with the
/// same source, relation and line that was not a target of the ref being re-run, whatever its
/// name, so the later ref expired the earlier one's edge. Reported; KC1 fixed the stale rule
/// (it also matches the target's label).
#[test]
fn two_refs_on_one_line_both_resolve() {
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "Cargo.toml", "[package]\nname = \"p\"\n");
    write(
        tmp.path(),
        "src/lib.rs",
        "fn outer() { foo(bar()); }\nfn foo(_: ()) {}\nfn bar() {}\n",
    );
    let store = MemStore::new();
    store
        .apply(extract_project(&config(tmp.path()), &[]).unwrap(), MTIME)
        .unwrap();
    let outer = store.node("sym:src/lib.rs::outer").unwrap().unwrap();
    let calls = (store.edges_of(outer.id).unwrap().into_iter())
        .filter(|e| e.src == outer.id && e.relation == Relation::Calls)
        .count();
    assert_eq!(calls, 2);
}

/// dev-SWIFT addition: a root without a manifest used to have no package, so the map left the
/// code out; the root is now a package of its own (`tests/no_manifest.rs` has the rest).
#[test]
fn root_without_manifest_is_a_package() {
    let tmp = tempfile::tempdir().unwrap();
    write(tmp.path(), "main.rs", "fn main() {}\n");
    write(tmp.path(), "sub/lib.rs", "fn lib() {}\n");
    let batch = extract_project(&config(tmp.path()), &[]).unwrap();
    assert_eq!(keys(&batch, NodeKind::Package), ["pkg:."]);
    assert_eq!(keys(&batch, NodeKind::Module), ["mod:.", "mod:sub"]);
    let store = MemStore::new();
    store.apply(batch, MTIME).unwrap();
    assert!(store.map_facts().unwrap().has_concepts());
    // Markdown alone is no code: a folder of notes stays document areas only, no block (F4).
    let notes = tempfile::tempdir().unwrap();
    write(notes.path(), "a.md", "# A\n");
    let batch = extract_project(&config(notes.path()), &[]).unwrap();
    assert!(keys(&batch, NodeKind::Package).is_empty());
}

#[test]
fn a_file_over_the_byte_cap_is_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = config(tmp.path());
    cfg.max_file_bytes = 1024 * 1024;
    write(tmp.path(), "small.rs", "fn small() {}\n");
    write(tmp.path(), "big.rs", &"/".repeat(1024 * 1024 + 1));
    let batch = extract_project(&cfg, &[]).unwrap();
    assert_eq!(keys(&batch, NodeKind::File), ["file:small.rs"]);
    assert!(!cfg.accepts("big.rs"));
    assert!(extract_files(&cfg, &["big.rs".into()], &[]).is_empty());
}

#[test]
fn the_max_files_cap_cuts_the_walk() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..5 {
        write(tmp.path(), &format!("f{i}.rs"), "fn f() {}\n");
    }
    let mut cfg = config(tmp.path());
    cfg.max_files = 3;
    let batch = extract_project(&cfg, &[]).unwrap();
    assert_eq!(
        keys(&batch, NodeKind::File),
        ["file:f0.rs", "file:f1.rs", "file:f2.rs"]
    );
}

#[test]
fn nodes_per_file_are_capped() {
    let tmp = tempfile::tempdir().unwrap();
    let src: String = (0..6_000).map(|i| format!("fn f{i}() {{}}\n")).collect();
    write(tmp.path(), "many.rs", &src);
    let heads: String = (0..5_100).map(|i| format!("# h{i}\n\n")).collect();
    write(tmp.path(), "many.md", &heads);
    let batch = extract_project(&config(tmp.path()), &[]).unwrap();
    let symbols = keys(&batch, NodeKind::Symbol).len();
    assert_eq!(symbols, 5_000);
    assert_eq!(node(&batch, "file:many.rs").extra["truncated"], 1_000);
    // The `Document` counts too: 4 999 headings fit beside it.
    assert_eq!(keys(&batch, NodeKind::Heading).len(), 4_999);
    assert_eq!(node(&batch, "file:many.md").extra["truncated"], 101);
}

#[test]
fn size_and_mtime_skip_the_hash() {
    let (_tmp, root) = fixture();
    let cfg = config(&root);
    let first = extract_project(&cfg, &[]).unwrap();
    let lib = first
        .replaces_files
        .iter()
        .find(|f| f.path == "src/lib.rs")
        .unwrap()
        .clone();
    // Same size and mtime: not read, so a wrong hash in the cache survives (F14).
    let bogus = FileSeen {
        sha256: "0".repeat(64),
        ..lib.clone()
    };
    let batch = extract_project(&cfg, std::slice::from_ref(&bogus)).unwrap();
    assert!(batch.seen_files.contains(&bogus));
    assert!(!batch.replaces_files.iter().any(|f| f.path == "src/lib.rs"));
    assert!(
        keys(&batch, NodeKind::Symbol)
            .iter()
            .all(|k| !k.starts_with("sym:src/lib.rs"))
    );
    // Touched (new mtime) but the same bytes: hashed, found equal, only the cache row moves.
    set_mtime(&root.join("src/lib.rs"), MTIME + 60);
    let batch = extract_project(&cfg, std::slice::from_ref(&lib)).unwrap();
    let seen = batch
        .seen_files
        .iter()
        .find(|f| f.path == "src/lib.rs")
        .unwrap();
    assert_eq!((seen.mtime, &seen.sha256), (MTIME + 60, &lib.sha256));
    assert!(!batch.replaces_files.iter().any(|f| f.path == "src/lib.rs"));
    // Changed bytes: re-extracted.
    write(&root, "src/lib.rs", "pub fn only() {}\n");
    let batch = extract_project(&cfg, std::slice::from_ref(&lib)).unwrap();
    assert!(batch.replaces_files.iter().any(|f| f.path == "src/lib.rs"));
    assert_eq!(
        keys(&batch, NodeKind::Symbol)
            .into_iter()
            .filter(|k| k.starts_with("sym:src/lib.rs"))
            .collect::<Vec<_>>(),
        ["sym:src/lib.rs::only"]
    );
}

#[test]
fn rewalks_keep_the_store_in_step() {
    let (_tmp, root) = fixture();
    let cfg = config(&root);
    let store = MemStore::new();
    store
        .apply(extract_project(&cfg, &[]).unwrap(), MTIME)
        .unwrap();
    let before = store.stats().unwrap();
    // Nothing changed: the second walk re-reads only the manifests and changes nothing.
    let again = extract_project(&cfg, &store.files().unwrap()).unwrap();
    let mut replaced: Vec<&str> = again
        .replaces_files
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    replaced.sort();
    assert_eq!(
        replaced,
        [
            "Cargo.toml",
            "tests/fixtures/demo/package.json",
            "web/package.json"
        ]
    );
    let applied = store.apply(again, MTIME + 1).unwrap();
    assert_eq!((applied.expired, applied.rejected_items), (0, 0));
    assert_eq!(store.stats().unwrap().nodes, before.nodes);
    assert_eq!(store.stats().unwrap().edges, before.edges);
    // A changed file, a deleted file, a vanished directory.
    write(
        &root,
        "src/util.rs",
        "pub fn clean() {}\npub fn fresh() {}\n",
    );
    std::fs::remove_file(root.join("scripts/common.sh")).unwrap();
    std::fs::remove_dir_all(root.join("go")).unwrap();
    let batch = extract_project(&cfg, &store.files().unwrap()).unwrap();
    assert_eq!(batch.gone_files, ["go/main.go", "scripts/common.sh"]);
    assert!(batch.expire.contains(&"mod:go".to_owned()));
    store.apply(batch, MTIME + 2).unwrap();
    let live = |key: &str| store.node(key).unwrap().is_some_and(|n| n.live());
    assert!(live("sym:src/util.rs::fresh"));
    assert!(!live("sym:src/util.rs::trim"));
    assert!(!live("file:scripts/common.sh"));
    assert!(!live("sym:scripts/common.sh::log"));
    assert!(!live("mod:go"));
    assert!(!live("sym:go/main.go::Server::Start"));
    assert!(live("sym:src/util.rs::clean"));
    // The cross-file call into util.rs survived its re-extraction (§3.1).
    let open = store.node("sym:src/lib.rs::Store::open").unwrap().unwrap();
    let clean = store.node("sym:src/util.rs::clean").unwrap().unwrap();
    assert!(
        store
            .edges_of(open.id)
            .unwrap()
            .iter()
            .any(|e| e.dst == clean.id)
    );
}

#[test]
fn extract_files_does_the_named_paths() {
    let (_tmp, root) = fixture();
    let cfg = config(&root);
    let store = MemStore::new();
    store
        .apply(extract_project(&cfg, &[]).unwrap(), MTIME)
        .unwrap();
    let known = store.files().unwrap();
    write(&root, "src/util.rs", "pub fn clean() {}\n");
    write(
        &root,
        "src/extra/new.rs",
        "pub fn brand_new() { clean(); }\n",
    );
    std::fs::remove_file(root.join("web/lib.js")).unwrap();
    let batch = extract_files(
        &cfg,
        &[
            "src/util.rs".into(),
            "src/extra/new.rs".into(),
            "web/lib.js".into(),
            "ignored/hidden.rs".into(),
            "../escape.rs".into(),
        ],
        &known,
    );
    let replaced: Vec<&str> = batch
        .replaces_files
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(replaced, ["src/extra/new.rs", "src/util.rs"]);
    assert_eq!(batch.gone_files, ["web/lib.js"]);
    assert!(keys(&batch, NodeKind::Module).contains(&"mod:src/extra".to_owned()));
    assert!(has_edge(
        &batch,
        "pkg:.",
        Relation::Contains,
        "mod:src/extra"
    ));
    assert!(!serde_json::to_string(&batch).unwrap().contains("ignored"));
    let applied = store.apply(batch, MTIME + 1).unwrap();
    assert_eq!(applied.rejected_items, 0);
    let live = |key: &str| store.node(key).unwrap().is_some_and(|n| n.live());
    assert!(live("sym:src/extra/new.rs::brand_new"));
    assert!(!live("sym:src/util.rs::trim"));
    assert!(!live("file:web/lib.js"));
    // A manifest among the paths restates the whole package structure (a project walk).
    let batch = extract_files(&cfg, &["Cargo.toml".into()], &store.files().unwrap());
    assert!(keys(&batch, NodeKind::Package).len() == 3);
    assert!(keys(&batch, NodeKind::Commit).is_empty());
}

#[test]
fn a_secret_looking_config_key_stores_no_value() {
    let (_tmp, root) = fixture();
    let batch = extract_project(&config(&root), &[]).unwrap();
    let key = node(&batch, "cfg:hae.jsonc:providers.nvidia.api_key");
    assert_eq!(key.text, "");
    assert_eq!(key.extra["secret"], true);
    assert_eq!(node(&batch, "cfg:hae.jsonc:model").text, "nvidia/nemotron");
    assert!(has_edge(
        &batch,
        "cfg:hae.jsonc:model",
        Relation::Configures,
        "pkg:."
    ));
    // A value that is a known secret under an innocent key is scrubbed.
    let mut cfg = config(&root);
    cfg.secrets = vec!["nvidia/nemotron".into()];
    let batch = extract_project(&cfg, &[]).unwrap();
    assert_eq!(node(&batch, "cfg:hae.jsonc:model").text, "***");
}

#[test]
fn symlinks_are_not_followed() {
    let (tmp, root) = fixture();
    let outside = tmp.path().join("outside");
    write(&outside, "secret.rs", "fn outside_secret() {}\n");
    std::os::unix::fs::symlink(outside.join("secret.rs"), root.join("src/link.rs")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("linked")).unwrap();
    let cfg = config(&root);
    let batch = extract_project(&cfg, &[]).unwrap();
    let json = serde_json::to_string(&batch).unwrap();
    assert!(!json.contains("outside_secret") && !json.contains("link"));
    assert!(!cfg.accepts("src/link.rs"));
    assert!(!cfg.accepts("linked/secret.rs"));
    let batch = extract_files(
        &cfg,
        &["src/link.rs".into(), "linked/secret.rs".into()],
        &[],
    );
    assert!(batch.is_empty());
}

#[test]
fn memory_entries_follow_the_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("memory");
    write(
        &dir,
        "MEMORY.md",
        "first fact\n§\nthe key is nvapi-MEMSECRET\n§\n\n§\nthird   fact\n",
    );
    let learned = tmp.path().join("proj/.hae/learned.md");
    write(
        learned.parent().unwrap(),
        "learned.md",
        "always run the gate",
    );
    let secrets = vec!["nvapi-MEMSECRET".to_owned()];
    let batch = extract_memory(&dir, Some(&learned), &secrets, 42);
    let mut entries: Vec<(String, String)> = (batch.nodes.iter())
        .map(|n| (n.key.split('/').next().unwrap().to_owned(), n.text.clone()))
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        [
            ("mem:.hae".to_owned(), "always run the gate".to_owned()),
            ("mem:MEMORY.md".to_owned(), "first fact".to_owned()),
            ("mem:MEMORY.md".to_owned(), "the key is ***".to_owned()),
            ("mem:MEMORY.md".to_owned(), "third fact".to_owned()),
        ]
    );
    assert!(batch.nodes.iter().all(|n| n.valid_from == 42));
    let user = dir.join("USER.md").to_string_lossy().into_owned();
    assert_eq!(batch.gone_files, [user]);
    let store = MemStore::new();
    store.apply(batch, 42).unwrap();
    // An entry removed from the file expires.
    write(&dir, "MEMORY.md", "first fact\n");
    store
        .apply(extract_memory(&dir, Some(&learned), &secrets, 43), 43)
        .unwrap();
    assert_eq!(store.stats().unwrap().nodes, 2);
    // A project walk never reports the memory files gone (they are not project paths).
    let project = tmp.path().join("proj");
    write(&project, "a.rs", "fn a() {}\n");
    let batch = extract_project(&config(&project), &store.files().unwrap()).unwrap();
    assert!(batch.gone_files.is_empty());
}

fn git(root: &Path, args: &[&str]) -> bool {
    std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Ann Author")
        .env("GIT_AUTHOR_EMAIL", "ann@example.invalid")
        .env("GIT_COMMITTER_NAME", "Ann Author")
        .env("GIT_COMMITTER_EMAIL", "ann@example.invalid")
        .env("GIT_AUTHOR_DATE", "2026-01-02T03:04:05Z")
        .env("GIT_COMMITTER_DATE", "2026-01-02T03:04:05Z")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn git_commits_touch_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    if !git(&root, &["init", "-q"]) {
        eprintln!("git is not available here; the parser and absent-git paths are unit-tested");
        return;
    }
    write(&root, "a.rs", "fn a() {}\n");
    assert!(git(&root, &["add", "."]));
    assert!(git(&root, &["commit", "-q", "-m", "add a"]));
    write(&root, "b.rs", "fn b() {}\n");
    assert!(git(&root, &["add", "."]));
    assert!(git(
        &root,
        &["commit", "-q", "-m", "add b", "-m", "with a body"]
    ));
    write(&root, "a.rs", "fn a2() {}\n");
    write(&root, "gone.rs", "fn g() {}\n");
    assert!(git(&root, &["add", "."]));
    assert!(git(&root, &["commit", "-q", "-m", "change a, add gone"]));
    std::fs::remove_file(root.join("gone.rs")).unwrap();
    let mut cfg = config(&root);
    cfg.git = true;
    let batch = extract_project(&cfg, &[]).unwrap();
    let commits: Vec<&hae_knowledge::NewNode> = (batch.nodes.iter())
        .filter(|n| n.kind == NodeKind::Commit)
        .collect();
    assert_eq!(commits.len(), 3);
    let mut subjects: Vec<&str> = commits.iter().map(|c| c.label.as_str()).collect();
    subjects.sort();
    assert_eq!(subjects, ["add a", "add b", "change a, add gone"]);
    let with_body = commits.iter().find(|c| c.label == "add b").unwrap();
    assert_eq!(with_body.text, "with a body");
    assert_eq!(with_body.valid_from, 1_767_323_045);
    assert!(!serde_json::to_string(&batch).unwrap().contains("Ann"));
    assert_eq!(with_body.extra["author"].as_str().unwrap().len(), 8);
    let touches: Vec<(&str, &str)> = (batch.edges.iter())
        .filter(|e| e.relation == Relation::Touches)
        .map(|e| {
            let subject = &node(&batch, &e.src_key).label;
            (subject.as_str(), e.dst_key.as_str())
        })
        .collect();
    let mut touches = touches;
    touches.sort();
    // `gone.rs` no longer exists: no edge to it, and the commit says its path (T133-003).
    let added = commits.iter().find(|c| c.label == "change a, add gone");
    assert_eq!(
        added.unwrap().extra[hae_knowledge::OTHER_FILES_KEY],
        serde_json::json!(["gone.rs"])
    );
    assert_eq!(
        touches,
        [
            ("add a", "file:a.rs"),
            ("add b", "file:b.rs"),
            ("change a, add gone", "file:a.rs"),
        ]
    );
    // The commits under one level-0 node (UID-W4, A-K6), from the oldest commit's time.
    let history = node(&batch, "history:.");
    assert_eq!(
        (history.kind, history.valid_from),
        (NodeKind::History, 1_767_323_045)
    );
    let held = (batch.edges.iter())
        .filter(|e| e.src_key == "history:." && e.relation == Relation::Contains)
        .count();
    assert_eq!(held, 3);
    let store = MemStore::new();
    assert_eq!(store.apply(batch, 0).unwrap().rejected_items, 0);
}

/// A repository with one commit (and `remote`, when given) in a fresh temporary directory.
fn repo_with(remote: Option<&str>) -> Option<(tempfile::TempDir, PathBuf)> {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("billing");
    std::fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    if !git(&root, &["init", "-q", "-b", "main"]) {
        eprintln!("git is not available here; the identity is unit-tested with a fake git");
        return None;
    }
    write(&root, "a.rs", "fn a() {}\n");
    assert!(git(&root, &["add", "."]));
    assert!(git(&root, &["commit", "-q", "-m", "add a"]));
    if let Some(url) = remote {
        assert!(git(&root, &["remote", "add", "origin", url]));
    }
    Some((tmp, root))
}

#[test]
fn a_repository_its_forge_and_branch_from_the_remote() {
    let Some((_tmp, root)) = repo_with(Some("https://user:tok@GitHub.com/Acme/billing.git")) else {
        return;
    };
    let mut cfg = config(&root);
    cfg.git = true;
    let batch = extract_project(&cfg, &[]).unwrap();
    assert_eq!(
        keys(&batch, NodeKind::Repository),
        ["repo:github.com/Acme/billing"]
    );
    let repo = node(&batch, "repo:github.com/Acme/billing");
    assert_eq!(repo.label, "Acme/billing");
    // The normalised remote only: no credentials, no path of this machine.
    assert_eq!(
        repo.extra,
        serde_json::json!({ "remote": "github.com/Acme/billing" })
    );
    assert_eq!(keys(&batch, NodeKind::Forge), ["forge:github.com"]);
    assert_eq!(
        keys(&batch, NodeKind::Branch),
        ["branch:github.com/Acme/billing@main"]
    );
    assert!(has_edge(
        &batch,
        "repo:github.com/Acme/billing",
        Relation::HostedOn,
        "forge:github.com"
    ));
    assert!(has_edge(
        &batch,
        "branch:github.com/Acme/billing@main",
        Relation::InRepository,
        "repo:github.com/Acme/billing"
    ));
    let commit = keys(&batch, NodeKind::Commit).pop().unwrap();
    assert!(has_edge(
        &batch,
        &commit,
        Relation::InRepository,
        "repo:github.com/Acme/billing"
    ));
    let json = serde_json::to_string(&batch).unwrap();
    let tmp_root = root.to_string_lossy().into_owned();
    assert!(!json.contains(&tmp_root), "an absolute path in a node");
    assert!(!json.contains("tok"), "a credential in a node");
    let store = MemStore::new();
    assert_eq!(store.apply(batch, 0).unwrap().rejected_items, 0);
}

#[test]
fn a_project_without_a_remote_is_a_local_repository() {
    let Some((_tmp, root)) = repo_with(None) else {
        return;
    };
    let hash = hae_knowledge::registry::project_hash(&root);
    let id = hae_knowledge::extract::git::identity(&root).unwrap();
    assert_eq!(id.repository, format!("repo:local/{hash}"));
    assert_eq!((id.label.as_str(), id.remote.as_deref()), ("billing", None));
    assert_eq!(id.forge(), None);
    let mut cfg = config(&root);
    cfg.git = true;
    let batch = extract_project(&cfg, &[]).unwrap();
    assert_eq!(
        keys(&batch, NodeKind::Repository),
        [format!("repo:local/{hash}")]
    );
    assert!(keys(&batch, NodeKind::Forge).is_empty());
    assert_eq!(node(&batch, &id.repository).extra, serde_json::json!({}));
    // A local (`file`) remote is a hash of it, never its path.
    assert!(git(
        &root,
        &["remote", "add", "origin", "/srv/git/billing.git"]
    ));
    let local = hae_knowledge::extract::git::identity(&root).unwrap();
    assert!(local.repository.starts_with("repo:local/"));
    assert_ne!(local.repository, id.repository);
    assert!(!local.repository.contains("srv"));
}

#[test]
fn not_a_repository_is_no_commits_and_no_error() {
    let (_tmp, root) = fixture();
    let mut cfg = config(&root);
    cfg.git = true;
    let batch = extract_project(&cfg, &[]).unwrap();
    assert!(keys(&batch, NodeKind::Commit).is_empty());
    assert!(keys(&batch, NodeKind::History).is_empty());
    let without = extract_project(&config(&root), &[]).unwrap();
    assert_eq!(batch, without);
}

#[test]
fn a_missing_root_is_an_error() {
    let cfg = config(Path::new("/nonexistent/hae-kc2-root"));
    assert!(extract_project(&cfg, &[]).is_err());
}

#[test]
fn languages_by_extension_and_config() {
    for (path, lang) in [
        ("a.rs", Some(Language::Rust)),
        ("a.ts", Some(Language::TypeScript)),
        ("a.mts", Some(Language::TypeScript)),
        ("a.tsx", Some(Language::Tsx)),
        ("a.jsx", Some(Language::JavaScript)),
        ("a.cjs", Some(Language::JavaScript)),
        ("a.py", Some(Language::Python)),
        ("a.go", Some(Language::Go)),
        ("a.sh", Some(Language::Bash)),
        ("a.swift", Some(Language::Swift)),
        ("a.MD", Some(Language::Markdown)),
        ("a.c", Some(Language::C)),
        ("a.h", Some(Language::C)),
        ("a.cc", Some(Language::Cpp)),
        ("a.HPP", Some(Language::Cpp)),
        ("a.cs", Some(Language::CSharp)),
        ("a.java", Some(Language::Java)),
        ("a.kt", Some(Language::Kotlin)),
        ("build.gradle.kts", Some(Language::Kotlin)),
        ("a.rb", Some(Language::Ruby)),
        ("sub/Rakefile", Some(Language::Ruby)),
        ("Gemfile", Some(Language::Ruby)),
        ("a.php", Some(Language::Php)),
        ("a.gradle", None),
        ("a.m", None),
        ("Makefile", None),
    ] {
        assert_eq!(Language::from_path(Path::new(path)), lang, "{path}");
    }
    // A language left out of `languages` gives a `File` node and nothing else.
    let (_tmp, root) = fixture();
    let mut cfg = config(&root);
    cfg.languages = vec![Language::Markdown];
    let batch = extract_project(&cfg, &[]).unwrap();
    assert!(keys(&batch, NodeKind::Symbol).is_empty());
    assert!(keys(&batch, NodeKind::File).contains(&"file:src/lib.rs".to_owned()));
    assert!(!keys(&batch, NodeKind::Document).is_empty());
}

/// §10: 2 000 generated files under 10 s. `cargo test -p hae-knowledge --test extract --
/// --ignored` runs it.
#[test]
#[ignore]
fn two_thousand_files_in_time() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..2_000 {
        let src: String = (0..20)
            .map(|j| format!("pub fn f{i}_{j}() {{ f{i}_{}(); }}\n", (j + 1) % 20))
            .collect();
        write(tmp.path(), &format!("m{}/f{i}.rs", i % 40), &src);
    }
    write(tmp.path(), "Cargo.toml", "[package]\nname = \"big\"\n");
    let start = SystemTime::now();
    let batch = extract_project(&config(tmp.path()), &[]).unwrap();
    let elapsed = start.elapsed().unwrap();
    assert_eq!(keys(&batch, NodeKind::File).len(), 2_001);
    assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
}

/// FR1 (V0.3.1 §5.3): the reading progress counts the files read, `(0, total)` first, `done`
/// rising by one to `total`; a second build with nothing changed reports no total above zero.
#[test]
fn progress_counts_the_files_read() {
    use hae_knowledge::extract::extract_project_with;
    use std::cell::RefCell;
    let (_tmp, root) = fixture();
    let cfg = config(&root);
    let calls = RefCell::new(Vec::new());
    let batch = extract_project_with(&cfg, &[], &|d, t| calls.borrow_mut().push((d, t))).unwrap();
    let calls = calls.into_inner();
    let total = batch.replaces_files.len() as u64;
    assert!(total > 0);
    assert_eq!(calls.first(), Some(&(0, total)));
    assert!(calls.iter().all(|&(_, t)| t == total));
    let done: Vec<u64> = calls.iter().map(|&(d, _)| d).collect();
    assert_eq!(
        done,
        (0..=total).collect::<Vec<_>>(),
        "monotonic, by one, ends at total"
    );

    let store = MemStore::new();
    store.apply(batch, MTIME).unwrap();
    let again = RefCell::new(Vec::new());
    let known = store.files().unwrap();
    extract_project_with(&cfg, &known, &|d, t| again.borrow_mut().push((d, t))).unwrap();
    assert_eq!(again.into_inner(), vec![(0, 0)]);
}
