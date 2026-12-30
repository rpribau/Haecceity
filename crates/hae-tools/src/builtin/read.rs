use std::ffi::OsString;
use std::path::{Path, PathBuf};

use base64::Engine;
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
/// The Anthropic API's limits for one image: 5 MB as base64 text, and 8000 px a side.
const MAX_IMAGE_BYTES: usize = 3_750_000;
const MAX_IMAGE_SIDE: u32 = 8000;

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
            // T87-001, T89-001: the path is opened once, before the ask; what was opened is judged
            // (`/dev/fd/<n>` is the file it duplicates, a link is what it named then) and is the
            // only thing read or listed. Nothing is looked up by name after the ask.
            let opened = super::opened::Opened::open_object(&path).await?;
            let real = opened.as_ref().map_or(path.as_path(), |o| o.real.as_path());
            let is_dir = opened.as_ref().is_ok_and(super::opened::Opened::is_dir);
            let reads_images = ctx.permissions.reads_images();
            // T76-001: a read that cannot succeed fails before anyone is asked. Nothing of the
            // content is returned.
            if let Ok(opened) = &opened
                && !is_dir
                && let Ok(bytes) = opened.read(MAX_IMAGE_BYTES as u64 + 1)
            {
                image_or_text(&path, &bytes, reads_images).map_err(|why| why.of(&path))?;
            }
            super::check_external(&ctx, real, is_dir).await?;
            // Asked also for what cannot be opened: whether a path is a fifo or a file nobody may
            // open is not told before the person or the rules allow the read.
            let metadata = opened
                .as_ref()
                .map_or_else(|_| json!({}), super::opened::Opened::ask_metadata);
            super::ask(
                &ctx,
                keys::READ,
                super::opened_patterns(&ctx, &path, real),
                vec!["*".into()],
                metadata,
            )
            .await?;

            let opened = match opened {
                Ok(opened) => opened,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let mut message = not_found(&ctx, &path).await;
                    message.push_str(&super::did_you_mean(&ctx, &args.file_path, &path).await);
                    return Err(ToolError::Failed(message));
                }
                Err(e) => return Err(not_opened(&path, &e)),
            };
            let offset = usize::try_from(args.offset.unwrap_or(1))
                .unwrap_or(usize::MAX)
                .max(1);
            let limit = args
                .limit
                .map_or(DEFAULT_LIMIT, |l| usize::try_from(l).unwrap_or(usize::MAX));
            let mut metadata = json!({ "filepath": path });
            let output = if is_dir {
                let entries = tokio::task::spawn_blocking(move || opened.entries())
                    .await
                    .map_err(super::join_error)?
                    .map_err(|e| super::io_error(&path, e))?;
                read_dir(&path, entries, offset, limit)
            } else {
                let bytes = opened
                    .read(u64::MAX)
                    .map_err(|e| super::io_error(&path, e))?;
                match image_or_text(&path, &bytes, reads_images).map_err(|why| why.of(&path))? {
                    Some(image) => {
                        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                        metadata["image"] = json!({ "media_type": image.media_type, "data": data });
                        format!(
                            "<path>{}</path>\n<type>image</type>\n({}, {}x{}, {} bytes; the \
                             picture is attached to this result)",
                            path.display(),
                            image.media_type,
                            image.width,
                            image.height,
                            bytes.len()
                        )
                    }
                    None => read_file(&path, &String::from_utf8_lossy(&bytes), offset, limit)?,
                }
            };
            Ok(ToolOutput {
                title: rel,
                output,
                metadata,
            })
        })
    }
}

/// fix-T90 (T90-001): a file the engine reads to send to the model for the person (`@file` in a
/// message, a command's `@path`), decided as [`ReadTool`] decides: opened once, the opened object
/// judged (the outside ask, then the `read` ask the credential gate and the rules see), and read
/// through what was opened. `None` when nothing is there or it is a folder (the text stays as typed).
pub async fn read_judged(ctx: &ToolContext, path: &Path) -> Result<Option<Vec<u8>>, ToolError> {
    let opened = match super::opened::Opened::open_object(path).await? {
        Ok(opened) => opened,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(not_opened(path, &e)),
    };
    if opened.is_dir() {
        return Ok(None);
    }
    super::check_external(ctx, &opened.real, false).await?;
    super::ask(
        ctx,
        keys::READ,
        super::opened_patterns(ctx, path, &opened.real),
        vec!["*".into()],
        opened.ask_metadata(),
    )
    .await?;
    opened
        .read(u64::MAX)
        .map(Some)
        .map_err(|e| super::io_error(path, e))
}

