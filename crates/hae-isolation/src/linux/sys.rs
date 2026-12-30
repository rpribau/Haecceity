//! The kernel's calls this crate makes, each with a safe face: the only file with `unsafe`.
#![allow(unsafe_code)]
// Some of `libc`'s constants have other integer types with musl than with glibc.
#![allow(clippy::unnecessary_cast)]

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use libc::{c_int, c_long, c_void, pid_t};

/// An `errno`.
pub type Errno = i32;
pub type Res<T> = Result<T, Errno>;

pub fn errno() -> Errno {
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(libc::EIO)
}

fn check(result: c_int) -> Res<c_int> {
    if result < 0 { Err(errno()) } else { Ok(result) }
}

fn owned(result: c_int) -> Res<OwnedFd> {
    // SAFETY: a descriptor the kernel just made and nothing else owns.
    check(result).map(|fd| unsafe { OwnedFd::from_raw_fd(fd) })
}

pub fn cstring(bytes: impl Into<Vec<u8>>) -> Res<CString> {
    CString::new(bytes).map_err(|_| libc::EINVAL)
}

// ---- files ----

pub fn openat(dir: RawFd, path: &CStr, flags: c_int, mode: u32) -> Res<OwnedFd> {
    // SAFETY: `path` ends in a NUL and lives through the call.
    owned(unsafe { libc::openat(dir, path.as_ptr(), flags, mode) })
}

/// `openat2` with `resolve` (Linux 5.6).
pub fn openat2(dir: RawFd, path: &CStr, flags: c_int, resolve: u64) -> Res<OwnedFd> {
    // SAFETY: `open_how` is plain numbers, for which zero is a value.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = flags as u64;
    how.resolve = resolve;
    // SAFETY: both pointers live through the call and the size is the structure's.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            c_long::from(dir),
            path.as_ptr(),
            &raw const how,
            size_of::<libc::open_how>(),
        )
    };
    owned(fd as c_int)
}

/// The target of the link `name` in `dir`; an empty `name` is the link `dir` itself is open on.
pub fn readlinkat(dir: RawFd, name: &CStr) -> Res<Vec<u8>> {
    let mut buf = vec![0u8; libc::PATH_MAX as usize + 1];
    // SAFETY: the kernel writes at most `buf.len()` bytes.
    let n = unsafe { libc::readlinkat(dir, name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        return Err(errno());
    }
    if n as usize == buf.len() {
        return Err(libc::ENAMETOOLONG);
    }
    buf.truncate(n as usize);
    Ok(buf)
}

pub fn fstat(fd: RawFd) -> Res<libc::stat> {
    // SAFETY: `stat` is plain numbers, and the kernel fills it.
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        check(libc::fstat(fd, &raw mut st)).map(|_| st)
    }
}

/// What `name` in `dir` is, a link not followed.
pub fn lstatat(dir: RawFd, name: &CStr) -> Res<libc::stat> {
    // SAFETY: as [`fstat`].
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        let flags = libc::AT_SYMLINK_NOFOLLOW;
        check(libc::fstatat(dir, name.as_ptr(), &raw mut st, flags)).map(|_| st)
    }
}

/// Whether `fd` is on a `/proc` file system.
pub fn on_proc(fd: RawFd) -> bool {
    // SAFETY: as [`fstat`].
    unsafe {
        let mut fs: libc::statfs = std::mem::zeroed();
        libc::fstatfs(fd, &raw mut fs) == 0 && fs.f_type as i64 == libc::PROC_SUPER_MAGIC as i64
    }
}

pub fn renameat2(from: RawFd, old: &CStr, to: RawFd, new: &CStr, flags: u32) -> Res<c_int> {
    // SAFETY: both names live through the call. The raw call: musl's libc has no wrapper everywhere.
    let r = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            c_long::from(from),
            old.as_ptr(),
            c_long::from(to),
            new.as_ptr(),
            flags,
        )
    };
    check(r as c_int)
}

