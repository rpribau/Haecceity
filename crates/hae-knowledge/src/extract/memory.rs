//! Approved memory (§2.3, §7): `MEMORY.md`, `USER.md` and the project's `.hae/learned.md`
//! split on `§` (as `hae-core`'s `memory.rs` reads them: whitespace collapsed, empty entries
//! dropped), one `MemoryEntry` per entry keyed by the file and 8 hex digits of the entry's
//! SHA-256. Each present file is in `replaces_files` under the path as given (absolute in the
//! engine, so it never collides with a project file and a project walk never reports it gone),
//! so a removed entry expires; a missing file is in `gone_files`.

use super::{cap, det_node, path_evidence};
use crate::types::{Batch, FileSeen, NodeKind};
use hae_protocol::text::scrub;
use sha2::{Digest, Sha256};
use std::path::Path;

/// One entry's text cap: `MEMORY.md`'s whole-file cap (`memory::MEMORY_CAP`).
const ENTRY_CHARS: usize = 2_200;
/// A memory file is small; anything over this is not read.
const MAX_BYTES: u64 = 1024 * 1024;

pub(crate) fn extract_memory_entries(
    dir: &Path,
    learned: Option<&Path>,
    secrets: &[String],
    now: u64,
) -> Batch {
    let mut batch = Batch::default();
    let files = [
        ("MEMORY.md".to_owned(), dir.join("MEMORY.md")),
        ("USER.md".to_owned(), dir.join("USER.md")),
    ];
    let learned = learned.map(|p| (".hae/learned.md".to_owned(), p.to_path_buf()));
    for (name, path) in files.into_iter().chain(learned) {
        let evidence_path = path.to_string_lossy().into_owned();
        // T90-002: no link is followed (a link was never read), and the file is read through
        // what was opened: `.hae/learned.md` swapped for a link after the check is not read.
        let meta = std::fs::symlink_metadata(&path);
        let Some(bytes) = meta
            .as_ref()
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_BYTES)
            .and_then(|_| hae_config::opened::read_no_link(&path).ok())
            .filter(|b| b.len() as u64 <= MAX_BYTES)
        else {
            batch.gone_files.push(evidence_path);
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for entry in text.split('§') {
            let entry = entry.split_whitespace().collect::<Vec<_>>().join(" ");
            if entry.is_empty() {
                continue;
            }
            let hash = format!("{:x}", Sha256::digest(entry.as_bytes()));
            let clean = scrub(&entry, secrets);
            batch.nodes.push(det_node(
                &format!("mem:{name}/{}", &hash[..8]),
                NodeKind::MemoryEntry,
                &cap(&clean, 60),
                &cap(&clean, ENTRY_CHARS),
                "memory",
                path_evidence(&evidence_path, None, None),
                now,
                serde_json::json!({ "file": name }),
            ));
        }
        batch.replaces_files.push(FileSeen {
            path: evidence_path,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
            bytes: bytes.len() as u64,
            mtime: meta.as_ref().map_or(0, super::walk::mtime),
            language: None,
        });
    }
    batch
}
