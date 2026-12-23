//! Global output truncation (OpenCode `Truncate.output`): 2000 lines / 50 KiB by default.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Limits from `Config::tool_output`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputLimits {
    pub max_lines: usize,
    pub max_bytes: usize,
}

impl Default for OutputLimits {
    fn default() -> Self {
        Self {
            max_lines: 2000,
            max_bytes: 50 * 1024,
        }
    }
}

/// Which end to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TruncateDirection {
    Head,
    /// Used by `bash`: keep the end, marker first.
    Tail,
}

/// Return `text` unchanged if within `limits`; otherwise write it in full to a new file in
/// `spill_dir` and return the kept part, the `...N lines truncated...` marker and the hint
/// `The tool call succeeded but the output was truncated. Full output saved to: <file>`.
pub fn truncate_output(
    text: &str,
    limits: &OutputLimits,
    direction: TruncateDirection,
    spill_dir: &Path,
) -> std::io::Result<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() <= limits.max_lines && text.len() <= limits.max_bytes {
        return Ok(text.to_string());
    }
    let totals = (lines.len(), text.len());
    let (mut kept, removed, unit) = match direction {
        TruncateDirection::Head => keep(lines.iter().copied(), totals, false, limits),
        TruncateDirection::Tail => keep(lines.iter().rev().copied(), totals, false, limits),
    };
    if direction == TruncateDirection::Tail {
        kept.reverse();
    }
    let file = spill_file(spill_dir)?;
    create_private(&file)?.write_all(text.as_bytes())?;
    tracing::debug!(removed, unit, bytes = text.len(), "tool output truncated");
    Ok(present(direction, &kept.join("\n"), removed, unit, &file))
}

/// The kept lines of a text, walking from its kept end (`newest`) while both limits hold, with the
/// count the marker gives and its unit. `totals` are the whole text's lines and bytes. `partial`:
/// `newest` holds only the last lines of a longer text, so when it runs out, the next line did not
/// fit (`Capture::finish` relies on this).
fn keep<'a>(
    newest: impl Iterator<Item = &'a str>,
    (lines, bytes): (usize, usize),
    partial: bool,
    limits: &OutputLimits,
) -> (Vec<&'a str>, usize, &'static str) {
    let mut kept: Vec<&str> = Vec::new();
    let mut kept_bytes = 0;
    let mut hit_bytes = false;
    for line in newest {
        if kept.len() >= limits.max_lines {
            break;
        }
        let size = line.len() + usize::from(!kept.is_empty());
        if kept_bytes + size > limits.max_bytes {
            hit_bytes = true;
            break;
        }
        kept.push(line);
        kept_bytes += size;
    }
    hit_bytes |= partial && kept.len() < limits.max_lines;
    if hit_bytes {
        let removed = bytes - kept_bytes;
        (kept, removed, "bytes")
    } else {
        let removed = lines - kept.len();
        (kept, removed, "lines")
    }
}

/// The text the model reads for a cut output: the kept part with the marker and the hint, in the
/// order the direction gives.
fn present(
    direction: TruncateDirection,
    kept: &str,
    removed: usize,
    unit: &str,
    file: &Path,
) -> String {
    let marker = format!("...{removed} {unit} truncated...");
    let hint = format!(
        "The tool call succeeded but the output was truncated. Full output saved to: {}\n\
         Use Grep to search the full content or Read with offset/limit to view specific sections.",
        file.display()
    );
    match direction {
        TruncateDirection::Head => format!("{kept}\n\n{marker}\n\n{hint}"),
        TruncateDirection::Tail => format!("{marker}\n\n{hint}\n\n{kept}"),
    }
}

/// A command's output as it arrives (T21-001). Up to the limits it is held in memory. Past them the
/// whole stream goes to a spill file and nothing more is held: `finish` reads back only the part
/// `Tail` keeps, so a runaway command costs disk space, not memory.
pub struct Capture {
    limits: OutputLimits,
    spill_dir: PathBuf,
    /// The stream so far, until it passes the limits.
    head: Vec<u8>,
    /// The spill file and its writer, once the stream has passed the limits.
    spill: Option<(PathBuf, File)>,
    bytes: usize,
    newlines: usize,
    /// The first failed write. `finish` reports it, and later chunks are dropped.
    error: Option<std::io::Error>,
}

