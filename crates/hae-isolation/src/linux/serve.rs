//! The answer to each call the filter sends here. The supervisor does the work itself on the file
//! it judged; only a change of mode, owner, times or attributes, a `connect` and an attach go
//! back to the kernel after the check, since none of these can show a file's content.
#![forbid(unsafe_code)]

use std::ffi::CString;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;

use super::filter::{CALLS, Call};
use super::sys::{self, Errno, Res, cstring};
use super::walk::{Caller, Found, Node, Server, kind, number};
use crate::Kind;

/// What the caller gets.
enum Answer {
    Value(i64),
    /// A copy of this descriptor.
    Open(OwnedFd),
    /// The kernel does the call after all.
    GoOn,
    /// Another thread answers.
    Later,
}

const REFUSED: Errno = libc::EPERM;

fn allowed(yes: bool) -> Res<()> {
    if yes { Ok(()) } else { Err(REFUSED) }
}

/// Debug builds only: opening one of these names is a fault in the supervisor, to test what follows.
#[cfg(debug_assertions)]
fn fault(path: &[u8]) {
    match path {
        b"hae-test-supervisor-panic" => panic!("asked for by a test"),
        b"hae-test-supervisor-abort" => std::process::abort(),
        _ => {}
    }
}

/// Answers calls until the process ends (`run.rs` ends it when no program is left).
pub fn serve(server: &Arc<Server>) -> ! {
    let listener = server.listener.as_raw_fd();
    loop {
        let call = match sys::receive(listener) {
            Ok(call) => call,
            // The caller was gone before its call was read, or a signal: wait for the next.
            Err(libc::ENOENT | libc::EINTR) => {
                // After the last program ended every wait returns at once (Linux 6.11).
                std::thread::yield_now();
                continue;
            }
            Err(_) => sys::exit(hae_config::child::NOT_DECIDED.into()),
        };
        let caller = Caller {
            id: call.id,
            tid: call.pid as i32,
        };
        // A call of another process namespace than this one's has no thread to look at.
        let answer = if caller.tid == 0 {
            Err(REFUSED)
        } else {
            answer(
                server,
                caller,
                libc::c_long::from(call.data.nr),
                call.data.args,
            )
        };
        let _ = match answer {
            Ok(Answer::Value(value)) => sys::reply(listener, call.id, Ok(value), false),
            Ok(Answer::GoOn) => sys::reply(listener, call.id, Ok(0), true),
            Ok(Answer::Open(fd)) => {
                let cloexec = open_flags(&call.data) & libc::O_CLOEXEC != 0;
                hand_over(listener, call.id, &fd, cloexec)
            }
            Ok(Answer::Later) => Ok(0),
            Err(e) => sys::reply(listener, call.id, Err(e), false),
        };
    }
}

fn open_flags(data: &libc::seccomp_data) -> i32 {
    match call_of(libc::c_long::from(data.nr)) {
        Some(Call::Open { at }) => data.args[1 + usize::from(at)] as i32,
        _ => 0,
    }
}

fn hand_over(listener: i32, id: u64, fd: &OwnedFd, cloexec: bool) -> Res<i32> {
    match sys::give(listener, id, fd.as_raw_fd(), cloexec) {
        Err(libc::ENOENT) => Err(libc::ENOENT),
        // The caller has as many files open as it may: it still waits for an answer.
        Err(_) => sys::reply(listener, id, Err(libc::EMFILE), false),
        given => given,
    }
}

fn call_of(nr: libc::c_long) -> Option<Call> {
    CALLS.iter().find(|(n, _)| *n == nr).map(|(_, call)| *call)
}

