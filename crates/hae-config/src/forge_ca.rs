//! The copy of a forge's certificate authority that the settings page chose (SETTINGS-UI.md §9.6,
//! ST6d): `<config_dir>/forge-ca/<host>-<hash>.pem`, 0600 in a 0700 folder, its one writer.
//!
//! The page's browser reads the file the person chose and sends its text; [`store`] checks it is
//! PEM certificates only (no key, nothing else, at most 64 KiB) and keeps a copy whose name holds
//! the SHA-256 of its bytes, so a new certificate is always a new path (`forge.<host>.ca_file`
//! changes, and the host's `[A11]` guard sees it). [`verify`] is the only way a path reaches the
//! key from a page: it must be such a copy, of that host, whose bytes still hash to its name.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use sha2::{Digest, Sha256};

/// The folder under the config dir.
pub const DIR: &str = "forge-ca";
/// The largest certificate file taken.
pub const MAX_BYTES: usize = 64 * 1024;
/// The most certificates in one file.
pub const MAX_CERTS: usize = 16;
/// The most copies the folder keeps (a page cannot fill the disk).
pub const MAX_COPIES: usize = 64;

/// A checked certificate file: the SHA-256 of each certificate (DER), as `openssl x509
/// -fingerprint -sha256` prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub fingerprints: Vec<String>,
}

/// Why a file is not taken: a fixed sentence, never the file's text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaError {
    #[error("a certificate file (PEM) of at most 64 KB, with certificates only")]
    NotACertificate,
    #[error("a certificate file chosen in this page")]
    NotACopy,
    #[error("the folder of certificate copies cannot be written")]
    Io,
}

/// Checks `pem`: one to [`MAX_CERTS`] `CERTIFICATE` blocks, each valid base64 of a DER
/// sequence, and nothing else but blank space.
pub fn check(pem: &[u8]) -> Result<Checked, CaError> {
    let bad = || CaError::NotACertificate;
    if pem.len() > MAX_BYTES {
        return Err(bad());
    }
    let text = std::str::from_utf8(pem).map_err(|_| bad())?;
    let mut fingerprints = Vec::new();
    let mut body: Option<String> = None;
    for line in text.lines().map(str::trim) {
        match (&mut body, line) {
            (None, "") => {}
            (None, "-----BEGIN CERTIFICATE-----") => body = Some(String::new()),
            (Some(b), "-----END CERTIFICATE-----") => {
                let der = base64::engine::general_purpose::STANDARD
                    .decode(b.as_bytes())
                    .map_err(|_| bad())?;
                if der.first() != Some(&0x30) || der.len() < 16 {
                    return Err(bad());
                }
                fingerprints.push(colons(&Sha256::digest(&der)));
                body = None;
            }
            (Some(b), l) if !l.starts_with("-----") => b.push_str(l),
            _ => return Err(bad()),
        }
    }
    if body.is_some() || fingerprints.is_empty() || fingerprints.len() > MAX_CERTS {
        return Err(bad());
    }
    Ok(Checked { fingerprints })
}

fn colons(bytes: &[u8]) -> String {
    let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    hex.join(":")
}

/// The file name of `host`'s copy of `pem`: the host in lower case (`:`, `[`, `]` as `_`), then
/// the first 16 hex digits of the SHA-256 of the bytes.
fn name(host: &str, pem: &[u8]) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let safe = !host.is_empty()
        && !host.starts_with('.')
        && host.len() <= 253
        && (host.chars())
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'));
    if !safe {
        return None;
    }
    let hash: String = Sha256::digest(pem)[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Some(format!("{}-{hash}.pem", host.replace([':', '[', ']'], "_")))
}

