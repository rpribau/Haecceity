//! T117-003: the inventory of the places that start a program with a cleared or rebuilt
//! environment. Such a place drops what `scripts/test-home.sh` set. A debug `hae` whose HOME is not
//! the account's starts no real `claude` by itself (`hae_config::legacy::process_env`), so a new
//! one is safe when it gives a temporary HOME (never the person's) and runs a debug build.

use std::collections::BTreeMap;
use std::path::Path;

/// Each file with such places, and how many lines of it have one.
const KNOWN: &[(&str, usize)] = &[
    ("bench/hae_harbor/agent.py", 1),
    ("bench/hae_harbor/opencode.py", 1),
    ("bench/tests/test_bench.py", 1),
    ("crates/hae-config/src/tree.rs", 2),
    ("crates/hae-config/tests/t117.rs", 1),
    ("crates/hae-core/src/isolation.rs", 1),
    ("crates/hae-core/tests/t49_git.rs", 1),
    ("crates/hae-fixture-forge/src/git_http.rs", 1),
    ("crates/hae-fixture-forge/tests/selftest.rs", 1),
    // UPDATE.md §5.1: the installer and `<hae> --version`, with the person's HOME on purpose; a debug
    // build does it only where a test gave it a loopback address.
    ("crates/hae-host/src/update.rs", 2),
    ("crates/hae-host/tests/claude_picker.rs", 1),
    ("crates/hae-knowledge/src/safe_git.rs", 3),
    ("crates/hae-provider/src/claude_code/mod.rs", 1),
    ("crates/hae-provider/src/claude_code/setup.rs", 2),
    ("crates/hae-serve/src/term/pty.rs", 1),
    ("crates/hae-web/src/extract/pdf.rs", 1),
    ("crates/hae/src/launch.rs", 1),
    ("crates/hae/tests/acp_e2e.rs", 1),
    ("crates/hae/tests/app.rs", 1),
    ("crates/hae/tests/cli.rs", 2),
    ("crates/hae/tests/common/mod.rs", 3),
    ("crates/hae/tests/e2e_frontends.rs", 1),
    ("crates/hae/tests/e2e_subagent.rs", 1),
    ("crates/hae/tests/forge_cli.rs", 1),
    ("crates/hae/tests/isolation.rs", 14),
    ("crates/hae/tests/key_cli.rs", 1),
    ("crates/hae/tests/mcp_import.rs", 1),
    ("crates/hae/tests/parent.rs", 1),
    ("crates/hae/tests/retest_t5.rs", 1),
    ("crates/hae/tests/screen_reader.rs", 1),
    ("crates/hae/tests/serve_e2e.rs", 1),
    ("crates/hae/tests/serve_places.rs", 1),
    ("crates/hae/tests/t103.rs", 1),
    ("crates/hae/tests/t104.rs", 2),
    ("crates/hae/tests/t117.rs", 5),
    ("crates/hae/tests/t118.rs", 2),
    ("crates/hae/tests/t124.rs", 5),
    ("crates/hae/tests/t134.rs", 2),
    ("crates/hae/tests/t140_update.rs", 2),
    ("crates/hae/tests/t28.rs", 1),
    ("crates/hae/tests/t54b.rs", 3),
    ("crates/hae/tests/t54c.rs", 2),
    ("crates/hae/tests/t54d.rs", 1),
    ("crates/hae/tests/t87.rs", 3),
    ("crates/hae/tests/t89.rs", 1),
    ("crates/hae/tests/t90.rs", 2),
    ("crates/hae/tests/t91.rs", 3),
    ("crates/hae/tests/t95.rs", 1),
    ("crates/hae/tests/team_cli.rs", 1),
    ("crates/hae/tests/team_e2e.rs", 2),
    ("crates/hae/tests/team_gitea_e2e.rs", 3),
    ("crates/hae/tests/trust_t25.rs", 1),
    ("crates/hae/tests/trust_t27.rs", 1),
    ("crates/hae/tests/trust_t30.rs", 1),
    ("crates/hae/tests/trust_t31.rs", 1),
    ("crates/hae/tests/trust_t32.rs", 1),
    ("crates/hae/tests/trust_t33.rs", 1),
    ("crates/hae/tests/trust_t35.rs", 1),
    ("crates/hae/tests/trust_t36.rs", 1),
    ("crates/hae/tests/trust_t38.rs", 1),
    ("crates/hae/tests/trust_t42.rs", 2),
    ("crates/hae/tests/update.rs", 2),
    ("eval/ask_user_check.py", 1),
    ("eval/knowledge_first_check.py", 2),
    ("eval/plan_mode_check.py", 1),
    ("eval/run.py", 2),
    ("sandbox/up.sh", 1),
    ("scripts/check-site-docs.py", 1),
    ("scripts/claude-shape-shim.py", 1),
    ("scripts/measure-app/measure.py", 4),
    ("scripts/test-install.sh", 5),
    ("ui/e2e/cards.spec.ts", 1),
    ("ui/e2e/real-catalog.spec.ts", 1),
    ("ui/e2e/real-harness.ts", 2),
    ("ui/e2e/real-open.spec.ts", 2),
    ("ui/e2e/real-settings.spec.ts", 3),
    ("ui/e2e/real-team.spec.ts", 4),
];

fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, usize>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(name.as_str(), "node_modules" | "target" | "dist" | "static") {
                walk(root, &path, found);
            }
            continue;
        }
        let needles: &[&str] = match path.extension().and_then(|e| e.to_str()) {
            Some("rs") => &["env_clear("],
            Some("ts" | "mjs" | "js") => &["spawn(", "spawnSync(", "execFile", "execSync("],
            Some("sh") => &["env -i "],
            Some("py") => &["env="],
            _ => continue,
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let lines = text
            .lines()
            .filter(|l| needles.iter().any(|n| l.contains(n)))
            .count();
        let rel = path.strip_prefix(root).unwrap().display().to_string();
        if lines > 0 && !rel.ends_with("t117_launchers.rs") {
            found.insert(rel, lines);
        }
    }
}

/// The paths the public export leaves out: `NOT_PUBLIC` in scripts/public-tree.sh, the one list.
fn left_out_paths(root: &Path) -> Vec<String> {
    let script = std::fs::read_to_string(root.join("scripts/public-tree.sh"))
        .expect("scripts/public-tree.sh");
    let body = script
        .split("NOT_PUBLIC=\"")
        .nth(1)
        .expect("NOT_PUBLIC=\" in scripts/public-tree.sh");
    body.split('"')
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Whether a KNOWN entry is required. A file under a path the export leaves out is required only when that path
/// is in the tree (`present`); the other files are always required. None of the left-out paths is nested.
fn required(file: &str, left_out: &[String], present: &dyn Fn(&str) -> bool) -> bool {
    match left_out
        .iter()
        .find(|p| file == p.as_str() || file.starts_with(&format!("{p}/")))
    {
        Some(p) => present(p),
        None => true,
    }
}

/// The required entries whose file is not found.
fn gone<'a>(
    known: &'a BTreeMap<String, usize>,
    found: &BTreeMap<String, usize>,
    left_out: &[String],
    present: &dyn Fn(&str) -> bool,
) -> Vec<&'a String> {
    known
        .keys()
        .filter(|f| !found.contains_key(*f) && required(f, left_out, present))
        .collect()
}

#[test]
fn a_file_under_a_path_the_export_leaves_out_is_required_only_when_that_path_is_in_the_tree() {
    let left_out = ["bench", "CLAUDE.md"].map(str::to_owned);
    let none = |_: &str| false;
    let bench_in = |p: &str| p == "bench";
    let claude_in = |p: &str| p == "CLAUDE.md";
    assert!(!required("bench/hae_harbor/agent.py", &left_out, &none));
    assert!(required("bench/hae_harbor/agent.py", &left_out, &bench_in));
    assert!(!required(
        "bench/hae_harbor/agent.py",
        &left_out,
        &claude_in
    ));
    assert!(
        required("benchmarks/run.rs", &left_out, &none),
        "a folder is a whole path component"
    );
    assert!(required("crates/hae/tests/t1.rs", &left_out, &none));
    assert!(!required("CLAUDE.md", &left_out, &none));
    assert!(required("CLAUDE.md", &left_out, &claude_in));
}

#[test]
fn a_known_file_that_is_gone_fails_unless_the_export_leaves_its_folder_out() {
    let left_out = ["bench"].map(str::to_owned);
    let known = BTreeMap::from([("bench/a.py".to_owned(), 1), ("crates/x.rs".to_owned(), 1)]);
    let found = BTreeMap::new();
    let none = |_: &str| false;
    assert_eq!(gone(&known, &found, &left_out, &none), vec!["crates/x.rs"]);
    let bench_in = |p: &str| p == "bench";
    assert_eq!(
        gone(&known, &found, &left_out, &bench_in),
        vec!["bench/a.py", "crates/x.rs"]
    );
}

#[test]
fn the_left_out_paths_are_read_from_the_export_script() {
    let paths = left_out_paths(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    for p in ["bench", "docs/design", "CLAUDE.md"] {
        assert!(paths.iter().any(|l| l == p), "{p} in {paths:?}");
    }
}

#[test]
fn every_place_that_clears_the_environment_is_known() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = BTreeMap::new();
    for dir in [
        "crates", "ui/e2e", "ui/tests", "ui/tools", "scripts", "bench", "eval", "sandbox",
    ] {
        walk(&root, &root.join(dir), &mut found);
    }
    let known: BTreeMap<String, usize> = KNOWN.iter().map(|(f, n)| ((*f).to_owned(), *n)).collect();
    let changed: Vec<String> = found
        .iter()
        .filter(|(file, n)| known.get(*file) != Some(n))
        .map(|(file, n)| format!("    (\"{file}\", {n}),"))
        .collect();
    let present = |p: &str| root.join(p).exists();
    let missing = gone(&known, &found, &left_out_paths(&root), &present);
    assert!(
        changed.is_empty() && missing.is_empty(),
        "A place that starts a program with a cleared or rebuilt environment is new or gone. Check \
         that it gives a temporary HOME, never the person's, and that no release `hae` is started \
         there; then update KNOWN.\nNow:\n{}\nGone: {missing:?}",
        changed.join("\n")
    );
}
