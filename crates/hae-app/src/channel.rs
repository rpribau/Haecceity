//! The lines of every engine on their way to one page (DESKTOP-APP.md §3.2, SIDEBAR.md §2.3), each with its
//! place's id, and the window's own words. The page asks (`/rx`) and gets every line there is; then it asks again. Two answers are at least one [`FRAME`] apart, so the lines
//! of a frame travel together `[D4]`: the first line after a quiet time does not wait.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// 20 answers a second at most (owner, 2026-12-29): at 60, a streamed answer was over the CPU budget.
pub const FRAME: Duration = Duration::from_millis(50);
/// Text the page has not asked for yet; above it the engines wait.
const BACKLOG: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct State {
    text: String,
    asked: bool,
    closed: bool,
}

/// One page's lines.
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

    /// A line of the engine of `place`, without its `\n`, while the page's connection is `open`. Waits
    /// while the page is far behind.
    // shortcut: a page that hangs holds the engines it shares with the other windows; give each page a limit when it is met.
    pub fn push(&self, place: &str, line: &str, open: &AtomicBool) {
        let mut state = self.lock();
        while state.text.len() > BACKLOG && !state.closed && open.load(Ordering::Acquire) {
            state = self.wait(state);
        }
        // Looked at under the lock: after the word that ends a connection, no line of it comes.
        if !open.load(Ordering::Acquire) {
            return;
        }
        self.add(state, place, line);
    }

    /// One of the window's own words (§7.3). Never waits.
    pub fn say(&self, word: &serde_json::Value) {
        self.add(self.lock(), "!", &word.to_string());
    }

    fn add(&self, mut state: MutexGuard<'_, State>, from: &str, line: &str) {
        if state.closed {
            return;
        }
        for part in [from, "\t", line, "\n"] {
            state.text.push_str(part);
        }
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

    /// Hands `answer` the lines there are, once for each [`Channel::ask`], until [`Channel::close`].
    pub fn serve(&self, mut answer: impl FnMut(String)) {
        let mut last: Option<Instant> = None;
        loop {
            let mut state = self.lock();
            while !(state.closed || state.asked && !state.text.is_empty()) {
                state = self.wait(state);
            }
            let rest = last.map_or(Duration::ZERO, |at| FRAME.saturating_sub(at.elapsed()));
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
            let lines = std::mem::take(&mut state.text);
            self.changed.notify_all();
            drop(state);
            last = Some(Instant::now());
            answer(lines);
        }
    }
}
