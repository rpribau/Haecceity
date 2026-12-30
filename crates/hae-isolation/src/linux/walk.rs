//! From the path a program gave to the file it names, found by the supervisor as the kernel would
//! find it for that program. The file is held open (`O_PATH`) and judged by the name the kernel
//! gives the open file, so what the program's memory says a moment later does not matter.
#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::ffi::CString;
use std::ffi::OsString;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use hae_config::child::Policy;

use super::sys::{self, Errno, Res, cstring};
use crate::{Judge, Kind};

const HOLD: i32 = libc::O_PATH | libc::O_CLOEXEC;

pub struct Server {
    pub judge: Judge,
    pub listener: OwnedFd,
    /// This process, whose own `/proc` folder is not the program's.
    me: i32,
    /// `/proc`, and its device.
    proc: OwnedFd,
    proc_device: libc::dev_t,
    /// `/proc/self/fd`: by [`number`] another way to open what a descriptor here is open on.
    /// Held, because the kernel's way there is most of what such an open costs.
    pub numbers: OwnedFd,
    /// Whether this system lets [`Server::copy`] work: Docker's default profile does not.
    pub copies: bool,
}

/// One waiting call and the thread that made it.
#[derive(Clone, Copy)]
pub struct Caller {
    pub id: u64,
    pub tid: i32,
}

/// An open file (`O_PATH`), what it is and the name the kernel gives it.
pub struct Node {
    pub fd: OwnedFd,
    pub stat: libc::stat,
    pub path: PathBuf,
}

/// What a path leads to: something, or a name that is free in a folder that exists.
pub enum Found {
    Here(Node),
    Free(Node, CString),
}

pub fn kind(stat: &libc::stat) -> Kind {
    match stat.st_mode & libc::S_IFMT {
        libc::S_IFREG => Kind::File,
        libc::S_IFDIR => Kind::Folder,
        _ => Kind::Other,
    }
}

fn is_link(stat: &libc::stat) -> bool {
    stat.st_mode & libc::S_IFMT == libc::S_IFLNK
}

impl Node {
    /// `name` in this folder, as the policy knows it.
    pub fn child(&self, name: &CString) -> PathBuf {
        let mut name = name.as_bytes();
        while let [head @ .., b'/'] = name {
            name = head;
        }
        self.path.join(OsString::from_vec(name.to_vec()))
    }
}

/// The name of `fd` in [`Server::numbers`].
pub fn number(fd: RawFd) -> Res<CString> {
    cstring(fd.to_string())
}

/// The process a path under `/proc/<number>/` is about.
pub fn process_of(path: &Path) -> Option<i32> {
    let mut parts = path.strip_prefix("/proc").ok()?.iter();
    parts.next()?.to_str()?.parse().ok()
}

/// Field `name` of `/proc/<tid>/status`.
fn status(tid: i32, name: &str) -> Res<String> {
    let text = std::fs::read_to_string(format!("/proc/{tid}/status")).map_err(|_| libc::ESRCH)?;
    let line = text.lines().find_map(|l| l.strip_prefix(name));
    Ok(line.ok_or(libc::ESRCH)?.trim().to_owned())
}

/// The fields of `/proc/<pid>/stat` after the program's name, from the state on.
fn fields(pid: i32) -> Option<Vec<i64>> {
    let text = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let after = text.iter().rposition(|b| *b == b')')? + 1;
    let text = String::from_utf8_lossy(&text[after..]).into_owned();
    let words = text.split_whitespace();
    Some(words.map(|w| w.parse().unwrap_or(0)).collect())
}

