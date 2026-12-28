//! A skill as files in memory before anything is written: the path rules, the caps, the
//! content hash. Every source (GitHub, URL, local path) goes through [`check_path`] and
//! [`Bundle::push`]; a refusal stops the whole install.

use std::path::Path;

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};

/// Files kept at most.
pub const MAX_FILES: usize = 50;
/// Bytes of one file at most.
pub const MAX_FILE: u64 = 256 << 10;
/// Bytes of all kept files at most.
pub const MAX_TOTAL: u64 = 5 << 20;
/// Folders a skill may bring (research `hermes-agent.md` §3.3); files directly in the skill's
/// folder are kept too, other folders are skipped.
pub const FOLDERS: &[&str] = &["references", "templates", "scripts", "assets", "examples"];
/// Generated folders never kept (and left out of the hash).
const CACHES: &[&str] = &["__pycache__", "node_modules"];
/// Path components of a kept file at most (`scripts/lib/x.py` has 3).
const MAX_DEPTH: usize = 4;

/// One file of a skill, path relative to the skill's folder with `/` separators.
#[derive(Debug, Clone)]
pub struct File {
    pub path: String,
    pub bytes: Vec<u8>,
    /// The source marked it executable (GitHub mode 100755, a local `x` bit). Never applied:
    /// the store writes every file without execute bits.
    pub executable: bool,
}

/// What a source delivered after the rules: kept files and the paths skipped with why.
#[derive(Debug, Default, Clone)]
pub struct Bundle {
    pub files: Vec<File>,
    pub skipped: Vec<String>,
    total: u64,
}

/// What to do with one path.
#[derive(Debug, PartialEq, Eq)]
pub enum Entry {
    Keep,
    Skip(&'static str),
}

/// The rules for a relative path from any source. `Err` refuses the install: absolute paths,
/// `..`, `.`, empty components, backslashes, control characters.
pub fn check_path(rel: &str) -> Result<Entry> {
    // Control, bidi and zero-width characters could disguise a path when it is printed.
    let unsafe_char = |c: char| {
        c.is_control()
            || c == '\\'
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
    };
    if rel.is_empty() || rel.starts_with('/') || rel.chars().any(unsafe_char) {
        bail!("unsafe path {rel:?} in the skill; refused");
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == "..")
    {
        bail!("unsafe path {rel:?} in the skill; refused");
    }
    Ok(if parts.iter().any(|p| p.starts_with('.')) {
        Entry::Skip("hidden")
    } else if parts.iter().any(|p| CACHES.contains(p)) {
        Entry::Skip("generated cache")
    } else if parts.len() > 1 && !FOLDERS.contains(&parts[0]) {
        Entry::Skip("outside the allowed folders")
    } else if parts.len() > MAX_DEPTH {
        Entry::Skip("nested too deep")
    } else {
        Entry::Keep
    })
}

impl Bundle {
    /// Adds a kept file; refuses past the caps and binary content (a NUL byte).
    pub fn push(&mut self, file: File) -> Result<()> {
        let size = file.bytes.len() as u64;
        if self.files.len() == MAX_FILES {
            bail!("more than {MAX_FILES} files in the skill; refused");
        }
        if size > MAX_FILE {
            bail!("{:?} is over {} KiB; refused", file.path, MAX_FILE >> 10);
        }
        if self.total + size > MAX_TOTAL {
            bail!("the skill is over {} MiB; refused", MAX_TOTAL >> 20);
        }
        if file.bytes.contains(&0) {
            bail!("{:?} is a binary file; refused", file.path);
        }
        self.total += size;
        self.files.push(file);
        Ok(())
    }

    pub fn skip(&mut self, path: &str, why: &str) {
        self.skipped.push(format!("{path} ({why})"));
    }

