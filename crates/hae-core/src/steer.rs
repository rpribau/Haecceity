//! Steer (docs/design/ATTACH-STEER-IMAGES.md §9.2, `[A10]`, `[A11]`): the slot between the op
//! router, which takes a steer the moment it comes, and the turn loop, which goes on with it.
//!
//! Two tokens. The op token is what Esc cancels. Each step of a turn runs under a child of it, the
//! step token, and that is all a steer cancels: an Esc is never lost, whenever it comes.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use hae_protocol::AttachRef;
use tokio_util::sync::CancellationToken;

/// The answer where no person drives the engine, or a Haecceity session started it (§9.6).
pub(crate) const REFUSED: &str = "steer is a person's act: not taken here";
/// The result of a call of the cut step that had not started.
pub(crate) const NOT_RUN: &str = "Not run: the person redirected the turn.";
/// Opens the stored message: every reader of a session, an older one too, takes a user message that
/// starts so for no turn. It does not say the command stopped (`[A28]`).
pub(crate) const REMINDER: &str = "<system-reminder>The person interrupted this turn to give the instruction below. Work you had finished is kept. A call that was still running was cut: it may have finished, stopped half-way, or still be running. Check before relying on it. Follow the instruction now.</system-reminder>";

/// An `Op::Steer` the engine has not applied yet.
#[derive(Debug)]
pub(crate) struct Steer {
    pub text: String,
    pub attachments: Vec<AttachRef>,
}

#[derive(Default)]
struct Slot {
    /// The op token and the step token, while an op that is a turn runs.
    turn: Option<(CancellationToken, CancellationToken)>,
    waiting: VecDeque<Steer>,
}

/// Shared by the router, the engine and its subagents (which only ask [`Self::cut`]).
#[derive(Default)]
pub(crate) struct Steers(Mutex<Slot>);

impl Steers {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The router's part: the step is cut and the steer waits for the loop. `Err`: no turn runs and
    /// nothing was cancelled; the steer is then a plain message.
    pub fn put(&self, steer: Steer) -> Result<(), Steer> {
        let mut slot = self.slot();
        let Some((_, step)) = &slot.turn else {
            return Err(steer);
        };
        step.cancel();
        slot.waiting.push_back(steer);
        Ok(())
    }

    /// A turn starts under the op token `op`.
    pub fn begin(&self, op: &CancellationToken) {
        self.slot().turn = Some((op.clone(), op.child_token()));
    }

    /// The step token of the turn under `op`; `op` itself where [`Self::begin`] was not called.
    pub fn step(&self, op: &CancellationToken) -> CancellationToken {
        (self.slot().turn.as_ref()).map_or_else(|| op.clone(), |(_, step)| step.clone())
    }

    /// The oldest waiting steer, for the turn that goes on; what follows runs under a new step token.
    pub fn take(&self) -> Option<Steer> {
        let mut slot = self.slot();
        let steer = slot.waiting.pop_front()?;
        if let Some((op, step)) = &mut slot.turn {
            *step = op.child_token();
        }
        Some(steer)
    }

    /// A steer waits that no step has taken.
    pub fn pending(&self) -> bool {
        !self.slot().waiting.is_empty()
    }

    /// The turn op returned: a steer it did not take is the next turn. `None` ends the turn here, in
    /// one step with the look at the slot, so [`Self::put`] never leaves one nobody will take.
    pub fn after_turn(&self) -> Option<Steer> {
        let mut slot = self.slot();
        let steer = slot.waiting.pop_front();
        if steer.is_none() {
            slot.turn = None;
        }
        steer
    }

    /// The step was cut by a steer and not by Esc.
    pub fn cut(&self) -> bool {
        (self.slot().turn.as_ref())
            .is_some_and(|(op, step)| step.is_cancelled() && !op.is_cancelled())
    }
}

/// The trace's one note of a steer (§9.3): counts and tool names, never the text.
pub(crate) fn note(step: u32, cut: &[String], not_run: u32, text: &str) -> String {
    let at = match step {
        0 => "before its first step".to_owned(),
        n => format!("at step {n}"),
    };
    let mut calls = format!(
        "{} call{} cancelled",
        cut.len(),
        if cut.len() == 1 { "" } else { "s" }
    );
    if !cut.is_empty() {
        // A name is the model's text.
        let names: Vec<String> = (cut.iter().take(8))
            .map(|n| hae_protocol::visible(n).chars().take(64).collect())
            .collect();
        calls.push_str(&format!(" ({})", names.join(", ")));
    }
    if not_run > 0 {
        calls.push_str(&format!(", {not_run} not run"));
    }
    format!(
        "steer: the person redirected the turn {at}; {calls}; {} characters",
        text.chars().count()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steer(text: &str) -> Steer {
        Steer {
            text: text.into(),
            attachments: Vec::new(),
        }
    }

    /// `[A10]`: a steer cancels the step only; Esc, at any moment after, ends every step.
    #[test]
    fn an_esc_is_never_lost_to_a_steer() {
        let (steers, op) = (Steers::default(), CancellationToken::new());
        assert!(steers.put(steer("idle")).is_err());
        assert!(!steers.cut());
        steers.begin(&op);
        let first = steers.step(&op);
        steers.put(steer("one")).unwrap();
        assert!(first.is_cancelled() && !op.is_cancelled() && steers.cut());
        assert_eq!(steers.take().unwrap().text, "one");
        let second = steers.step(&op);
        assert!(!second.is_cancelled() && !steers.cut());
        op.cancel();
        assert!(second.is_cancelled() && !steers.cut());
    }

    /// `[A11]`: a late steer is given back, and only then is the turn over.
    #[test]
    fn a_steer_not_taken_is_given_back_after_the_turn() {
        let (steers, op) = (Steers::default(), CancellationToken::new());
        steers.begin(&op);
        steers.put(steer("a")).unwrap();
        steers.put(steer("b")).unwrap();
        assert_eq!(steers.after_turn().unwrap().text, "a");
        assert_eq!(steers.after_turn().unwrap().text, "b");
        assert!(steers.after_turn().is_none());
        assert!(steers.put(steer("c")).is_err(), "no turn runs");
    }

    #[test]
    fn the_note_counts_and_never_quotes() {
        assert_eq!(
            note(4, &["bash".into()], 0, "secret text"),
            "steer: the person redirected the turn at step 4; 1 call cancelled (bash); 11 characters"
        );
        let hostile = note(0, &["a\nb".into(), "read".into()], 2, "é");
        assert!(!hostile.contains('\n'), "{hostile}");
        assert!(hostile.contains("before its first step; 2 calls cancelled ("));
        assert!(
            hostile.ends_with(", read), 2 not run; 1 characters"),
            "{hostile}"
        );
    }
}