/// What a person's path names ([`open_for_person`]).
#[derive(Debug)]
pub struct ForPerson {
    /// As the tools name it: relative to the project, absolute outside it.
    pub path: String,
    /// Where the kernel says the opened object is.
    pub real: PathBuf,
    /// The file's size, however much of it was read.
    pub size: u64,
    pub what: PersonFile,
}

#[derive(Debug)]
pub enum PersonFile {
    /// The first `cap + 1` bytes of a text: longer than `cap` means there is more.
    Text(Vec<u8>),
    /// One of the four pictures, within the limits.
    Picture(Vec<u8>),
    /// The names in the folder and whether each is a folder itself, read from what was opened. The
    /// caller drops what `hae_config::opened::name_below` does not let through.
    Folder(Vec<(OsString, bool)>),
    /// Neither a text nor a picture a model can get. Nobody was asked.
    Refused(NotRead),
    /// A place no reader reads for a model, in the judge's words. Nobody was asked (R2).
    Never(String),
}

/// 0.3.2 (docs/design/ATTACH-STEER-IMAGES.md R1, `[A1]`): a path the person attached, decided as
/// [`ReadTool`] decides: opened once, a no-read place refused, the opened object judged (the
/// outside ask, then the `read` ask), and only what was opened then given: a text up to `cap`, a
/// picture whatever the session's model reads, or a folder's names. `None` when nothing is there.
/// An error's words hold no path.
pub async fn open_for_person(
    ctx: &ToolContext,
    path: &Path,
    cap: u64,
) -> Result<Option<ForPerson>, ToolError> {
    let failed = |e: &std::io::Error| ToolError::Failed(why_not_opened(e));
    let path = &super::normalize(path);
    let opened = match super::opened::Opened::open_object(path).await? {
        Ok(opened) => opened,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(&e)),
    };
    let real = opened.real.clone();
    let meta = opened.handle().map(std::fs::File::metadata).transpose();
    let meta = meta.map_err(|e| failed(&e))?;
    let found = |what| ForPerson {
        path: super::relative(ctx, path),
        real: real.clone(),
        size: meta.as_ref().map_or(0, std::fs::Metadata::len),
        what,
    };
    let judged = match &meta {
        Some(meta) => hae_config::opened::judge(&real, meta),
        None => hae_config::opened::judge_folder(None, path, &real),
    };
    if let Err(e) = judged {
        return Ok(Some(found(PersonFile::Never(e.to_string()))));
    }
    let is_dir = opened.is_dir();
    let mut what = PersonFile::Folder(Vec::new());
    if !is_dir {
        let mut bytes = opened.read(cap + 1).map_err(|e| failed(&e))?;
        if is_binary(path, &bytes) && sniff_image(&bytes).is_some() {
            bytes = opened
                .read(MAX_IMAGE_BYTES as u64 + 1)
                .map_err(|e| failed(&e))?;
        }
        what = match image_or_text(path, &bytes, true) {
            Ok(None) => PersonFile::Text(bytes),
            Ok(Some(_)) => PersonFile::Picture(bytes),
            // T76-001: what cannot be given is said before anyone is asked.
            Err(why) => return Ok(Some(found(PersonFile::Refused(why)))),
        };
    }
    super::check_external(ctx, &real, is_dir).await?;
    super::ask(
        ctx,
        keys::READ,
        super::opened_patterns(ctx, path, &real),
        vec!["*".into()],
        opened.ask_metadata(),
    )
    .await?;
    if is_dir {
        let entries = tokio::task::spawn_blocking(move || opened.entries())
            .await
            .map_err(super::join_error)?;
        what = PersonFile::Folder(entries.map_err(|e| failed(&e))?);
    }
    Ok(Some(found(what)))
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

