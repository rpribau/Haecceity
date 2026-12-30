//! Links (S4, `[D16]`): the window never leaves the page; a link of an answer opens in the person's
//! browser, its scheme checked here again.

use std::process::{Command, Stdio};

use hae_config::child::{Class, std_command_as};

/// `link` as the opener gets it, when it may be opened: `http`, `https` and `mailto` only.
pub fn may_open(link: &str) -> Option<String> {
    let url = url::Url::parse(link).ok()?;
    matches!(url.scheme(), "http" | "https" | "mailto").then(|| url.into())
}

/// Opens `link` with the system's opener by its fixed path, as `hae serve --open` does; false: not
/// a link that may be opened, or no opener.
pub fn open(link: &str) -> bool {
    let (Some(link), Some(mut opener)) = (may_open(link), opener()) else {
        return false;
    };
    let child = opener
        .arg(link)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    child
        .map(|mut child| std::thread::spawn(move || child.wait()))
        .is_ok()
}

fn opener() -> Option<Command> {
    // Debug builds only: no test opens the person's browser.
    #[cfg(debug_assertions)]
    if let Some(test) = std::env::var_os("HAE_TEST_OPENER") {
        return Some(std_command_as(test, Class::Outside));
    }
    if cfg!(target_os = "macos") {
        Some(std_command_as("/usr/bin/open", Class::Outside))
    } else {
        hae_config::child::system_xdg_open().map(|opener| std_command_as(opener, Class::Outside))
    }
}
