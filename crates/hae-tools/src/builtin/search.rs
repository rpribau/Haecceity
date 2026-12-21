//! Shared gitignore-aware walking for `glob`, `grep` and `list`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ignore::overrides::OverrideBuilder;

use crate::ToolError;

/// Result cap of `glob`, `grep` and `list`.
pub(super) const LIMIT: usize = 100;

/// Files under `root` (or `root` itself if it is a file), honouring `.gitignore`/`.ignore`
/// even outside a git repo and skipping hidden files. `globs` use ripgrep `-g` syntax
/// (`*.rs` matches at any depth, `!x` excludes).
pub(super) fn files(root: &Path, globs: &[String]) -> Result<Vec<PathBuf>, ToolError> {
    let mut overrides = OverrideBuilder::new(root);
    for glob in globs {
        overrides
            .add(glob)
            .map_err(|e| ToolError::Failed(format!("invalid glob `{glob}`: {e}")))?;
    }
    let overrides = overrides
        .build()
        .map_err(|e| ToolError::Failed(e.to_string()))?;
    let walker = ignore::WalkBuilder::new(root)
        .require_git(false)
        .overrides(overrides)
        .sort_by_file_name(Ord::cmp)
        .build();
    Ok(walker
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(ignore::DirEntry::into_path)
        .collect())
}

/// Newest first; ties by path so the order is deterministic.
pub(super) fn sort_by_mtime(paths: &mut [PathBuf]) {
    let mtime = |p: &PathBuf| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    };
    paths.sort_by_cached_key(|p| (std::cmp::Reverse(mtime(p)), p.clone()));
}

/// `path` argument (default cwd) resolved and checked to exist.
pub(super) async fn search_root(
    ctx: &crate::ToolContext,
    path: Option<&str>,
) -> Result<PathBuf, ToolError> {
    let root = match path {
        Some(p) => super::resolve(ctx, p),
        None => ctx.cwd.clone(),
    };
    if !root.exists() {
        let hint = match path {
            Some(p) => super::did_you_mean(ctx, p, &root).await,
            None => String::new(),
        };
        return Err(ToolError::Failed(format!(
            "Path not found: {}{hint}",
            root.display()
        )));
    }
    Ok(root)
}