pub fn linkat(from: RawFd, old: &CStr, to: RawFd, new: &CStr, flags: c_int) -> Res<c_int> {
    // SAFETY: both names live through the call.
    check(unsafe { libc::linkat(from, old.as_ptr(), to, new.as_ptr(), flags) })
}

pub fn unlinkat(dir: RawFd, name: &CStr, flags: c_int) -> Res<c_int> {
    // SAFETY: `name` lives through the call.
    check(unsafe { libc::unlinkat(dir, name.as_ptr(), flags) })
}

pub fn mkdirat(dir: RawFd, name: &CStr, mode: u32) -> Res<c_int> {
    // SAFETY: `name` lives through the call.
    check(unsafe { libc::mkdirat(dir, name.as_ptr(), mode) })
}

pub fn mknodat(dir: RawFd, name: &CStr, mode: u32, dev: u64) -> Res<c_int> {
    // SAFETY: `name` lives through the call.
    check(unsafe { libc::mknodat(dir, name.as_ptr(), mode, dev) })
}

pub fn symlinkat(target: &CStr, dir: RawFd, name: &CStr) -> Res<c_int> {
    // SAFETY: both names live through the call.
    check(unsafe { libc::symlinkat(target.as_ptr(), dir, name.as_ptr()) })
}

pub fn ftruncate(fd: RawFd, len: i64) -> Res<c_int> {
    // SAFETY: numbers only.
    check(unsafe { libc::ftruncate(fd, len) })
}

pub fn pipe() -> Res<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: the kernel writes two descriptors, which nothing else owns.
    check(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) })?;
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Reads until `buf` is full or the other end closed; the bytes read.
pub fn read(fd: RawFd, buf: &mut [u8]) -> usize {
    let mut done = 0;
    while done < buf.len() {
        let rest = &mut buf[done..];
        // SAFETY: the kernel writes at most `rest.len()` bytes.
        let n = unsafe { libc::read(fd, rest.as_mut_ptr().cast(), rest.len()) };
        match n {
            0 => break,
            n if n > 0 => done += n as usize,
            _ if errno() == libc::EINTR => {}
            _ => break,
        }
    }
    done
}

pub fn write(fd: RawFd, bytes: &[u8]) -> bool {
    // SAFETY: the kernel reads `bytes.len()` bytes.
    unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) == bytes.len() as isize }
}

/// Standard input, output and error on `/dev/null`: a process that stays behind a program must
/// not keep the program's pipes open.
pub fn drop_stdio() {
    if let Ok(null) = openat(libc::AT_FDCWD, c"/dev/null", libc::O_RDWR, 0) {
        for fd in 0..=2 {
            // SAFETY: numbers only; nothing in this process owns 0 to 2.
            unsafe { libc::dup2(null.as_raw_fd(), fd) };
        }
        if null.as_raw_fd() <= 2 {
            std::mem::forget(null);
        }
    }
}

/// Closes every descriptor above standard error (`[SA14]`: one opened before the policy reads
/// through every rule). `false`: the kernel cannot (before Linux 5.9).
pub fn close_inherited() -> bool {
    // SAFETY: called first in a process that owns no descriptor yet.
    unsafe {
        libc::syscall(
            libc::SYS_close_range,
            3 as c_long,
            c_long::from(u32::MAX),
            0,
        ) == 0
    }
}

// ---- processes ----

pub fn setsid() {
    // SAFETY: no arguments. Fails only for a group leader.
    unsafe { libc::setsid() };
}

pub fn pid() -> pid_t {
    // SAFETY: no arguments.
    unsafe { libc::getpid() }
}

/// `None` in the child.
pub fn fork() -> Res<Option<pid_t>> {
    // SAFETY: the launcher has one thread (it runs before any runtime, `main`), so the child may
    // use everything its parent could.
    check(unsafe { libc::fork() }).map(|pid| (pid != 0).then_some(pid))
}

