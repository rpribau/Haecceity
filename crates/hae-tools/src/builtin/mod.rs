//! Built-in tools. Names, parameter names and descriptions follow OpenCode V1 (the shape
//! models were tuned on, e.g. `filePath`, `oldString`). Each `*Args` struct is the argument
//! contract; its doc comments become the JSON Schema descriptions. Descriptions and parameter
//! doc comments derived from OpenCode are MIT licensed: see NOTICE.md.

mod bash;
mod edit;
mod glob;
mod grep;
mod list;
mod opened;
mod read;
mod search;
mod todo;
mod web_search;
mod webfetch;
mod write;

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use hae_protocol::{ToolDefinition, keys};

pub use bash::{
    BackgroundJob, BashArgs, BashTool, FOLDER_ASKED, INTERPRETER_INPUT as BASH_INTERPRETER_INPUT,
    UNPARSED as BASH_UNPARSED, adopt_background_jobs, background_jobs,
    command_patterns as bash_command_patterns, shell_words, stop_background_job,
    stop_background_jobs, without_messages, without_text,
};
pub use edit::{EditArgs, EditTool};
pub use glob::{GlobArgs, GlobTool};
pub use grep::{GrepArgs, GrepTool};
pub use list::{ListArgs, ListTool};
pub use opened::{Restorer, read_opened, restore_opened};
pub use read::{
    ForPerson, NotRead, PersonFile, ReadArgs, ReadTool, is_picture, open_for_person, read_judged,
    sniff_image,
};
pub use todo::{TodoWriteArgs, TodoWriteTool};
pub use web_search::{WebCategory, WebRecency, WebSearchArgs, WebSearchTool};
pub use webfetch::{WebFetchArgs, WebFetchFormat, WebFetchTool};
pub use write::{WriteArgs, WriteTool};

use crate::{PermissionAsk, Tool, ToolContext, ToolError};

/// Every built-in tool that needs nothing but its context. `web_search` and `webfetch` need the
/// process's web engine: core registers them (`hae-core/src/web.rs`).
pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(ReadTool),
        Arc::new(WriteTool),
        Arc::new(EditTool),
        Arc::new(BashTool),
        Arc::new(GlobTool),
        Arc::new(GrepTool),
        Arc::new(ListTool),
        Arc::new(TodoWriteTool),
    ]
}

/// JSON Schema of `T` with subschemas inlined and `$schema`/`title` removed (what the API and
/// `ToolDefinition` expect).
fn parameters<T: schemars::JsonSchema>() -> serde_json::Value {
    let generator = schemars::generate::SchemaSettings::draft2020_12()
        .with(|s| {
            s.inline_subschemas = true;
            s.meta_schema = None;
        })
        .into_generator();
    let mut schema = generator.into_root_schema_for::<T>().to_value();
    strip_titles(&mut schema);
    schema
}

fn strip_titles(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("title").is_some_and(serde_json::Value::is_string) {
                map.remove("title");
            }
            map.remove("$schema");
            map.values_mut().for_each(strip_titles);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(strip_titles),
        _ => {}
    }
}

fn definition<T: schemars::JsonSchema>(name: &str, description: &str) -> ToolDefinition {
    ToolDefinition {
        name: name.to_string(),
        description: description.trim().to_string(),
        parameters: parameters::<T>(),
    }
}

/// Deserialize already-validated arguments (serde errors are still possible, e.g. on
/// hand-built values in tests).
fn parse<T: serde::de::DeserializeOwned>(args: serde_json::Value) -> Result<T, ToolError> {
    serde_json::from_value(args).map_err(|e| ToolError::InvalidArguments(e.to_string()))
}

/// Absolute, lexically normalised path (`.`/`..` removed) for a model-supplied path.
fn resolve(ctx: &ToolContext, path: &str) -> PathBuf {
    normalize(&ctx.cwd.join(path))
}

