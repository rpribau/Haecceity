//! `hae app` (DESKTOP-APP.md §3.3): starts the window program, `hae-app`, on this folder and gives
//! the prompt back. The window starts its engine itself (`hae serve --app`).

use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

/// How long the start is watched: a window that cannot open (a missing library) ends at once.
const WATCH: Duration = Duration::from_millis(500);

pub fn run(folder: &Path, mode: Option<&str>) -> ExitCode {
    // Only beside the real file of the running `hae`: never `PATH`, a setting or a variable.
    let program = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map(|hae| hae.with_file_name(format!("hae-app{}", std::env::consts::EXE_SUFFIX)));
    let program = match program {
        Ok(program) if program.is_file() => program,
        _ => {
            // Linux: until a release has the window ([D8]; the comment in release.yml says when).
            let why = if cfg!(target_os = "linux") {
                "The desktop app is not on Linux yet: use `hae serve --open`"
            } else {
                "the desktop app is not installed beside `hae`: run the install line again, \
                 or use `hae serve --open`"
            };
            eprintln!("hae: {why}");
            return ExitCode::FAILURE;
        }
    };
    // Not through the launcher: it is the person's front end, as this command is, and it needs the
    // whole environment (a provider's key may be there) for the engine it starts.
    let mut command = Command::new(program);
    command.arg(folder);
    if let Some(mode) = mode {
        command.args(["--permission-mode", mode]);
    }
    command
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Ctrl+C in this terminal is not for the window.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            eprintln!("hae: cannot start the desktop app: {e}");
            return ExitCode::FAILURE;
        }
    };
    let start = Instant::now();
    while start.elapsed() < WATCH {
        match child.try_wait() {
            // It gave the folder to a window that is open already.
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => {
                eprintln!("hae: the desktop app did not start ({status})");
                // What the system's loader answers when a library is missing.
                if cfg!(target_os = "linux") && status.code() == Some(127) {
                    eprintln!(
                        "It needs WebKitGTK 4.1 (libwebkit2gtk-4.1-0 on Ubuntu and Debian). \
                         Without it, use `hae serve --open`."
                    );
                }
                return ExitCode::FAILURE;
            }
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    ExitCode::SUCCESS
}