pub fn exec(argv: &[CString], env: &[CString]) -> Errno {
    let list = |strings: &[CString]| -> Vec<_> {
        let pointers = strings.iter().map(|s| s.as_ptr());
        pointers.chain([std::ptr::null()]).collect()
    };
    let (argv, env) = (list(argv), list(env));
    // SAFETY: two NULL-terminated lists of strings that live through the call.
    unsafe { libc::execvpe(argv[0], argv.as_ptr(), env.as_ptr()) };
    errno()
}

pub fn exit(code: i32) -> ! {
    // SAFETY: never returns.
    unsafe { libc::_exit(code) }
}

/// A child that ended, and how (`waitpid`'s status): `None` when none has.
pub fn reap() -> Option<(pid_t, c_int)> {
    let mut status = 0;
    // SAFETY: the kernel writes `status`.
    let pid = unsafe { libc::waitpid(-1, &raw mut status, libc::WNOHANG) };
    (pid > 0).then_some((pid, status))
}

pub fn wait(pid: pid_t) -> c_int {
    let mut status = 0;
    // SAFETY: the kernel writes `status`.
    while unsafe { libc::waitpid(pid, &raw mut status, 0) } < 0 && errno() == libc::EINTR {}
    status
}

pub fn kill(pid: pid_t, signal: c_int) {
    // SAFETY: numbers only.
    unsafe { libc::kill(pid, signal) };
}

/// Ends this process as `status` (`waitpid`'s) says another ended: with its code, or by its signal.
pub fn end_as(status: c_int) -> ! {
    if libc::WIFSIGNALED(status) {
        let signal = libc::WTERMSIG(status);
        // SAFETY: plain values; the default action of `signal` ends the process here.
        unsafe {
            let none = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            libc::setrlimit(libc::RLIMIT_CORE, &raw const none);
            libc::signal(signal, libc::SIG_DFL);
            let mut only: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&raw mut only);
            libc::sigaddset(&raw mut only, signal);
            libc::sigprocmask(libc::SIG_UNBLOCK, &raw const only, std::ptr::null_mut());
            libc::raise(signal);
        }
        exit(128 + signal);
    }
    exit(libc::WEXITSTATUS(status))
}

/// Blocks every signal in this thread and those it starts; the mask before.
pub fn block_signals() -> libc::sigset_t {
    // SAFETY: both sets are this function's own.
    unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        let mut before: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&raw mut all);
        libc::sigprocmask(libc::SIG_SETMASK, &raw const all, &raw mut before);
        before
    }
}

pub fn restore_signals(mask: &libc::sigset_t) {
    // SAFETY: `mask` came from [`block_signals`].
    unsafe { libc::sigprocmask(libc::SIG_SETMASK, mask, std::ptr::null_mut()) };
}

/// A descriptor that is readable when a child ended (the signal stays blocked).
pub fn child_signals() -> Res<OwnedFd> {
    // SAFETY: the set is this function's own.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&raw mut set);
        libc::sigaddset(&raw mut set, libc::SIGCHLD);
        owned(libc::signalfd(
            -1,
            &raw const set,
            libc::SFD_CLOEXEC | libc::SFD_NONBLOCK,
        ))
    }
}

/// Lets `SIGUSR1` interrupt a call that blocks in the thread that asks for it ([`interrupt`]).
pub fn interruptible() {
    extern "C" fn nothing(_: c_int) {}
    // SAFETY: the handler does nothing; without `SA_RESTART` the blocked call returns `EINTR`.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = nothing as extern "C" fn(c_int) as libc::sighandler_t;
        libc::sigaction(libc::SIGUSR1, &raw const action, std::ptr::null_mut());
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&raw mut set);
        libc::sigaddset(&raw mut set, libc::SIGUSR1);
        libc::pthread_sigmask(libc::SIG_UNBLOCK, &raw const set, std::ptr::null_mut());
    }
}

