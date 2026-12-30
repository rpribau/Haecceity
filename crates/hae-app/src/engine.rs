//! An engine as the window knows it `[D19]`: lines in, lines out, and an end. Its one kind today is a
//! child, `hae serve --app --parent`, on one Unix socket pair (S1); a remote gateway would be another. Its
//! lines carry the number of a page's connection (SIDEBAR.md §2.3).

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use crate::shell::Env;

/// The last bytes of the engine's stderr kept for "The engine stopped".
const DETAIL: usize = 4096;

/// The `hae` this window may start (S10, `[D6]`): never `PATH`, a setting or a variable.
pub fn find() -> Result<PathBuf, String> {
    let program = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| format!("cannot tell where this program is: {e}"))?;
    find_for(&program)
}

/// In a bundle (`…/Contents/MacOS/hae-app`), the path the install script wrote in
/// `Contents/Resources/engine-path`; outside one, the `hae` beside `program`.
pub fn find_for(program: &Path) -> Result<PathBuf, String> {
    let folder = program.parent().unwrap_or(Path::new("/"));
    let contents = folder
        .ends_with("Contents/MacOS")
        .then(|| folder.with_file_name("Resources"));
    let engine = match contents {
        Some(resources) => {
            let bytes = hae_config::opened::read_no_link(&resources.join("engine-path"))
                .map_err(|_| "the app does not know its engine: run the install line again")?;
            PathBuf::from(String::from_utf8_lossy(&bytes).trim_end_matches('\n'))
        }
        None => folder.join("hae"),
    };
    if engine.is_absolute() && engine.is_file() {
        Ok(engine)
    } else {
        Err("`hae` is not where the app expects it: run the install line again".to_owned())
    }
}

/// Why an engine is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// It ended; the last lines it said on its stderr.
    Stopped { detail: String },
    /// It is not of this window's version (`None`: too old to say which it is).
    Version { engine: Option<String> },
}

impl End {
    /// The window's word about `place` (SIDEBAR.md §7.3).
    pub fn word(&self, place: &str) -> Value {
        match self {
            Self::Stopped { detail } => json!({"place": place, "end": "stopped", "detail": detail}),
            Self::Version { engine } => {
                json!({"place": place, "end": "version", "engine": engine, "app": crate::VERSION})
            }
        }
    }
}

/// What the window is told of an engine, besides its lines.
#[derive(Debug, PartialEq, Eq)]
pub enum News {
    /// Its first line came.
    Heard,
    /// Nothing lives in it, or something does again.
    Idle(bool),
    /// It is gone, its chats saved.
    Gone(End),
}

/// What an engine is started with.
#[derive(Debug, PartialEq, Eq)]
pub struct What {
    pub folder: PathBuf,
    /// After `serve --app --parent <version>`.
    pub args: Vec<OsString>,
}

pub struct Engine {
    socket: UnixStream,
    gone: Receiver<()>,
}