/// What `read` says of a path it could not open as a file or a folder (T89-001).
fn not_opened(path: &Path, e: &std::io::Error) -> ToolError {
    ToolError::Failed(format!(
        "Cannot read {}: {}",
        path.display(),
        why_not_opened(e)
    ))
}

fn why_not_opened(e: &std::io::Error) -> String {
    if e.raw_os_error() == Some(nix::errno::Errno::EACCES as i32) {
        "it may not be opened (its permissions)".to_owned()
    } else if e.to_string() == super::opened::NOT_REGULAR {
        "it is not a regular file or a folder (a pipe, socket or device is not read)".to_owned()
    } else {
        e.to_string()
    }
}

fn read_dir(
    path: &Path,
    entries: Vec<(std::ffi::OsString, bool)>,
    offset: usize,
    limit: usize,
) -> String {
    let mut entries: Vec<String> = entries
        .into_iter()
        .map(|(name, is_dir)| {
            let mut name = name.to_string_lossy().into_owned();
            if is_dir {
                name.push('/');
            }
            name
        })
        .collect();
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
    format!(
        "<path>{}</path>\n<type>directory</type>\n<entries>\n{body}</entries>\n{trailer}",
        path.display()
    )
}

struct Image {
    media_type: &'static str,
    width: u32,
    height: u32,
}

/// Why a file is neither a text nor a picture a model can get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotRead {
    /// Not a text, and not one of the four pictures.
    #[error("")]
    Binary,
    #[error(" (an image, and this session's model cannot read images)")]
    NoImages,
    #[error(" (the image is larger than the limit of {MAX_IMAGE_BYTES} bytes)")]
    TooLarge,
    #[error(" (the image's header cannot be read)")]
    BadHeader,
    #[error(" (the image is {0}x{1}; the limit is {MAX_IMAGE_SIDE} px a side)")]
    TooWide(u32, u32),
}

impl NotRead {
    fn of(self, path: &Path) -> ToolError {
        ToolError::Failed(format!("Cannot read binary file: {}{self}", path.display()))
    }
}

/// `Ok(None)`: read it as text. `Ok(Some)`: an image to attach. `Err`: it cannot be read.
fn image_or_text(path: &Path, bytes: &[u8], reads_images: bool) -> Result<Option<Image>, NotRead> {
    if !is_binary(path, bytes) {
        return Ok(None);
    }
    let Some((media_type, size)) = sniff_image(bytes) else {
        return Err(NotRead::Binary);
    };
    if !reads_images {
        return Err(NotRead::NoImages);
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(NotRead::TooLarge);
    }
    let Some((width, height)) = size else {
        return Err(NotRead::BadHeader);
    };
    if width.max(height) > MAX_IMAGE_SIDE {
        return Err(NotRead::TooWide(width, height));
    }
    Ok(Some(Image {
        media_type,
        width,
        height,
    }))
}

/// Whether `bytes` are one of the four pictures within the limits (`true`) or a text (`false`), by
/// the `read` tool's rules. For bytes that have no path (a person's upload), so by content alone.
pub fn is_picture(bytes: &[u8]) -> Result<bool, NotRead> {
    image_or_text(Path::new(""), bytes, true).map(|image| image.is_some())
}

