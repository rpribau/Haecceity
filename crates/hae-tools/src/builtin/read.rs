use std::path::Path;

use futures::future::BoxFuture;
use hae_protocol::{ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::{Tool, ToolContext, ToolError, ToolOutput};

/// `read`: line-numbered file contents (`N: text`), 2000 lines / 2000-char lines / 50 KiB
/// caps, directory listing, binary detection, "did you mean" on a missing file.
/// Permission `read` (pattern = path); `external_directory` outside the project.
pub struct ReadTool;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReadArgs {
    /// The absolute path to the file or directory to read
    pub file_path: String,
    /// The line number to start reading from (1-indexed)
    pub offset: Option<u64>,
    /// The maximum number of lines to read (defaults to 2000)
    pub limit: Option<u64>,
}

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
Read a file or directory from the local filesystem. If the path does not exist, an error is returned.

Usage:
- The filePath parameter should be an absolute path.
- By default, this tool returns up to 2000 lines from the start of the file.
- The offset parameter is the line number to start from (1-indexed).
- To read later sections, call this tool again with a larger offset.
- Use the grep tool to find specific content in large files or files with long lines.
- If you are unsure of the correct file path, use the glob tool to look up filenames by glob pattern.
- Contents are returned with each line prefixed by its line number as `<line>: <content>`. For example, if a file has contents \"foo\\n\", you will receive \"1: foo\\n\". For directories, entries are returned one per line (without line numbers) with a trailing `/` for subdirectories.
- Any line longer than 2000 characters is truncated.
- Call this tool in parallel when you know there are multiple files you want to read.
- Avoid tiny repeated slices (30 line chunks). If you need more context, read a larger window.
";

const DEFAULT_LIMIT: usize = 2000;
const MAX_LINE_CHARS: usize = 2000;
const MAX_BYTES: usize = 50 * 1024;

const BINARY_EXTENSIONS: &[&str] = &[
    "zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar", "exe", "dll", "so", "dylib", "a", "o",
    "obj", "lib", "class", "jar", "war", "wasm", "pyc", "pyo", "bin", "doc", "docx", "xls", "xlsx",
    "ppt", "pptx", "odt", "ods", "odp", "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "pdf",
    "mp3", "mp4", "mov", "avi", "woff", "woff2", "ttf", "otf", "sqlite", "db",
];

impl Tool for ReadTool {
    fn name(&self) -> &str {
        "read"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<ReadArgs>("read", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let args: ReadArgs = super::parse(args)?;
            let path = super::resolve(&ctx, &args.file_path);
            let rel = super::relative(&ctx, &path);
            let metadata = tokio::fs::metadata(&path).await;
            let is_dir = metadata.as_ref().is_ok_and(|m| m.is_dir());
            super::check_external(&ctx, &path, is_dir).await?;
            super::ask(
                &ctx,
                keys::READ,
                super::file_patterns(&ctx, &path),
                vec!["*".into()],
                json!({}),
            )
            .await?;

            if metadata.is_err() {
                let mut message = not_found(&path).await;
                message.push_str(&super::did_you_mean(&ctx, &args.file_path, &path).await);
                return Err(ToolError::Failed(message));
            }
            let offset = usize::try_from(args.offset.unwrap_or(1))
                .unwrap_or(usize::MAX)
                .max(1);
            let limit = args
                .limit
                .map_or(DEFAULT_LIMIT, |l| usize::try_from(l).unwrap_or(usize::MAX));
            let output = if is_dir {
                read_dir(&path, offset, limit).await?
            } else {
                let bytes = tokio::fs::read(&path)
                    .await
                    .map_err(|e| super::io_error(&path, e))?;
                if is_binary(&path, &bytes) {
                    return Err(ToolError::Failed(format!(
                        "Cannot read binary file: {}",
                        path.display()
                    )));
                }
                read_file(&path, &String::from_utf8_lossy(&bytes), offset, limit)?
            };
            Ok(ToolOutput {
                title: rel,
                output,
                metadata: json!({ "filepath": path }),
            })
        })
    }
}