fn answer(server: &Arc<Server>, caller: Caller, nr: libc::c_long, args: [u64; 6]) -> Res<Answer> {
    let cwd = libc::AT_FDCWD;
    let fd = |n: usize| args[n] as i32;
    let string = |n: usize| server.string(caller, args[n]);
    // The folder's descriptor of an `…at` call, and where its other arguments start.
    let folder = |at: bool| if at { (fd(0), 1) } else { (cwd, 0) };
    let done = |_: i32| Answer::Value(0);
    match call_of(nr).ok_or(libc::ENOSYS)? {
        Call::Open { at } => {
            let (dir, n) = folder(at);
            let (flags, mode) = (args[n + 1] as i32, args[n + 2] as u32);
            open(server, caller, dir, &string(n)?, flags, mode)
        }
        #[cfg(target_arch = "x86_64")]
        Call::Creat => {
            let flags = libc::O_CREAT | libc::O_WRONLY | libc::O_TRUNC;
            open(server, caller, cwd, &string(0)?, flags, args[1] as u32)
        }
        Call::Rename { at, flags } => {
            let (old, new) = if at {
                (
                    server.parent(caller, fd(0), &string(1)?)?,
                    server.parent(caller, fd(2), &string(3)?)?,
                )
            } else {
                (
                    server.parent(caller, cwd, &string(0)?)?,
                    server.parent(caller, cwd, &string(1)?)?,
                )
            };
            for (dir, name) in [&old, &new] {
                allowed(loses_its_name(server, dir, name)?)?;
            }
            let flags = if flags { args[4] as u32 } else { 0 };
            server.still(caller)?;
            let (from, to) = (old.0.fd.as_raw_fd(), new.0.fd.as_raw_fd());
            sys::renameat2(from, &old.1, to, &new.1, flags).map(done)
        }
        Call::Link { at } => {
            let (from, to, flags) = if at {
                (
                    (fd(0), string(1)?),
                    server.parent(caller, fd(2), &string(3)?)?,
                    fd(4),
                )
            } else {
                (
                    (cwd, string(0)?),
                    server.parent(caller, cwd, &string(1)?)?,
                    0,
                )
            };
            let node = if from.1.is_empty() && flags & libc::AT_EMPTY_PATH != 0 {
                server.descriptor(caller, from.0)?
            } else {
                let follow = flags & libc::AT_SYMLINK_FOLLOW != 0;
                server.find(caller, from.0, &from.1, follow)?
            };
            allowed(server.judge.link(&node.path, kind(&node.stat)))?;
            allowed(server.judge.create(&to.0.child(&to.1)))?;
            server.still(caller)?;
            // The file that was judged, not its name, which may be another's by now.
            let (from, file) = (server.numbers.as_raw_fd(), number(node.fd.as_raw_fd())?);
            let dir = to.0.fd.as_raw_fd();
            sys::linkat(from, &file, dir, &to.1, libc::AT_SYMLINK_FOLLOW).map(done)
        }
        Call::Unlink { at } => {
            let (dir, n) = folder(at);
            let flags = if at { fd(2) } else { 0 };
            remove(server, caller, dir, &string(n)?, flags)
        }
        #[cfg(target_arch = "x86_64")]
        Call::Rmdir => remove(server, caller, cwd, &string(0)?, libc::AT_REMOVEDIR),
        Call::Mkdir { at } => {
            let (dir, n) = folder(at);
            let (dir, name) = free(server, caller, dir, &string(n)?)?;
            let mode = server.masked(caller, args[n + 1] as u32)?;
            sys::mkdirat(dir.fd.as_raw_fd(), &name, mode).map(done)
        }
        Call::Mknod { at } => {
            let (dir, n) = folder(at);
            let (dir, name) = free(server, caller, dir, &string(n)?)?;
            let mode = server.masked(caller, args[n + 1] as u32)?;
            sys::mknodat(dir.fd.as_raw_fd(), &name, mode, args[n + 2]).map(done)
        }
        Call::Symlink { at } => {
            let target = cstring(string(0)?)?;
            let (dir, n) = if at { (fd(1), 2) } else { (cwd, 1) };
            let (dir, name) = free(server, caller, dir, &string(n)?)?;
            sys::symlinkat(&target, dir.fd.as_raw_fd(), &name).map(done)
        }
        Call::Truncate => {
            let node = server.find(caller, cwd, &string(0)?, true)?;
            allowed(server.judge.write(&node.path, kind(&node.stat)))?;
            server.still(caller)?;
            let flags = libc::O_WRONLY | libc::O_CLOEXEC | libc::O_NONBLOCK;
            let name = number(node.fd.as_raw_fd())?;
            let file = sys::openat(server.numbers.as_raw_fd(), &name, flags, 0)?;
            sys::ftruncate(file.as_raw_fd(), args[1] as i64).map(done)
        }
        Call::Connect => connect(server, caller, args[1], args[2]),
        Call::Attach => allowed(server.is_ours(args[1] as i32)).map(|()| Answer::GoOn),
        Call::Memory => allowed(server.is_ours(args[0] as i32)).map(|()| Answer::GoOn),
        Call::Change {
            folder,
            path,
            flags,
            follow,
        } => {
            let dir = folder.map_or(cwd, fd);
            let flags = flags.map_or(0, fd);
            let follow = follow && flags & libc::AT_SYMLINK_NOFOLLOW == 0;
            let path = match path {
                // `futimens` is `utimensat` with no path.
                Some(n) if args[n] != 0 => string(n)?,
                _ => Vec::new(),
            };
            let node = if path.is_empty() {
                server.descriptor(caller, dir)
            } else {
                server.find(caller, dir, &path, follow)
            };
            // What is not there is the kernel's to say.
            if let Ok(node) = node {
                allowed(server.judge.change(&node.path))?;
                allowed(!server.anothers_terminal(&node.stat))?;
            }
            Ok(Answer::GoOn)
        }
    }
}

