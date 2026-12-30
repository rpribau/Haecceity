//! ST3a (docs/design/SETTINGS-UI.md §6.5, §7.4, Q6; audit `[A13]`): what a start says about the
//! settings. A weakening (§6.2) logged since a surface last showed it is said once at that
//! surface's next start: `hae serve`'s banner, the TUI's first frame, a page's `InitializeResult`.
//! A settings file that stops loading after the start is described here in fixed words.
//!
//! The log is a file a command can edit where the isolation is not on: every text from it goes
//! through `visible()` and is clipped; nothing here holds a value the log did not already scrub.

use std::path::Path;

use hae_config::ConfigError;
use hae_config::settings_log::{self, Entry, Surface, Viewer};
use hae_protocol::visible;
use hae_protocol::wire::SettingsLogEntry;

/// The longest value shown in a notice line.
const MAX_VALUE: usize = 60;

/// The weakenings `viewer` has not shown yet, oldest first. A log that cannot be read is none
/// (its error is the settings page's to show, `settings/get`).
pub fn unseen(state_dir: &Path, viewer: Viewer) -> Vec<Entry> {
    settings_log::read(state_dir)
        .map(|all| all.into_iter().filter(|e| e.unseen_by(viewer)).collect())
        .unwrap_or_default()
}

/// The lines a terminal surface prints at its start, and the entries marked as shown by it: said
/// once (§6.5). The page's copy is not marked here; its "Keep it" sends `settings/seen`.
pub fn say_once(state_dir: &Path, viewer: Viewer) -> Vec<String> {
    let entries = unseen(state_dir, viewer);
    if entries.is_empty() {
        return Vec::new();
    }
    let ids: Vec<u64> = entries.iter().map(|e| e.id).collect();
    if let Err(e) = settings_log::mark_seen(state_dir, &ids, viewer) {
        tracing::warn!(error = %e, "the settings log was not marked; the notice is said again");
    }
    entries.iter().map(line).collect()
}

/// The page's copy, for `InitializeResult.weakenings`: not marked as seen.
/// `can_undo` is the entry's own (no hidden value); `settings/undo` checks the file again.
pub fn for_page(state_dir: &Path) -> Vec<SettingsLogEntry> {
    unseen(state_dir, Viewer::Web)
        .iter()
        .map(|e| hae_config::settings::log_entry(e, e.undo().is_some()))
        .collect()
}

/// "Since you last looked: isolation.children changed from on to off on Tue 22 Dec at 14:02,
/// from the web page."
pub fn line(entry: &Entry) -> String {
    let what: Vec<String> = (entry.changes.iter())
        .map(|c| {
            format!(
                "{} changed from {} to {}",
                visible(&c.key),
                value(&c.old),
                value(&c.new)
            )
        })
        .collect();
    let when = i64::try_from(entry.at_ms)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format(" on %a %-d %b at %H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let from = match entry.surface {
        Surface::Web => "the web page",
        Surface::Tui => "the terminal",
        Surface::Cli => "a command",
    };
    format!(
        "Since you last looked: {}{when}, from {from}.",
        what.join("; ")
    )
}

fn value(v: &serde_json::Value) -> String {
    let text = match v {
        serde_json::Value::Null => "none".to_owned(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let shown = visible(&text);
    match shown.char_indices().nth(MAX_VALUE) {
        Some((at, _)) => format!("{}…", &shown[..at]),
        None => shown,
    }
}

/// Where and why the settings stopped loading, in fixed words: a path, a line and a parser's
/// fixed reason, or the key whose value is wrong. Never a value from the file (a serde message
/// can quote one, and the value can be a secret).
pub fn problem(err: &ConfigError) -> String {
    match err {
        ConfigError::Io { path, source } => {
            format!("{}: it cannot be read ({})", shown(path), source.kind())
        }
        ConfigError::Parse { path, message } => {
            format!("{}: {}", shown(path), visible(message))
        }
        ConfigError::Invalid { at, .. } => {
            format!("{}: the value is not one this setting takes", visible(at))
        }
        ConfigError::Substitution { placeholder, .. } => {
            format!("{} cannot be filled in", visible(placeholder))
        }
    }
}

fn shown(path: &Path) -> String {
    visible(&path.display().to_string())
}

/// The sentence a new chat shows when the settings stopped loading after the start (§7.4).
pub fn reload_warning(problem: &str) -> String {
    format!(
        "Your settings file cannot be read ({problem}). New chats use the settings Haecceity \
         started with until it is fixed."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_config::settings_log::{Class, NewEntry, Written};
    use serde_json::json;

    fn log(dir: &Path, path: &[&str], old: serde_json::Value, new: serde_json::Value, weak: bool) {
        settings_log::append(
            dir,
            NewEntry {
                surface: Surface::Web,
                class: Class::Confirmed,
                weakening: weak,
                changes: vec![Written {
                    path: path.iter().map(|s| (*s).to_owned()).collect(),
                    old: Some(old),
                    new: Some(new),
                }],
                undoes: None,
            },
            &[],
        )
        .unwrap();
    }

    #[test]
    fn a_weakening_is_said_once_at_the_next_start() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        log(dir, &["model"], json!("a"), json!("b"), false);
        log(
            dir,
            &["isolation", "children"],
            json!("on"),
            json!("off"),
            true,
        );
        let first = say_once(dir, Viewer::Serve);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            first[0].starts_with(
                "Since you last looked: isolation.children changed from on to off on "
            ),
            "{first:?}"
        );
        assert!(first[0].ends_with(", from the web page."), "{first:?}");
        // Said once to the serve terminal; the TUI and the page have not shown it yet.
        assert!(say_once(dir, Viewer::Serve).is_empty());
        assert_eq!(for_page(dir).len(), 1);
        assert_eq!(
            for_page(dir).len(),
            1,
            "the page's copy waits for settings/seen"
        );
        assert_eq!(say_once(dir, Viewer::Tui).len(), 1);
        assert!(say_once(dir, Viewer::Tui).is_empty());
        settings_log::mark_seen(dir, &[2], Viewer::Web).unwrap();
        assert!(for_page(dir).is_empty());
    }

    #[test]
    fn a_planted_line_is_shown_as_text_and_clipped() {
        let tmp = tempfile::tempdir().unwrap();
        log(
            tmp.path(),
            &["hooks", "x\u{1b}[2J", "command"],
            serde_json::Value::Null,
            json!(format!("rm \u{1b}]0;t\u{7} {}", "a".repeat(200))),
            true,
        );
        let lines = say_once(tmp.path(), Viewer::Tui);
        assert!(!lines[0].contains('\u{1b}'), "{lines:?}");
        assert!(lines[0].contains("from none to rm "), "{lines:?}");
        assert!(lines[0].contains('…') && lines[0].len() < 260, "{lines:?}");
    }

    #[test]
    fn a_problem_never_quotes_a_value() {
        let invalid = ConfigError::Invalid {
            at: "provider.timeout_ms".into(),
            message: "invalid type: string \"sk-secret\", expected u64".into(),
        };
        let text = problem(&invalid);
        assert_eq!(
            text,
            "provider.timeout_ms: the value is not one this setting takes"
        );
        let sub = ConfigError::Substitution {
            placeholder: "{env:KEY}".into(),
            message: "sk-secret".into(),
        };
        assert!(!problem(&sub).contains("sk-secret"));
    }
}
