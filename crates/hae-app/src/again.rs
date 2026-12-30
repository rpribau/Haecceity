//! Opening again after an update (UPDATE.md §5.4). The window believes its own check, never the page (S9): the engine
//! it would start next and the program it would open must both say one version, and not this one.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// macOS checks a new program for seconds at its first start.
const ANSWERS: Duration = Duration::from_secs(30);
/// How long the copy that opens first may take before the others are started.
const LISTENS: Duration = Duration::from_secs(10);

/// Whether `engine` and `app` are both of one version that is not this window's. An engine alone would only open
/// the old window again, on the screen that says the two do not fit. It may take a minute: not for the main thread.
pub fn changed(engine: &Path, app: &Path) -> bool {
    let next = version(engine, "hae");
    next.is_some() && next.as_deref() != Some(crate::VERSION) && next == version(app, "hae-app")
}

/// What `program --version` says after `name`, in its first line.
fn version(program: &Path, name: &str) -> Option<String> {
    let mut child = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    let (said, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = BufReader::new(out.take(256)).read_line(&mut line);
        drop(said.send(read.map(|_| line)));
    });
    let line = answer.recv_timeout(ANSWERS);
    let _ = child.kill();
    let _ = child.wait();
    let line = line.ok()?.ok()?;
    let version = line.trim_end().strip_prefix(name)?.strip_prefix(' ')?;
    Some(version.to_owned())
}

/// The folders to open: each once, the one in front last, so its window is on top.
pub fn folders(open: impl IntoIterator<Item = PathBuf>, front: Option<PathBuf>) -> Vec<PathBuf> {
    let mut each: Vec<PathBuf> = Vec::new();
    for folder in open {
        if !each.contains(&folder) && Some(&folder) != front.as_ref() {
            each.push(folder);
        }
    }
    each.extend(front);
    each
}

/// Starts `app` once for each folder, with what this copy was given. Without a mode the first is the one copy
/// (`one.rs`), and the others give it their folders: they wait for its socket in `state`.
pub fn open(
    app: &Path,
    folders: &[PathBuf],
    mode: Option<&str>,
    env: &[(OsString, OsString)],
    state: Option<&Path>,
) {
    for (at, folder) in folders.iter().enumerate() {
        if let Some(state) = state.filter(|_| at == 1 && mode.is_none()) {
            let start = Instant::now();
            while UnixStream::connect(crate::one::socket(state)).is_err()
                && start.elapsed() < LISTENS
            {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        // Not through the launcher: it is the person's window, as this one is.
        let started = Command::new(app)
            .arg(folder)
            .args(mode.into_iter().flat_map(|m| ["--permission-mode", m]))
            // It has a folder, so it does not ask the shell again.
            .envs(env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .process_group(0)
            .spawn();
        if let Err(e) = started {
            eprintln!("hae-app: the new version cannot start: {e}");
        }
    }
}
