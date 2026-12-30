//! T143-002: addresses written from the settings page. A key from this computer's environment is
//! never sent to one of them, by any later `hae`; only a key saved for that origin is. One empty
//! folder per mark, so two writers cannot lose each other's and nothing is read or parsed.

use std::path::{Path, PathBuf};

use sha2::Digest;

/// The folder of marks, beside your settings file (to trust an address again, delete it).
pub const DIR: &str = "page-addresses";

/// The id a search server's address is marked under; no provider id holds a dot.
pub const WEB_SERVER: &str = "web.server";

fn path(user_dir: &Path, id: &str, origin: &str) -> PathBuf {
    let name = sha2::Sha256::digest(format!("{id}\n{origin}").as_bytes());
    let name: String = name.iter().map(|b| format!("{b:02x}")).collect();
    user_dir.join(DIR).join(name)
}

/// Marks `origin` for `id`. Call it before the address is written.
pub fn add(user_dir: &Path, id: &str, origin: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(path(user_dir, id, origin))
}

/// Whether the page wrote `origin` for `id`. A mark that cannot be looked at counts as one.
pub fn is_marked(user_dir: &Path, id: &str, origin: &str) -> bool {
    match std::fs::symlink_metadata(path(user_dir, id, origin)) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}