/// Whether what is at `name` in `dir` may lose that name, or, with nothing there, get it.
fn loses_its_name(server: &Server, dir: &Node, name: &CString) -> Res<bool> {
    let path = dir.child(name);
    match sys::lstatat(dir.fd.as_raw_fd(), &trimmed(name)?) {
        Ok(stat) => Ok(server.judge.remove(&path, kind(&stat))),
        Err(libc::ENOENT) => Ok(server.judge.create(&path)),
        Err(e) => Err(e),
    }
}

/// `name` without the slashes at its end (`mv dir/ other/`), which would follow a link.
fn trimmed(name: &CString) -> Res<CString> {
    let bytes = name.as_bytes();
    let end = bytes
        .iter()
        .rposition(|b| *b != b'/')
        .map_or(1, |at| at + 1);
    cstring(&bytes[..end.min(bytes.len())])
}

/// The folder and name something is to be made at, once that is allowed.
fn free(server: &Server, caller: Caller, dir: i32, path: &[u8]) -> Res<(Node, CString)> {
    let (dir, name) = server.parent(caller, dir, path)?;
    // What is there already is the kernel's to say (`mkdir -p` counts on "exists").
    if sys::lstatat(dir.fd.as_raw_fd(), &trimmed(&name)?).is_err() {
        allowed(server.judge.create(&dir.child(&name)))?;
    }
    server.still(caller)?;
    Ok((dir, name))
}

fn remove(server: &Server, caller: Caller, dir: i32, path: &[u8], flags: i32) -> Res<Answer> {
    let (dir, name) = server.parent(caller, dir, path)?;
    let stat = sys::lstatat(dir.fd.as_raw_fd(), &trimmed(&name)?)?;
    allowed(server.judge.remove(&dir.child(&name), kind(&stat)))?;
    server.still(caller)?;
    sys::unlinkat(dir.fd.as_raw_fd(), &name, flags).map(|_| Answer::Value(0))
}

fn open(
    server: &Arc<Server>,
    caller: Caller,
    dir: i32,
    path: &[u8],
    flags: i32,
    mode: u32,
) -> Res<Answer> {
    #[cfg(debug_assertions)]
    fault(path);
    let has = |flag: i32| flags & flag == flag;
    let (make, only_new) = (has(libc::O_CREAT), has(libc::O_CREAT | libc::O_EXCL));
    // `O_NOCTTY`: this process leads a session, and a terminal must not become its own.
    let own = libc::O_CLOEXEC | libc::O_NOCTTY;
    let follow = !has(libc::O_NOFOLLOW) && !only_new;
    // Again when another program made or removed the file in between.
    for _ in 0..16 {
        let node = match server.look(caller, dir, path, follow, make)? {
            Found::Here(_) if only_new => return Err(libc::EEXIST),
            Found::Here(node) => node,
            Found::Free(..) if !make => return Err(libc::ENOENT),
            Found::Free(..) if path.ends_with(b"/") => return Err(libc::EISDIR),
            Found::Free(folder, name) => {
                allowed(server.judge.create(&folder.child(&name)))?;
                let mode = server.masked(caller, mode & 0o7777)?;
                server.still(caller)?;
                let at = folder.fd.as_raw_fd();
                let new = flags | own | libc::O_EXCL | libc::O_NOFOLLOW;
                let file = match sys::openat(at, &name, new, mode) {
                    Err(libc::EEXIST) if !only_new => continue,
                    file => file?,
                };
                let listener = server.listener.as_raw_fd();
                let cloexec = has(libc::O_CLOEXEC);
                if hand_over(listener, caller.id, &file, cloexec) == Err(libc::ENOENT) {
                    // A signal took the caller out of its call (before Linux 5.19): it asks again,
                    // and must not find the file it was to make.
                    let _ = sys::unlinkat(at, &name, 0);
                }
                return Ok(Answer::Later);
            }
        };
        let flags = flags & !(libc::O_CREAT | libc::O_EXCL);
        return open_node(server, caller, &node, flags, mode);
    }
    Err(libc::EAGAIN)
}

