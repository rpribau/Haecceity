//! MC3 (0.3.1 §4.5, R7): no `Op`, tool, slash command, skill or subagent reaches the writer of `mcp.json`. The
//! writer functions of `hae_config::mcp_write` are called from the host's catalog verbs (behind their gate), its
//! settings verbs (ST6m, SETTINGS-UI §7.1: behind the settings gate and its confirmation) and from `hae mcp`
//! only: asserted over the sources, as `unattended_table_covers_every_key` reads them.

use std::path::{Path, PathBuf};

const WRITERS: &[&str] = &[
    "add_user_server",
    "add_user_servers",
    "add_project_server",
    "remove_user_server",
    "replace_user_server",
];

/// Where a call may stand, relative to `crates/`.
const ALLOWED: &[&str] = &[
    "hae-config/src/mcp_write.rs",
    "hae-host/src/catalog.rs",
    "hae-host/src/settings.rs",
    "hae/src/mcp_cmd.rs",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// `word` stands in `text` as a whole identifier.
fn names(text: &str, word: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word).any(|(i, _)| {
        !text[..i].chars().next_back().is_some_and(ident)
            && !text[i + word.len()..].chars().next().is_some_and(ident)
    })
}

#[test]
fn only_the_catalog_and_hae_mcp_reach_the_mcp_json_writer() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut seen = Vec::new();
    for krate in std::fs::read_dir(crates).unwrap().flatten() {
        let src = krate.path().join("src");
        if !src.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let rel = file
                .strip_prefix(crates)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            for w in WRITERS.iter().filter(|w| names(&text, w)) {
                assert!(
                    ALLOWED.contains(&rel.as_str()),
                    "{rel} names `{w}`: only the catalog's and the settings' gates and `hae mcp` may write mcp.json"
                );
                seen.push(rel.clone());
            }
        }
    }
    for must in [
        "hae-host/src/catalog.rs",
        "hae-host/src/settings.rs",
        "hae/src/mcp_cmd.rs",
    ] {
        assert!(
            seen.iter().any(|s| s == must),
            "{must} no longer calls the writer: {seen:?}"
        );
    }
    assert!(names("x(add_user_server)", "add_user_server"));
    assert!(!names("add_user_servers", "add_user_server"));
}