/// PNG, JPEG, GIF or WebP by their first bytes, with the width and height they are drawn at when
/// the headers say it.
pub fn sniff_image(b: &[u8]) -> Option<(&'static str, Option<(u32, u32)>)> {
    let be16 = |i: usize| {
        Some(u32::from(u16::from_be_bytes(
            b.get(i..i + 2)?.try_into().ok()?,
        )))
    };
    let le16 = |i: usize| {
        Some(u32::from(u16::from_le_bytes(
            b.get(i..i + 2)?.try_into().ok()?,
        )))
    };
    let le32 = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        let be32 = |i: usize| Some(be16(i)? << 16 | be16(i + 2)?);
        // Only an `IHDR` in first place holds the size a decoder obeys.
        let size = (b.get(12..16) == Some(b"IHDR"))
            .then(|| be32(16).zip(be32(20)))
            .flatten();
        return Some(("image/png", size));
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        return Some(("image/gif", gif_size(b)));
    }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        let size = match b.get(12..16) {
            Some(b"VP8X") => le32(24)
                .zip(le32(26))
                .map(|(w, h)| ((w & 0xff_ffff) + 1, (h >> 8) + 1)),
            Some(b"VP8 ") => le16(26)
                .zip(le16(28))
                .map(|(w, h)| (w & 0x3fff, h & 0x3fff)),
            Some(b"VP8L") => le32(21).map(|v| ((v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1)),
            _ => None,
        };
        return Some(("image/webp", size));
    }
    if !b.starts_with(&[0xff, 0xd8, 0xff]) {
        return None;
    }
    // Segments up to the frame header (SOF0-15, except the tables C4, C8, CC).
    let mut i = 2;
    let size = loop {
        let (Some(&0xff), Some(&marker)) = (b.get(i), b.get(i + 1)) else {
            break None;
        };
        match marker {
            // Not a segment: a decoder scans on past `FF 00`, so a "length" here would skip over
            // the frame header it reads.
            0x00 => break None,
            0xff => i += 1,
            0x01 | 0xd0..=0xd9 => i += 2,
            0xc0..=0xcf if ![0xc4, 0xc8, 0xcc].contains(&marker) => {
                break be16(i + 7).zip(be16(i + 5));
            }
            _ => match be16(i + 2) {
                Some(length) => i += 2 + length as usize,
                None => break None,
            },
        }
    };
    Some(("image/jpeg", size))
}

/// The size a GIF is drawn at: the logical screen and every frame's right and bottom edges, since
/// a decoder draws a frame larger than its screen (T121-002). No pixel is decoded. `None`: a block
/// decoders do not agree on, so no size can be trusted.
fn gif_size(b: &[u8]) -> Option<(u32, u32)> {
    let le16 = |i: usize| {
        Some(u32::from(u16::from_le_bytes(
            b.get(i..i + 2)?.try_into().ok()?,
        )))
    };
    let table = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            3usize << ((flags & 7) + 1)
        }
    };
    let (mut width, mut height) = (le16(6)?, le16(8)?);
    let mut i = 13 + b.get(10).map_or(0, |&flags| table(flags));
    loop {
        match b.get(i) {
            // The trailer, or a file that stops short: decoders draw what came.
            None | Some(0x3b) => break,
            Some(0x00) => {
                i += 1;
                continue;
            }
            Some(0x2c) => {
                if let (Some(x), Some(w)) = (le16(i + 1), le16(i + 5)) {
                    width = width.max(x + w);
                }
                if let (Some(y), Some(h)) = (le16(i + 3), le16(i + 7)) {
                    height = height.max(y + h);
                }
                // the descriptor, its colour table and the LZW code size
                i += 11 + b.get(i + 9).map_or(0, |&flags| table(flags));
            }
            // A graphic control block shorter than 4 is read as 4 by some decoders.
            Some(0x21) if b.get(i + 1) == Some(&0xf9) && b.get(i + 2).is_some_and(|&n| n < 4) => {
                return None;
            }
            Some(0x21) => i += 2,
            Some(_) => return None,
        }
        // Sub-blocks, to the empty one.
        while let Some(&n) = b.get(i) {
            i += 1 + usize::from(n);
            if n == 0 {
                break;
            }
        }
    }
    Some((width, height))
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
/// T91-003: the folder is opened once, judged as opened (inside the project when written inside it,
/// never a no-read place) and listed through its descriptor, never by name again.
async fn not_found(ctx: &ToolContext, path: &Path) -> String {
    let mut message = format!("File not found: {}", path.display());
    let (Some(dir), Some(base)) = (path.parent(), path.file_stem()) else {
        return message;
    };
    let base = base.to_string_lossy().to_lowercase();
    let (owned, root) = (dir.to_owned(), ctx.project_root.clone());
    let names = tokio::task::spawn_blocking(move || {
        let opened = super::opened::Opened::object(&owned).ok()?;
        (opened.is_dir()
            && hae_config::opened::judge_folder(Some(&root), &owned, &opened.real).is_ok())
        .then(|| opened.entries().ok())
        .flatten()
    })
    .await
    .ok()
    .flatten()
    .unwrap_or_default();
    let mut suggestions = Vec::new();
    for (entry, _) in names {
        let name = Path::new(&entry)
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name.contains(&base) || base.contains(&name) {
            suggestions.push(dir.join(&entry).display().to_string());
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
