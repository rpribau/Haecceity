//! T117-004: the sessions of the terminal multiplexers that run outside this supervisor. Whoever
//! writes to a session's socket or named pipe types into the person's windows, so no program here
//! gets there: who holds it is asked at the call itself, so neither the place nor the time a
//! session was started matters. One a program here started is its own and stays open to it.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

use hae_config::child::MULTIPLEXERS;

use super::walk::Server;

/// The socket or pipe of a session.
struct Session {
    path: PathBuf,
    /// Its device and number; `None` when nothing is at `path` (moved since it was made).
    file: Option<(u64, u64)>,
}

impl Server {
    /// Whether what is at `path`, or for a folder what it holds, is a session outside.
    // shortcut: one that was moved from outside after it was made is known by its last name only,
    // and only `screen`'s are when the program is set-group-id, whose descriptors nobody may see;
    // the kernel's `sock_diag` names the file of a socket, when that matters.
    //
    // T134-004: of any name, a program that holds the other end of a terminal is a multiplexer or a
    // terminal, and a private socket of it (this account's, closed to others) a way to type into
    // it. Not the agents' of ssh and GnuPG: `sshd` holds both for whoever works over ssh.
    pub fn session(&self, path: &Path, stat: &libc::stat) -> bool {
        let folder = match stat.st_mode & libc::S_IFMT {
            libc::S_IFSOCK | libc::S_IFIFO => false,
            libc::S_IFDIR => true,
            _ => return false,
        };
        let name = path.file_name().unwrap_or_default();
        let me = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
        let private = stat.st_mode & libc::S_IFMT == libc::S_IFSOCK
            && stat.st_mode & 0o007 == 0
            && me == Some(stat.st_uid)
            && !agents(name.as_bytes());
        // By name first, which costs less; every open file is looked at for a private socket only.
        let named = outside(|pid| self.is_ours(pid), multiplexer);
        let terminals = private
            .then(|| outside(|pid| self.is_ours(pid), holds_a_terminal))
            .into_iter()
            .flatten();
        named.chain(terminals).any(|pid| {
            // `screen` names its own `<pid>.<name>`.
            let screens = || name.as_bytes().starts_with(format!("{pid}.").as_bytes());
            (!folder && screens())
                || held(pid).iter().any(|session| match session.file {
                    _ if folder => {
                        let real = session.path.canonicalize();
                        real.as_ref().unwrap_or(&session.path).starts_with(path)
                    }
                    Some(file) => file == (stat.st_dev, stat.st_ino),
                    None => session.path.file_name() == Some(name),
                })
        })
    }
}

/// Whether `pid` has the name of a multiplexer.
fn multiplexer(pid: i32) -> bool {
    // `tmux: server`
    let name = std::fs::read(format!("/proc/{pid}/comm")).unwrap_or_default();
    MULTIPLEXERS.iter().any(|m| name.starts_with(m.as_bytes()))
}

/// Whether `pid` has the other end of a terminal open (`/dev/ptmx`, `/dev/pts/ptmx`).
fn holds_a_terminal(pid: i32) -> bool {
    let files = std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter();
    files.flatten().flatten().any(|fd| {
        std::fs::read_link(fd.path())
            .is_ok_and(|to| to.starts_with("/dev") && to.file_name() == Some(OsStr::new("ptmx")))
    })
}

/// Whether `name` is that of an ssh or GnuPG agent's socket (`launch.rs::AGENT`, the same names).
fn agents(name: &[u8]) -> bool {
    let name = String::from_utf8_lossy(name);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let gnupg = ["gpg-agent", "scdaemon", "keyboxd", "dirmngr", "uiserver"];
    name.strip_prefix("agent.").is_some_and(digits)
        || (name
            .strip_prefix("s.")
            .and_then(|n| n.split_once(".agent.")))
        .is_some_and(|(one, two)| !one.is_empty() && !two.is_empty())
        || (name.strip_prefix("S.")).is_some_and(|n| gnupg.iter().any(|g| n.starts_with(g)))
}

