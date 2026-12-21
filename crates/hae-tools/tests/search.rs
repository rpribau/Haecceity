//! `glob`, `grep` and `list`.
mod common;

use std::time::{Duration, SystemTime};

use common::Fixture;
use hae_protocol::keys;
use hae_tools::builtin::{GlobTool, GrepTool, ListTool};
use serde_json::json;

/// A project with a `.gitignore` (no git repo needed) and files with distinct mtimes.
fn project() -> Fixture {
    let fx = Fixture::new();
    fx.write(".gitignore", "ignored/\n*.log\n");
    fx.write("ignored/hidden.rs", "fn needle() {}\n");
    fx.write("debug.log", "needle\n");
    fx.write("src/old.rs", "fn needle() {}\n");
    fx.write("src/new.rs", "// needle here\nfn other() {}\n");
    fx.write("README.md", "no match\n");
    let set_mtime = |rel: &str, secs: u64| {
        let file = std::fs::File::options()
            .write(true)
            .open(fx.path(rel))
            .unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    };
    set_mtime("src/old.rs", 1_000_000);
    set_mtime("src/new.rs", 2_000_000);
    fx
}

#[tokio::test]
async fn glob_respects_gitignore_and_sorts_by_mtime() {
    let fx = project();
    let out = fx.run(&GlobTool, json!({"pattern": "*.rs"})).await.unwrap();
    assert_eq!(
        out.output,
        format!(
            "{}\n{}",
            fx.path("src/new.rs").display(),
            fx.path("src/old.rs").display()
        )
    );
    assert_eq!(fx.gate.asks()[0].permission, keys::GLOB);
    assert_eq!(fx.gate.asks()[0].patterns, ["*.rs"]);

    let out = fx
        .run(&GlobTool, json!({"pattern": "*.nope"}))
        .await
        .unwrap();
    assert_eq!(out.output, "No files found");
}

#[tokio::test]
async fn glob_limit_trailer() {
    let fx = Fixture::new();
    for i in 0..105 {
        fx.write(&format!("f{i:03}.txt"), "");
    }
    let out = fx
        .run(&GlobTool, json!({"pattern": "*.txt"}))
        .await
        .unwrap();
    let lines: Vec<&str> = out.output.lines().collect();
    assert_eq!(lines.len(), 102);
    assert_eq!(
        lines[101],
        "(Results are truncated: showing first 100 results. Consider using a more specific path or pattern.)"
    );
    // Same mtime ties break by path, so repeated runs agree.
    let again = fx
        .run(&GlobTool, json!({"pattern": "*.txt"}))
        .await
        .unwrap();
    assert_eq!(out.output, again.output);
}

#[tokio::test]
async fn grep_format_and_gitignore() {
    let fx = project();
    let out = fx
        .run(&GrepTool, json!({"pattern": "needle"}))
        .await
        .unwrap();
    assert_eq!(
        out.output,
        format!(
            "Found 2 matches\n{}:\n  Line 1: // needle here\n\n{}:\n  Line 1: fn needle() {{}}\n",
            fx.path("src/new.rs").display(),
            fx.path("src/old.rs").display()
        )
    );
    assert_eq!(fx.gate.asks()[0].permission, keys::GREP);

    let out = fx
        .run(&GrepTool, json!({"pattern": "needle", "include": "*.md"}))
        .await
        .unwrap();
    assert_eq!(out.output, "No files found");
    assert!(fx.run(&GrepTool, json!({"pattern": "("})).await.is_err());
}

#[tokio::test]
async fn grep_limit_trailer() {
    let fx = Fixture::new();
    let text: String = (0..150).map(|i| format!("hit {i}\n")).collect();
    fx.write("many.txt", text);
    let out = fx.run(&GrepTool, json!({"pattern": "hit"})).await.unwrap();
    assert!(
        out.output
            .starts_with("Found 100 matches (more matches available)\n"),
        "{}",
        out.output
    );
    assert!(out.output.contains("  Line 100: hit 99\n"));
    assert!(!out.output.contains("hit 100"));
    assert!(
        out.output
            .ends_with("\n(Results truncated. Consider using a more specific path or pattern.)")
    );
}

#[tokio::test]
async fn list_tree_respects_gitignore() {
    let fx = project();
    fx.write("node_modules/pkg/index.js", "");
    fx.write("src/deep/x.txt", "");
    let out = fx
        .run(&ListTool, json!({"path": fx.root, "ignore": ["*.md"]}))
        .await
        .unwrap();
    assert_eq!(
        out.output,
        format!(
            "{}/\n  src/\n    deep/\n      x.txt\n    new.rs\n    old.rs\n",
            fx.root.display()
        )
    );
    assert_eq!(fx.gate.asks()[0].permission, keys::LIST);

    std::fs::create_dir_all(fx.path("empty")).unwrap();
    let out = fx.run(&ListTool, json!({"path": "empty"})).await.unwrap();
    assert_eq!(out.output, "No files found");
}

#[tokio::test]
async fn list_limit_trailer() {
    let fx = Fixture::new();
    for i in 0..120 {
        fx.write(&format!("d/f{i:03}.txt"), "");
    }
    let out = fx.run(&ListTool, json!({})).await.unwrap();
    assert!(
        out.output.contains("      f099.txt\n") || out.output.contains("    f099.txt\n"),
        "{}",
        out.output
    );
    assert!(!out.output.contains("f100.txt"));
    assert!(out.output.ends_with("(Results are truncated: showing first 100 files. Use a more specific path or the ignore parameter.)"));
}

#[tokio::test]
async fn list_siblings_survive_a_large_subtree_at_the_limit() {
    let fx = Fixture::new();
    for i in 0..300 {
        fx.write(&format!("gcc/f{i:03}.o"), "");
    }
    fx.write("patches/0001.patch", "");
    fx.write("patches/0002.patch", "");
    fx.write("scripts/build.sh", "");
    let out = fx.run(&ListTool, json!({})).await.unwrap();
    assert!(
        out.output
            .contains("  patches/\n    0001.patch\n    0002.patch\n"),
        "{}",
        out.output
    );
    assert!(
        out.output.contains("  scripts/\n    build.sh\n"),
        "{}",
        out.output
    );
    assert!(!out.output.contains("f299.o"), "{}", out.output);
    assert!(
        out.output.contains("(Not fully listed: gcc/.)\n"),
        "{}",
        out.output
    );
    assert_eq!(out.metadata["truncated"], true);
}

#[tokio::test]
async fn list_limit_gives_every_directory_a_share() {
    let fx = Fixture::new();
    for d in 0..25 {
        for f in 0..5 {
            fx.write(&format!("d{d:02}/f{f}.txt"), "");
        }
    }
    let out = fx.run(&ListTool, json!({})).await.unwrap();
    assert_eq!(out.output.matches("f3.txt\n").count(), 25, "{}", out.output);
    assert!(!out.output.contains("f4.txt"), "{}", out.output);
    assert!(
        out.output.contains("(Not fully listed: d00/, d01/, d02/, d03/, d04/, d05/, d06/, d07/, d08/, d09/, d10/, d11/, d12/, d13/, d14/, d15/, d16/, d17/, d18/, d19/, and 5 more.)"),
        "{}",
        out.output
    );
}
