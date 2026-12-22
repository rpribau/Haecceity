//! The masked key field (FR5, `docs/design/V0.3.1.md` §5.7, §5.9 "Paste in the terminal"):
//! [`SecretField`] holds what is typed or pasted and shows only how many characters it has;
//! [`prompt`] is the one-line masked prompt of `hae key set`. FR3's set-up uses the field.
//!
//! Input rules: printable characters and pastes append (a paste's line breaks and spaces are
//! dropped, never taken as Enter); Backspace deletes; Enter submits, unless it arrives less than
//! [`BURST`] after the previous key (a pasted line break without bracketed paste); Esc and Ctrl+C
//! cancel. No branch formats an event or the buffer.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use hae_config::keys::Secret;

/// An Enter closer than this to the previous key is part of a paste, not a person's answer.
/// Longer than the trust screen's 10 ms (`[P7]`: a paste over a slow SSH link arrives in pieces).
pub const BURST: Duration = Duration::from_millis(100);

/// What a key did to the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Editing,
    Submit,
    Cancel,
}

/// The buffer of a masked field. `Debug` shows the count only.
#[derive(Default)]
pub struct SecretField {
    buffer: String,
    last: Option<Instant>,
}

impl std::fmt::Debug for SecretField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretField({})", self.label())
    }
}

impl SecretField {
    pub fn new() -> Self {
        Self::default()
    }

    /// One key at `now`.
    pub fn key(&mut self, key: KeyEvent, now: Instant) -> Outcome {
        let previous = self.last.replace(now);
        if key.kind == KeyEventKind::Release {
            return Outcome::Editing;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => Outcome::Cancel,
            KeyCode::Char('c' | 'd') if ctrl => Outcome::Cancel,
            KeyCode::Char('u') if ctrl => {
                self.buffer.clear();
                Outcome::Editing
            }
            KeyCode::Enter => {
                if previous.is_some_and(|p| now.saturating_duration_since(p) < BURST) {
                    Outcome::Editing
                } else {
                    Outcome::Submit
                }
            }
            KeyCode::Backspace => {
                self.buffer.pop();
                Outcome::Editing
            }
            KeyCode::Char(c) if !ctrl && c.is_ascii_graphic() => {
                self.buffer.push(c);
                Outcome::Editing
            }
            _ => Outcome::Editing,
        }
    }

    /// A paste (bracketed or not) at `now`: its printable characters, nothing else.
    pub fn paste(&mut self, text: &str, now: Instant) {
        self.last = Some(now);
        self.buffer
            .extend(text.chars().filter(|c| c.is_ascii_graphic()));
    }

    /// How many characters the field holds, never which.
    pub fn label(&self) -> String {
        match self.buffer.len() {
            1 => "1 character".to_owned(),
            n => format!("{n} characters"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// The key, leaving the field empty.
    pub fn take(&mut self) -> Secret {
        Secret::new(std::mem::take(&mut self.buffer))
    }
}

/// Turns bracketed paste and raw mode off when dropped: also on an error and on a panic.
struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = execute!(io::stderr(), event::DisableBracketedPaste);
        let _ = disable_raw_mode();
    }
}

/// A one-line masked prompt on the terminal: `label`, then the count of characters as they are
/// typed or pasted; nothing of the key is echoed. `None` on Esc or Ctrl+C, or an empty Enter.
pub fn prompt(label: &str) -> io::Result<Option<Secret>> {
    let mut err = io::stderr();
    enable_raw_mode()?;
    let _guard = Guard;
    execute!(err, event::EnableBracketedPaste)?;
    let mut field = SecretField::new();
    let draw = |err: &mut io::Stderr, field: &SecretField| -> io::Result<()> {
        write!(err, "\r\x1b[2K{label} ({})", field.label())?;
        err.flush()
    };
    draw(&mut err, &field)?;
    let answer = loop {
        let outcome = match event::read()? {
            Event::Key(key) => field.key(key, Instant::now()),
            Event::Paste(text) => {
                field.paste(&text, Instant::now());
                Outcome::Editing
            }
            _ => Outcome::Editing,
        };
        match outcome {
            Outcome::Editing => draw(&mut err, &field)?,
            Outcome::Cancel => break None,
            Outcome::Submit if field.is_empty() => break None,
            Outcome::Submit => break Some(field.take()),
        }
    };
    write!(err, "\r\n")?;
    err.flush()?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn the_field_shows_a_count_and_never_the_key() {
        let t = Instant::now();
        let mut f = SecretField::new();
        f.paste("planted-key-0042\n", t);
        assert_eq!(f.label(), "16 characters");
        assert!(!format!("{f:?}").contains("planted"));
        // Enter right after the paste is its line break, not an answer.
        assert_eq!(f.key(key(KeyCode::Enter), t), Outcome::Editing);
        f.key(key(KeyCode::Backspace), t + BURST);
        assert_eq!(f.label(), "15 characters");
        assert_eq!(f.key(key(KeyCode::Enter), t + BURST * 3), Outcome::Submit);
        let secret = f.take();
        assert_eq!(secret.expose(), "planted-key-004");
        assert!(f.is_empty());
        assert!(!format!("{secret:?}").contains("planted"));
    }

    #[test]
    fn esc_and_ctrl_c_cancel_and_spaces_are_not_kept() {
        let t = Instant::now();
        let mut f = SecretField::new();
        f.key(key(KeyCode::Char(' ')), t);
        f.key(key(KeyCode::Char('a')), t);
        assert_eq!(f.label(), "1 character");
        assert_eq!(f.key(key(KeyCode::Esc), t), Outcome::Cancel);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(f.key(ctrl_c, t), Outcome::Cancel);
        let ctrl_u = KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL);
        f.key(ctrl_u, t);
        assert!(f.is_empty());
    }
}
