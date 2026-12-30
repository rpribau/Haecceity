//! Which system calls the supervisor answers, which are refused outright, and the BPF program that
//! says so to the kernel. Every call that turns a path into content, a second name or a
//! connection is in [`CALLS`]; every way round them is in [`REFUSED`] or [`ABSENT`].
#![forbid(unsafe_code)]
// Some of `libc`'s constants have other integer types with musl than with glibc.
#![allow(clippy::unnecessary_cast)]

use libc::{c_long, sock_filter};

/// A call the supervisor answers. The numbers are the positions of its arguments.
#[derive(Debug, Clone, Copy)]
pub enum Call {
    /// `open(path, flags, mode)`, or with a folder's descriptor first.
    Open {
        at: bool,
    },
    #[cfg(target_arch = "x86_64")]
    Creat,
    /// `flags`: `renameat2` has them.
    Rename {
        at: bool,
        flags: bool,
    },
    Link {
        at: bool,
    },
    Unlink {
        at: bool,
    },
    #[cfg(target_arch = "x86_64")]
    Rmdir,
    Mkdir {
        at: bool,
    },
    Mknod {
        at: bool,
    },
    Symlink {
        at: bool,
    },
    Truncate,
    Connect,
    Bind,
    Listen,
    /// `ptrace(request, pid)`: only the two requests that attach get here.
    Attach,
    /// `process_vm_readv` and `process_vm_writev`.
    Memory,
    /// Mode, owner, times and attributes: judged, then the kernel does it.
    Change {
        folder: Option<usize>,
        path: Option<usize>,
        flags: Option<usize>,
        follow: bool,
    },
}

/// The same numbers on every architecture; `libc` lacks some of them on aarch64.
const FCHMODAT2: c_long = 452;
const SETXATTRAT: c_long = 463;
const REMOVEXATTRAT: c_long = 466;
/// The first number this list was not checked against (`syscall_64.tbl`, 2026-12): from here on a
/// call "does not exist", so a later kernel's new way to open a file is closed, not open. The
/// x32 numbers (bit 30) are above it too.
const FIRST_UNKNOWN: u32 = 467;

/// `ptrace`'s requests that attach to a process that did not ask for it.
const ATTACHES: [u32; 2] = [libc::PTRACE_ATTACH as u32, libc::PTRACE_SEIZE as u32];

const fn on_path(path: usize, follow: bool) -> Call {
    Call::Change {
        folder: None,
        path: Some(path),
        flags: None,
        follow,
    }
}

const fn on_folder(flags: Option<usize>) -> Call {
    Call::Change {
        folder: Some(0),
        path: Some(1),
        flags,
        follow: true,
    }
}

const ON_FD: Call = Call::Change {
    folder: Some(0),
    path: None,
    flags: None,
    follow: true,
};

pub const CALLS: &[(c_long, Call)] = &[
    (libc::SYS_openat, Call::Open { at: true }),
    (
        libc::SYS_renameat2,
        Call::Rename {
            at: true,
            flags: true,
        },
    ),
    (
        libc::SYS_renameat,
        Call::Rename {
            at: true,
            flags: false,
        },
    ),
    (libc::SYS_linkat, Call::Link { at: true }),
    (libc::SYS_unlinkat, Call::Unlink { at: true }),
    (libc::SYS_mkdirat, Call::Mkdir { at: true }),
    (libc::SYS_mknodat, Call::Mknod { at: true }),
    (libc::SYS_symlinkat, Call::Symlink { at: true }),
    (libc::SYS_truncate, Call::Truncate),
    (libc::SYS_connect, Call::Connect),
    (libc::SYS_bind, Call::Bind),
    (libc::SYS_listen, Call::Listen),
    (libc::SYS_ptrace, Call::Attach),
    (libc::SYS_process_vm_readv, Call::Memory),
    (libc::SYS_process_vm_writev, Call::Memory),
    (libc::SYS_fchmodat, on_folder(None)),
    (FCHMODAT2, on_folder(Some(3))),
    (libc::SYS_fchownat, on_folder(Some(4))),
    (libc::SYS_utimensat, on_folder(Some(3))),
    (SETXATTRAT, on_folder(Some(2))),
    (REMOVEXATTRAT, on_folder(Some(2))),
    (libc::SYS_setxattr, on_path(0, true)),
    (libc::SYS_lsetxattr, on_path(0, false)),
    (libc::SYS_removexattr, on_path(0, true)),
    (libc::SYS_lremovexattr, on_path(0, false)),
    (libc::SYS_fchmod, ON_FD),
    (libc::SYS_fchown, ON_FD),
    (libc::SYS_fsetxattr, ON_FD),
    (libc::SYS_fremovexattr, ON_FD),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_open, Call::Open { at: false }),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_creat, Call::Creat),
    #[cfg(target_arch = "x86_64")]
    (
        libc::SYS_rename,
        Call::Rename {
            at: false,
            flags: false,
        },
    ),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_link, Call::Link { at: false }),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_unlink, Call::Unlink { at: false }),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_rmdir, Call::Rmdir),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_mkdir, Call::Mkdir { at: false }),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_mknod, Call::Mknod { at: false }),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_symlink, Call::Symlink { at: false }),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_chmod, on_path(0, true)),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_chown, on_path(0, true)),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_lchown, on_path(0, false)),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_utime, on_path(0, true)),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_utimes, on_path(0, true)),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_futimesat, on_folder(None)),
];