/// `path` with `.`/`..` removed, lexically.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Entries `did_you_mean` visits before giving up.
const SUGGEST_CAP: usize = 20_000;

/// `\n\nDid you mean …?` for a missing `path` (`written` is the model's spelling), or "" when no
/// readable candidate exists. Never corrects the path; see `suggestions` for the matching.
async fn did_you_mean(ctx: &ToolContext, written: &str, path: &Path) -> String {
    // [S103] The walk would be of the whole home.
    if ctx.no_project {
        return String::new();
    }
    let named_parent = Path::new(written)
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count()
        > 1;
    let (cwd, missing) = (ctx.cwd.clone(), path.to_path_buf());
    let Ok(found) = tokio::task::spawn_blocking(move || {
        suggestions(
            &cwd,
            &missing,
            if named_parent { 2 } else { 1 },
            SUGGEST_CAP,
        )
    })
    .await
    else {
        return String::new();
    };
    // A bare file name is too weak a match to list several.
    if !named_parent && found.len() > 1 {
        return String::new();
    }
    let mut shown = Vec::new();
    // T91-003: a name found by the walk is kept only below the folder walked, as it is now.
    for candidate in found
        .into_iter()
        .filter(|f| hae_config::opened::name_below(&ctx.cwd, f))
    {
        // Asked like grep asks per file: a denied (or refused) candidate is never named.
        let patterns = file_patterns(ctx, &candidate);
        if ask(
            ctx,
            keys::READ,
            patterns,
            vec!["*".into()],
            serde_json::json!({}),
        )
        .await
        .is_ok()
        {
            shown.push(format!("`{}`", candidate.display()));
        }
    }
    match shown.as_slice() {
        [] => String::new(),
        [one] => format!("\n\nDid you mean {one}?"),
        many => format!("\n\nDid you mean one of these?\n{}", many.join("\n")),
    }
}

/// Existing entries under `cwd` (gitignore-aware and skipping hidden ones, like `glob`) whose
/// trailing components equal `missing`'s, at least `min` of them. Only the longest such matches
/// count; none when there are more than 3 or the walk passes `cap` entries.
fn suggestions(cwd: &Path, missing: &Path, min: usize, cap: usize) -> Vec<PathBuf> {
    let tail: Vec<Component> = missing.components().rev().collect();
    let shared = |p: &Path| {
        p.components()
            .rev()
            .zip(&tail)
            .take_while(|(a, b)| a == *b)
            .count()
    };
    let (mut best, mut found) = (min, Vec::new());
    let walker = ignore::WalkBuilder::new(cwd)
        .require_git(false)
        .sort_by_file_name(Ord::cmp)
        .build();
    for (visited, entry) in walker.filter_map(Result::ok).enumerate() {
        if visited >= cap {
            return Vec::new();
        }
        if entry.depth() == 0 {
            continue;
        }
        let n = shared(entry.path());
        if n > best {
            (best, found) = (n, Vec::new());
        }
        if n == best {
            found.push(entry.into_path());
        }
    }
    if found.len() > 3 { Vec::new() } else { found }
}

