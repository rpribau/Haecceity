//! `hae-app <folder>`: the window on one project. `hae app` starts it.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(folder), None) = (args.next(), args.next()) else {
        return failed("start the desktop app with `hae app`, in the project's folder");
    };
    if folder == "--version" {
        println!("hae-app {}", hae_app::VERSION);
        return ExitCode::SUCCESS;
    }
    // S3: the window is a person's front end, so nothing a session started opens one.
    if hae_config::keys::under_session() {
        return failed("a Haecceity session started this command; the desktop app is for you");
    }
    let folder = match Path::new(&folder).canonicalize() {
        Ok(folder) if folder.is_dir() => folder,
        _ => return failed("the project's folder cannot be opened"),
    };
    let engine = match hae_app::engine::find() {
        Ok(engine) => engine,
        Err(e) => return failed(&e),
    };
    #[cfg(target_os = "macos")]
    match hae_app::window::run(engine, folder) {
        Ok(never) => match never {},
        Err(e) => failed(&format!("the window cannot open: {e}")),
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (engine, folder);
        failed("The desktop app is not on this system yet: use `hae serve --open`")
    }
}

fn failed(why: &str) -> ExitCode {
    eprintln!("hae-app: {why}");
    ExitCode::from(2)
}
