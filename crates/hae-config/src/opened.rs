//! fix-T90: the one rule for a file whose content the engine reads to send on (to a model, a
//! provider, a child or a front end): it is opened once, what was opened is judged where the kernel
//! says it is, and the content is read through that descriptor. Nothing is looked up by name again,
//! so a link swapped after the open changes nothing (T87-001, T89-001, T90-001, T90-002).

use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::{Component, Path, PathBuf};

use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;

/// The error text of a file that is not a regular one (a fifo, a socket, a device).
pub const NOT_REGULAR: &str = "not a regular file";
/// The error text of a project file that, as opened, is outside the project.
pub const OUTSIDE: &str = "resolves outside the project";
/// The error text of a `.env` file: only the `read` tool's ask lets the model have one (T95-001).
pub const ENV_FILE: &str = "a .env file, which the model may not read unasked";

/// `path` opened once for reading (never blocking on a fifo, never a controlling terminal), and
/// where the kernel says the opened object is.
pub fn open_object(path: &Path) -> io::Result<(File, PathBuf)> {
    let flags = OFlag::O_CLOEXEC | OFlag::O_NOCTTY | OFlag::O_NONBLOCK | OFlag::O_RDONLY;
    let file = File::from(open(path, flags, Mode::empty())?);
    let real = fd_path(&file)
        .or_else(|| path.canonicalize().ok())
        .unwrap_or_else(|| path.to_owned());
    Ok((file, real))
}

/// A regular file opened once ([`open_object`]); anything else is refused.
pub fn open_regular(path: &Path) -> io::Result<(File, PathBuf)> {
    let (file, real) = open_object(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(NOT_REGULAR));
    }
    Ok((file, real))
}

/// Up to `cap` bytes from the start of `file`, through its descriptor (its offset is not moved).
pub fn read_at_most(file: &File, cap: u64) -> io::Result<Vec<u8>> {
    let (mut out, mut buf) = (Vec::new(), vec![0; 64 * 1024]);
    while (out.len() as u64) < cap {
        match file.read_at(&mut buf, out.len() as u64) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    out.truncate(usize::try_from(cap).unwrap_or(usize::MAX));
    Ok(out)
}

/// A file of the project `root` (or one the person named outside it), read for the model: opened
/// once; when `path` is inside `root` as written, the opened file must be inside `root` too (a link
/// out of the project is not followed, [`OUTSIDE`]), and a `.env` file is not read, whatever its
/// name here ([`ENV_FILE`]: `AGENTS.md` as a link to `.env`, `{file:.env}` in a project's config).
/// The kernel's path of it and its bytes.
pub fn read_in(root: &Path, path: &Path) -> io::Result<(PathBuf, Vec<u8>)> {
    let (file, real) = open_regular(path)?;
    if crate::load::lexical(path).starts_with(root) && !inside(root, &real) {
        return Err(io::Error::other(OUTSIDE));
    }
    if crate::guarded_read(&below(root, &real).to_string_lossy()) {
        return Err(io::Error::other(ENV_FILE));
    }
    Ok((real, read_at_most(&file, u64::MAX)?))
}

/// A regular file the engine names (not a path the model gives), opened once without following a
/// link at its last part, read through the descriptor: a link put at the name is not read.
pub fn read_no_link(path: &Path) -> io::Result<Vec<u8>> {
    let flags = OFlag::O_CLOEXEC
        | OFlag::O_NOCTTY
        | OFlag::O_NONBLOCK
        | OFlag::O_RDONLY
        | OFlag::O_NOFOLLOW;
    let file = File::from(open(path, flags, Mode::empty())?);
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(NOT_REGULAR));
    }
    read_at_most(&file, u64::MAX)
}

/// [`read_in`] as text (lossy UTF-8).
pub fn read_text_in(root: &Path, path: &Path) -> io::Result<(PathBuf, String)> {
    read_in(root, path).map(|(real, bytes)| (real, String::from_utf8_lossy(&bytes).into_owned()))
}

/// `real` as the tools name it: relative to `root` when below it, so the folder names above the
/// project say nothing about its files.
fn below(root: &Path, real: &Path) -> PathBuf {
    let resolved = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    (real
        .strip_prefix(root)
        .or_else(|_| real.strip_prefix(resolved)))
    .unwrap_or(real)
    .to_owned()
}

/// `real` (a kernel path) is below `root` as written or as resolved.
fn inside(root: &Path, real: &Path) -> bool {
    real.starts_with(root) || root.canonicalize().is_ok_and(|r| real.starts_with(r))
}

/// Where the kernel says an open descriptor is.
#[cfg(target_vendor = "apple")]
pub fn fd_path(fd: impl AsFd) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    nix::fcntl::fcntl(fd, nix::fcntl::FcntlArg::F_GETPATH(&mut path)).ok()?;
    absolute(path)
}

/// Where the kernel says an open descriptor is.
#[cfg(target_os = "linux")]
pub fn fd_path(fd: impl AsFd) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    let path = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_fd().as_raw_fd())).ok()?;
    // A file removed since it was opened is named `<path> (deleted)`.
    if path.to_string_lossy().ends_with(" (deleted)") {
        return None;
    }
    absolute(path)
}

/// Where the kernel says an open descriptor is: not known here.
#[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
pub fn fd_path(_: impl AsFd) -> Option<PathBuf> {
    None
}

fn absolute(path: PathBuf) -> Option<PathBuf> {
    matches!(path.components().next(), Some(Component::RootDir)).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_link_out_is_not_read_and_a_fifo_does_not_block() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (root, out) = (base.join("p"), base.join("secret"));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&out, "key").unwrap();
        std::fs::write(root.join("a.md"), "mine").unwrap();
        std::os::unix::fs::symlink(&out, root.join("b.md")).unwrap();
        assert_eq!(read_in(&root, &root.join("a.md")).unwrap().1, b"mine");
        let e = read_in(&root, &root.join("b.md")).unwrap_err();
        assert_eq!(e.to_string(), OUTSIDE);
        // A file the person named outside the project is read as opened.
        assert_eq!(read_in(&root, &out).unwrap().1, b"key");
        // T95-001: a `.env` file is not read under any name; its example is.
        for name in [".env", "prod.env", "UP.ENV", ".env.local", ".env.example"] {
            std::fs::write(root.join(name), "K=1").unwrap();
        }
        std::os::unix::fs::symlink(".env", root.join("AGENTS.md")).unwrap();
        for name in [".env", "prod.env", "UP.ENV", ".env.local", "AGENTS.md"] {
            let e = read_in(&root, &root.join(name)).unwrap_err();
            assert_eq!(e.to_string(), ENV_FILE, "{name}");
        }
        assert_eq!(
            read_in(&root, &root.join(".env.example")).unwrap().1,
            b"K=1"
        );
        nix::unistd::mkfifo(&root.join("f"), Mode::from_bits_truncate(0o600)).unwrap();
        assert_eq!(
            read_in(&root, &root.join("f")).unwrap_err().to_string(),
            NOT_REGULAR
        );
        assert_eq!(read_no_link(&root.join("a.md")).unwrap(), b"mine");
        assert!(read_no_link(&root.join("b.md")).is_err());
    }
}