/// Interrupts what `thread` (not joined yet) blocks in, if it called [`interruptible`].
pub fn interrupt<T>(thread: &std::thread::JoinHandle<T>) {
    use std::os::unix::thread::JoinHandleExt;
    // SAFETY: the handle is not joined, so its id is valid.
    unsafe { libc::pthread_kill(thread.as_pthread_t() as libc::pthread_t, libc::SIGUSR1) };
}

/// Children whose parent ended become this process's: a supervisor stays the ancestor of all its
/// programs, which is what lets it read their arguments where `kernel.yama.ptrace_scope` is 1.
pub fn adopt_orphans() -> Res<c_int> {
    // SAFETY: numbers only.
    check(unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) })
}

pub fn umask_none() {
    // SAFETY: numbers only.
    unsafe { libc::umask(0) };
}

/// The events of each descriptor, waiting for one.
pub fn poll(fds: &mut [libc::pollfd]) {
    // SAFETY: the kernel reads and writes `fds.len()` entries.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
}

/// Up to `buf.len()` bytes at `at` in the memory of thread `tid`. A read stops at the end of a
/// page it may not read, so what was read may be less.
pub fn read_memory(tid: pid_t, at: u64, buf: &mut [u8]) -> Res<usize> {
    let local = libc::iovec {
        iov_base: buf.as_mut_ptr().cast(),
        iov_len: buf.len(),
    };
    let remote = libc::iovec {
        iov_base: at as usize as *mut c_void,
        iov_len: buf.len(),
    };
    // SAFETY: the kernel writes at most `buf.len()` bytes into `buf`; `remote` is another process's
    // address, checked by the kernel.
    let n = unsafe { libc::process_vm_readv(tid, &raw const local, 1, &raw const remote, 1, 0) };
    if n < 0 { Err(errno()) } else { Ok(n as usize) }
}

// ---- a program's own socket ----

/// `pidfd_open`'s flag for one thread (Linux 6.9), newer than `libc`.
pub const PIDFD_THREAD: u32 = libc::O_EXCL as u32;

/// A descriptor of process `pid`; with [`PIDFD_THREAD`] of the thread `pid`.
pub fn pidfd(pid: pid_t, flags: u32) -> Res<OwnedFd> {
    // SAFETY: numbers only.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, c_long::from(pid), c_long::from(flags)) };
    owned(fd as c_int)
}

/// A copy of the descriptor `fd` of `process` (a [`pidfd`]): the same open file or socket.
pub fn copy_fd(process: &OwnedFd, fd: RawFd) -> Res<OwnedFd> {
    let process = c_long::from(process.as_raw_fd());
    // SAFETY: numbers only.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_pidfd_getfd,
            process,
            c_long::from(fd),
            0 as c_long,
        )
    };
    owned(fd as c_int)
}

/// Whether a call on `fd` waits (no `O_NONBLOCK`).
pub fn blocks(fd: RawFd) -> bool {
    // SAFETY: numbers only.
    unsafe { libc::fcntl(fd, libc::F_GETFL) & libc::O_NONBLOCK == 0 }
}

/// `connect`, with the bytes of a `sockaddr`.
pub fn connect(socket: RawFd, address: &[u8]) -> Res<c_int> {
    let len = address.len() as libc::socklen_t;
    // SAFETY: the kernel reads `len` bytes, which live through the call, at any alignment.
    check(unsafe { libc::connect(socket, address.as_ptr().cast(), len) })
}

/// `bind`, with the bytes of a `sockaddr`.
pub fn bind(socket: RawFd, address: &[u8]) -> Res<c_int> {
    let len = address.len() as libc::socklen_t;
    // SAFETY: as [`connect`].
    check(unsafe { libc::bind(socket, address.as_ptr().cast(), len) })
}

pub fn listen(socket: RawFd, backlog: c_int) -> Res<c_int> {
    // SAFETY: numbers only.
    check(unsafe { libc::listen(socket, backlog) })
}