/// Whether `pid` holds the master of pseudo-terminal `index`. A master whose number is not said
/// (Linux 5.14, the isolation's floor, says it) counts for every terminal. The
/// descriptors of another user's process cannot be read, and are not counted: their terminals are
/// not ours to open anyway.
fn holds_master(pid: i32, index: u32) -> bool {
    let Ok(open) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    open.flatten().any(|fd| {
        let ptmx = std::fs::read_link(fd.path())
            .is_ok_and(|to| to.file_name() == Some(std::ffi::OsStr::new("ptmx")));
        let number = fd.file_name();
        let number = number.to_string_lossy();
        ptmx && std::fs::read_to_string(format!("/proc/{pid}/fdinfo/{number}")).is_ok_and(|info| {
            let said = info.lines().find_map(|l| l.strip_prefix("tty-index:"));
            said.and_then(|n| n.trim().parse::<u32>().ok())
                .is_none_or(|n| n == index)
        })
    })
}

impl Server {
    pub fn new(policy: Policy, listener: OwnedFd, copies: bool) -> Res<Self> {
        let proc = sys::openat(libc::AT_FDCWD, c"/proc", HOLD, 0)?;
        Ok(Self {
            judge: Judge::new(policy),
            listener,
            me: sys::pid(),
            proc_device: sys::fstat(proc.as_raw_fd())?.st_dev,
            numbers: sys::openat(proc.as_raw_fd(), c"self/fd", HOLD, 0)?,
            proc,
            copies,
        })
    }

    fn node(&self, fd: OwnedFd) -> Res<Node> {
        let stat = sys::fstat(fd.as_raw_fd())?;
        let mut path = sys::readlinkat(self.numbers.as_raw_fd(), &number(fd.as_raw_fd())?)?;
        // A file whose name is gone still holds what it held under it.
        if let Some(name) = path.strip_suffix(b" (deleted)") {
            path.truncate(name.len());
        }
        let path = PathBuf::from(OsString::from_vec(path));
        Ok(Node { fd, stat, path })
    }

    /// An error when `caller` stopped waiting: what was read of its process (a path, its folder)
    /// may be another's. Asked before anything is changed; an open file or a "go on" for a caller
    /// that is gone reaches nobody.
    pub fn still(&self, caller: Caller) -> Res<()> {
        let waits = sys::waits(self.listener.as_raw_fd(), caller.id);
        if waits { Ok(()) } else { Err(libc::ESRCH) }
    }

    /// The string at `at` in the caller's memory.
    pub fn string(&self, caller: Caller, at: u64) -> Res<Vec<u8>> {
        // A divisor of the page's size: a read never needs the next page, which may not be there.
        const PIECE: u64 = 256;
        let mut out = Vec::new();
        while out.len() < libc::PATH_MAX as usize {
            let from = at.wrapping_add(out.len() as u64);
            let mut buf = [0u8; PIECE as usize];
            let room = (PIECE - from % PIECE) as usize;
            let n = match sys::read_memory(caller.tid, from, &mut buf[..room]) {
                Ok(n) if n > 0 => n,
                // A program closed to its own user (`PR_SET_DUMPABLE`) cannot be read.
                Err(libc::EPERM) => return Err(libc::EPERM),
                _ => return Err(libc::EFAULT),
            };
            if let Some(end) = buf[..n].iter().position(|b| *b == 0) {
                out.extend(&buf[..end]);
                return Ok(out);
            }
            out.extend(&buf[..n]);
        }
        Err(libc::ENAMETOOLONG)
    }

    /// Fills `out` from `at` in the caller's memory.
    pub fn bytes(&self, caller: Caller, at: u64, out: &mut [u8]) -> Res<()> {
        match sys::read_memory(caller.tid, at, out) {
            Ok(n) if n == out.len() => Ok(()),
            // As in [`Self::string`].
            Err(libc::EPERM) => Err(libc::EPERM),
            _ => Err(libc::EFAULT),
        }
    }

    /// A copy of the caller's descriptor `fd`: the same socket.
    // shortcut: before Linux 6.9 a thread with a table of descriptors of its own (`CLONE_FILES`
    // undone) gets the one of its process; no way to name a thread there.
    pub fn copy(&self, caller: Caller, fd: i32) -> Res<OwnedFd> {
        let process = sys::pidfd(caller.tid, sys::PIDFD_THREAD).or_else(|_| {
            let process = status(caller.tid, "Tgid:")?;
            sys::pidfd(process.parse().map_err(|_| libc::ESRCH)?, 0)
        })?;
        sys::copy_fd(&process, fd)
    }

