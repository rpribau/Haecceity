//! `cargo run -p hae-config --example skills_check -- <dir>`: run the real skill loader on
//! every skill folder under `<dir>`, one folder at a time (so the cap and name shadowing hide
//! nothing), and print one JSON line per folder: `{"dir", "loaded", "name", "description",
//! "warnings", "status"}`; it applies the frontmatter rules only (`read_skill_dir`), not the trust
//! guard that holds back installed skills (TR4), since the question is whether a skill parses;
//! `status` is `ready` or what the skill needs on this host with the built-in tools (no MCP).
//! Read-only: it parses `SKILL.md` frontmatter and runs nothing. Used by `scripts/skills_compat.py`.

use std::path::{Path, PathBuf};

/// Folders below `<dir>` searched for `SKILL.md` (symlinked folders are followed).
const MAX_DEPTH: usize = 6;

fn skill_dirs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if dir.join("SKILL.md").is_file() {
        out.push(dir.to_path_buf());
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            !name.starts_with('.') && name != "node_modules" && p.is_dir()
        })
        .collect();
    children.sort();
    for child in children.into_iter().filter(|_| depth < MAX_DEPTH) {
        skill_dirs(&child, depth + 1, out);
    }
}

fn main() {
    let Some(root) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: skills_check <dir>");
        std::process::exit(2);
    };
    let mut dirs = Vec::new();
    skill_dirs(&root, 0, &mut dirs);
    let shown = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();
    for dir in dirs {
        let (skill, warnings) = hae_config::read_skill_dir(&dir);
        let full = dir.display().to_string();
        let warnings: Vec<String> = warnings
            .iter()
            .map(|w| w.replacen(&full, &shown(&dir), 1))
            .collect();
        let line = serde_json::json!({
            "dir": shown(&dir),
            "loaded": skill.is_some(),
            "name": skill.as_ref().map(|s| s.name.clone()),
            "description": skill.as_ref().map(|s| s.description.clone()),
            "warnings": warnings,
            "status": skill.as_ref().map(|s| {
                hae_config::readiness(s, hae_config::BUILTIN_TOOLS)
                    .err()
                    .unwrap_or_else(|| "ready".to_owned())
            }),
        });
        println!("{line}");
    }
}
