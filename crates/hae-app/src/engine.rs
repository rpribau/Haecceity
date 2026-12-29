//! The engine as the window knows it `[D19]`: lines in, lines out, and an end. Its one kind today is a
//! child, `hae serve --app`, on one Unix socket pair (S1); a remote gateway would be another.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;

use crate::channel::{Channel, End};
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

/// What the answer to `initialize` says of the engine.
#[derive(Debug, PartialEq, Eq)]
pub struct Hello {
    pub version: String,
    pub project: String,
}

/// The [`Hello`] of a wire line, when it is that answer.
pub fn hello(line: &str) -> Option<Hello> {
    let line: Value = serde_json::from_str(line).ok()?;
    let result = line.get("result")?;
    Some(Hello {
        version: result["server"]["version"].as_str()?.to_owned(),
        project: result["project"]["name"].as_str()?.to_owned(),
    })
}

/// What the window is told, besides the lines in the [`Channel`].
pub enum News {
    /// The engine answered, and is of this window's version. The project's name.
    Ready(String),
    /// The engine is gone, its chats saved.
    Gone,
}

pub struct Engine {
    socket: UnixStream,
    gone: Receiver<()>,
}

impl Engine {
    /// Starts `program` on `folder`; how that goes is told by `channel` and `news`. `env`:
    /// what the login shell adds to this process's environment. `input`: the page's lines, one
    /// message each. Call it on the thread that starts the window's other
    /// children: the pair is close-on-exec only once this returns.
    pub fn start(
        program: &Path,
        folder: &Path,
        mode: Option<&str>,
        env: &Env,
        input: Receiver<String>,
        channel: Arc<Channel>,
        news: impl Fn(News) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (ours, theirs) = UnixStream::pair()?;
        // Not through the launcher: it is the person's engine, with their whole environment.
        let mut command = Command::new(program);
        command
            .args(["serve", "--app"])
            .args(mode.into_iter().flat_map(|m| ["--permission-mode", m]))
            .current_dir(folder)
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
            channel.end(live(command, &reader, &channel, &news));
            drop(ended);
            news(News::Gone);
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
fn live(mut command: Command, socket: &UnixStream, channel: &Channel, news: &impl Fn(News)) -> End {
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
    let answered = read(socket, channel, news);
    // Nothing is read any more, so nothing may be written either.
    let _ = socket.shutdown(Shutdown::Both);
    let status = child.wait();
    // The last words may still be in the pipe; a stray child could hold it open.
    let _ = all_said.recv_timeout(Duration::from_millis(200));
    // An older `hae` does not know `--app`: its usage error is 2, before any line.
    if !answered && status.is_ok_and(|s| s.code() == Some(2)) {
        return End::Version { engine: None };
    }
    let kept = detail.lock().unwrap_or_else(PoisonError::into_inner);
    let detail = String::from_utf8_lossy(&kept).trim().to_owned();
    End::Stopped { detail }
}

/// Hands the engine's lines to the page until the engine ends or is of another version; whether
/// any line came.
fn read(socket: &UnixStream, channel: &Channel, news: &impl Fn(News)) -> bool {
    let mut reader = BufReader::with_capacity(64 * 1024, socket);
    let (mut line, mut any, mut known) = (String::new(), false, false);
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            // A line cut by the end is no message.
            Ok(_) if line.ends_with('\n') => line.pop(),
            _ => return any,
        };
        any = true;
        if !known && let Some(hello) = hello(&line) {
            if hello.version != crate::VERSION {
                channel.end(End::Version {
                    engine: Some(hello.version),
                });
                return any;
            }
            known = true;
            news(News::Ready(hello.project));
        }
        channel.push(&line);
    }
}