/// "Operation not permitted": what gives a file another place in the tree (in a user namespace
/// any program could mount or `chroot`), opens one without naming it, takes one from another
/// process, or opens one through a queue this filter does not see (`io_uring`; Docker refuses it
/// the same way, and libraries fall back).
const REFUSED: &[c_long] = &[
    libc::SYS_mount,
    libc::SYS_umount2,
    libc::SYS_pivot_root,
    libc::SYS_chroot,
    libc::SYS_open_tree,
    libc::SYS_move_mount,
    libc::SYS_fsopen,
    libc::SYS_fsconfig,
    libc::SYS_fsmount,
    libc::SYS_fspick,
    libc::SYS_mount_setattr,
    libc::SYS_open_by_handle_at,
    libc::SYS_pidfd_getfd,
    libc::SYS_io_uring_setup,
    libc::SYS_io_uring_enter,
    libc::SYS_io_uring_register,
];

/// "Function not implemented", which programs read as an older kernel: `openat2` (its flags are in
/// the program's memory, so they cannot be judged here; every caller has `openat` to go back to),
/// and Landlock, whose rules a program sets on itself and which files the supervisor opens for it
/// would not obey: better none than one that does not hold.
const ABSENT: &[c_long] = &[
    libc::SYS_openat2,
    libc::SYS_landlock_create_ruleset,
    libc::SYS_landlock_add_rule,
    libc::SYS_landlock_restrict_self,
];

/// The calls that can open a TCP connection with their first bytes (`MSG_FASTOPEN`), past the
/// check of [`Call::Connect`], and the argument that holds their flags: with that flag "not
/// supported", as a kernel with it turned off says, and programs fall back to `connect`.
const SENDS: &[(c_long, usize)] = &[
    (libc::SYS_sendto, 3),
    (libc::SYS_sendmsg, 2),
    (libc::SYS_sendmmsg, 3),
];

/// A program that closes its memory to its own user (`ssh-agent` at its start) closes it to the
/// supervisor too, which then cannot read the paths of its calls. So `prctl(PR_SET_DUMPABLE, 0)`
/// says it was done and does nothing.
const STAYS_READABLE: u32 = libc::PR_SET_DUMPABLE as u32;

/// `AUDIT_ARCH_*` of this build (`linux/audit.h`; `libc` has none): the ELF machine, 64 bits,
/// little endian. A 32-bit program's calls have other numbers and are all refused.
#[cfg(target_arch = "x86_64")]
const ARCH: u32 = 62 | 0x8000_0000 | 0x4000_0000;
#[cfg(target_arch = "aarch64")]
const ARCH: u32 = 183 | 0x8000_0000 | 0x4000_0000;

/// Offsets in `struct seccomp_data`; an argument's low half comes first (little endian).
const NR: u32 = 0;
const AT_ARCH: u32 = 4;
const fn argument(n: usize) -> u32 {
    16 + 8 * n as u32
}

fn code(code: u32, k: u32, jt: u8, jf: u8) -> sock_filter {
    sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    }
}

fn load(at: u32) -> sock_filter {
    code(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, at, 0, 0)
}

fn jump(test: u32, k: u32, jt: u8, jf: u8) -> sock_filter {
    code(libc::BPF_JMP | test | libc::BPF_K, k, jt, jf)
}

fn answer(action: u32) -> sock_filter {
    code(libc::BPF_RET | libc::BPF_K, action, 0, 0)
}

