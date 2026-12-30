//! T87-001 to T87-003: a file tool judges what a path names when it opens it, and writes through
//! what it opened. The path an ask carries is where the kernel says the opened object is
//! (`F_GETPATH` on macOS, `/proc/self/fd` on Linux), so `/dev/fd/<n>` is judged as the file it
//! duplicates; and a link changed while the ask is open changes nothing, because nothing is looked
//! up by name again after the ask: an existing file is written through its descriptor, a new one is
//! made through the descriptor of the folder that was judged.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use hae_config::opened::fd_path;
use nix::errno::Errno;
use nix::fcntl::{OFlag, open, openat};
use nix::sys::stat::{Mode, fstatat, mkdirat};
use nix::unistd::{UnlinkatFlags, unlinkat};

/// What a path names, held open.
pub(super) struct Opened {
    /// The file, when it exists.
    file: Option<File>,
    /// Else its nearest existing folder, and the names below it a write creates.
    dir: Option<OwnedFd>,
    missing: Vec<OsString>,
    /// Where the kernel says the opened object is, with `missing` joined: what is asked about.
    pub(super) real: PathBuf,
}

const FLAGS: OFlag = OFlag::O_CLOEXEC
    .union(OFlag::O_NOCTTY)
    .union(OFlag::O_NONBLOCK);

impl Opened {
    /// `path` for reading (T89-001): what it names, opened once and never looked up by name again:
    /// a regular file, or a folder. Anything else (a fifo, a socket, a device) is refused.
    pub(super) fn object(path: &Path) -> io::Result<Self> {
        let file = File::from(open(path, FLAGS | OFlag::O_RDONLY, Mode::empty())?);
        let meta = file.metadata()?;
        if meta.is_file() {
            return Ok(Self::of(file, path));
        }
        if !meta.is_dir() {
            return Err(io::Error::other(NOT_REGULAR));
        }
        let mut opened = Self::of(file, path);
        opened.dir = opened.file.take().map(OwnedFd::from);
        Ok(opened)
    }

    /// [`Opened::object`] off the async threads.
    pub(super) async fn open_object(path: &Path) -> Result<io::Result<Self>, crate::ToolError> {
        let owned = path.to_owned();
        tokio::task::spawn_blocking(move || Self::object(&owned))
            .await
            .map_err(super::join_error)
    }

    /// An opened folder ([`Opened::object`]), not the folder of a missing file.
    pub(super) fn is_dir(&self) -> bool {
        self.file.is_none() && self.dir.is_some() && self.missing.is_empty()
    }

    /// The entries of an opened folder, read through its descriptor: each name, and whether it is
    /// a folder itself (a link is not followed).
    pub(super) fn entries(&self) -> io::Result<Vec<(OsString, bool)>> {
        use nix::dir::{Dir, Type};
        use std::os::unix::ffi::OsStrExt;
        let Some(dir) = self.dir.as_ref().filter(|_| self.is_dir()) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut listed = Dir::from_fd(dir.try_clone()?)?;
        for entry in listed.iter() {
            let entry = entry?;
            let name = std::ffi::OsStr::from_bytes(entry.file_name().to_bytes());
            if name == "." || name == ".." {
                continue;
            }
            let is_dir = match entry.file_type() {
                Some(kind) => kind == Type::Directory,
                None => {
                    fstatat(dir, name, nix::fcntl::AtFlags::AT_SYMLINK_NOFOLLOW).is_ok_and(|s| {
                        use nix::sys::stat::SFlag;
                        SFlag::from_bits_truncate(s.st_mode) & SFlag::S_IFMT == SFlag::S_IFDIR
                    })
                }
            };
            out.push((name.to_owned(), is_dir));
        }
        Ok(out)
    }

