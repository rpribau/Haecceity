use std::path::Path;

use futures::future::BoxFuture;
use hae_protocol::{ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::FileText;
use super::opened::Opened;
use crate::{Replaced, Tool, ToolContext, ToolError, ToolOutput};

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
            let _guard = super::lock_file(&path).await;

            if path.is_dir() {
                return Err(ToolError::Failed(format!(
                    "Path is a directory, not a file: {}",
                    path.display()
                )));
            }
            // T87-001/002: judged on what the path names now, and written through what was opened.
            let opened = Opened::open_for_write(&path).await?;
            super::check_external(&ctx, &opened.real, false).await?;
            let exists = opened.exists();
            let old = FileText::decode(&String::from_utf8_lossy(
                &opened.read(u64::MAX).unwrap_or_default(),
            ));
            let new = args.content.replace("\r\n", "\n");
            let patterns = super::opened_patterns(&ctx, &path, &opened.real);
            let diff = super::unified_diff(&rel, &patterns, &old.text, &new);
            super::ask(
                &ctx,
                keys::EDIT,
                patterns,
                vec!["*".into()],
                json!({ "filepath": path, "diff": diff }),
            )
            .await?;

            replace(&ctx, opened, &path, old.encode(&new).into_bytes()).await?;
            Ok(ToolOutput {
                title: rel,
                output: "Wrote file successfully.".into(),
                metadata: json!({ "filepath": path, "exists": exists, "diff": diff }),
            })
        })
    }
}

/// Writes `bytes` over the file `edit` or `write` opened, and tells the gate just before and just
/// after (REWIND.md D6). The old content is read here, not when the ask was raised: a person may
/// have changed the file while the ask was open, and what is replaced is what must be kept.
pub(super) async fn replace(
    ctx: &ToolContext,
    opened: Opened,
    path: &Path,
    bytes: Vec<u8>,
) -> Result<(), ToolError> {
    use std::os::unix::fs::MetadataExt;
    let real = opened.real.clone();
    let before = opened.read(u64::MAX).ok();
    let meta = opened.handle().and_then(|f| f.metadata().ok());
    ctx.permissions
        .before_write(Replaced {
            real: &real,
            existed: opened.exists(),
            linked: meta.as_ref().is_some_and(|m| m.nlink() > 1),
            mode: meta.as_ref().map(|m| m.mode() & 0o7777),
            bytes: before.as_deref(),
        })
        .await;
    opened.write_async(path, bytes.clone()).await?;
    ctx.permissions.after_write(&real, &bytes).await;
    Ok(())
}
