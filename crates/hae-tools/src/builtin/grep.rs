use std::path::PathBuf;

use futures::future::BoxFuture;
use grep_regex::RegexMatcher;
use grep_searcher::sinks::Lossy;
use grep_searcher::{BinaryDetection, SearcherBuilder};
use hae_protocol::{ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::opened::Opened;
use super::search::{self, LIMIT};
use crate::{Tool, ToolContext, ToolError, ToolOutput};

/// `grep`: regex search over gitignore-aware files (ripgrep libraries, in `spawn_blocking`),
/// limit 100 matches, `Found N matches` format. Permission `grep` (pattern = regex), then
/// `read` per file with matches, so `read` denies also hide the file's lines.
pub struct GrepTool;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GrepArgs {
    /// The regex pattern to search for in file contents
    pub pattern: String,
    /// The directory to search in. Defaults to the current working directory.
    pub path: Option<String>,
    /// File pattern to include in the search (e.g. "*.js", "*.{ts,tsx}")
    pub include: Option<String>,
}

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
- Fast content search tool that works with any codebase size
- Searches file contents using regular expressions
- Supports full regex syntax (eg. \"log.*Error\", \"function\\s+\\w+\", etc.)
- Filter files by pattern with the include parameter (eg. \"*.js\", \"*.{ts,tsx}\")
- Returns file paths and line numbers with matching lines, newest files first
- Use this tool when you need to find files containing specific patterns
- If you need to identify/count the number of matches within files, use the Bash tool with `rg` (ripgrep) directly. Do NOT use `grep`.
";

const MAX_LINE_CHARS: usize = 2000;

impl Tool for GrepTool {
    fn name(&self) -> &str {
        "grep"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<GrepArgs>("grep", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let args: GrepArgs = super::parse(args)?;
            let matcher = RegexMatcher::new_line_matcher(&args.pattern)
                .map_err(|e| ToolError::Failed(format!("Invalid regex pattern: {e}")))?;
            let root = search::search_root(&ctx, args.path.as_deref()).await?;
            // T89-002: judged and walked where the root was when it was opened.
            let real = search::real_root(&root).await?;
            let is_dir = real.is_dir();
            if is_dir && super::not_searched(&ctx, &real) {
                return Err(ToolError::Failed(super::NAME_A_FOLDER.into()));
            }
            super::check_external(&ctx, &real, is_dir).await?;
            super::ask(
                &ctx,
                keys::GREP,
                vec![args.pattern.clone()],
                vec!["*".into()],
                json!({ "pattern": args.pattern, "path": real, "include": args.include }),
            )
            .await?;

            let walk_root = (root, real);
            let globs: Vec<String> = args.include.into_iter().collect();
            let (blocking_ctx, handle) = (ctx.clone(), tokio::runtime::Handle::current());
            let (matches, total) = tokio::task::spawn_blocking(move || {
                let (root, real) = walk_root;
                search_files(&root, &real, &globs, &matcher, &blocking_ctx, &handle)
            })
            .await
            .map_err(super::join_error)??;

            let output = if matches.is_empty() {
                "No files found".to_string()
            } else {
                format_matches(&matches, total)
            };
            Ok(ToolOutput {
                title: args.pattern,
                output,
                metadata: json!({ "matches": total, "truncated": total > LIMIT }),
            })
        })
    }
}

/// Matches as `(file, [(line number, text)])` in newest-file-first order, capped at
/// [`LIMIT`] lines, plus the total number of matching lines.
type Matches = Vec<(PathBuf, Vec<(u64, String)>)>;

/// T89-002: each file is opened once, judged by what it opened (the `read` ask carries the kernel's
/// path of it, where the no-read rows and the credential gate see it) and searched through that
/// descriptor. A file that opens to a place outside the root that was judged is skipped: the walk
/// never follows a link out of it.
fn search_files(
    root: &std::path::Path,
    real: &std::path::Path,
    globs: &[String],
    matcher: &RegexMatcher,
    ctx: &ToolContext,
    handle: &tokio::runtime::Handle,
) -> Result<(Matches, usize), ToolError> {
    let mut files = search::files(real, globs)?;
    search::sort_by_mtime(&mut files);
    let mut searcher = SearcherBuilder::new()
        .binary_detection(BinaryDetection::quit(0))
        .line_number(true)
        .build();
    let (mut matches, mut total) = (Matches::new(), 0);
    for found in files {
        // Unreadable files are skipped like ripgrep does.
        let Ok(opened) = Opened::object(&found) else {
            continue;
        };
        let (Some(file), true) = (opened.handle(), opened.real.starts_with(real)) else {
            continue;
        };
        let mut lines = Vec::new();
        let _ = searcher.search_file(
            matcher,
            file,
            Lossy(|number, line: &str| {
                let line = line.trim_end_matches(['\n', '\r']);
                lines.push((number, line.chars().take(MAX_LINE_CHARS).collect()));
                Ok(true)
            }),
        );
        if lines.is_empty() {
            continue;
        }
        let shown = search::shown(root, real, &found);
        // Blocking thread: the `read` permission may wait for the user, like `read` does.
        match handle.block_on(super::ask(
            ctx,
            keys::READ,
            super::opened_patterns(ctx, &shown, &opened.real),
            vec!["*".into()],
            opened.ask_metadata(),
        )) {
            Ok(()) => {}
            Err(ToolError::PermissionDenied { .. }) => continue,
            Err(e) => return Err(e),
        }
        let room = LIMIT.saturating_sub(total);
        total += lines.len();
        if room > 0 {
            lines.truncate(room);
            matches.push((shown, lines));
        }
    }
    Ok((matches, total))
}

fn format_matches(matches: &Matches, total: usize) -> String {
    let shown: usize = matches.iter().map(|(_, lines)| lines.len()).sum();
    let more = if total > shown {
        " (more matches available)"
    } else {
        ""
    };
    let mut out = format!("Found {shown} matches{more}\n");
    let blocks: Vec<String> = matches
        .iter()
        .map(|(file, lines)| {
            let mut block = format!("{}:\n", file.display());
            for (number, text) in lines {
                block.push_str(&format!("  Line {number}: {text}\n"));
            }
            block
        })
        .collect();
    out.push_str(&blocks.join("\n"));
    if total > shown {
        out.push_str("\n(Results truncated. Consider using a more specific path or pattern.)");
    }
    out
}
