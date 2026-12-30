//! Prompts that wait for a running turn (docs/design/V0.3.2-PART-B.md §4.1): between the op router,
//! which numbers each `Op::UserInput` and takes a change the moment it comes, and the engine's loop,
//! which asks here what to do with a numbered prompt. One lock: a prompt is changed or started,
//! never both.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use hae_protocol::{AgentEvent, Op, QueueChange};

use crate::commands::rewind;

/// The answer where no person drives the engine, or a Haecceity session started it.
pub(crate) const REFUSED: &str = "changing a waiting prompt is a person's act: not taken here";
/// Removing is the other act, so nothing typed is lost by a slip.
pub(crate) const EMPTY: &str = "a waiting prompt cannot be changed to nothing: remove it instead";

#[derive(Debug, Default)]
enum Entry {
    #[default]
    Waiting,
    Edited(String),
    Withdrawn,
}

#[derive(Default)]
struct Waiting {
    /// Prompts numbered so far, for the life of the engine.
    last: u64,
    prompts: BTreeMap<u64, Entry>,
    /// Ops without a number that start a turn, not started yet.
    others: usize,
    /// The loop runs an op that starts a turn.
    running: bool,
}

/// Shared by the router and the loop.
#[derive(Default)]
pub(crate) struct Queue(Mutex<Waiting>);

impl Queue {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The router's part: the number of an `Op::UserInput` that arrived, 1 for the first.
    pub fn add(&self) -> u64 {
        let mut waiting = self.waiting();
        waiting.last += 1;
        let nth = waiting.last;
        waiting.prompts.insert(nth, Entry::Waiting);
        nth
    }

    /// `Op::ChangeQueued`: the new text, or `None` to withdraw. `tell` gets the answer under the
    /// lock, so it is said before the prompt's turn says anything.
    pub fn change(&self, nth: u64, text: Option<String>, tell: impl FnOnce(AgentEvent)) {
        let mut waiting = self.waiting();
        let (change, text) = match (waiting.prompts.get_mut(&nth), text) {
            (None, _) => (QueueChange::Started, None),
            // Two tabs: withdrawn stays withdrawn.
            (Some(Entry::Withdrawn), _) => (QueueChange::Withdrawn, None),
            (Some(entry), None) => {
                *entry = Entry::Withdrawn;
                (QueueChange::Withdrawn, None)
            }
            (Some(entry), Some(text)) => {
                *entry = Entry::Edited(text.clone());
                (QueueChange::Edited, Some(text))
            }
        };
        tell(AgentEvent::QueueChanged { nth, change, text });
    }

    /// An op without a number goes to the loop.
    pub fn sent(&self, op: &Op) {
        self.waiting().others += usize::from(starts_turn(op));
    }

    /// The loop takes `op`: false when it was withdrawn.
    pub fn begin(&self, nth: Option<u64>, op: &mut Op) -> bool {
        let starts = starts_turn(op);
        // Running first: between the two a going-back finds one or the other.
        self.waiting().running = starts;
        let go_on = nth.is_none_or(|nth| self.start(nth, op));
        let mut waiting = self.waiting();
        if nth.is_none() && starts {
            waiting.others = waiting.others.saturating_sub(1);
        }
        waiting.running &= go_on;
        go_on
    }

    /// The op the loop took is done.
    pub fn done(&self) {
        self.waiting().running = false;
    }

    /// Why nobody goes back in the chat now (docs/design/REWIND.md §5.5).
    pub fn busy(&self) -> Option<&'static str> {
        let waiting = self.waiting();
        let prompt = |e: &Entry| !matches!(e, Entry::Withdrawn);
        if waiting.running {
            Some(rewind::TURN_RUNS)
        } else if waiting.others > 0 || waiting.prompts.values().any(prompt) {
            Some(rewind::WAITS)
        } else {
            None
        }
    }

    /// The loop takes prompt `nth`: false when it was withdrawn; an edited one gets its new text.
    pub fn start(&self, nth: u64, op: &mut Op) -> bool {
        match self.waiting().prompts.remove(&nth) {
            Some(Entry::Withdrawn) => false,
            Some(Entry::Edited(new)) => {
                if let Op::UserInput { text, .. } = op {
                    *text = new;
                }
                true
            }
            Some(Entry::Waiting) | None => true,
        }
    }
}

fn starts_turn(op: &Op) -> bool {
    match op {
        Op::UserInput { .. } | Op::RunCommand { .. } => true,
        Op::Command { name, args } => crate::commands::starts_turn(name, args),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(queue: &Queue, nth: u64, text: Option<&str>) -> (QueueChange, Option<String>) {
        let mut said = None;
        queue.change(nth, text.map(str::to_owned), |e| said = Some(e));
        match said {
            Some(AgentEvent::QueueChanged {
                nth: of,
                change,
                text,
            }) if of == nth => (change, text),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_prompt_is_changed_or_started_never_both() {
        let queue = Queue::default();
        assert_eq!((queue.add(), queue.add()), (1, 2));
        assert_eq!(
            change(&queue, 1, Some("a")),
            (QueueChange::Edited, Some("a".into()))
        );
        assert_eq!(
            change(&queue, 1, Some("b")),
            (QueueChange::Edited, Some("b".into()))
        );
        let mut op = Op::UserInput {
            text: "old".into(),
            attachments: Vec::new(),
        };
        assert!(queue.start(1, &mut op));
        assert!(matches!(&op, Op::UserInput { text, .. } if text == "b"));
        for late in [Some("c"), None] {
            assert_eq!(change(&queue, 1, late), (QueueChange::Started, None));
        }
        assert_eq!(change(&queue, 2, None), (QueueChange::Withdrawn, None));
        // The other tab's edit does not bring it back.
        assert_eq!(change(&queue, 2, Some("d")), (QueueChange::Withdrawn, None));
        assert!(!queue.start(2, &mut op));
        // A number nobody gave.
        assert_eq!(change(&queue, 9, None), (QueueChange::Started, None));
        assert_eq!(queue.add(), 3);
    }

    #[test]
    fn what_waits_or_runs_keeps_the_chat_from_going_back() {
        let queue = Queue::default();
        let mut typed = Op::UserInput {
            text: "a".into(),
            attachments: Vec::new(),
        };
        let command = |name: &str, args: &str| Op::Command {
            name: name.into(),
            args: args.into(),
        };
        assert_eq!(queue.busy(), None);
        let nth = queue.add();
        assert_eq!(queue.busy(), Some(rewind::WAITS));
        change(&queue, nth, None);
        assert_eq!(queue.busy(), None);
        assert!(!queue.begin(Some(nth), &mut typed));
        assert_eq!(queue.busy(), None);
        for mut op in [typed, command("plan", "a page"), command("learn", "")] {
            queue.sent(&op);
            assert_eq!(queue.busy(), Some(rewind::WAITS), "{op:?}");
            assert!(queue.begin(None, &mut op));
            assert_eq!(queue.busy(), Some(rewind::TURN_RUNS), "{op:?}");
            queue.done();
            assert_eq!(queue.busy(), None);
        }
        for mut op in [command("undo", ""), command("plan", ""), Op::Compact] {
            queue.sent(&op);
            assert!(queue.begin(None, &mut op));
            assert_eq!(queue.busy(), None, "{op:?}");
        }
    }
}
