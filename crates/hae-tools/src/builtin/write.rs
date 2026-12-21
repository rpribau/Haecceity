use futures::future::BoxFuture;
use hae_protocol::{ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::FileText;
use crate::{Tool, ToolContext, ToolError, ToolOutput};

/// `write`: create/overwrite a file (parent dirs created, BOM/line endings preserved).
/// Permission `edit` (pattern = project-relative path, metadata `{filepath, diff}`).
pub struct WriteTool;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WriteArgs {
    /// The content to write to the file
    pub content: String,
    /// The absolute path to the file to write (must be absolute, not relative)
    pub file_path: String,
}

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
Writes a file to the local filesystem.

Usage:
- This tool will overwrite the existing file if there is one at the provided path.
- If this is an existing file, you MUST use the Read tool first to read the file's contents. This tool will fail if you did not read the file first.
- ALWAYS prefer editing existing files in the codebase. NEVER write new files unless explicitly required.
- NEVER proactively create documentation files (*.md) or README files. Only create documentation files if explicitly requested by the User.
- Only use emojis if the user explicitly requests it. Avoid writing emojis to files unless asked.
";

impl Tool for WriteTool {
    fn name(&self) -> &str {
        "write"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<WriteArgs>("write", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let args: WriteArgs = super::parse(args)?;
            let path = super::resolve(&ctx, &args.file_path);
            let rel = super::relative(&ctx, &path);
            super::check_external(&ctx, &path, false).await?;
            let _guard = super::lock_file(&path).await;

            if path.is_dir() {
                return Err(ToolError::Failed(format!(
                    "Path is a directory, not a file: {}",
                    path.display()
                )));
            }
            let exists = path.exists();
            let old = match tokio::fs::read(&path).await {
                Ok(bytes) => FileText::decode(&String::from_utf8_lossy(&bytes)),
                Err(_) => FileText::decode(""),
            };
            let new = args.content.replace("\r\n", "\n");
            let diff = super::unified_diff(&rel, &old.text, &new);
            super::ask(
                &ctx,
                keys::EDIT,
                super::file_patterns(&ctx, &path),
                vec!["*".into()],
                json!({ "filepath": path, "diff": diff }),
            )
            .await?;

            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|e| super::io_error(parent, e))?;
            }
            tokio::fs::write(&path, old.encode(&new))
                .await
                .map_err(|e| super::io_error(&path, e))?;
            Ok(ToolOutput {
                title: rel,
                output: "Wrote file successfully.".into(),
                metadata: json!({ "filepath": path, "exists": exists, "diff": diff }),
            })
        })
    }
}
