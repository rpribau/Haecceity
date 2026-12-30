//! The three processes of one started program. The one the engine started waits and ends as the
//! program does, so its pid, group, exit code and signal are what the engine expects. The
//! supervisor, in a session of its own (a kill of the program's group is not for it), starts the
//! program, answers its calls and stays until the last process under the filter ended: a server
//! a command leaves behind goes on working, and goes on being closed out.
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ffi::CString;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;

use hae_config::child::{NOT_DECIDED, Policy, WATCHED};

use super::filter;
use super::serve::{STACK, serve};
use super::sys::{self, Errno};
use super::walk::Server;

/// Runs `argv` with the environment `env` under `policy`, in the caller's place: returns only when
/// it could not start.
/// Called by the launcher, a process with one thread.
pub fn run(policy: Policy, argv: &[CString], env: &[CString]) -> Result<Infallible, String> {
    let why = |what: &str, e: Errno| {
        let error = std::io::Error::from_raw_os_error(e);
        format!("{what}: {error}")
    };
    if !sys::close_inherited() {
        return Err(why("close_range", sys::errno()));
    }
    if !sys::notification_fits() {
        return Err(why("seccomp user notification", libc::ENOSYS));
    }
    let (status, tell) = sys::pipe().map_err(|e| why("pipe", e))?;
    // A signal for the program's group is the program's to act on.
    let mask = sys::block_signals();
    match sys::fork().map_err(|e| why("fork", e))? {
        Some(_) => {
            drop(tell);
            sys::drop_stdio();
            let mut raw = [0u8; 4];
            if sys::read(status.as_raw_fd(), &mut raw) == raw.len() {
                sys::end_as(i32::from_ne_bytes(raw));
            }
            // The supervisor is gone, so nothing the program opens opens any more.
            sys::kill(0, libc::SIGKILL);
            sys::exit(NOT_DECIDED.into());
        }
        None => {
            drop(status);
            supervise(policy, (argv, env), &mask, tell)
        }
    }
}

/// A program with its arguments, and its environment.
type Program<'a> = (&'a [CString], &'a [CString]);

fn supervise(policy: Policy, what: Program, mask: &libc::sigset_t, tell: OwnedFd) -> ! {
    let failed = |what: &str, e: Errno| -> ! {
        let error = std::io::Error::from_raw_os_error(e);
        eprintln!("hae: isolation: {what}: {error}");
        sys::exit(NOT_DECIDED.into())
    };
    if let Err(e) = sys::adopt_orphans() {
        failed("prctl", e);
    }
    let (ours, its) = match sys::socket_pair() {
        Ok(pair) => pair,
        Err(e) => failed("socketpair", e),
    };
    let program = match sys::fork() {
        Ok(Some(pid)) => pid,
        Ok(None) => {
            drop((ours, tell));
            start(what, mask, &its)
        }
        Err(e) => failed("fork", e),
    };
    let held = its.as_raw_fd();
    drop(its);
    let listener = sys::receive_fd(ours.as_raw_fd());
    // The program is a copy of this process and waits: it has the same byte at the same address. A
    // container may allow the filter and refuse this, and then no call could be answered.
    let byte = b"?";
    let read = sys::read_memory(program, byte.as_ptr() as u64, &mut [0; 1]);
    if let (Some(_), Err(e)) = (&listener, read) {
        failed("seccomp user notification needs process_vm_readv", e);
    }
    // Docker's default profile allows all of the above and refuses this one: `serve.rs`, `connect`.
    let copy = sys::pidfd(program, 0).and_then(|program| sys::copy_fd(&program, held));
    let copies = !matches!(copy, Err(libc::EPERM | libc::ENOSYS));
    drop(copy);
    sys::setsid();
    sys::drop_stdio();
    sys::umask_none();
    // A fault in any thread ends the whole supervisor, and with it every open of the program: a
    // thread that ended alone would leave its caller waiting for ever.
    std::panic::set_hook(Box::new(|_| sys::exit(NOT_DECIDED.into())));
    let _ = std::env::set_current_dir("/");
    let server = listener.and_then(|listener| Server::new(policy, listener, copies).ok());
    let Some(server) = server.map(Arc::new) else {
        // The program did not get its filter and said why; nothing was started.
        drop(ours);
        let _ = sys::write(tell.as_raw_fd(), &sys::wait(program).to_ne_bytes());
        sys::exit(0);
    };
    sys::wake_here(server.listener.as_raw_fd());
    let children = sys::child_signals();
    let spawned = (0..WORKERS).filter(|_| {
        let server = server.clone();
        let thread = std::thread::Builder::new().stack_size(STACK);
        thread.spawn(move || serve(&server)).is_ok()
    });
    let (true, Ok(children)) = (spawned.count() > 0, children) else {
        sys::kill(program, libc::SIGKILL);
        sys::exit(NOT_DECIDED.into());
    };
    // The program waits for this byte, so none of its calls comes before there is an answer.
    let _ = sys::write(ours.as_raw_fd(), b"g");
    drop(ours);
    watch(&server, program, &children, tell)
}

