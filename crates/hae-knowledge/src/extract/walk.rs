//! The project walk (§3.1, F13) and its single-path twin [`accepts`] (F10). Both refuse the same
//! things: hidden components, `target/`, `node_modules/`, `.git/` at any depth, `exclude` globs,
//! `.gitignore`/`.ignore` rules from the root down (also without a `.git`: `require_git(false)`),
//! symlinks, and files over `max_file_bytes`. The project root is the boundary: ignore files above
//! it, the global gitignore and `.git/info/exclude` are not read, so a store does not depend on
//! the machine it was built on.

use super::{ExtractConfig, parent};
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use ignore::gitignore::GitignoreBuilder;
use std::path::{Component, Path};

const ALWAYS_SKIPPED: [&str; 3] = ["target", "node_modules", ".git"];

/// One file the walk accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Walked {
    pub path: String,
    pub bytes: u64,
    pub mtime: u64,
}

pub(crate) fn mtime(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

fn excludes(cfg: &ExtractConfig) -> GlobSet {
    let mut b = GlobSetBuilder::new();
    for g in &cfg.exclude {
        match Glob::new(g) {
            Ok(g) => {
                b.add(g);
            }
            Err(e) => tracing::warn!("knowledge.exclude {g:?} ignored: {e}"),
        }
    }
    b.build().unwrap_or_else(|_| GlobSet::empty())
}

/// Directories the walk enters at most: `max_files`, and never fewer than this (a tree of empty
/// or skipped folders costs time with no file to show for it; T49's 200 000 empty directories
/// took 4.6 s per walk).
pub(crate) const MIN_DIRS: usize = 1_000;

/// Every accepted regular file under the root, sorted by path, at most `max_files`, entering at
/// most `max(max_files, MIN_DIRS)` directories (a warning names either cut).
pub(crate) fn walk(cfg: &ExtractConfig) -> Vec<Walked> {
    walk_with(cfg, cfg.max_files.max(MIN_DIRS))
}

pub(crate) fn walk_with(cfg: &ExtractConfig, max_dirs: usize) -> Vec<Walked> {
    if home_or_above(&cfg.root) {
        return Vec::new();
    }
    let globs = excludes(cfg);
    let root = cfg.root.clone();
    let filter_root = root.clone();
    let walker = WalkBuilder::new(&root)
        .hidden(true)
        .parents(false)
        .ignore(true)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .require_git(false)
        .follow_links(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(move |e| {
            let name = e.file_name().to_string_lossy();
            if ALWAYS_SKIPPED.contains(&name.as_ref()) || key_folder(e.path()) {
                return false;
            }
            match e.path().strip_prefix(&filter_root) {
                Ok(rel) if !rel.as_os_str().is_empty() => !globs.is_match(rel),
                _ => true,
            }
        })
        .build();
    let mut out = Vec::new();
    let mut dirs = 0usize;
    for entry in walker.flatten() {
        if entry.file_type().is_some_and(|t| t.is_dir()) {
            dirs += 1;
            if dirs > max_dirs {
                tracing::warn!(
                    "knowledge: the walk stopped after {max_dirs} directories; {} and later \
                     folders are not in the graph",
                    entry.path().display()
                );
                break;
            }
            continue;
        }
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(&root) else {
            continue;
        };
        let Some(rel) = slash_path(rel) else {
            continue;
        };
        // T95-001: `prod.env` is not hidden, and is no more read than `.env`.
        if hae_config::guarded_read(&rel) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() > cfg.max_file_bytes {
            continue;
        }
        if out.len() >= cfg.max_files {
            tracing::warn!(
                "knowledge: the walk stopped at {} files (knowledge.max_files); {rel} and later \
                 files are not in the graph",
                cfg.max_files
            );
            break;
        }
        out.push(Walked {
            path: rel,
            bytes: meta.len(),
            mtime: mtime(&meta),
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// T94-001: whether `root` is the person's home folder or one above it. Such a folder is not a
/// project: it is never walked.
pub fn home_or_above(root: &Path) -> bool {
    std::env::home_dir().is_some_and(|home| covers(root, &home))
}

fn covers(root: &Path, home: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    real(home).starts_with(real(root))
}

/// FR5 `[P10]`: Haecceity's model key folder (`model-keys/` holding a `keys.json`) is never
/// walked, by its shape: this crate cannot ask where the data folder is. ST7a: nor is the folder
/// of the secrets typed in the page (`secrets/` holding a file named by 32 hexadecimal digits).
fn key_folder(dir: &Path) -> bool {
    let named = |name: &str| dir.file_name().is_some_and(|n| n == name);
    (named("model-keys")
        && (std::fs::symlink_metadata(dir.join("keys.json")).is_ok() || has_key_temp(dir)))
        || (named("secrets") && has_secret(dir))
}

fn has_secret(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            let name = e.file_name();
            name.len() == 32
                && name
                    .to_string_lossy()
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit())
        })
    })
}

/// A `keys.json.<pid>.<hex>.tmp` left by a crashed first save holds the key too (T56-009).
fn has_key_temp(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("keys.json.") && name.ends_with(".tmp")
        })
    })
}

