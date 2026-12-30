use futures::future::BoxFuture;
use hae_protocol::{ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::search::{self, LIMIT};
use crate::{Tool, ToolContext, ToolError, ToolOutput};

/// `glob`: gitignore-aware file match, absolute paths sorted by mtime, limit 100.
/// Permission `glob` (pattern = glob).
pub struct GlobTool;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GlobArgs {
    /// The glob pattern to match files against
    #[schemars(example = "**/*")]
    pub pattern: String,
    /// The directory to search in. If not specified, the current working directory will be used. IMPORTANT: Omit this field to use the default directory. DO NOT enter "undefined" or "null" - simply omit it for the default behavior. Must be a valid directory path if provided.
    pub path: Option<String>,
}

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
- Fast file pattern matching tool that works with any codebase size
- Supports glob patterns like \"**/*.js\" or \"src/**/*.ts\"
- Returns matching file paths sorted by modification time
- Use this tool when you need to find files by name patterns
- You have the capability to call multiple tools in a single response. When several searches do not depend on each other, make them in the same response.
";

impl Tool for GlobTool {
    fn name(&self) -> &str {
        "glob"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<GlobArgs>("glob", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let args: GlobArgs = super::parse(args)?;
            let root = search::search_root(&ctx, args.path.as_deref()).await?;
            if !root.is_dir() {
                return Err(ToolError::Failed(format!(
                    "glob path must be a directory: {}",
                    root.display()
                )));
            }
            // T89-002: judged and walked where the root was when it was opened.
            let real = search::real_root(&root).await?;
            if super::not_searched(&ctx, &real) {
                return Err(ToolError::Failed(super::NAME_A_FOLDER.into()));
            }
            super::check_external(&ctx, &real, true).await?;
            super::ask(
                &ctx,
                keys::GLOB,
                vec![args.pattern.clone()],
                vec!["*".into()],
                json!({ "pattern": args.pattern, "path": real }),
            )
            .await?;

            let (walk_root, pattern) = (root.clone(), args.pattern.clone());
            let mut files = tokio::task::spawn_blocking(move || {
                let found = search::below(&real, search::files(&real, &[pattern])?);
                let mut files: Vec<_> = (found.iter())
                    .map(|f| search::shown(&walk_root, &real, f))
                    .collect();
                search::sort_by_mtime(&mut files);
                Ok::<_, ToolError>(files)
            })
            .await
            .map_err(super::join_error)??;

            let truncated = files.len() > LIMIT;
            files.truncate(LIMIT);
            let mut output = if files.is_empty() {
                "No files found".to_string()
            } else {
                files
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            if truncated {
                output.push_str(&format!("\n\n(Results are truncated: showing first {LIMIT} results. Consider using a more specific path or pattern.)"));
            }
            Ok(ToolOutput {
                title: super::relative(&ctx, &root),
                output,
                metadata: json!({ "count": files.len(), "truncated": truncated }),
            })
        })
    }
}
