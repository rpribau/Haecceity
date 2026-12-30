//! One running copy a person (DESKTOP-APP.md §3.3, `[D13]`): the copy that runs listens on a socket
//! in `<state>/app/`, a private folder, and another start gives it its folder and ends. The socket
//! takes that one message and nothing else: never a wire line, a choice or a setting. The folder is
//! opened as any other, so every trust question is still asked. In doubt a second copy runs.

use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long either side waits for a message of the other.
const LIMIT: Duration = Duration::from_secs(2);
/// How long the copy that runs may take to open the folder: a busy machine takes seconds for a window.
const OPENS: Duration = Duration::from_secs(10);
/// The longest folder.
const LONGEST: u64 = 4096;

pub(crate) fn socket(state: &Path) -> PathBuf {
    state.join("app/open")
}

/// Gives `folder` to the copy that runs; false: there is none of this version, or it did not answer.
pub fn give(state: &Path, folder: &Path) -> bool {
    let given = || -> std::io::Result<bool> {
        let mut other = UnixStream::connect(socket(state))?;
        other.set_read_timeout(Some(LIMIT))?;
        other.set_write_timeout(Some(LIMIT))?;
        // It says its version first: an older copy would start the new `hae`, and refuse it.
        let mut version = vec![0; crate::VERSION.len() + 1];
        other.read_exact(&mut version)?;
        if version != format!("{}\n", crate::VERSION).as_bytes() {
            return Ok(false);
        }
        other.write_all(folder.as_os_str().as_bytes())?;
        other.shutdown(std::net::Shutdown::Write)?;
        other.set_read_timeout(Some(OPENS))?;
        let mut opened = [0];
        other.read_exact(&mut opened)?;
        Ok(opened == *b"1")
    };
    given().unwrap_or(false)
}

/// A folder another start wants open. Dropped unanswered, that start opens it itself.
pub struct Given {
    pub folder: PathBuf,
    from: UnixStream,
}

impl Given {
    pub fn opened(mut self) {
        let _ = self.from.write_all(b"1");
    }
}

/// The socket, taken away when dropped.
pub struct Socket {
    path: PathBuf,
    inode: u64,
}

impl Drop for Socket {
    fn drop(&mut self) {
        // A copy started since may have its own there.
        if std::fs::symlink_metadata(&self.path).is_ok_and(|m| m.ino() == self.inode) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Listens for the folders of other starts, in place of the copy before. Call it after [`give`].
pub fn listen(state: &Path, open: impl Fn(Given) + Send + 'static) -> std::io::Result<Socket> {
    let path = socket(state);
    private(&state.join("app"))?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    let inode = std::fs::symlink_metadata(&path)?.ino();
    std::thread::spawn(move || {
        for from in listener.incoming().flatten() {
            if let Some(given) = take(from) {
                open(given);
            }
        }
    });
    Ok(Socket { path, inode })
}

/// Makes `folder` one that only this person enters; an error when it cannot be.
fn private(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700).create(folder)?;
    let found = std::fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != nix::unistd::geteuid().as_raw() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// The one message: the full path of a folder that exists.
fn take(mut from: UnixStream) -> Option<Given> {
    from.set_read_timeout(Some(LIMIT)).ok()?;
    from.set_write_timeout(Some(LIMIT)).ok()?;
    writeln!(from, "{}", crate::VERSION).ok()?;
    let mut path = Vec::new();
    (&from).take(LONGEST + 1).read_to_end(&mut path).ok()?;
    let path = PathBuf::from(OsString::from_vec(path));
    if path.as_os_str().len() as u64 > LONGEST || !path.is_absolute() {
        return None;
    }
    let folder = path.canonicalize().ok().filter(|folder| folder.is_dir())?;
    Some(Given { folder, from })
}
