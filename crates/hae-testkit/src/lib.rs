//! T139-001 (fix-LNX7, fix-LNX9): the one way the tests write a program and start it. Dev-only.
//!
//! Linux refuses to start a file that any process holds open for writing (`ETXTBSY`, "Text file
//! busy"; macOS does the same). A test thread that forks while another thread still has the new
//! program open for writing hands its child that descriptor until the child execs, so the start
//! fails for a moment. That start can be `Command::spawn` in the test, or a shell or a script that
//! starts the program (its exit code is then 126 and the words are on stderr, not an error here).
//!
//! [`write_program_mode`] therefore never opens the program in this process: a `/bin/sh` child
//! writes it and exits before the call returns. The test process holds no descriptor of the file,
//! so no fork of its threads can inherit one, and once the call returns no process has it open.
//! [`start`] keeps its retry for a spawn that still reports `ETXTBSY`; nothing else is retried.
//!
//! Compiles everywhere: the child is Unix-only, and elsewhere the file is written in place.

use std::io;
use std::path::Path;
use std::time::Duration;

/// `ETXTBSY` on Linux and macOS.
const ETXTBSY: i32 = 26;

/// 100 tries, 10 ms apart: about 1 s. A stale descriptor lasts until its child execs, which takes
/// microseconds, and well under a second under load. An error that outlasts the bound is a real
/// fault, and the last error is returned as it is.
const TRIES: u32 = 100;

/// Writes `body` to `path` as a program with mode 0755.
pub fn write_program(path: &Path, body: impl AsRef<[u8]>) -> io::Result<()> {
    write_program_mode(path, body, 0o755)
}

/// Writes `body` to `path` with `mode`, through a shell child that closes the file before it exits
/// (see the module doc). The body is an argument: no pipe, which a sibling spawn could keep open
/// (T115-004); `printf` is a shell builtin, so no program is looked up on `PATH`. A body over the
/// system's argument limit (128 KiB on Linux) is refused by the system, and the error is returned.
#[cfg(unix)]
pub fn write_program_mode(path: &Path, body: impl AsRef<[u8]>, mode: u32) -> io::Result<()> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    // Replaces a file that is there, read-only or not, as the rename it replaces did.
    let _ = std::fs::remove_file(path);
    let status = Command::new("/bin/sh")
        .arg("-c")
        .arg(r#"printf '%s' "$2" > "$1""#)
        .arg("sh")
        .arg(path)
        .arg(OsStr::from_bytes(body.as_ref()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "{}: the shell did not write the program ({status})",
            path.display()
        )));
    }
    // A mode change takes no descriptor, so it cannot race a start.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// Copies the program `from` to `to` (a copy of `hae`, or of a fake program, which a test then
/// starts). `cp` writes the copy in its own process, which exits before this returns, as
/// [`write_program_mode`] does for its file. Replaces a file that is there, as `fs::copy` does.
#[cfg(unix)]
pub fn copy_program(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let (from, to) = (from.as_ref(), to.as_ref());
    let _ = std::fs::remove_file(to);
    let status = Command::new("/bin/cp")
        .arg(from)
        .arg(to)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{} -> {}: cp did not copy the program ({status})",
            from.display(),
            to.display()
        )))
    }
}

/// Copies `from` to `to` (elsewhere there is no `ETXTBSY` to avoid by a child).
#[cfg(not(unix))]
pub fn copy_program(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    std::fs::copy(from, to).map(drop)
}

/// Writes `body` to `path` with `mode` (elsewhere there is no `ETXTBSY` to avoid by a child).
#[cfg(not(unix))]
pub fn write_program_mode(path: &Path, body: impl AsRef<[u8]>, mode: u32) -> io::Result<()> {
    let _ = mode;
    std::fs::write(path, body)
}

/// Runs `attempt` (a `spawn` or an `output` of a [`write_program`] file) and runs it again, for
/// up to about a second, only while it fails with `ETXTBSY`. Any other error is returned at once.
pub fn start<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..TRIES {
        match attempt() {
            Err(e) if e.raw_os_error() == Some(ETXTBSY) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            other => return other,
        }
    }
    attempt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn a_program_is_written_whole_under_its_name_and_started() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prog");
        write_program(&path, "#!/bin/sh\necho hi\n").unwrap();
        let out = start(|| std::process::Command::new(&path).output()).unwrap();
        assert_eq!(out.stdout, b"hi\n");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("prog")]);
    }

    #[test]
    fn a_body_with_shell_metacharacters_is_written_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prog");
        let body = "#!/bin/sh\necho '$HOME \\n %s \"x\" `y` $(z)'\n";
        write_program(&path, body).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
    }

    #[test]
    fn an_error_other_than_busy_is_returned_at_once() {
        let mut calls = 0;
        let err = start::<()>(|| {
            calls += 1;
            Err(io::Error::from_raw_os_error(2))
        })
        .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(2));
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_busy_program_is_tried_again_and_then_its_error_is_returned() {
        let mut calls = 0;
        let err = start::<()>(|| {
            calls += 1;
            Err(io::Error::from_raw_os_error(ETXTBSY))
        })
        .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(ETXTBSY));
        assert_eq!(calls, TRIES);
    }
}
