use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use futures::future::BoxFuture;
use hae_protocol::{ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::opened::Opened;
use super::search::{self, LIMIT};
use crate::{Tool, ToolContext, ToolError, ToolOutput};

/// `list`: gitignore-aware directory tree (limit 100 entries). Permission `list` (patterns = path,
/// as written and resolved, like `read`).
pub struct ListTool;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListArgs {
    /// The absolute path to the directory to list (must be absolute, not relative)
    pub path: Option<String>,
    /// List of glob patterns to ignore
    #[serde(default)]
    pub ignore: Vec<String>,
}

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
Lists files and directories in a given path as a tree. The path parameter must be an absolute path, not a relative path. You can optionally provide an array of glob patterns to ignore with the ignore parameter. Files ignored by .gitignore and common build/dependency directories are skipped. Use it when you need to see what is in one folder.
";

/// Directories never worth listing (OpenCode `IGNORE_PATTERNS`).
const DEFAULT_IGNORES: &[&str] = &[
    "node_modules/",
    "__pycache__/",
    ".git/",
    "dist/",
    "build/",
    "target/",
    "vendor/",
    "bin/",
    "obj/",
    ".idea/",
    ".vscode/",
    ".zig-cache/",
    "zig-out",
    ".coverage",
    "coverage/",
    "tmp/",
    "temp/",
    ".cache/",
    "cache/",
    "logs/",
    ".venv/",
    "venv/",
    "env/",
];

impl Tool for ListTool {
    fn name(&self) -> &str {
        "list"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<ListArgs>("list", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let args: ListArgs = super::parse(args)?;
            let root = search::search_root(&ctx, args.path.as_deref()).await?;
            if !root.is_dir() {
                return Err(ToolError::Failed(format!(
                    "Path is not a directory: {}",
                    root.display()
                )));
            }
            // T89-002: judged and walked where the root was when it was opened.
            let opened = Opened::open_object(&root)
                .await?
                .map_err(|e| super::io_error(&root, e))?;
            let real = opened.real.clone();
            super::check_external(&ctx, &real, true).await?;
            let rel = super::relative(&ctx, &root);
            super::ask(
                &ctx,
                keys::LIST,
                super::opened_patterns(&ctx, &root, &real),
                vec!["*".into()],
                json!({ "path": root }),
            )
            .await?;

            if super::not_searched(&ctx, &real) {
                return one_level(&root, rel, &opened, &args.ignore);
            }
            let globs: Vec<String> = DEFAULT_IGNORES
                .iter()
                .map(|g| (*g).to_string())
                .chain(args.ignore)
                .map(|g| format!("!{g}"))
                .collect();
            let walk_root = real.clone();
            let files = tokio::task::spawn_blocking(move || {
                search::files(&walk_root, &globs).map(|f| search::below(&walk_root, f))
            })
            .await
            .map_err(super::join_error)??;
            let truncated = files.len() > LIMIT;
            let relative: Vec<PathBuf> = files
                .iter()
                .filter_map(|f| f.strip_prefix(&real).ok().map(Path::to_path_buf))
                .collect();
            let (kept, cut) = nearest_first(relative, LIMIT);

            let output = if files.is_empty() {
                "No files found".to_string()
            } else {
                let mut out = format!("{}/\n{}", root.display(), render(&kept));
                if truncated {
                    out.push_str(&format!("\n(Not fully listed: {}.)", dir_names(&cut)));
                    out.push_str(&format!("\n(Results are truncated: showing first {LIMIT} files. Use a more specific path or the ignore parameter.)"));
                }
                out
            };
            Ok(ToolOutput {
                title: rel,
                output,
                metadata: json!({ "count": kept.len(), "truncated": truncated }),
            })
        })
    }
}