/// Ends what `socket` does, listening included.
pub fn shutdown(socket: RawFd) {
    // SAFETY: numbers only.
    unsafe { libc::shutdown(socket, libc::SHUT_RDWR) };
}

/// The address `socket` has, as the bytes of a `sockaddr`.
pub fn address_of(socket: RawFd) -> Res<Vec<u8>> {
    let mut room = vec![0u8; size_of::<libc::sockaddr_storage>()];
    let mut len = room.len() as libc::socklen_t;
    // SAFETY: the kernel writes at most `len` bytes, at any alignment.
    check(unsafe { libc::getsockname(socket, room.as_mut_ptr().cast(), &raw mut len) })?;
    room.truncate(len as usize);
    Ok(room)
}

// ---- a socket pair that carries the listener ----

pub fn socket_pair() -> Res<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    let kind = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC;
    // SAFETY: the kernel writes two descriptors, which nothing else owns.
    check(unsafe { libc::socketpair(libc::AF_UNIX, kind, 0, fds.as_mut_ptr()) })?;
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Room for one control message with one descriptor, aligned as `cmsghdr`.
type Control = [u64; 8];

fn with_message<T>(control: &mut Control, run: impl FnOnce(&mut libc::msghdr) -> T) -> T {
    let mut byte = [0u8; 1];
    let mut iov = libc::iovec {
        iov_base: byte.as_mut_ptr().cast(),
        iov_len: 1,
    };
    // SAFETY: `msghdr` is numbers and pointers, for which zero is a value.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &raw mut iov;
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    // SAFETY: arithmetic only.
    message.msg_controllen = unsafe { libc::CMSG_SPACE(size_of::<RawFd>() as u32) } as _;
    run(&mut message)
}

pub fn send_fd(socket: RawFd, fd: RawFd) -> Res<()> {
    let mut control = Control::default();
    with_message(&mut control, |message| {
        // SAFETY: the control buffer has room for one header and one descriptor.
        let sent = unsafe {
            let header = libc::CMSG_FIRSTHDR(message);
            (*header).cmsg_level = libc::SOL_SOCKET;
            (*header).cmsg_type = libc::SCM_RIGHTS;
            (*header).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
            libc::CMSG_DATA(header).cast::<RawFd>().write_unaligned(fd);
            libc::sendmsg(socket, message, 0)
        };
        if sent < 0 { Err(errno()) } else { Ok(()) }
    })
}

pub fn receive_fd(socket: RawFd) -> Option<OwnedFd> {
    let mut control = Control::default();
    with_message(&mut control, |message| {
        // SAFETY: the kernel fills the buffers `with_message` gave it; a header is read only when
        // the kernel wrote one, and its descriptor is new here.
        unsafe {
            if libc::recvmsg(socket, message, libc::MSG_CMSG_CLOEXEC) <= 0 {
                return None;
            }
            let header = libc::CMSG_FIRSTHDR(message);
            if header.is_null() || (*header).cmsg_type != libc::SCM_RIGHTS {
                return None;
            }
            let fd = libc::CMSG_DATA(header).cast::<RawFd>().read_unaligned();
            Some(OwnedFd::from_raw_fd(fd))
        }
    })
}

// ---- seccomp ----

/// `SECCOMP_FILTER_FLAG_RESTART_BEFORE_RECV`, newer than `libc`.
const RESTART_BEFORE_RECV: u64 = 1 << 6;