/// Threads that answer: more would only wait for the same few processors.
const WORKERS: usize = 4;

/// The program's process: its filter, its listener to the supervisor, then the program.
fn start((argv, env): Program, mask: &libc::sigset_t, supervisor: &OwnedFd) -> ! {
    let failed = |what: &str| -> ! {
        eprintln!("hae: isolation: {what}");
        sys::exit(NOT_DECIDED.into())
    };
    // From here on every open waits for the supervisor: nothing here opens a file.
    let listener = match sys::install(&filter::program()) {
        Ok(listener) => listener,
        Err(libc::EBUSY) => failed(WATCHED),
        Err(e) => failed(&format!(
            "seccomp user notification: {}",
            std::io::Error::from_raw_os_error(e)
        )),
    };
    if sys::send_fd(supervisor.as_raw_fd(), listener.as_raw_fd()).is_err() {
        failed("the supervisor is gone");
    }
    drop(listener);
    if sys::read(supervisor.as_raw_fd(), &mut [0u8; 1]) != 1 {
        failed("the supervisor did not start");
    }
    sys::restore_signals(mask);
    let e = sys::exec(argv, env);
    eprintln!(
        "hae: cannot start {}: {}",
        argv[0].to_string_lossy(),
        std::io::Error::from_raw_os_error(e)
    );
    sys::exit(127)
}

/// Reaps what ends, tells how the program ended, and ends itself when no process under the filter
/// is left. When the waiting process is killed alone, the program goes with it.
fn watch(server: &Arc<Server>, program: i32, children: &OwnedFd, tell: OwnedFd) -> ! {
    let mut tell = Some(tell);
    loop {
        let entry = |fd: i32, events: i16| libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        let mut fds = [
            // No event asked for: only "no process uses the filter any more" (Linux 5.9).
            entry(server.listener.as_raw_fd(), 0),
            entry(children.as_raw_fd(), libc::POLLIN),
            entry(tell.as_ref().map_or(-1, AsRawFd::as_raw_fd), 0),
        ];
        sys::poll(&mut fds);
        if fds[1].revents != 0 {
            sys::read(children.as_raw_fd(), &mut [0u8; 1024]);
        }
        while let Some((pid, status)) = sys::reap() {
            if pid == program
                && let Some(tell) = tell.take()
            {
                let _ = sys::write(tell.as_raw_fd(), &status.to_ne_bytes());
            }
        }
        if fds[2].revents & libc::POLLERR != 0 && tell.take().is_some() {
            // T114: the program and what it started (this process adopts their orphans).
            for pid in hae_config::tree::descendants(sys::pid()) {
                sys::kill(pid, libc::SIGKILL);
            }
            sys::kill(program, libc::SIGKILL);
        }
        if fds[0].revents & libc::POLLHUP != 0 && tell.is_none() {
            sys::exit(0);
        }
    }
}
