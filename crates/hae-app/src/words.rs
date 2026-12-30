//! The words the system draws: the window's title, the picker's and the closing question (SIDEBAR.md §8.5; the
//! other counts are of the mock `docs/design/ui-mock-3/desktop.js`).

use std::collections::BTreeSet;
use std::path::Path;

use hae_config::places::HOME;

use crate::page::Running;

/// The title of every window.
pub const TITLE: &str = "Haecceity";
pub const STOP: &str = "Stop and close";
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

/// The title of the picker that asks where a gone folder is now: `project` is the name the window's own
/// list has for it (R22).
pub fn find_title(project: &str) -> String {
    format!("Where is {} now?", in_sentence(&name(project)))
}

/// What runs under every window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Runs {
    pub turns: u64,
    pub terminals: u64,
    /// Where a turn runs.
    pub places: BTreeSet<String>,
    /// A page did not answer: a turn may run that no other page knows of.
    pub unsure: bool,
}

/// [S115] Each page counts the same engines, so the places are joined and the largest count holds, never
/// the sum. `None`: a page that did not answer.
pub fn joined<'a>(pages: impl IntoIterator<Item = Option<&'a Running>>) -> Runs {
    let mut all = Runs::default();
    for page in pages {
        let Some(page) = page else {
            all.unsure = true;
            continue;
        };
        all.turns = all.turns.max(page.turns);
        all.terminals = all.terminals.max(page.terminals);
        all.places.extend(page.places.iter().cloned());
    }
    all
}

/// What runs without the turns the person was told of a moment ago, in the page's question before the update: not
/// asked twice. Terminals, and turns no word of that page named, are still asked about.
pub fn untold(mut all: Runs, told: &Running) -> Runs {
    all.places.retain(|place| !told.places.contains(place));
    if all.places.is_empty() {
        all.turns = all.turns.saturating_sub(told.turns);
    }
    all
}

/// The question before closing stops what runs; `None`: nothing runs, so nothing is asked. `project`: the name
/// the window's own list has for a place, never the page's text.
pub fn question(all: &Runs, project: impl Fn(&str) -> Option<String>) -> Option<(String, String)> {
    let loose = all.places.contains(HOME);
    let projects: Vec<&String> = all.places.iter().filter(|p| *p != HOME).collect();
    // All of them by name (DA0, proposal 9).
    let mut names: Vec<String> = (projects.iter())
        .map(|p| project(p).map_or("a project".to_owned(), |p| in_sentence(&name(&p))))
        .collect();
    let place = names.pop().map(|last| match names.is_empty() {
        true => last,
        false => format!("{} and {last}", names.join(", ")),
    });
    let place = match (place, loose) {
        (place, false) => place,
        (None, true) => Some("a chat with no folder".to_owned()),
        (Some(place), true) => Some(format!("{place} and in a chat with no folder")),
    };
    let place = place.map_or(String::new(), |place| format!(" in {place}"));
    if all.places.len() > 1 {
        return Some((
            format!("Something is running{place}."),
            "Closing stops all of it.".into(),
        ));
    }
    let turns = all.turns.max(all.places.len() as u64);
    let turn = match turns {
        0 => None,
        1 => Some(format!("A turn is running{place}")),
        n => Some(format!("{n} turns are running{place}")),
    };
    // The page does not say where the terminals are.
    let terminal = match (all.terminals, &turn) {
        (0, _) => None,
        (1, None) => Some("A terminal is open".to_owned()),
        (1, Some(_)) => Some("a terminal is open".to_owned()),
        (n, _) => Some(format!("{n} terminals are open")),
    };
    let what = match (turns, all.terminals) {
        (1, 1) => "both",
        (0, 0) | (1, 0) | (0, 1) => "it",
        _ => "them",
    };
    let parts: Vec<String> = turn.into_iter().chain(terminal).collect();
    let head = match parts.is_empty() {
        true if all.unsure => "A turn may be running".to_owned(),
        true => return None,
        false => parts.join(" and "),
    };
    Some((format!("{head}."), format!("Closing stops {what}.")))
}