/// Opens what was found and judged; `flags` as the caller gave them.
fn open_node(
    server: &Arc<Server>,
    caller: Caller,
    node: &Node,
    flags: i32,
    bits: u32,
) -> Res<Answer> {
    let has = |flag: i32| flags & flag == flag;
    let what = node.stat.st_mode & libc::S_IFMT;
    if what == libc::S_IFLNK {
        return Err(libc::ELOOP);
    }
    if has(libc::O_DIRECTORY) && what != libc::S_IFDIR {
        return Err(libc::ENOTDIR);
    }
    allowed(!server.anothers_terminal(&node.stat))?;
    let mode = flags & libc::O_ACCMODE;
    let kind = kind(&node.stat);
    // A pipe, a socket and the like have no path: the caller holds them already.
    if node.path.is_absolute() {
        if mode != libc::O_WRONLY {
            allowed(server.judge.read(&node.path, kind))?;
        }
        // In a folder (`O_TMPFILE`) nothing is changed until the file gets a name.
        if (mode != libc::O_RDONLY || has(libc::O_TRUNC)) && kind != Kind::Folder {
            allowed(server.judge.write(&node.path, kind))?;
        }
        server.proc_open(node)?;
    }
    let bits = if has(libc::O_TMPFILE) {
        server.masked(caller, bits & 0o7777)?
    } else {
        0
    };
    // Reading an ordinary file or folder changes nothing, whoever asked.
    let reads = mode == libc::O_RDONLY && !has(libc::O_TRUNC) && kind != Kind::Other;
    if !reads {
        server.still(caller)?;
    }
    let mut path = number(node.fd.as_raw_fd())?;
    let is_tty = what == libc::S_IFCHR && node.stat.st_rdev == libc::makedev(5, 0);
    if is_tty {
        path = server.terminal(caller)?;
    }
    let waits = mode != libc::O_RDWR && !has(libc::O_NONBLOCK);
    if what == libc::S_IFIFO && waits && node.path.is_absolute() {
        return pipe(server, caller, flags & !libc::O_NOFOLLOW, node);
    }
    let flags = (flags & !libc::O_NOFOLLOW) | libc::O_CLOEXEC | libc::O_NOCTTY;
    sys::openat(server.numbers.as_raw_fd(), &path, flags, bits).map(Answer::Open)
}

/// Opens a named pipe, which waits for its other end: in a thread of its own, so that the program
/// at the other end can be answered meanwhile. Gives up when the caller does.
fn pipe(server: &Arc<Server>, caller: Caller, flags: i32, node: &Node) -> Res<Answer> {
    // `node` closes with this call.
    let held = node.fd.try_clone().map_err(|_| libc::EMFILE)?;
    let path = number(held.as_raw_fd())?;
    let cloexec = flags & libc::O_CLOEXEC != 0;
    let (one, two) = (server.clone(), server.clone());
    let opener = move || {
        sys::interruptible();
        let listener = one.listener.as_raw_fd();
        loop {
            match sys::openat(one.numbers.as_raw_fd(), &path, flags | libc::O_CLOEXEC, 0) {
                Ok(fd) => {
                    let _ = hand_over(listener, caller.id, &fd, cloexec);
                    break;
                }
                Err(libc::EINTR) if one.still(caller).is_ok() => {}
                Err(e) => {
                    let _ = sys::reply(listener, caller.id, Err(e), false);
                    break;
                }
            }
        }
        drop(held);
    };
    let spawn = || std::thread::Builder::new().stack_size(STACK);
    let opener = spawn().spawn(opener).map_err(|_| libc::EAGAIN)?;
    let watcher = move || {
        while !opener.is_finished() {
            std::thread::sleep(Duration::from_millis(50));
            if two.still(caller).is_err() {
                sys::interrupt(&opener);
            }
        }
    };
    // Without the watcher the opener waits on, also for a caller that is gone.
    let _ = spawn().spawn(watcher);
    Ok(Answer::Later)
}

/// The stack of a thread here: paths are on the heap.
pub const STACK: usize = 256 * 1024;

/// A socket of the brokers' folders is refused; every other address goes on.
// shortcut: another thread of the program can change the address after the check. A program that
// aims at the person's `tmux` that way can as well use `systemd-run --user` (docs/PROVIDERS.md);
// connecting for the caller, when that is closed too.
fn connect(server: &Server, caller: Caller, at: u64, len: u64) -> Res<Answer> {
    let mut address = [0u8; 110];
    let len = (len as usize).min(address.len());
    let Ok(n) = sys::read_memory(caller.tid, at, &mut address[..len]) else {
        return Ok(Answer::GoOn);
    };
    let address = &address[..n];
    let unix = (libc::AF_UNIX as u16).to_ne_bytes();
    // An abstract name (its first byte is 0) is no file.
    if n < 3 || address[..2] != unix || address[2] == 0 {
        return Ok(Answer::GoOn);
    }
    let path = &address[2..];
    let end = path.iter().position(|b| *b == 0).unwrap_or(path.len());
    if let Ok(node) = server.find(caller, libc::AT_FDCWD, &path[..end], true) {
        allowed(server.judge.connect(&node.path))?;
    }
    Ok(Answer::GoOn)
}