impl Engine {
    /// Starts `program` on `what`, asked on a thread of its own because it looks at the disk; an error
    /// of it is the engine's end. `env`: what the login shell adds to this process's environment.
    /// `input`: the lines for it, numbered. `line`: one of its lines, with its connection's number.
    /// Call it on the thread that starts the window's other children: the pair is close-on-exec only
    /// once this returns.
    pub fn start(
        program: &Path,
        env: &Env,
        what: impl FnOnce() -> Result<What, String> + Send + 'static,
        input: Receiver<String>,
        line: impl Fn(u64, &str) + Send + 'static,
        news: impl Fn(News) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (ours, theirs) = UnixStream::pair()?;
        // Not through the launcher: it is the person's engine, with their whole environment.
        let mut command = Command::new(program);
        command
            .args(["serve", "--app", "--parent", crate::VERSION])
            .envs(env.iter().map(|(name, value)| (name, value)))
            .stdin(OwnedFd::from(theirs.try_clone()?))
            .stdout(OwnedFd::from(theirs))
            .stderr(Stdio::piped());
        let (mut writer, reader) = (ours.try_clone()?, ours.try_clone()?);
        std::thread::spawn(move || {
            for mut line in input {
                line.push('\n');
                if writer.write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let (ended, gone) = mpsc::channel();
        // Not on the caller's thread: macOS checks a new program for seconds at its first start.
        std::thread::spawn(move || {
            let end = match what() {
                Ok(What { folder, args }) => {
                    command.current_dir(folder).args(args);
                    live(command, &reader, &line, &news)
                }
                Err(detail) => End::Stopped { detail },
            };
            drop(ended);
            news(News::Gone(end));
        });
        Ok(Self { socket: ours, gone })
    }

    /// Closes the channel: the engine saves every chat and ends, as on Ctrl+C.
    pub fn close(&self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }

    /// Waits until the engine is gone, `limit` at most.
    pub fn wait(&self, limit: Duration) {
        let _ = self.gone.recv_timeout(limit);
    }
}

/// The engine's life, from its start to its end; why it ended.
fn live(
    mut command: Command,
    socket: &UnixStream,
    line: &impl Fn(u64, &str),
    news: &impl Fn(News),
) -> End {
    let child = command.spawn();
    // With it goes our copy of the engine's end: while one is open, its end is not seen.
    drop(command);
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            return End::Stopped {
                detail: format!("the engine cannot start: {e}"),
            };
        }
    };
    let detail = Arc::new(Mutex::new(Vec::new()));
    // Its drop is the message.
    let (said, all_said) = mpsc::channel::<()>();
    if let Some(mut stderr) = child.stderr.take() {
        let detail = detail.clone();
        std::thread::spawn(move || {
            let mut buf = [0; 1024];
            while let Ok(n @ 1..) = stderr.read(&mut buf) {
                let mut kept = detail.lock().unwrap_or_else(PoisonError::into_inner);
                kept.extend_from_slice(&buf[..n]);
                let over = kept.len().saturating_sub(DETAIL);
                kept.drain(..over);
            }
            drop(said);
        });
    }
    let (heard, other) = read(socket, line, news);
    // Nothing is read any more, so nothing may be written either.
    let _ = socket.shutdown(Shutdown::Both);
    let status = child.wait();
    // The last words may still be in the pipe; a stray child could hold it open.
    let _ = all_said.recv_timeout(Duration::from_millis(200));
    if other.is_some() {
        return End::Version { engine: other };
    }
    let kept = detail.lock().unwrap_or_else(PoisonError::into_inner);
    let detail = String::from_utf8_lossy(&kept).trim().to_owned();
    // An older `hae` does not know `--parent`: its usage error is 2, before any line. Every other 2 is a
    // refusal of its own, with its reason (R4: the empty folder is not empty).
    if !heard && status.is_ok_and(|s| s.code() == Some(2)) && detail.contains("unexpected argument")
    {
        return End::Version { engine: None };
    }
    End::Stopped { detail }
}

/// Hands on the engine's lines until it ends or says that it is of another version; whether any line
/// came, and that version.
fn read(
    socket: &UnixStream,
    said: &impl Fn(u64, &str),
    news: &impl Fn(News),
) -> (bool, Option<String>) {
    let mut reader = BufReader::with_capacity(64 * 1024, socket);
    let (mut line, mut heard) = (String::new(), false);
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            // A line cut by the end is no message.
            Ok(_) if line.ends_with('\n') => line.pop(),
            _ => return (heard, None),
        };
        if !std::mem::replace(&mut heard, true) {
            news(News::Heard);
        }
        match line.split_once('\t') {
            Some(("!", "idle")) => news(News::Idle(true)),
            Some(("!", "busy")) => news(News::Idle(false)),
            Some(("!", word)) => {
                if let Some(version) = word.strip_prefix("version\t") {
                    return (heard, Some(version.to_owned()));
                }
            }
            Some((n, message)) => {
                if let Ok(n) = n.parse() {
                    said(n, message);
                }
            }
            None => {}
        }
    }
}
