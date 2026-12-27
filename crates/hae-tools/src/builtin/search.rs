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

/// T90-005: the walk lists folders by name below `real`: a folder replaced by a link while it
/// walks names another folder's files. Only a file that, looked up again now, is itself below
/// `real` is kept: a name read through the link either resolves into the other folder or is not
/// in the judged one. shortcut: one more lookup per file; a file of the same name in both folders,
/// seen during a swap, is still listed (its name only, which the judged folder also has).
pub(super) fn below(real: &Path, files: Vec<PathBuf>) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|f| f.canonicalize().is_ok_and(|c| c.starts_with(real)))
        .collect()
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

/// T89-002: where the kernel says `root` is once it is opened (a link is what it named then). The
/// walk goes below this path, so a link swapped later at the name given changes nothing; a file
/// of the walk that is read is judged again by what it opens to (`grep`).
pub(super) async fn real_root(root: &Path) -> Result<PathBuf, ToolError> {
    super::opened::Opened::open_object(root)
        .await?
        .map(|o| o.real)
        .map_err(|e| super::io_error(root, e))
}

/// `shown` as the person gave it: `found` (below `real`) put back below `root`.
pub(super) fn shown(root: &Path, real: &Path, found: &Path) -> PathBuf {
    match found.strip_prefix(real) {
        Ok(rest) if rest.as_os_str().is_empty() => root.to_owned(),
        Ok(rest) => root.join(rest),
        Err(_) => found.to_owned(),
    }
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