/// Puts `program` on this thread and what it starts, for good; its listener.
pub fn install(program: &[libc::sock_filter]) -> Res<OwnedFd> {
    let filter = libc::sock_fprog {
        len: program.len() as u16,
        filter: program.as_ptr().cast_mut(),
    };
    // SAFETY: numbers only. Without it an unprivileged process gets no filter, and a setuid
    // program (`sudo`) would run with more rights than its supervisor.
    check(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) })?;
    let killable = libc::SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV as u64;
    let mut last = libc::ENOSYS;
    // The two flags keep a signal from interrupting a call half way: Linux 5.19 has the first.
    for extra in [killable | RESTART_BEFORE_RECV, killable, 0] {
        let flags = extra
            | libc::SECCOMP_FILTER_FLAG_NEW_LISTENER as u64
            | libc::SECCOMP_FILTER_FLAG_SPEC_ALLOW as u64;
        // SAFETY: `filter` and what it points to live through the call; the kernel copies them.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_seccomp,
                c_long::from(libc::SECCOMP_SET_MODE_FILTER),
                flags,
                &raw const filter,
            )
        };
        match owned(fd as c_int) {
            Err(libc::EINVAL) => last = libc::EINVAL,
            other => return other,
        }
    }
    Err(last)
}

/// The kernel may write a longer notification than this build knows; it says how long.
const ROOM: usize = 512;
#[repr(C, align(8))]
struct Room([u8; ROOM]);

pub fn notification_fits() -> bool {
    // SAFETY: the kernel writes three 16-bit sizes.
    unsafe {
        let mut sizes: libc::seccomp_notif_sizes = std::mem::zeroed();
        let get = c_long::from(libc::SECCOMP_GET_NOTIF_SIZES);
        libc::syscall(libc::SYS_seccomp, get, 0 as c_long, &raw mut sizes) == 0
            && usize::from(sizes.seccomp_notif) <= ROOM
    }
}

/// Wakes the supervisor on the caller's processor (Linux 6.6); without it, only slower.
pub fn wake_here(listener: RawFd) {
    // SAFETY: the third argument is the flag itself.
    unsafe { libc::ioctl(listener, libc::SECCOMP_IOCTL_NOTIF_SET_FLAGS, 1 as c_long) };
}

/// The next call to answer; waits for one.
pub fn receive(listener: RawFd) -> Res<libc::seccomp_notif> {
    let mut room = Room([0; ROOM]);
    // SAFETY: zeroed as the kernel asks, aligned, and at least as long as it writes
    // ([`notification_fits`]); the structure is plain numbers.
    unsafe {
        check(libc::ioctl(
            listener,
            libc::SECCOMP_IOCTL_NOTIF_RECV,
            &raw mut room,
        ))?;
        Ok((&raw const room).cast::<libc::seccomp_notif>().read())
    }
}

/// Whether the caller of `id` still waits: only then is its process the one that asked.
pub fn waits(listener: RawFd, id: u64) -> bool {
    // SAFETY: the kernel reads one number.
    unsafe { libc::ioctl(listener, libc::SECCOMP_IOCTL_NOTIF_ID_VALID, &raw const id) == 0 }
}

/// The result of the call: a value, an error, or "let the kernel do it".
pub fn reply(listener: RawFd, id: u64, answer: Result<i64, Errno>, go_on: bool) -> Res<c_int> {
    let response = libc::seccomp_notif_resp {
        id,
        val: answer.unwrap_or(0),
        error: -answer.err().unwrap_or(0),
        flags: if go_on {
            libc::SECCOMP_USER_NOTIF_FLAG_CONTINUE as u32
        } else {
            0
        },
    };
    // SAFETY: the kernel reads the structure.
    check(unsafe {
        libc::ioctl(
            listener,
            libc::SECCOMP_IOCTL_NOTIF_SEND,
            &raw const response,
        )
    })
}

/// Gives the caller of `id` a copy of `fd` as the call's result (Linux 5.14).
pub fn give(listener: RawFd, id: u64, fd: RawFd, cloexec: bool) -> Res<c_int> {
    let give = libc::seccomp_notif_addfd {
        id,
        flags: libc::SECCOMP_ADDFD_FLAG_SEND as u32,
        srcfd: fd as u32,
        newfd: 0,
        newfd_flags: if cloexec { libc::O_CLOEXEC as u32 } else { 0 },
    };
    // SAFETY: the kernel reads the structure.
    check(unsafe { libc::ioctl(listener, libc::SECCOMP_IOCTL_NOTIF_ADDFD, &raw const give) })
}
