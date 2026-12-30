//! One shell on a pseudo-terminal: the only file that names `portable-pty`. Two threads a terminal,
//! since both ends of a pseudo-terminal block: one reads, and reaps the shell; one writes.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use hae_protocol::visible;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::mpsc;

use super::env::Env;

/// Bytes of one read, and of one `terminal/output` at most.
pub const CHUNK: usize = 32 * 1024;
/// Reads waiting for the terminal's task; full, the thread waits, and with it the program.
const CHUNKS: usize = 8;
/// `terminal/write`s waiting for the program to read them.
pub const INPUTS: usize = 64;
/// How often the reader asks whether the shell is gone, while nothing is printed.
const LOOK: Duration = Duration::from_millis(100);
/// How long output is still read once the shell is gone: what left it may print for ever.
const LAST_WORDS: Duration = Duration::from_millis(500);

pub enum FromPty {
    Output(Vec<u8>),
    /// The shell is gone: its exit code, or the signal's name.
    Exit(Option<i32>, Option<String>),
}

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    pub input: SyncSender<String>,
    /// The shell's pid: the leader of the terminal's session.
    pub shell: i32,
}

/// Why a terminal did not start, in the host's fixed words: never the system's own text.
pub const NO_SHELL: &str = "no shell found";
pub const NO_FOLDER: &str = "the project's folder is gone";
pub const NO_TERMINAL: &str = "the system has no free terminal";

pub fn start(
    shell: &Path,
    folder: &Path,
    env: &Env,
    (cols, rows): (u16, u16),
) -> Result<(Pty, mpsc::Receiver<FromPty>), &'static str> {
    // `portable-pty` would start in the home folder instead, without a word.
    if !folder.is_dir() {
        return Err(NO_FOLDER);
    }
    let pair = (native_pty_system().openpty(size(cols, rows))).map_err(|_| NO_TERMINAL)?;
    let mut reader = pair.master.try_clone_reader().map_err(|_| NO_TERMINAL)?;
    let mut writer = pair.master.take_writer().map_err(|_| NO_TERMINAL)?;
    let mut command = CommandBuilder::new(shell);
    command.arg("-l");
    command.env_clear();
    for (name, value) in env {
        command.env(name, value);
    }
    command.env(OsStr::new("SHELL"), shell);
    command.cwd(folder);
    let mut child = pair.slave.spawn_command(command).map_err(|_| NO_SHELL)?;
    // Only the shell's side holds it now, so its end is an end of file here.
    drop(pair.slave);
    #[cfg(unix)]
    let master = pair.master.as_raw_fd();
    #[cfg(not(unix))]
    let master = None;
    let pid = (child.process_id().and_then(|p| i32::try_from(p).ok())).ok_or(NO_SHELL)?;

    let (output, from_pty) = mpsc::channel(CHUNKS);
    let (alive, dead) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let mut buffer = vec![0; CHUNK];
        // T124-004: the shell is reaped when it ends, not when its output does: on Linux a job
        // that ignored the hang-up holds the terminal open, and the output then never ends.
        let mut ended = None;
        loop {
            if ended.is_none()
                && let Ok(Some(status)) = child.try_wait()
            {
                ended = Some((status, Instant::now()));
            }
            if ended
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() > LAST_WORDS)
            {
                break;
            }
            if !readable(master, LOOK) {
                if ended.is_some() {
                    break;
                }
                continue;
            }
            match reader.read(&mut buffer) {
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if output
                        .blocking_send(FromPty::Output(buffer[..n].to_vec()))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let status = ended
            .map(|(status, _)| status)
            .or_else(|| child.wait().ok());
        // Closed before the writer: nothing more is read of this terminal.
        drop(reader);
        drop(alive);
        let signal = status.as_ref().and_then(|s| s.signal().map(visible));
        let code = status.filter(|_| signal.is_none());
        let code = code.and_then(|s| i32::try_from(s.exit_code()).ok());
        let _ = output.blocking_send(FromPty::Exit(code, signal));
    });
    let (input, typed) = sync_channel::<String>(INPUTS);
    std::thread::spawn(move || {
        for text in typed {
            if writer.write_all(text.as_bytes()).is_err() {
                break;
            }
        }
        // `portable-pty` types a line end when it drops its writer, which would run what stands at
        // the prompt: only once the shell is gone.
        let _ = dead.recv();
        drop(writer);
    });
    let pty = Pty {
        master: pair.master,
        input,
        shell: pid,
    };
    Ok((pty, from_pty))
}

/// Whether a read of `master` would not wait, after `within` at most. Where that cannot be asked,
/// it is so: the read waits, as it did.
#[cfg(unix)]
fn readable(master: Option<std::os::fd::RawFd>, within: Duration) -> bool {
    let Some(fd) = master else { return true };
    let mut ask = [filedescriptor::pollfd {
        fd,
        events: filedescriptor::POLLIN,
        revents: 0,
    }];
    !matches!(filedescriptor::poll(&mut ask, Some(within)), Ok(0))
}

#[cfg(not(unix))]
fn readable(_: Option<i32>, _: Duration) -> bool {
    true
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Pty {
    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.master.resize(size(cols, rows));
    }

    /// The group that reads the keyboard now: the shell's at a prompt, else a program's.
    pub fn foreground(&self) -> Option<i32> {
        #[cfg(unix)]
        return self.master.process_group_leader();
        #[cfg(not(unix))]
        None
    }
}

/// Ends the shell and what runs in the foreground; blocks for two seconds at most.
pub fn end(shell: i32, foreground: Option<i32>) {
    #[cfg(unix)]
    hae_config::tree::end_terminal(shell, foreground);
    #[cfg(not(unix))]
    let _ = (shell, foreground);
}