    /// Whether `pid` runs under this supervisor: every such process descends from it
    /// ([`sys::adopt_orphans`]), and no other does.
    pub fn is_ours(&self, pid: i32) -> bool {
        let mut at = pid;
        while at > 1 && at != self.me {
            let Some(parent) = fields(at).and_then(|f| f.get(1).copied()) else {
                return false;
            };
            if parent == i64::from(self.me) {
                return true;
            }
            at = parent as i32;
        }
        false
    }

    /// The mode bits `caller`'s umask leaves of `mode`.
    pub fn masked(&self, caller: Caller, mode: u32) -> Res<u32> {
        let mask = status(caller.tid, "Umask:")?;
        Ok(mode & !u32::from_str_radix(&mask, 8).unwrap_or(0o077))
    }

    /// The device of `caller`'s controlling terminal: what `/dev/tty` is for it.
    pub fn terminal(&self, caller: Caller) -> Res<CString> {
        let fields = fields(caller.tid).ok_or(libc::ESRCH)?;
        let device = fields.get(4).copied().unwrap_or(0) as u64;
        let (major, minor) = (libc::major(device), libc::minor(device));
        match major {
            // Unix98 pseudo-terminals.
            136..=143 => cstring(format!("/dev/pts/{}", (major - 136) * 256 + minor)),
            4 if minor < 64 => cstring(format!("/dev/tty{minor}")),
            _ => Err(libc::ENXIO),
        }
    }

    /// Rule T (T113-001): whether `stat` is a terminal of somebody else: a process outside this
    /// supervisor has it as its controlling terminal (the one hae runs in, any other of the
    /// person), or holds its master (T124-005: a terminal of the page before its shell took it,
    /// and after). Any device can be one (a serial console too), so only those that never are, or
    /// are always the caller's own, are let through unasked.
    // shortcut: the check and the open are not one step. A terminal of the same number in another
    // `devpts` (a container) is taken for this one: closed, not open.
    pub fn anothers_terminal(&self, stat: &libc::stat) -> bool {
        if stat.st_mode & libc::S_IFMT != libc::S_IFCHR {
            return false;
        }
        let device = (libc::major(stat.st_rdev), libc::minor(stat.st_rdev));
        match device {
            // `/dev/null` and its like; `/dev/tty`, the caller's own; `/dev/ptmx`, a new one.
            (1, _) | (5, 0 | 2) => return false,
            // `/dev/tty0` and `/dev/console`: whichever console is in front, under another number.
            (4, 0) | (5, 1) => return true,
            _ => {}
        }
        let anothers = |pid: i32| {
            let tty = fields(pid).and_then(|f| f.get(4).copied()).unwrap_or(0);
            let tty = u64::from(tty as u32);
            (libc::major(tty), libc::minor(tty)) == device && !self.is_ours(pid)
        };
        // The number of a `/dev/pts/<n>`, which its master's `tty-index` also is.
        let index = matches!(device.0, 136..=143).then(|| (device.0 - 136) * 256 + device.1);
        let master = |pid: i32| {
            index.is_some_and(|index| holds_master(pid, index))
                && pid != self.me
                && !self.is_ours(pid)
        };
        let Ok(processes) = std::fs::read_dir("/proc") else {
            return true;
        };
        // Asked twice: a process of ours that ends in between looks like a stranger once.
        (processes.flatten())
            .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
            .any(|pid| (anothers(pid) && anothers(pid)) || (master(pid) && master(pid)))
    }

    /// What the caller's own descriptor `folder` (or `AT_FDCWD`, the folder it is in) is open on.
    fn start(&self, caller: Caller, folder: i32) -> Res<OwnedFd> {
        let name = if folder == libc::AT_FDCWD {
            format!("{}/cwd", caller.tid)
        } else {
            format!("{}/fd/{folder}", caller.tid)
        };
        sys::openat(self.proc.as_raw_fd(), &cstring(name)?, HOLD, 0).map_err(|e| match e {
            libc::ENOENT if folder != libc::AT_FDCWD => libc::EBADF,
            // The caller is closed to its own user.
            libc::EACCES => libc::EPERM,
            e => e,
        })
    }