/// A relative path as `/`-joined UTF-8 normal components; `None` for anything else.
fn slash_path(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(p) => parts.push(p.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `raw` (project-relative, or absolute under the root) as a clean project-relative path.
pub(crate) fn relative(cfg: &ExtractConfig, raw: &str) -> Option<String> {
    let p = Path::new(raw);
    let rel = if p.is_absolute() {
        p.strip_prefix(&cfg.root).ok()?
    } else {
        p
    };
    slash_path(rel)
}

/// A path the walk could have produced: relative, no hidden or always-skipped component (memory
/// files in `known` are absolute or under `.hae/`, so a project walk never reports them gone).
pub(crate) fn walkable_shape(path: &str) -> bool {
    !path.starts_with('/')
        && !hae_config::guarded_read(path)
        && path
            .split('/')
            .all(|c| !c.is_empty() && !c.starts_with('.') && !ALWAYS_SKIPPED.contains(&c))
}

pub(crate) fn accepts(cfg: &ExtractConfig, raw: &str) -> bool {
    let Some(rel) = relative(cfg, raw) else {
        return false;
    };
    if !walkable_shape(&rel) || rel == crate::OUTSIDE {
        return false;
    }
    let full = cfg.root.join(&rel);
    let meta = std::fs::symlink_metadata(&full).ok();
    if meta.as_ref().is_some_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
    if meta
        .as_ref()
        .is_some_and(|m| m.is_file() && m.len() > cfg.max_file_bytes)
    {
        return false;
    }
    // The exclude globs, on the path and on every parent directory (the walk prunes directories).
    let globs = excludes(cfg);
    let mut dir = rel.clone();
    loop {
        if globs.is_match(&dir) {
            return false;
        }
        let up = parent(&dir);
        if up == "." {
            break;
        }
        dir = up;
    }
    // Every directory from the root down to the file's own: any ignored ancestor refuses it.
    let parts: Vec<&str> = rel.split('/').collect();
    for depth in 0..parts.len() {
        // A symlinked directory on the way would lead outside what the walk sees.
        if depth + 1 < parts.len()
            && std::fs::symlink_metadata(cfg.root.join(parts[..=depth].join("/")))
                .is_ok_and(|m| m.file_type().is_symlink())
        {
            return false;
        }
        if depth + 1 < parts.len() && key_folder(&cfg.root.join(parts[..=depth].join("/"))) {
            return false;
        }
        let target_is_dir = depth + 1 < parts.len() || is_dir;
        let target = parts[..=depth].join("/");
        if ignored(cfg, &parts[..depth], &target, target_is_dir) {
            return false;
        }
    }
    true
}

/// Whether `target` is ignored by the ignore files of `dirs` (the directories above it, root
/// first): the deepest rule that matches decides; `.ignore` beats `.gitignore` in one directory.
fn ignored(cfg: &ExtractConfig, dirs: &[&str], target: &str, is_dir: bool) -> bool {
    for depth in (0..=dirs.len()).rev() {
        let dir = cfg.root.join(dirs[..depth].join("/"));
        let rel_in_dir = target.split('/').skip(depth).collect::<Vec<_>>().join("/");
        for name in [".ignore", ".gitignore"] {
            let file = dir.join(name);
            if !file.is_file() {
                continue;
            }
            let mut b = GitignoreBuilder::new(&dir);
            if b.add(&file).is_some() {
                continue;
            }
            let Ok(gi) = b.build() else {
                continue;
            };
            let m = gi.matched(&rel_in_dir, is_dir);
            if m.is_ignore() {
                return true;
            }
            if m.is_whitelist() {
                return false;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The directory cap, by count: 50 empty folders sorted before the one file; a cap of 10
    /// stops before it, a cap of 100 reaches it, and the default cap is at least `MIN_DIRS`.
    #[test]
    fn the_walk_stops_after_max_dirs_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for i in 0..50 {
            std::fs::create_dir(root.join(format!("d{i:03}"))).unwrap();
        }
        std::fs::create_dir(root.join("zzz")).unwrap();
        std::fs::write(root.join("zzz/a.rs"), "fn a() {}\n").unwrap();
        let cfg = ExtractConfig {
            root,
            languages: vec![crate::Language::Rust],
            exclude: Vec::new(),
            max_files: 5,
            max_file_bytes: 1024,
            git: false,
            secrets: Vec::new(),
        };
        assert!(walk_with(&cfg, 10).is_empty());
        let paths = |w: Vec<Walked>| w.into_iter().map(|w| w.path).collect::<Vec<_>>();
        assert_eq!(paths(walk_with(&cfg, 100)), ["zzz/a.rs"]);
        assert_eq!(paths(walk(&cfg)), ["zzz/a.rs"], "max(max_files, MIN_DIRS)");
    }

    /// FR5 [P10]: a project that is the data folder: `model-keys/keys.json` is neither walked nor
    /// accepted; a folder of that name without a key file, and a project's own `keys.json`, are.
    #[test]
    fn the_model_key_folder_is_never_walked() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("model-keys")).unwrap();
        std::fs::write(root.join("model-keys/keys.json"), "{\"v\":1}").unwrap();
        std::fs::write(root.join("model-keys/keys.json.1.ab.tmp"), "x").unwrap();
        std::fs::create_dir_all(root.join("src/model-keys")).unwrap();
        std::fs::write(root.join("src/model-keys/a.json"), "{}").unwrap();
        std::fs::write(root.join("keys.json"), "{}").unwrap();
        // T56-009: a crashed first save leaves only the temporary file, and that folder is skipped too.
        std::fs::create_dir_all(root.join("deep/model-keys")).unwrap();
        std::fs::write(root.join("deep/model-keys/keys.json.9.ef.tmp"), "x").unwrap();
        // ST7a: the secrets typed in the page; a project's own `secrets/` is a folder like another.
        let typed = "secrets/0123456789abcdef0123456789abcdef";
        std::fs::create_dir_all(root.join("secrets")).unwrap();
        std::fs::write(root.join(typed), "x").unwrap();
        std::fs::create_dir_all(root.join("src/secrets")).unwrap();
        std::fs::write(root.join("src/secrets/a.rs"), "").unwrap();
        let cfg = ExtractConfig {
            root,
            languages: Vec::new(),
            exclude: Vec::new(),
            max_files: 50,
            max_file_bytes: 1024,
            git: false,
            secrets: Vec::new(),
        };
        let paths: Vec<String> = walk(&cfg).into_iter().map(|w| w.path).collect();
        assert_eq!(
            paths,
            ["keys.json", "src/model-keys/a.json", "src/secrets/a.rs"]
        );
        assert!(!accepts(&cfg, typed));
        assert!(!accepts(&cfg, "model-keys/keys.json"));
        assert!(!accepts(&cfg, "model-keys/keys.json.1.ab.tmp"));
        assert!(!accepts(&cfg, "deep/model-keys/keys.json.9.ef.tmp"));
        assert!(accepts(&cfg, "src/model-keys/a.json"));
        // T98-005: what a path outside the project is recorded as is not a file of it.
        assert!(!accepts(&cfg, crate::OUTSIDE));
    }
}
