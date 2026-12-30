//! The words the system draws: the window's title and the closing question (DESKTOP-APP.md §3.1; the
//! other counts are the mock's, `docs/design/ui-mock-3/desktop.js`).

use std::path::Path;

use crate::page::Running;

pub const STOP: &str = "Stop and close";
pub const STOP_RELOAD: &str = "Stop and reload";
pub const STOP_AGAIN: &str = "Stop and open again";
pub const KEEP: &str = "Keep the window";
pub const KEEP_ALL: &str = "Keep the windows";

/// A folder's name as the system shows it.
pub fn folder(path: &Path) -> String {
    name(
        &path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy(),
    )
}

/// A project's name as the system shows it: nothing hidden in it, 60 characters at most.
pub fn name(raw: &str) -> String {
    let shown = hae_protocol::visible(raw);
    if shown.chars().count() <= 60 {
        return shown;
    }
    shown.chars().take(59).chain(['…']).collect()
}

/// A name with a space could read as part of the sentence that holds it (`x. Nothing runs here`), so
/// it is quoted; one without stands bare.
fn in_sentence(name: &str) -> String {
    if !name.contains(char::is_whitespace) {
        return name.to_owned();
    }
    format!("“{}”", name.replace(['“', '”'], "'"))
}

/// The question before `act` ("Closing", "Reloading") stops what runs in `project`; `None`: nothing
/// runs, so nothing is asked. `running` is `None` when the page did not answer.
pub fn question(project: &str, act: &str, running: Option<Running>) -> Option<(String, String)> {
    let project = in_sentence(project);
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

/// The one question before quitting stops what runs in several projects (proposal 9 of the mock's
/// notes): each is named with what runs in it. With one it is [`question`].
pub fn quitting(projects: &[(String, Option<Running>)]) -> Option<(String, String)> {
    let mut each: Vec<(String, String)> = projects
        .iter()
        .filter_map(|(project, running)| question(project, "Closing", *running))
        .collect();
    if each.len() < 2 {
        return each.pop();
    }
    let head = format!("Something is running in {} projects.", each.len());
    let lines: Vec<String> = each.into_iter().map(|(line, _)| line).collect();
    Some((
        head,
        format!("{}\nClosing stops all of it.", lines.join("\n")),
    ))
}

/// What runs without the turns the person was told of a moment ago, in the page's question before the update: not
/// asked twice. Its terminals and every other window are still asked about.
pub fn untold(running: Running) -> Running {
    Running {
        turns: 0,
        ..running
    }
}

/// What runs in two windows on one project; `None`: a page did not answer and nothing is known to run.
pub fn both(a: Option<Running>, b: Option<Running>) -> Option<Running> {
    let (x, y) = (a.unwrap_or_default(), b.unwrap_or_default());
    let all = Running {
        // T131-005: counts a page says, so they must not wrap to "nothing runs".
        turns: x.turns.saturating_add(y.turns),
        terminals: x.terminals.saturating_add(y.terminals),
        waiting: x.waiting || y.waiting,
    };
    (a.is_some() && b.is_some() || all.turns.saturating_add(all.terminals) > 0).then_some(all)
}