/// The BPF program. Opening with `O_PATH` stays the kernel's: such a descriptor reads nothing, and
/// the flag is in a register, where no other thread can change it after the check.
pub fn program() -> Vec<sock_filter> {
    let (eq, ge, set) = (libc::BPF_JEQ, libc::BPF_JGE, libc::BPF_JSET);
    let errno = |e: i32| answer(libc::SECCOMP_RET_ERRNO | e as u32);
    let allow = || answer(libc::SECCOMP_RET_ALLOW);
    let ask = || answer(libc::SECCOMP_RET_USER_NOTIF);
    let mut out = vec![
        load(AT_ARCH),
        jump(eq, ARCH, 1, 0),
        errno(libc::ENOSYS),
        load(NR),
        jump(ge, FIRST_UNKNOWN, 0, 1),
        errno(libc::ENOSYS),
    ];
    for (list, error) in [(ABSENT, libc::ENOSYS), (REFUSED, libc::EPERM)] {
        for nr in list {
            out.extend([jump(eq, *nr as u32, 0, 1), errno(error)]);
        }
    }
    for (nr, flags) in SENDS {
        out.extend([
            jump(eq, *nr as u32, 0, 4),
            load(argument(*flags)),
            jump(set, libc::MSG_FASTOPEN as u32, 0, 1),
            errno(libc::EOPNOTSUPP),
            allow(),
        ]);
    }
    out.extend([
        jump(eq, libc::SYS_prctl as u32, 0, 6),
        load(argument(0)),
        jump(eq, STAYS_READABLE, 0, 3),
        load(argument(1)),
        jump(eq, 0, 0, 1),
        errno(0),
        allow(),
    ]);
    for (nr, call) in CALLS {
        let nr = *nr as u32;
        match call {
            Call::Open { at } => out.extend([
                jump(eq, nr, 0, 4),
                load(argument(1 + usize::from(*at))),
                jump(set, libc::O_PATH as u32, 0, 1),
                allow(),
                ask(),
            ]),
            Call::Attach => out.extend([
                jump(eq, nr, 0, 5),
                load(argument(0)),
                jump(eq, ATTACHES[0], 1, 0),
                jump(eq, ATTACHES[1], 0, 1),
                ask(),
                allow(),
            ]),
            _ => out.extend([jump(eq, nr, 0, 1), ask()]),
        }
    }
    out.push(allow());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the program as the kernel does, on the five kinds of instruction it uses.
    fn run(program: &[sock_filter], arch: u32, nr: u32, args: [u32; 4]) -> u32 {
        let (mut at, mut acc) = (0, 0);
        loop {
            let i = &program[at];
            at += 1;
            let test = |yes: bool| usize::from(if yes { i.jt } else { i.jf });
            match i.code as u32 {
                c if c == libc::BPF_LD | libc::BPF_W | libc::BPF_ABS => {
                    acc = match i.k {
                        NR => nr,
                        AT_ARCH => arch,
                        k => args[(k as usize - 16) / 8],
                    }
                }
                c if c == libc::BPF_RET | libc::BPF_K => return i.k,
                c if c == libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K => at += test(acc == i.k),
                c if c == libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K => at += test(acc >= i.k),
                c if c == libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K => {
                    at += test(acc & i.k != 0)
                }
                c => panic!("instruction {c:#x}"),
            }
        }
    }

    #[test]
    fn every_listed_call_is_asked_or_refused_and_the_rest_allowed() {
        let p = program();
        let (ask, allow) = (libc::SECCOMP_RET_USER_NOTIF, libc::SECCOMP_RET_ALLOW);
        let errno = |e: i32| libc::SECCOMP_RET_ERRNO | e as u32;
        let go = |nr: c_long, args| run(&p, ARCH, nr as u32, args);
        for (nr, call) in CALLS {
            let args = match call {
                Call::Attach => [ATTACHES[1], 0, 0, 0],
                _ => [0; 4],
            };
            assert_eq!(go(*nr, args), ask, "{nr} {call:?}");
        }
        for nr in REFUSED {
            assert_eq!(go(*nr, [0; 4]), errno(libc::EPERM), "{nr}");
        }
        for nr in ABSENT {
            assert_eq!(go(*nr, [0; 4]), errno(libc::ENOSYS), "{nr}");
        }
        for nr in [libc::SYS_read, libc::SYS_execve, libc::SYS_statx] {
            assert_eq!(go(nr, [0; 4]), allow, "{nr}");
        }
        let fast = libc::MSG_FASTOPEN as u32;
        for (nr, flags) in SENDS {
            let mut args = [fast; 4];
            assert_eq!(go(*nr, args), errno(libc::EOPNOTSUPP), "{nr}");
            args[*flags] = !fast;
            assert_eq!(go(*nr, args), allow, "{nr}");
        }
        let path = libc::O_PATH as u32;
        assert_eq!(go(libc::SYS_openat, [0, 0, path, 0]), allow);
        // The flag of another argument is not this one's.
        assert_eq!(go(libc::SYS_openat, [path, path, 0, path]), ask);
        for request in [libc::PTRACE_TRACEME as u32, libc::PTRACE_PEEKDATA as u32] {
            assert_eq!(go(libc::SYS_ptrace, [request, 0, 0, 0]), allow);
        }
        assert_eq!(go(libc::SYS_ptrace, [ATTACHES[0], 0, 0, 0]), ask);
        // Only closing its memory is skipped, with the answer "done".
        assert_eq!(go(libc::SYS_prctl, [STAYS_READABLE, 0, 0, 0]), errno(0));
        assert_eq!(go(libc::SYS_prctl, [STAYS_READABLE, 1, 0, 0]), allow);
        assert_eq!(go(libc::SYS_prctl, [0; 4]), allow);
        // A 32-bit call, an x32 call and a call of a later kernel.
        let absent = errno(libc::ENOSYS);
        assert_eq!(run(&p, 3 | 0x4000_0000, 5, [0; 4]), absent);
        assert_eq!(run(&p, ARCH, 0x4000_0002, [0; 4]), absent);
        assert_eq!(run(&p, ARCH, FIRST_UNKNOWN, [0; 4]), absent);
    }
}
