//! `hae-app [folder [--permission-mode MODE]]`: the window on one project. `hae app` starts it with
//! the folder; its icon
//! starts it with none, for the last project.

use std::io::IsTerminal;
use std::path::Path;
use std::process::ExitCode;

use hae_app::{one, settings, shell};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let folder = args.next();
    // T134-007: the mode `hae app` was given, for every engine of this window.
    let mode = match (args.next(), args.next(), args.next()) {
        (None, ..) => None,
        (Some(flag), Some(mode), None) if flag == "--permission-mode" => mode.into_string().ok(),
        _ => return failed("start the desktop app with `hae app`, in the project's folder"),
    };
    if folder.as_deref().is_some_and(|arg| arg == "--version") {
        println!("hae-app {}", hae_app::VERSION);
        return ExitCode::SUCCESS;
    }
    if folder.as_deref().is_some_and(|arg| arg == shell::PRINT) {
        return match shell::print() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => failed(&e.to_string()),
        };
    }
    // S3: the window is a person's front end, so nothing a session started opens one.
    if hae_config::keys::under_session() {
        return failed("a Haecceity session started this command; the desktop app is for you");
    }
    let state = hae_config::state_dir();
    // `hae app` has the shell's environment already, and so has any start from a terminal.
    let ask_shell = folder.is_none() && !std::io::stdin().is_terminal();
    let folder = match folder {
        Some(folder) => match Path::new(&folder).canonicalize() {
            Ok(folder) if folder.is_dir() => Some(folder),
            _ => return failed("the project's folder cannot be opened"),
        },
        None => state
            .iter()
            .flat_map(|state| settings::folders(state))
            .find_map(|folder| folder.canonicalize().ok().filter(|f| f.is_dir())),
    };
    let engine = match hae_app::engine::find() {
        Ok(engine) => engine,
        Err(e) => return failed(&e),
    };
    // A copy that runs has another mode, so a start with one is a copy of its own.
    if mode.is_none()
        && let (Some(state), Some(folder)) = (&state, &folder)
        && one::give(state, folder)
    {
        return ExitCode::SUCCESS;
    }
    #[cfg(any(target_os = "macos", all(target_os = "linux", feature = "window")))]
    match hae_app::window::run(engine, folder, state, ask_shell, mode) {
        Ok(never) => match never {},
        Err(e) => failed(&format!("the window cannot open: {e}")),
    }
    #[cfg(not(any(target_os = "macos", all(target_os = "linux", feature = "window"))))]
    {
        let _ = (engine, folder, ask_shell, mode);
        failed("The desktop app is not on this system yet: use `hae serve --open`")
    }
}

fn failed(why: &str) -> ExitCode {
    eprintln!("hae-app: {why}");
    ExitCode::from(2)
}
