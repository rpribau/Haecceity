//! T139-001: the one way the tests write a program and start it. Dev-only.
//!
//! Linux refuses to start a file that any process holds open for writing (`ETXTBSY`, "Text file
//! busy"; macOS does the same). A test thread that forks while another thread still has the new
//! program open for writing hands its child that descriptor until the child execs, so the first
//! start of a fresh program can fail for a moment. [`write_program`] writes, syncs and closes the
//! file before it is named. [`start`] retries that one error. A successful start proves that no
//! writer is left, so no later start of that file can fail this way.
//!
//! Compiles everywhere: only the mode bits are Unix-specific, and the start retry is a no-op elsewhere.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// `ETXTBSY` on Linux and macOS.
const ETXTBSY: i32 = 26;

/// 100 tries, 10 ms apart: about 1 s. A stale descriptor lasts until its child execs, which takes
/// microseconds, and well under a second under load. An error that outlasts the bound is a real
/// fault (a writer that never closed), and the last error is returned as it is.
const TRIES: u32 = 100;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Writes `body` to `path` as a program with mode 0755.
pub fn write_program(path: &Path, body: impl AsRef<[u8]>) -> io::Result<()> {
    write_program_mode(path, body, 0o755)
}

/// Writes `body` to `path` with `mode`: into a temporary name beside it, synced and closed, then
/// renamed over `path`, so no reader sees a part-written file. (The rename does not stop the
/// stale-descriptor race by itself; [`start`] does.)
pub fn write_program_mode(path: &Path, body: impl AsRef<[u8]>, mode: u32) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("a program needs a file name"))?;
    let mut tmp = OsString::from(".");
    tmp.push(name);
    tmp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = path.with_file_name(tmp);
    let written =
        write_synced(&tmp, body.as_ref(), mode).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// `body` in a new file at `tmp` with `mode`, synced; the file is closed when this returns.
fn write_synced(tmp: &Path, body: &[u8], mode: u32) -> io::Result<()> {
    let mut file = std::fs::File::create(tmp)?;
    file.write_all(body)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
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
        assert_eq!(
            names,
            vec![OsString::from("prog")],
            "no temporary name is left"
        );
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
