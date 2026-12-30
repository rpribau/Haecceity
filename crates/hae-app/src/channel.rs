//! The engine's lines on their way to the page (DESKTOP-APP.md §3.2). The page asks (`/rx`) and gets
//! every line there is; then it asks again. Two answers are at least one [`FRAME`] apart, so the lines
//! of a frame travel together `[D4]`: the first line after a quiet time does not wait.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::json;

/// 20 answers a second at most (owner, 2026-12-29): at 60, a streamed answer was over the CPU budget.
pub const FRAME: Duration = Duration::from_millis(50);
/// Text the page has not asked for yet; above it the engine waits.
const BACKLOG: usize = 8 * 1024 * 1024;

/// Why there are no more lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The engine ended; the last lines it said on its stderr.
    Stopped { detail: String },
    /// The engine is not of this window's version (`None`: too old to say which it is).
    Version { engine: Option<String> },
}

impl End {
    /// What the page is told (`/rx` answers it with status 410).
    pub fn json(&self) -> String {
        match self {
            Self::Stopped { detail } => json!({"end": "stopped", "detail": detail}),
            Self::Version { engine } => {
                json!({"end": "version", "engine": engine, "app": crate::VERSION})
            }
        }
        .to_string()
    }
}

/// The answer to one `/rx`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Wire lines, each with its `\n`.
    Lines(String),
    End(End),
}

#[derive(Default)]
struct State {
    text: String,
    asked: bool,
    end: Option<End>,
    closed: bool,
}

/// One engine's lines for one page.
#[derive(Default)]
pub struct Channel {
    state: Mutex<State>,
    changed: Condvar,
}

impl Channel {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A line of the engine, without its `\n`. Waits while the page is far behind.
    pub fn push(&self, line: &str) {
        let mut state = self.lock();
        while state.text.len() > BACKLOG && !state.closed {
            state = self.wait(state);
        }
        if state.closed {
            return;
        }
        state.text.push_str(line);
        state.text.push('\n');
        self.changed.notify_all();
    }

    /// No line comes any more. The first reason stays.
    pub fn end(&self, end: End) {
        self.lock().end.get_or_insert(end);
        self.changed.notify_all();
    }

    /// The page asks for what there is.
    pub fn ask(&self) {
        self.lock().asked = true;
        self.changed.notify_all();
    }

    /// The page is gone: nobody asks, and what the engine still says is dropped.
    pub fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.text = String::new();
        self.changed.notify_all();
    }

    /// Hands `answer` one [`Answer`] for each [`Channel::ask`], until [`Channel::close`].
    pub fn serve(&self, mut answer: impl FnMut(Answer)) {
        let mut last: Option<Instant> = None;
        loop {
            let mut state = self.lock();
            while !state.closed && !(state.asked && (!state.text.is_empty() || state.end.is_some()))
            {
                state = self.wait(state);
            }
            // The end does not rest: after the last lines, "the engine stopped" comes at once.
            let ended = state.end.is_some() && state.text.is_empty();
            let rest = last
                .filter(|_| !ended)
                .map_or(Duration::ZERO, |at| FRAME.saturating_sub(at.elapsed()));
            if !rest.is_zero() && !state.closed {
                // Asleep, not waiting on each line: one wake-up a frame.
                drop(state);
                std::thread::sleep(rest);
                state = self.lock();
            }
            if state.closed {
                return;
            }
            state.asked = false;
            let next = match &state.end {
                Some(end) if state.text.is_empty() => Answer::End(end.clone()),
                _ => Answer::Lines(std::mem::take(&mut state.text)),
            };
            self.changed.notify_all();
            drop(state);
            last = Some(Instant::now());
            answer(next);
        }
    }
}