    /// What the caller's own descriptor `fd` is open on.
    pub fn descriptor(&self, caller: Caller, fd: i32) -> Res<Node> {
        if fd < 0 && fd != libc::AT_FDCWD {
            return Err(libc::EBADF);
        }
        self.node(self.start(caller, fd)?)
    }

    /// What `path` leads to, which must exist; `follow`: also when it ends in a link.
    pub fn find(&self, caller: Caller, folder: i32, path: &[u8], follow: bool) -> Res<Node> {
        match self.look(caller, folder, path, follow, false)? {
            Found::Here(node) => Ok(node),
            Found::Free(..) => Err(libc::ENOENT),
        }
    }

    /// What `path` leads to. One `openat2` for nearly every path, two for a `free` name when those
    /// are asked for; [`Self::walk`] for paths that mean something else to this process than to the
    /// caller (`/proc/self`, `/dev/fd/3`), and for one that ends in a link to a free name.
    // shortcut: a link of the program's own to `/proc/self/…` that this process lacks (a descriptor
    // number) is "not found"; the walk for every missing file when a program needs that.
    pub fn look(
        &self,
        caller: Caller,
        folder: i32,
        path: &[u8],
        follow: bool,
        free: bool,
    ) -> Res<Found> {
        if path.is_empty() {
            return Err(libc::ENOENT);
        }
        // The caller's root folder is this process's: `chroot` is refused.
        let start = if path.starts_with(b"/") {
            None
        } else {
            Some(self.start(caller, folder)?)
        };
        let has = |part: &[u8]| path.windows(part.len()).any(|w| w == part);
        if !has(b"proc/") && !has(b"dev/fd") {
            let flags = if follow {
                HOLD
            } else {
                HOLD | libc::O_NOFOLLOW
            };
            let resolve = libc::RESOLVE_NO_MAGICLINKS;
            let at = start.as_ref().map_or(libc::AT_FDCWD, AsRawFd::as_raw_fd);
            match sys::openat2(at, &cstring(path)?, flags, resolve) {
                Ok(fd) => {
                    let node = self.node(fd)?;
                    if process_of(&node.path) != Some(self.me) {
                        return Ok(Found::Here(node));
                    }
                }
                Err(libc::ELOOP) => {}
                Err(libc::ENOENT) if free => {
                    if let Some((folder, name)) = self.free(at, path) {
                        return Ok(Found::Free(folder, name));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        let start = match start {
            Some(start) => start,
            None => sys::openat(libc::AT_FDCWD, c"/", HOLD, 0)?,
        };
        self.walk(caller, start, path, follow)
    }

    /// The folder and last name of `path` when nothing at all has that name, not even a link.
    fn free(&self, at: RawFd, path: &[u8]) -> Option<(Node, CString)> {
        let split = path.iter().rposition(|b| *b == b'/').map_or(0, |n| n + 1);
        let (folder, name) = path.split_at(split);
        let folder = if folder.is_empty() { b"." } else { folder };
        let name = cstring(name).ok().filter(|n| !n.is_empty())?;
        let flags = HOLD | libc::O_DIRECTORY;
        let resolve = libc::RESOLVE_NO_MAGICLINKS;
        let folder = sys::openat2(at, &cstring(folder).ok()?, flags, resolve).ok()?;
        let gone = sys::lstatat(folder.as_raw_fd(), &name).err() == Some(libc::ENOENT);
        let folder = self.node(folder).ok()?;
        (gone && process_of(&folder.path) != Some(self.me)).then_some((folder, name))
    }

    /// `path` from `at`, one name after the other.
    fn walk(&self, caller: Caller, at: OwnedFd, path: &[u8], follow: bool) -> Res<Found> {
        let mut rest: VecDeque<Vec<u8>> = parts(path).collect();
        let mut folder = path.ends_with(b"/");
        let mut at = at;
        let mut links = 0;
        while let Some(name) = rest.pop_front() {
            let last = rest.is_empty();
            let name = cstring(name)?;
            let flags = HOLD | libc::O_NOFOLLOW;
            let next = match sys::openat(at.as_raw_fd(), &name, flags, 0) {
                Err(libc::ENOENT) if last => return Ok(Found::Free(self.node(at)?, name)),
                next => next?,
            };
            let stat = sys::fstat(next.as_raw_fd())?;
            if !is_link(&stat) || (last && !follow && !folder) {
                at = next;
                continue;
            }
            links += 1;
            if links > 40 {
                return Err(libc::ELOOP);
            }
            let mut target = sys::readlinkat(next.as_raw_fd(), c"")?;
            if stat.st_dev == self.proc_device {
                let here = self.node(at)?;
                match (here.path.as_os_str() == "/proc", name.as_bytes()) {
                    (true, b"self") => target = status(caller.tid, "Tgid:")?.into_bytes(),
                    (true, b"thread-self") => {
                        let process = status(caller.tid, "Tgid:")?;
                        target = format!("{process}/task/{}", caller.tid).into_bytes();
                    }
                    // `/proc/mounts` and the like are links as any other.
                    (true, _) => {}
                    // `/proc/<pid>/fd/3`, `cwd`, `exe`: not a path but the open file itself.
                    (false, _) => {
                        if !process_of(&here.path).is_some_and(|pid| self.is_ours(pid)) {
                            return Err(libc::EACCES);
                        }
                        at = sys::openat(here.fd.as_raw_fd(), &name, HOLD, 0)?;
                        continue;
                    }
                }
                at = here.fd;
            }
            if target.is_empty() {
                return Err(libc::ENOENT);
            }
            if target.starts_with(b"/") {
                at = sys::openat(libc::AT_FDCWD, c"/", HOLD, 0)?;
            }
            folder |= last && target.ends_with(b"/");
            for part in parts(&target).collect::<Vec<_>>().into_iter().rev() {
                rest.push_front(part);
            }
        }
        let node = self.node(at)?;
        if folder && kind(&node.stat) != Kind::Folder {
            return Err(libc::ENOTDIR);
        }
        Ok(Found::Here(node))
    }

    /// The folder of `path` and its last name, for a call that works on the name itself. A slash
    /// at the end stays on the name: what it means there is the kernel's to say.
    pub fn parent(&self, caller: Caller, folder: i32, path: &[u8]) -> Res<(Node, CString)> {
        if path.is_empty() {
            return Err(libc::ENOENT);
        }
        let end = path.iter().rposition(|b| *b != b'/').map_or(0, |at| at + 1);
        if end == 0 {
            let root = sys::openat(libc::AT_FDCWD, c"/", HOLD, 0)?;
            return Ok((self.node(root)?, cstring("/")?));
        }
        let split = path[..end].iter().rposition(|b| *b == b'/');
        let (dir, name) = match split {
            Some(at) => (&path[..=at], &path[at + 1..]),
            None => (&b"."[..], path),
        };
        let dir = self.find(caller, folder, dir, true)?;
        if kind(&dir.stat) != Kind::Folder {
            return Err(libc::ENOTDIR);
        }
        Ok((dir, cstring(name)?))
    }

    /// A program may open its own `/proc` files and those of the others here; of any other
    /// process not the two that hold what that process holds (its memory, its environment).
    pub fn proc_open(&self, node: &Node) -> Result<(), Errno> {
        let secret = ["mem", "environ"].iter().any(|n| node.path.ends_with(n));
        // `/proc` may be mounted at a second place too.
        if !secret || !sys::on_proc(node.fd.as_raw_fd()) {
            return Ok(());
        }
        match process_of(&node.path) {
            Some(pid) if self.is_ours(pid) => Ok(()),
            _ => Err(libc::EACCES),
        }
    }
}

fn parts(path: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    path.split(|b| *b == b'/')
        .filter(|part| !part.is_empty())
        .map(<[u8]>::to_vec)
}