/// R24 ([S101]): the names in the folder that was asked about, through its descriptor, and nothing
/// of what is inside its folders. No ignore file counts: a home that is a repository often ignores
/// everything.
fn one_level(
    root: &Path,
    title: String,
    opened: &Opened,
    ignore: &[String],
) -> Result<ToolOutput, ToolError> {
    let mut skip = ignore::overrides::OverrideBuilder::new(&opened.real);
    for glob in ignore {
        skip.add(&format!("!{glob}"))
            .map_err(|e| ToolError::Failed(format!("invalid glob `{glob}`: {e}")))?;
    }
    let skip = (skip.build()).map_err(|e| ToolError::Failed(e.to_string()))?;
    let entries = opened.entries().map_err(|e| super::io_error(root, e))?;
    let mut names: Vec<(bool, String)> = entries
        .into_iter()
        .filter(|(name, is_dir)| {
            !name.as_encoded_bytes().starts_with(b".") && !skip.matched(name, *is_dir).is_ignore()
        })
        // Folders first, as in the tree.
        .map(|(name, is_dir)| (!is_dir, name.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    let truncated = names.len() > LIMIT;
    names.truncate(LIMIT);
    let mut out = format!("{}/\n", root.display());
    for (file, name) in &names {
        out.push_str(&format!("  {name}{}\n", if *file { "" } else { "/" }));
    }
    out.push_str("\n(Only the names in this folder: list one of its folders to see inside it.)");
    if truncated {
        out.push_str(&format!(
            "\n(Results are truncated: showing first {LIMIT} names.)"
        ));
    }
    Ok(ToolOutput {
        title,
        output: out,
        metadata: json!({ "count": names.len(), "truncated": truncated }),
    })
}

/// Keeps `limit` files nearest the root: by depth, then the n-th file of every directory before any
/// (n+1)-th, so one large subtree cannot take the limit from its siblings. Returns the kept files and
/// the directories of the dropped ones. Walk order breaks ties, so the result is deterministic.
fn nearest_first(files: Vec<PathBuf>, limit: usize) -> (Vec<PathBuf>, BTreeSet<PathBuf>) {
    let mut seen: HashMap<PathBuf, usize> = HashMap::new();
    let mut ranked: Vec<(usize, usize, PathBuf)> = files
        .into_iter()
        .map(|f| {
            let n = seen
                .entry(f.parent().unwrap_or(Path::new("")).to_path_buf())
                .or_default();
            *n += 1;
            (f.components().count(), *n - 1, f)
        })
        .collect();
    ranked.sort_by_key(|(depth, n, _)| (*depth, *n));
    let dropped = ranked.split_off(limit.min(ranked.len()));
    let cut = dropped
        .iter()
        .map(|(_, _, f)| f.parent().unwrap_or(Path::new("")).to_path_buf())
        .collect();
    (ranked.into_iter().map(|(_, _, f)| f).collect(), cut)
}

/// Up to 20 of the cut directories as `dir/` (`./` is the listed directory), then a count of the rest.
fn dir_names(dirs: &BTreeSet<PathBuf>) -> String {
    let mut names: Vec<String> = dirs
        .iter()
        .take(20)
        .map(|d| {
            if d.as_os_str().is_empty() {
                "./".to_string()
            } else {
                format!("{}/", d.display())
            }
        })
        .collect();
    if dirs.len() > 20 {
        names.push(format!("and {} more", dirs.len() - 20));
    }
    names.join(", ")
}

/// Indented tree of `files` (relative paths): directories first, then files, each sorted.
fn render(files: &[PathBuf]) -> String {
    let dirs: BTreeSet<&Path> = files
        .iter()
        .flat_map(|f| f.ancestors().skip(1))
        .filter(|d| !d.as_os_str().is_empty())
        .collect();
    let mut out = String::new();
    render_dir(Path::new(""), 1, &dirs, files, &mut out);
    out
}

fn render_dir(
    dir: &Path,
    depth: usize,
    dirs: &BTreeSet<&Path>,
    files: &[PathBuf],
    out: &mut String,
) {
    let indent = "  ".repeat(depth);
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    for sub in dirs.iter().filter(|d| d.parent() == Some(dir)) {
        out.push_str(&format!("{indent}{}/\n", name(sub)));
        render_dir(sub, depth + 1, dirs, files, out);
    }
    let mut names: Vec<String> = files
        .iter()
        .filter(|f| f.parent() == Some(dir))
        .map(|f| name(f))
        .collect();
    names.sort();
    for file in names {
        out.push_str(&format!("{indent}{file}\n"));
    }
}