    /// `path` for a write: the file opened (read and write, else write only), or its nearest
    /// existing folder. A dangling link is followed to where a write through it creates the file.
    pub(super) fn for_write(path: &Path) -> io::Result<Self> {
        let opened = match open(path, FLAGS | OFlag::O_RDWR, Mode::empty()) {
            Err(Errno::EACCES) => open(path, FLAGS | OFlag::O_WRONLY, Mode::empty()),
            other => other,
        };
        match opened {
            Ok(fd) => Ok(Self::of(regular(File::from(fd))?, path)),
            Err(Errno::ENOENT) => {
                if path.symlink_metadata().is_ok() {
                    let target = super::dangling_target(path);
                    if target.symlink_metadata().is_err() {
                        return Self::missing(&target);
                    }
                    return Err(Errno::ENOENT.into());
                }
                Self::missing(path)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// [`Opened::for_write`] off the async threads.
    pub(super) async fn open_for_write(path: &Path) -> Result<Self, crate::ToolError> {
        let owned = path.to_owned();
        tokio::task::spawn_blocking(move || Self::for_write(&owned))
            .await
            .map_err(super::join_error)?
            .map_err(|e| super::io_error(path, e))
    }

    /// [`Opened::write`] off the async threads.
    pub(super) async fn write_async(
        self,
        path: &Path,
        bytes: Vec<u8>,
    ) -> Result<(), crate::ToolError> {
        tokio::task::spawn_blocking(move || self.write(&bytes))
            .await
            .map_err(super::join_error)?
            .map_err(|e| super::io_error(path, e))
    }

    fn of(file: File, path: &Path) -> Self {
        let real = fd_path(&file)
            .or_else(|| path.canonicalize().ok())
            .unwrap_or_else(|| path.to_owned());
        Self {
            file: Some(file),
            dir: None,
            missing: Vec::new(),
            real,
        }
    }

    /// A file that does not exist: its nearest existing folder, opened.
    fn missing(path: &Path) -> io::Result<Self> {
        let mut names = Vec::new();
        let mut at = path;
        loop {
            let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
                return Err(Errno::ENOENT.into());
            };
            names.push(name.to_owned());
            at = parent;
            match open(
                at,
                FLAGS | OFlag::O_RDONLY | OFlag::O_DIRECTORY,
                Mode::empty(),
            ) {
                Ok(dir) => {
                    names.reverse();
                    let base = fd_path(&dir)
                        .or_else(|| at.canonicalize().ok())
                        .unwrap_or_else(|| at.to_owned());
                    let real = names.iter().fold(base, |p, n| p.join(n));
                    return Ok(Self {
                        file: None,
                        dir: Some(dir),
                        missing: names,
                        real,
                    });
                }
                Err(Errno::ENOENT) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// T90-006: the metadata of a `read` ask for this object: a regular file with more than one
    /// name carries its device and inode (`links`), so the credential gate judges the file and
    /// not only the name it was opened by (a hard link made in the project).
    pub(super) fn ask_metadata(&self) -> serde_json::Value {
        use std::os::unix::fs::MetadataExt;
        match self.file.as_ref().and_then(|f| f.metadata().ok()) {
            Some(m) if m.is_file() && m.nlink() > 1 => {
                serde_json::json!({ "links": { "dev": m.dev(), "ino": m.ino() } })
            }
            _ => serde_json::json!({}),
        }
    }

    /// The opened regular file.
    pub(super) fn handle(&self) -> Option<&File> {
        self.file.as_ref()
    }

    /// The file exists.
    pub(super) fn exists(&self) -> bool {
        self.file.is_some()
    }

    /// Up to `cap` bytes from the start, through the descriptor (its offset is not moved: a
    /// descriptor shared with the engine keeps its own).
    pub(super) fn read(&self, cap: u64) -> io::Result<Vec<u8>> {
        let Some(file) = &self.file else {
            return Ok(Vec::new());
        };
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

    /// Replaces the content with `bytes`, through what was opened: the file's own descriptor, or
    /// the missing folders and the file made below the folder that was judged. A name that appears
    /// there meanwhile as a link is not followed, and a file that appears is not overwritten.
    pub(super) fn write(self, bytes: &[u8]) -> io::Result<()> {
        self.put(bytes, None).map(drop)
    }

    /// [`Opened::write`]; `mode` is given to a file that is made, before it holds anything.
    fn put(self, bytes: &[u8], mode: Option<u32>) -> io::Result<File> {
        let file = match self.file {
            Some(file) => {
                // T89-006: a file renamed over this one while the ask was open (a "safe save")
                // left it with no name: the approved write would land where nothing reaches, so
                // nothing is written and the call says why. A file only renamed is still written.
                use std::os::unix::fs::MetadataExt;
                if file.metadata()?.nlink() == 0 {
                    return Err(io::Error::other(
                        "the file was replaced while the ask was open; nothing was written",
                    ));
                }
                file.set_len(0)?;
                file
            }
            None => {
                let file = create(self.dir, &self.missing)?;
                if let Some(mode) = mode {
                    use std::os::unix::fs::PermissionsExt;
                    // Never set-user-id or its like: the number comes from a record.
                    file.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))?;
                }
                file
            }
        };
        file.write_all_at(bytes, 0)?;
        Ok(file)
    }
}

/// `path` opened once as `write` opens it, for the engine to put a file back (REWIND.md R2).
pub fn restore_opened(path: &Path) -> io::Result<Restorer> {
    Opened::for_write(path).map(Restorer)
}

/// A file to be put back, or the place of one that is not there. A link in the path was followed:
/// the caller judges [`Restorer::real`] before anything is written.
pub struct Restorer(Opened);

impl Restorer {
    /// Where the kernel says the opened file is.
    pub fn real(&self) -> &Path {
        &self.0.real
    }

    pub fn exists(&self) -> bool {
        self.0.exists()
    }

    fn metadata(&self) -> Option<std::fs::Metadata> {
        self.0.handle()?.metadata().ok()
    }

    /// Its permission bits.
    pub fn mode(&self) -> Option<u32> {
        use std::os::unix::fs::MetadataExt;
        self.metadata().map(|m| m.mode() & 0o7777)
    }

    /// The opened file has another name too, so writing it would write that one.
    pub fn linked(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        self.exists() && self.metadata().is_none_or(|m| m.nlink() > 1)
    }

    /// Up to `cap` bytes from its start; none of a file that is not there.
    pub fn read(&self, cap: u64) -> io::Result<Vec<u8>> {
        self.0.read(cap)
    }

    /// Replaces the content through what was opened, synced; `mode` only when the file is made.
    pub fn write(self, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
        self.0.put(bytes, mode)?.sync_all()
    }

    /// Removes the name while it still is the file that was opened, in the folder the kernel said
    /// it is in. Between the comparison and the removal another program could swap the name: no
    /// system call removes a file by its descriptor.
    pub fn remove(self) -> io::Result<()> {
        use std::os::unix::fs::MetadataExt;
        let changed = || io::Error::other("the file was moved or replaced; nothing was removed");
        let (Some(opened), Some(parent), Some(name)) = (
            self.metadata(),
            self.0.real.parent(),
            self.0.real.file_name(),
        ) else {
            return Err(Errno::ENOENT.into());
        };
        let flags = FLAGS | OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW;
        let dir = open(parent, flags, Mode::empty())?;
        // A folder above it that became a link leads the name elsewhere.
        if fd_path(&dir).as_deref() != Some(parent) {
            return Err(changed());
        }
        let found = fstatat(&dir, name, nix::fcntl::AtFlags::AT_SYMLINK_NOFOLLOW)?;
        // The two numbers have other types on macOS and on Linux.
        #[allow(clippy::unnecessary_cast)]
        if (found.st_dev as u64, found.st_ino as u64) != (opened.dev(), opened.ino()) {
            return Err(changed());
        }
        Ok(unlinkat(&dir, name, UnlinkatFlags::NoRemoveDir)?)
    }
}

fn create(dir: Option<OwnedFd>, missing: &[OsString]) -> io::Result<File> {
    let (Some(mut dir), Some((name, folders))) = (dir, missing.split_last()) else {
        return Err(Errno::ENOENT.into());
    };
    for folder in folders {
        match mkdirat(&dir, folder.as_os_str(), Mode::from_bits_truncate(0o777)) {
            // A parallel write into the same new folder made it first.
            Ok(()) | Err(Errno::EEXIST) => {}
            Err(e) => return Err(e.into()),
        }
        let flags = FLAGS | OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW;
        dir = match openat(&dir, folder.as_os_str(), flags, Mode::empty()) {
            Ok(next) => next,
            // T89-005: a link to a folder not made yet (`build -> ../out/build`) is not followed.
            Err(e) => match nix::fcntl::readlinkat(&dir, folder.as_os_str()) {
                // T90-009: the link leads to a folder that exists: it was put there meanwhile.
                Ok(_)
                    if fstatat(&dir, folder.as_os_str(), nix::fcntl::AtFlags::empty()).is_ok() =>
                {
                    return Err(io::Error::other(format!(
                        "`{}` became a link while the ask was open; nothing was written",
                        folder.to_string_lossy()
                    )));
                }
                Ok(to) => {
                    return Err(io::Error::other(format!(
                        "`{}` is a link to `{}`, which does not exist; nothing was written \
                         (make that folder first)",
                        folder.to_string_lossy(),
                        to.to_string_lossy()
                    )));
                }
                Err(_) => return Err(e.into()),
            },
        };
    }
    let flags = OFlag::O_CLOEXEC
        | OFlag::O_NOCTTY
        | OFlag::O_WRONLY
        | OFlag::O_CREAT
        | OFlag::O_EXCL
        | OFlag::O_NOFOLLOW;
    match openat(
        &dir,
        name.as_os_str(),
        flags,
        Mode::from_bits_truncate(0o666),
    ) {
        Ok(fd) => Ok(File::from(fd)),
        Err(Errno::EEXIST) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "something was put at this name while the ask was open; nothing was written",
        )),
        Err(e) => Err(e.into()),
    }
}

/// fix-T89: a regular file read once, through what was opened, with where the kernel says it is:
/// a reader outside this crate (a project skill) judges that path, never the name again.
/// fix-T91r: through the one door (never a no-read place).
pub fn read_opened(path: &Path) -> io::Result<(PathBuf, Vec<u8>)> {
    hae_config::opened::read_judged(path)
}

pub(super) const NOT_REGULAR: &str = hae_config::opened::NOT_REGULAR;

/// `file` when it is a regular file: a device, pipe or socket is not written or read by name.
fn regular(file: File) -> io::Result<File> {
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::Error::other(NOT_REGULAR))
    }
}