/// Checks `pem` and keeps its copy for `host` under `config_dir`; returns the copy's path (the
/// value `forge.<host>.ca_file` takes) and what was checked. The same bytes give the same path;
/// an existing copy is left as it is.
pub fn store(config_dir: &Path, host: &str, pem: &[u8]) -> Result<(PathBuf, Checked), CaError> {
    let checked = check(pem)?;
    let name = name(host, pem).ok_or(CaError::NotACopy)?;
    let dir = config_dir.join(DIR);
    folder(&dir)?;
    let path = dir.join(&name);
    if verify(config_dir, host, &path).is_ok() {
        return Ok((path, checked));
    }
    let copies = fs::read_dir(&dir).map_err(|_| CaError::Io)?.count();
    if copies >= MAX_COPIES {
        return Err(CaError::Io);
    }
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let written = (|| {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        out.write_all(pem)?;
        out.sync_all()?;
        fs::rename(&tmp, &path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(CaError::Io);
    }
    Ok((path, checked))
}

/// `path` is a copy [`store`] made for `host`: in the folder, named for that host and for its
/// bytes, a regular file (no link) of this user that only this user can write.
pub fn verify(config_dir: &Path, host: &str, path: &Path) -> Result<Checked, CaError> {
    let not = || CaError::NotACopy;
    let dir = config_dir.join(DIR);
    if path.parent() != Some(dir.as_path()) {
        return Err(not());
    }
    let meta = fs::symlink_metadata(path).map_err(|_| not())?;
    if !meta.is_file() || meta.mode() & 0o077 != 0 || meta.len() > MAX_BYTES as u64 {
        return Err(not());
    }
    let mut bytes = Vec::new();
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc_nofollow())
        .open(path)
        .map_err(|_| not())?;
    let opened = file.metadata().map_err(|_| not())?;
    if (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
        return Err(not());
    }
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| not())?;
    let named = name(host, &bytes).ok_or_else(not)?;
    if path.file_name().and_then(|n| n.to_str()) != Some(named.as_str()) {
        return Err(not());
    }
    check(&bytes).map_err(|_| not())
}

/// `O_NOFOLLOW`: the open refuses a link swapped in after the check.
fn libc_nofollow() -> i32 {
    #[cfg(target_os = "linux")]
    {
        0o400000
    }
    #[cfg(not(target_os = "linux"))]
    {
        0x0100
    }
}

/// The folder exists, is a real folder, and no one else may enter it; created 0700.
fn folder(dir: &Path) -> Result<(), CaError> {
    if fs::symlink_metadata(dir).is_err() {
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent).map_err(|_| CaError::Io)?;
        }
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(CaError::Io),
        }
    }
    let meta = fs::symlink_metadata(dir).map_err(|_| CaError::Io)?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 {
        return Err(CaError::Io);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// The test root of `crates/hae-tools/tests/fixtures/` (made by `make-tls.sh`).
    const PEM: &str = include_str!("../../hae-tools/tests/fixtures/tls-root.pem");

    #[test]
    fn a_file_that_is_not_a_certificate_is_refused() {
        assert_eq!(check(PEM.as_bytes()).unwrap().fingerprints.len(), 1);
        let key = format!("{PEM}-----BEGIN PRIVATE KEY-----\nMIIB\n-----END PRIVATE KEY-----\n");
        let big = format!("{PEM}{}", " \n".repeat(MAX_BYTES));
        for bad in [
            "",
            "hello",
            key.as_str(),
            big.as_str(),
            "-----BEGIN CERTIFICATE-----\nnot base64!\n-----END CERTIFICATE-----\n",
            "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
            "-----BEGIN CERTIFICATE-----\nMIIB\n",
            &format!("text before\n{PEM}"),
        ] {
            assert_eq!(
                check(bad.as_bytes()),
                Err(CaError::NotACertificate),
                "{bad:.40}"
            );
        }
    }

    #[test]
    fn the_copy_is_private_and_named_for_its_host_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let (path, checked) = store(dir.path(), "Git.Home.Lan:3000", PEM.as_bytes()).unwrap();
        assert_eq!(fs::read(&path).unwrap(), PEM.as_bytes());
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir.path().join(DIR)), 0o700);
        let file = path.file_name().unwrap().to_str().unwrap();
        assert!(file.starts_with("git.home.lan_3000-"), "{file}");
        assert_eq!(verify(dir.path(), "git.home.lan:3000", &path), Ok(checked));
        // The same bytes, the same copy; another host or a changed copy is not that copy.
        assert_eq!(
            store(dir.path(), "git.home.lan:3000", PEM.as_bytes())
                .unwrap()
                .0,
            path
        );
        assert!(verify(dir.path(), "other.lan", &path).is_err());
        let other = dir.path().join("elsewhere.pem");
        fs::write(&other, PEM).unwrap();
        assert!(verify(dir.path(), "git.home.lan:3000", &other).is_err());
        fs::write(&path, PEM.replace("MIIB", "MIIC")).unwrap();
        assert!(verify(dir.path(), "git.home.lan:3000", &path).is_err());
    }

    #[test]
    fn a_link_or_a_loose_copy_is_not_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = store(dir.path(), "git.home.lan", PEM.as_bytes()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(verify(dir.path(), "git.home.lan", &path).is_err());
        fs::remove_file(&path).unwrap();
        let real = dir.path().join("real.pem");
        fs::write(&real, PEM).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        assert!(verify(dir.path(), "git.home.lan", &path).is_err());
    }
}