fn read_file(path: &Path, text: &str, offset: usize, limit: usize) -> Result<String, ToolError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    if offset > total && !(total == 0 && offset == 1) {
        return Err(ToolError::Failed(format!(
            "Offset {offset} is out of range for this file ({total} lines)"
        )));
    }
    let mut out = Vec::new();
    let mut bytes = 0;
    let mut capped = false;
    for (i, line) in lines.iter().enumerate().skip(offset - 1).take(limit) {
        let line = match line.char_indices().nth(MAX_LINE_CHARS) {
            Some((cut, _)) => {
                format!(
                    "{}... (line truncated to {MAX_LINE_CHARS} chars)",
                    &line[..cut]
                )
            }
            None => (*line).to_string(),
        };
        let numbered = format!("{}: {line}", i + 1);
        if bytes + numbered.len() + 1 > MAX_BYTES {
            capped = true;
            break;
        }
        bytes += numbered.len() + 1;
        out.push(numbered);
    }
    let last = offset - 1 + out.len();
    let trailer = if capped {
        format!(
            "(Output capped at 50 KB. Showing lines {offset}-{last}. Use offset={} to continue.)",
            last + 1
        )
    } else if last < total {
        format!(
            "(Showing lines {offset}-{last} of {total}. Use offset={} to continue.)",
            last + 1
        )
    } else {
        format!("(End of file - total {total} lines)")
    };
    let body = if out.is_empty() {
        String::new()
    } else {
        format!("{}\n", out.join("\n"))
    };
    // The trailer sits outside <content> so a model cannot take it for file text.
    Ok(format!(
        "<path>{}</path>\n<type>file</type>\n<content>\n{body}</content>\n{trailer}",
        path.display()
    ))
}

async fn read_dir(path: &Path, offset: usize, limit: usize) -> Result<String, ToolError> {
    let mut entries = Vec::new();
    let mut dir = tokio::fs::read_dir(path)
        .await
        .map_err(|e| super::io_error(path, e))?;
    while let Some(entry) = dir
        .next_entry()
        .await
        .map_err(|e| super::io_error(path, e))?
    {
        let mut name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().await.is_ok_and(|t| t.is_dir()) {
            name.push('/');
        }
        entries.push(name);
    }
    entries.sort();
    let total = entries.len();
    let shown: Vec<&str> = entries
        .iter()
        .skip(offset - 1)
        .take(limit)
        .map(String::as_str)
        .collect();
    let last = offset - 1 + shown.len();
    let trailer = if last < total {
        format!(
            "(Showing {} of {total} entries. Use 'offset' parameter to read beyond entry {last})",
            shown.len()
        )
    } else {
        format!("({total} entries)")
    };
    let body: String = shown.iter().map(|e| format!("{e}\n")).collect();
    Ok(format!(
        "<path>{}</path>\n<type>directory</type>\n<entries>\n{body}</entries>\n{trailer}",
        path.display()
    ))
}

/// Extension list, a NUL byte, or > 30 % non-printable bytes in the first 4 KiB.
fn is_binary(path: &Path, bytes: &[u8]) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    if ext.is_some_and(|e| BINARY_EXTENSIONS.contains(&e.as_str())) {
        return true;
    }
    let head = &bytes[..bytes.len().min(4096)];
    if head.contains(&0) {
        return true;
    }
    let odd = head
        .iter()
        .filter(|&&b| b < 9 || (b > 13 && b < 32))
        .count();
    !head.is_empty() && odd * 10 > head.len() * 3
}

/// `File not found` plus up to 3 siblings whose stem contains (or is contained in) the
/// missing one's.
async fn not_found(path: &Path) -> String {
    let mut message = format!("File not found: {}", path.display());
    let (Some(dir), Some(base)) = (path.parent(), path.file_stem()) else {
        return message;
    };
    let base = base.to_string_lossy().to_lowercase();
    let mut suggestions = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = Path::new(&entry.file_name())
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if name.contains(&base) || base.contains(&name) {
                suggestions.push(entry.path().display().to_string());
            }
        }
    }
    suggestions.sort();
    suggestions.truncate(3);
    if !suggestions.is_empty() {
        message.push_str("\n\nDid you mean one of these?\n");
        message.push_str(&suggestions.join("\n"));
    }
    message
}