/// A finished capture: what the model reads, whether it was cut, and the first characters of the
/// whole output (the metadata preview).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Captured {
    pub text: String,
    pub truncated: bool,
    pub preview: String,
}

impl Capture {
    pub fn new(limits: &OutputLimits, spill_dir: &Path) -> Self {
        Self {
            limits: *limits,
            spill_dir: spill_dir.to_path_buf(),
            head: Vec::new(),
            spill: None,
            bytes: 0,
            newlines: 0,
            error: None,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.bytes += chunk.len();
        self.newlines += chunk.iter().filter(|&&b| b == b'\n').count();
        if self.error.is_some() {
            return;
        }
        if let Some((_, file)) = &mut self.spill {
            if let Err(e) = file.write_all(chunk) {
                self.error = Some(e);
            }
            return;
        }
        self.head.extend_from_slice(chunk);
        let past_limits =
            self.bytes > self.limits.max_bytes || self.newlines + 1 > self.limits.max_lines;
        if past_limits && let Err(e) = self.start_spill() {
            self.error = Some(e);
        }
    }

    /// Bytes held in memory: at most the byte limit and one chunk, however much is printed.
    pub fn held(&self) -> usize {
        self.head.len()
    }

    fn start_spill(&mut self) -> std::io::Result<()> {
        let path = spill_file(&self.spill_dir)?;
        let mut file = create_private(&path)?;
        file.write_all(&self.head)?;
        self.head = Vec::new();
        self.spill = Some((path, file));
        Ok(())
    }

    /// What `truncate_output(Tail)` gives for the whole stream, and the first `preview_chars`
    /// characters of the whole stream.
    pub fn finish(self, preview_chars: usize) -> std::io::Result<Captured> {
        if let Some(e) = self.error {
            return Err(e);
        }
        let Some((path, _writer)) = self.spill else {
            let text = String::from_utf8_lossy(&self.head).into_owned();
            let preview = text.chars().take(preview_chars).collect();
            return Ok(Captured {
                text,
                truncated: false,
                preview,
            });
        };
        let mut file = File::open(&path)?;
        // Four bytes per character at most: this prefix holds `preview_chars` whole characters.
        let mut prefix = Vec::new();
        (&mut file)
            .take(preview_chars as u64 * 4)
            .read_to_end(&mut prefix)?;
        let preview: String = String::from_utf8_lossy(&prefix)
            .chars()
            .take(preview_chars)
            .collect();
        // The last `max_bytes + 1` bytes hold the kept part. The first line of that window may be
        // cut short, so it is dropped. The window is longer than `max_bytes`, so the dropped line
        // (and its unseen head) could never fit in the walk (`keep`, `partial`).
        let start = self.bytes.saturating_sub(self.limits.max_bytes + 1);
        file.seek(SeekFrom::Start(start as u64))?;
        let mut window = Vec::new();
        file.read_to_end(&mut window)?;
        let partial = start > 0;
        if partial {
            let cut = window
                .iter()
                .position(|&b| b == b'\n')
                .map_or(window.len(), |i| i + 1);
            window.drain(..cut);
        }
        let window = String::from_utf8_lossy(&window);
        let (mut kept, removed, unit) = keep(
            window.split('\n').rev(),
            (self.newlines + 1, self.bytes),
            partial,
            &self.limits,
        );
        kept.reverse();
        tracing::debug!(removed, unit, bytes = self.bytes, "tool output truncated");
        Ok(Captured {
            text: present(
                TruncateDirection::Tail,
                &kept.join("\n"),
                removed,
                unit,
                &path,
            ),
            truncated: true,
            preview,
        })
    }
}

/// Set `path` to `mode` when it differs (unix only).
fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o777 != mode) {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// A spill file created `0600`.
fn create_private(path: &Path) -> std::io::Result<File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)
}

/// New `tool_<ascending id>` path in `dir` (created if missing).
fn spill_file(dir: &Path) -> std::io::Result<PathBuf> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir)?;
    // T64-002: the session's folder and the root above it are the person's alone.
    for d in [Some(dir), dir.parent()].into_iter().flatten() {
        private(d, 0o700);
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(dir.join(format!("tool_{nanos:x}_{seq:04}")))
}