    /// Refuses a bundle without `SKILL.md` at its top.
    pub fn require_skill_md(&self) -> Result<()> {
        if !self.files.iter().any(|f| f.path == "SKILL.md") {
            bail!("no SKILL.md at the top of the skill; refused");
        }
        Ok(())
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    /// `sha256:<hex>` over every file sorted by path: path, NUL, length (8 bytes, little
    /// endian), bytes. The lengths make the encoding unambiguous.
    pub fn content_hash(&self) -> String {
        let mut files: Vec<&File> = self.files.iter().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut hasher = Sha256::new();
        for file in files {
            hasher.update(file.path.as_bytes());
            hasher.update([0]);
            hasher.update((file.bytes.len() as u64).to_le_bytes());
            hasher.update(&file.bytes);
        }
        format!("sha256:{}", hex(&hasher.finalize()))
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The language of a file that can run: by shebang, then by extension.
pub fn language(file: &File) -> Option<&'static str> {
    let first = file.bytes.split(|b| *b == b'\n').next().unwrap_or_default();
    let shebang = String::from_utf8_lossy(first);
    let by_shebang = shebang.strip_prefix("#!").and_then(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let program = match words.first().copied() {
            Some(p) if p.ends_with("/env") => words.get(1).copied(),
            p => p,
        }?;
        let name = program.rsplit('/').next()?;
        Some(match name {
            n if n.starts_with("python") => "python",
            "sh" | "bash" | "zsh" | "dash" => "shell",
            "node" | "deno" | "bun" => "javascript",
            "ruby" => "ruby",
            "perl" => "perl",
            _ => "other",
        })
    });
    // A script without an extension is known by its `#!` line alone.
    let extension = Path::new(&file.path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    by_shebang.or(match extension {
        "py" => Some("python"),
        "sh" | "bash" | "zsh" => Some("shell"),
        "js" | "mjs" | "cjs" | "ts" => Some("javascript"),
        "rb" => Some("ruby"),
        "pl" => Some("perl"),
        "php" => Some("php"),
        _ => None,
    })
}

/// A skill folder on this machine (a local source, or the store's copy). The folder itself may
/// be a link the user named; inside it, links, hard links, devices, sockets and FIFOs refuse.
pub fn read_dir(root: &Path) -> Result<Bundle> {
    let mut bundle = Bundle::default();
    let root = &root.canonicalize()?;
    walk(root, root, "", &mut bundle)?;
    bundle.require_skill_md()?;
    Ok(bundle)
}

fn walk(root: &Path, dir: &Path, prefix: &str, bundle: &mut Bundle) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            bail!("a file name in {} is not UTF-8; refused", dir.display());
        };
        let rel = format!("{prefix}{name}");
        let meta = std::fs::symlink_metadata(entry.path())?;
        let kind = meta.file_type();
        if kind.is_symlink() {
            bail!("{rel:?} is a symbolic link; refused");
        }
        let verdict = check_path(&rel)?;
        if kind.is_dir() {
            // A skipped folder is not read at all (a hidden `.git` can be large).
            match check_path(&format!("{rel}/x"))? {
                Entry::Skip(why) => bundle.skip(&format!("{rel}/"), why),
                Entry::Keep => walk(root, &entry.path(), &format!("{rel}/"), bundle)?,
            }
            continue;
        }
        if !kind.is_file() {
            bail!("{rel:?} is not a regular file; refused");
        }
        if let Entry::Skip(why) = verdict {
            bundle.skip(&rel, why);
            continue;
        }
        // T91-011: opened once with no link at its name followed, inside the skill as opened and
        // never a no-read place (the one door); what was opened is judged and read, not the name.
        let (opened, _) = hae_config::opened::open_judged(Some(root), &entry.path(), false)
            .map_err(|e| anyhow::anyhow!("{rel:?}: {e}; refused"))?;
        let meta = opened.metadata()?;
        if links(&meta) > 1 {
            bail!("{rel:?} is a hard link; refused");
        }
        if meta.len() > MAX_FILE {
            bail!("{rel:?} is over {} KiB; refused", MAX_FILE >> 10);
        }
        bundle.push(File {
            bytes: hae_config::opened::read_at_most(&opened, MAX_FILE)?,
            executable: executable(&meta),
            path: rel,
        })?;
    }
    Ok(())
}

#[cfg(unix)]
fn links(meta: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::nlink(meta)
}

#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0
}

#[cfg(not(unix))]
fn links(_: &std::fs::Metadata) -> u64 {
    1
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    false
}