/// The processes that are `such` and not `ours`.
fn outside(ours: impl Fn(i32) -> bool, such: impl Fn(i32) -> bool) -> impl Iterator<Item = i32> {
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    processes
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(move |pid| such(*pid))
        .filter(move |pid| !ours(*pid))
}

/// The named sockets and pipes `pid` has open.
fn held(pid: i32) -> Vec<Session> {
    let dir = PathBuf::from(format!("/proc/{pid}"));
    // Of the network namespace the process is in.
    let table = std::fs::read(dir.join("net/unix")).unwrap_or_default();
    let names = bound(&table);
    let id = |stat: std::fs::Metadata| (stat.dev(), stat.ino());
    let mut held = Vec::new();
    for fd in std::fs::read_dir(dir.join("fd"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(link) = std::fs::read_link(fd.path()) else {
            continue;
        };
        if let Some(name) = names.get(link.as_os_str().as_bytes()) {
            // As the process sees it: from its root folder, or from the folder it is in.
            let (from, name) = match name.strip_prefix("/") {
                Ok(name) => (dir.join("root"), name),
                Err(_) => (dir.join("cwd"), name.as_path()),
            };
            let stat = std::fs::metadata(from.join(name)).ok();
            held.push(Session {
                path: std::fs::read_link(&from).unwrap_or(from).join(name),
                file: stat.filter(|s| s.file_type().is_socket()).map(id),
            });
        } else if let Ok(stat) = std::fs::metadata(fd.path())
            && stat.file_type().is_fifo()
            && link.is_absolute()
        {
            held.push(Session {
                path: link,
                file: Some(id(stat)),
            });
        }
    }
    held
}

/// `/proc/net/unix` as what `/proc/<pid>/fd` shows (`socket:[<inode>]`) to the name it was bound
/// to: `Num RefCount Protocol Flags Type St Inode Path`. An abstract name (`@…`) is no file.
fn bound(table: &[u8]) -> BTreeMap<Vec<u8>, PathBuf> {
    let named = |line: &[u8]| {
        let (mut field, mut rest) = (&line[..0], line);
        for _ in 0..7 {
            rest = rest.trim_ascii_start();
            let end = rest.iter().position(|b| *b == b' ')?;
            (field, rest) = (&rest[..end], &rest[end + 1..]);
        }
        let path = PathBuf::from(OsStr::from_bytes(rest));
        (!rest.starts_with(b"@")).then(|| ([b"socket:[", field, b"]"].concat(), path))
    };
    table.split(|b| *b == b'\n').filter_map(named).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T134-004: the sockets that stay open though their program holds a terminal too (`sshd`).
    #[test]
    fn an_agents_socket_is_known_by_its_name() {
        for agent in [
            "agent.4711",
            "s.Ab1.agent.Cd2",
            "S.gpg-agent.ssh",
            "S.scdaemon",
        ] {
            assert!(agents(agent.as_bytes()), "{agent}");
        }
        for other in [
            "agent.", "agent.4x", "s.agent.", "default", "S.other", "4711.tty",
        ] {
            assert!(!agents(other.as_bytes()), "{other}");
        }
    }

    #[test]
    fn a_bound_socket_is_known_by_its_number() {
        let table = b"Num       RefCount Protocol Flags    Type St Inode Path\n\
            0000000000000000: 00000002 00000000 00010000 0001 01 12345 /tmp/a b/s\n\
            0000000000000000: 00000003 00000000 00000000 0001 03   77\n\
            0000000000000000: 00000002 00000000 00010000 0001 01   78 @abstract\n\
            0000000000000000: 00000002 00000000 00010000 0001 01   79 rel/s\n";
        let names = bound(table);
        let name = |key: &str| names.get(key.as_bytes()).map(|p| p.to_str().unwrap());
        assert_eq!(name("socket:[12345]"), Some("/tmp/a b/s"));
        assert_eq!(name("socket:[79]"), Some("rel/s"));
        assert_eq!((name("socket:[77]"), name("socket:[78]")), (None, None));
    }
}
