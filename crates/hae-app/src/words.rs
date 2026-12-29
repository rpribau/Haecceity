//! The words the system draws: the window's title and the closing question (DESKTOP-APP.md §3.1; the
//! other counts are the mock's, `docs/design/ui-mock-3/desktop.js`).

use crate::page::Running;

pub const STOP: &str = "Stop and close";
pub const STOP_RELOAD: &str = "Stop and reload";
pub const KEEP: &str = "Keep the window";

/// A project's name as the system shows it: nothing hidden in it, 60 characters at most.
pub fn name(raw: &str) -> String {
    let shown = hae_protocol::visible(raw);
    if shown.chars().count() <= 60 {
        return shown;
    }
    shown.chars().take(59).chain(['…']).collect()
}

/// The question before `act` ("Closing", "Reloading") stops what runs in `project`; `None`: nothing
/// runs, so nothing is asked. `running` is `None` when the page did not answer.
pub fn question(project: &str, act: &str, running: Option<Running>) -> Option<(String, String)> {
    let Some(Running {
        turns, terminals, ..
    }) = running
    else {
        return Some((
            format!("A turn may be running in {project}."),
            format!("{act} stops it."),
        ));
    };
    let turn = match turns {
        0 => None,
        1 => Some("A turn is running".to_owned()),
        n => Some(format!("{n} turns are running")),
    };
    let terminal = match (terminals, &turn) {
        (0, _) => None,
        (1, None) => Some("A terminal is open".to_owned()),
        (1, Some(_)) => Some("a terminal is open".to_owned()),
        (n, _) => Some(format!("{n} terminals are open")),
    };
    let what = match (turns, terminals) {
        (1, 1) => "both",
        (1, 0) | (0, 1) => "it",
        _ => "them",
    };
    let parts: Vec<String> = turn.into_iter().chain(terminal).collect();
    (!parts.is_empty()).then(|| {
        (
            format!("{} in {project}.", parts.join(" and ")),
            format!("{act} stops {what}."),
        )
    })
}