/// Path relative to the project root (the permission pattern), or absolute when outside. The root
/// counts both as written and resolved, so a resolved path (`/private/tmp/…` for `/tmp/…`) is
/// relative too.
fn relative(ctx: &ToolContext, path: &Path) -> String {
    let real_root = real_path(&ctx.project_root);
    [Some(&ctx.project_root), real_root.as_ref()]
        .into_iter()
        .flatten()
        .find_map(|root| path.strip_prefix(root).ok())
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Permission patterns for a file: the path as written and its resolved path, when they differ.
/// Both are asked, so a deny on either spelling denies, and a rule written with either matches.
fn file_patterns(ctx: &ToolContext, path: &Path) -> Vec<String> {
    let resolved = relative(
        ctx,
        &real_path(path).unwrap_or_else(|| dangling_target(path)),
    );
    let mut patterns = vec![relative(ctx, path)];
    if !patterns.contains(&resolved) {
        patterns.push(resolved);
    }
    patterns
}

/// [`file_patterns`] of a file that was opened (T87-001): the path as written and where the opened
/// object is.
fn opened_patterns(ctx: &ToolContext, path: &Path, real: &Path) -> Vec<String> {
    let mut patterns = vec![relative(ctx, path)];
    let real = relative(ctx, real);
    if !patterns.contains(&real) {
        patterns.push(real);
    }
    patterns
}

async fn ask(
    ctx: &ToolContext,
    permission: &str,
    patterns: Vec<String>,
    always: Vec<String>,
    metadata: serde_json::Value,
) -> Result<(), ToolError> {
    ctx.permissions
        .ask(PermissionAsk {
            permission: permission.to_string(),
            patterns,
            always,
            metadata,
        })
        .await
}

/// Ask `external_directory` (pattern `<dir>/*`) when `path` is outside the project root.
/// `is_dir` says whether `path` itself is the directory to grant.
async fn check_external(ctx: &ToolContext, path: &Path, is_dir: bool) -> Result<(), ToolError> {
    match external_ask(ctx, path, is_dir) {
        Some(ask) => ctx.permissions.ask(ask).await,
        None => Ok(()),
    }
}

/// The request of [`check_external`]; `None` inside the project.
fn external_ask(ctx: &ToolContext, path: &Path, is_dir: bool) -> Option<PermissionAsk> {
    // Compared on real paths: a symlink inside the project can point outside it. With no project
    // nothing is inside, Haecceity's own empty folder neither.
    let real = real_path(path);
    if !ctx.no_project
        && let (Some(real), Some(root)) = (&real, real_path(&ctx.project_root))
        && real.starts_with(root)
    {
        return None;
    }
    let path = real.as_deref().unwrap_or(path);
    let dir = if is_dir {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let pattern = format!("{}/*", dir.to_string_lossy().trim_end_matches('/'));
    let mut metadata = serde_json::json!({ "filepath": path, "parentDir": dir });
    // SIDEBAR.md D9: a yes for the whole chat never covers the home or the person's keys.
    // T148-001: nor a hidden folder of the home.
    let once = (hae_config::places::once(dir).map(|o| o.as_str())).or_else(|| {
        hae_config::places::reaches_hidden(&[dir.to_owned()], &ctx.project_root).then_some("hidden")
    });
    if let Some(once) = once {
        metadata["once"] = once.into();
    }
    Some(PermissionAsk {
        permission: keys::EXTERNAL_DIRECTORY.to_owned(),
        always: if once.is_some() {
            Vec::new()
        } else {
            vec![pattern.clone()]
        },
        patterns: vec![pattern],
        metadata,
    })
}

/// R24 ([S101]): in a chat with no folder, `real` is a folder no search goes through whole.
fn not_searched(ctx: &ToolContext, real: &Path) -> bool {
    ctx.no_project && hae_config::places::once(real).is_some_and(|once| once.is_private())
}

/// What `glob` and `grep` answer the model there, unasked.
const NAME_A_FOLDER: &str =
    "Name a folder: a chat with no folder does not search your whole home folder.";

/// `path` with its symlinks resolved; a missing tail is kept as written. `None` when a link
/// cannot be resolved (dangling or looping), so the caller must treat it as outside.
fn real_path(path: &Path) -> Option<PathBuf> {
    if let Ok(real) = path.canonicalize() {
        return Some(real);
    }
    if path.symlink_metadata().is_ok() {
        return None;
    }
    Some(real_path(path.parent()?)?.join(path.file_name()?))
}

/// Where a dangling link points: its target, followed through further links, lexically normalised.
/// `real_path` gives up on such a link, but a write through it still creates the target.
fn dangling_target(path: &Path) -> PathBuf {
    // shortcut: 40 hops like the kernel's limit; a longer or looping chain stops there, unresolved.
    let mut current = path.to_path_buf();
    for _ in 0..40 {
        let Ok(target) = current.read_link() else {
            break;
        };
        // The folder as the kernel walks it (T84-002): `d/../x` through a linked `d` is not the
        // lexical `x`.
        let next = current.parent().unwrap_or(Path::new("/")).join(target);
        current = match (next.parent().and_then(real_path), next.file_name()) {
            (Some(dir), Some(name)) => dir.join(name),
            _ => normalize(&next),
        };
    }
    current
}

fn io_error(path: &Path, e: std::io::Error) -> ToolError {
    ToolError::Failed(format!("{}: {e}", path.display()))
}

fn join_error(e: tokio::task::JoinError) -> ToolError {
    ToolError::Failed(format!("tool task failed: {e}"))
}

/// Unified diff between two texts, as shown in permission dialogs and the TUI and kept in the
/// session file. T95-003: a `.env` file (`patterns`, its names) that has content gives its counts
/// only, no line of it: this is where every dialog, session file, export, stream and trace takes a
/// change from.
fn unified_diff(path: &str, patterns: &[String], old: &str, new: &str) -> String {
    if !old.is_empty() && patterns.iter().any(|p| hae_config::guarded_read(p)) {
        let (added, removed) = changed_lines(old, new);
        // T95-015: one line for each, so whatever counts a diff's lines counts these.
        return format!(
            "--- {path}\n+++ {path}\n@@ a .env file: its lines are not shown; {added} added, {removed} removed @@\n{}{}",
            "-[not shown]\n".repeat(removed),
            "+[not shown]\n".repeat(added),
        );
    }
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(path, path)
        .to_string()
}

/// How many lines a change adds and removes.
fn changed_lines(old: &str, new: &str) -> (usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for change in similar::TextDiff::from_lines(old, new).iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => added += 1,
            similar::ChangeTag::Delete => removed += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    (added, removed)
}

/// Serialises `edit`/`write` calls on the same file (the model may issue parallel calls).
async fn lock_file(path: &Path) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Mutex<()>>>> =
        Mutex::new(BTreeMap::new());
    let lock = {
        let mut locks = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
        // shortcut: entries are never evicted; fine for a session's worth of edited files.
        locks.entry(path.to_path_buf()).or_default().clone()
    };
    lock.lock_owned().await
}

const BOM: char = '\u{feff}';

/// Text with its BOM removed and line endings normalised to LF, plus the raw text so `encode`
/// can keep each line's own ending.
struct FileText {
    bom: bool,
    raw: String,
    text: String,
}

impl FileText {
    fn decode(raw: &str) -> Self {
        let bom = raw.starts_with(BOM);
        let raw = raw.strip_prefix(BOM).unwrap_or(raw);
        Self {
            bom,
            raw: raw.to_string(),
            text: raw.replace("\r\n", "\n"),
        }
    }

    /// `text` (LF endings) with the original BOM and line endings re-applied. Unchanged lines keep
    /// their own ending; a new or replaced line gets the file's majority ending.
    fn encode(&self, text: &str) -> String {
        let text = text.strip_prefix(BOM).unwrap_or(text);
        let crlf = self.raw.matches("\r\n").count() * 2 > self.raw.matches('\n').count();
        let ending = if crlf { "\r\n" } else { "\n" };
        let raw_lines: Vec<&str> = self.raw.split_inclusive('\n').collect();
        let new_lines: Vec<&str> = text.split_inclusive('\n').collect();
        let mut body = String::with_capacity(text.len());
        for op in similar::TextDiff::from_lines(&self.text, text).ops() {
            match *op {
                similar::DiffOp::Equal { old_index, len, .. } => {
                    body.extend(raw_lines[old_index..old_index + len].iter().copied());
                }
                similar::DiffOp::Insert {
                    new_index, new_len, ..
                }
                | similar::DiffOp::Replace {
                    new_index, new_len, ..
                } => {
                    for line in &new_lines[new_index..new_index + new_len] {
                        match line.strip_suffix('\n') {
                            Some(line) => {
                                body.push_str(line);
                                body.push_str(ending);
                            }
                            None => body.push_str(line),
                        }
                    }
                }
                similar::DiffOp::Delete { .. } => {}
            }
        }
        if self.bom {
            format!("{BOM}{body}")
        } else {
            body
        }
    }
}

#[cfg(test)]
mod tests {
    /// T95-015: the lines of a `.env` file's diff are counted right by whatever counts lines.
    #[test]
    fn a_redacted_diff_counts_its_lines_and_shows_none() {
        let names = [".env".to_owned()];
        let diff = super::unified_diff(".env", &names, "A=1\nB=2\n", "A=1\nB=3\nC=4\n");
        let count = |c: char| {
            let body = diff.lines().skip_while(|l| !l.starts_with("@@"));
            body.filter(|l| l.starts_with(c)).count()
        };
        assert_eq!((count('+'), count('-')), (2, 1), "{diff}");
        assert!(
            diff.contains("2 added, 1 removed") && !diff.contains('='),
            "{diff}"
        );
    }

    /// T84-002: `write` and `edit` are the in-engine tools that change a file the model names, and
    /// both ask `edit` with it, which is where a protected place is judged (`hae-core`
    /// `permission::protected_edit`). A new tool here must be judged too, and tested in
    /// `crates/hae/tests/isolation.rs` `t84_every_file_tool_…` if it writes.
    #[test]
    fn the_built_in_tools_are_known() {
        let names: Vec<String> = super::all().iter().map(|t| t.name().to_owned()).collect();
        assert_eq!(
            names,
            [
                "read",
                "write",
                "edit",
                "bash",
                "glob",
                "grep",
                "list",
                "todowrite"
            ]
        );
    }

    use std::path::Path;

    use super::{FileText, real_path, suggestions};

    #[test]
    fn suggestions_prefer_the_longest_tail_and_respect_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for rel in ["src/ledger.c", "test/ledger.c", "src/a", "src/b"] {
            std::fs::create_dir_all(root.join(rel).parent().unwrap()).unwrap();
            std::fs::write(root.join(rel), "").unwrap();
        }
        let missing = root.join("_T/src/ledger.c");
        assert_eq!(
            suggestions(root, &missing, 2, 100),
            vec![root.join("src/ledger.c")]
        );
        // Name alone: both are found (`did_you_mean` then names neither).
        assert_eq!(
            suggestions(root, Path::new("/x/ledger.c"), 1, 100),
            vec![root.join("src/ledger.c"), root.join("test/ledger.c")]
        );
        // The walk sees the root, 2 dirs and 4 files: a cap of 3 stops it before a guess.
        assert!(suggestions(root, &missing, 2, 3).is_empty());
    }

    #[test]
    fn real_path_resolves_links_and_keeps_missing_tails() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        std::fs::create_dir(base.join("outside")).unwrap();
        std::os::unix::fs::symlink(base.join("outside"), base.join("link")).unwrap();
        std::os::unix::fs::symlink(base.join("gone"), base.join("dangling")).unwrap();
        assert_eq!(
            real_path(&base.join("link/new.txt")),
            Some(base.join("outside/new.txt"))
        );
        assert_eq!(real_path(&base.join("dangling/x")), None);
    }

    #[test]
    fn encode_keeps_each_line_ending() {
        let mixed = FileText::decode("a\nb\r\nc\n");
        assert_eq!(mixed.encode("a\nb\nx\nc\n"), "a\nb\r\nx\nc\n");
        let crlf = FileText::decode("a\r\nb\r\n");
        assert_eq!(crlf.encode("a\nx\nb\n"), "a\r\nx\r\nb\r\n");
        let bare = FileText::decode("a\nb");
        assert_eq!(bare.encode("a\nb\nc"), "a\nb\nc");
    }
}