#[cfg(test)]
mod tests {
    use super::Opened;

    #[test]
    fn a_new_file_is_made_in_the_folder_that_was_opened_not_where_its_name_leads_later() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (real, other) = (base.join("real"), base.join("other"));
        std::fs::create_dir(&real).unwrap();
        std::fs::create_dir(&other).unwrap();
        std::os::unix::fs::symlink(&real, base.join("link")).unwrap();
        let opened = Opened::for_write(&base.join("link/new/x.txt")).unwrap();
        assert_eq!(opened.real, real.join("new/x.txt"));
        std::fs::remove_file(base.join("link")).unwrap();
        std::os::unix::fs::symlink(&other, base.join("link")).unwrap();
        opened.write(b"x").unwrap();
        assert_eq!(std::fs::read(real.join("new/x.txt")).unwrap(), b"x");
        assert!(!other.join("new").exists());
    }

    #[test]
    fn an_existing_file_is_written_through_its_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (a, b) = (base.join("a.txt"), base.join("b.txt"));
        std::fs::write(&a, "old a").unwrap();
        std::fs::write(&b, "old b").unwrap();
        let opened = Opened::for_write(&a).unwrap();
        assert!(opened.exists());
        assert_eq!(opened.read(u64::MAX).unwrap(), b"old a");
        // `a.txt` is now another file: the opened one is still the one written.
        std::fs::rename(&a, base.join("kept.txt")).unwrap();
        std::os::unix::fs::symlink(&b, &a).unwrap();
        opened.write(b"new").unwrap();
        assert_eq!(std::fs::read(base.join("kept.txt")).unwrap(), b"new");
        assert_eq!(std::fs::read(&b).unwrap(), b"old b");
    }

    #[test]
    fn a_file_that_appears_while_asked_is_not_overwritten_and_a_device_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let opened = Opened::for_write(&base.join("x.txt")).unwrap();
        std::fs::write(base.join("x.txt"), "theirs").unwrap();
        assert!(opened.write(b"mine").is_err());
        assert_eq!(std::fs::read(base.join("x.txt")).unwrap(), b"theirs");
        assert!(Opened::for_write(std::path::Path::new("/dev/null")).is_err());
    }

    /// `/dev/fd/<n>` is judged as the file it names (T87-001).
    #[test]
    fn a_descriptor_name_is_judged_as_its_file() {
        use std::os::fd::AsRawFd;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().canonicalize().unwrap().join("held.txt");
        std::fs::write(&file, "held").unwrap();
        let held = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        let name = format!("/dev/fd/{}", held.as_raw_fd());
        let opened = Opened::for_write(std::path::Path::new(&name)).unwrap();
        assert_eq!(opened.real, file);
        assert_eq!(Opened::object(&file).unwrap().real, file);
    }
}
