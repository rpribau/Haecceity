//! SUBAGENTS SA4 (§6.2, `docs/design/SUBAGENTS.md`): who may run beside whom. Read-only children
//! share the gate up to a limit; any other child runs alone. One gate per top-level engine.

use std::sync::{Arc, Mutex};

use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::run::lock;

#[derive(Default)]
pub(crate) struct ChildGate {
    state: Mutex<GateState>,
    changed: Notify,
    /// T82-004: held by the one child on a provider that takes one at a time, however it got
    /// there: a fallback moves a child that already has a shared place.
    pub single: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
struct GateState {
    inside: u32,
    /// The one inside is an [`Kind::Alone`] child.
    alone: bool,
    /// They hold later shared children back, so a writer is not starved.
    alone_waiting: u32,
    lowered: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Kind {
    /// A read-only child, beside at most `limit - 1` others.
    Shared { limit: u32 },
    /// Any other child.
    Alone,
}

/// The gate's wait was cancelled.
#[derive(Debug)]
pub(crate) struct Cancelled;

impl ChildGate {
    /// Waits for a place; `Err` when `cancel` fires first. The place is given back on drop.
    pub async fn enter(
        &self,
        kind: Kind,
        cancel: &CancellationToken,
    ) -> Result<Place<'_>, Cancelled> {
        let _waiting = matches!(kind, Kind::Alone).then(|| Waiting::new(self));
        loop {
            // Made before the look, so a change between the two still wakes this wait.
            let changed = self.changed.notified();
            if cancel.is_cancelled() {
                return Err(Cancelled);
            }
            if self.take(kind) {
                return Ok(Place(self));
            }
            tokio::select! {
                _ = cancel.cancelled() => return Err(Cancelled),
                _ = changed => {}
            }
        }
    }

    fn take(&self, kind: Kind) -> bool {
        let mut state = lock(&self.state);
        let free = match kind {
            Kind::Shared { limit } => {
                let limit = if state.lowered { 1 } else { limit.max(1) };
                !state.alone && state.alone_waiting == 0 && state.inside < limit
            }
            Kind::Alone => state.inside == 0,
        };
        if free {
            state.inside += 1;
            state.alone = matches!(kind, Kind::Alone);
        }
        free
    }

    /// From now on at most one child at a time, for the rest of the session; the children inside
    /// finish. False when it was lowered already.
    pub fn lower(&self) -> bool {
        !std::mem::replace(&mut lock(&self.state).lowered, true)
    }
}

/// A child's place in the gate.
pub(crate) struct Place<'a>(&'a ChildGate);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        state.inside -= 1;
        state.alone = false;
        drop(state);
        self.0.changed.notify_waiters();
    }
}

/// An `Alone` child's wait, counted until it ends in any way.
struct Waiting<'a>(&'a ChildGate);

impl<'a> Waiting<'a> {
    fn new(gate: &'a ChildGate) -> Self {
        lock(&gate.state).alone_waiting += 1;
        Self(gate)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        lock(&self.0.state).alone_waiting -= 1;
        self.0.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use futures::FutureExt;

    use super::*;

    const THREE: Kind = Kind::Shared { limit: 3 };

    /// Polls the wait once: `Some` when it got its place.
    macro_rules! now {
        ($wait:expr) => {
            (&mut $wait).now_or_never().map(|r| r.unwrap())
        };
    }

    #[tokio::test]
    async fn three_shared_enter_and_the_fourth_waits() {
        let (gate, cancel) = (ChildGate::default(), CancellationToken::new());
        let mut places = Vec::new();
        for _ in 0..3 {
            places.push(gate.enter(THREE, &cancel).await.unwrap());
        }
        let mut fourth = Box::pin(gate.enter(THREE, &cancel));
        assert!(now!(fourth).is_none());
        places.pop();
        assert!(now!(fourth).is_some());
    }

    #[tokio::test]
    async fn alone_waits_for_everyone_and_blocks_newcomers() {
        let (gate, cancel) = (ChildGate::default(), CancellationToken::new());
        let first = gate.enter(THREE, &cancel).await.unwrap();
        let second = gate.enter(THREE, &cancel).await.unwrap();
        let mut writer = Box::pin(gate.enter(Kind::Alone, &cancel));
        assert!(now!(writer).is_none());
        let mut late = Box::pin(gate.enter(THREE, &cancel));
        assert!(now!(late).is_none(), "a waiting writer holds it back");
        drop(first);
        assert!(now!(writer).is_none(), "one is still inside");
        drop(second);
        assert!(now!(late).is_none());
        let writer = now!(writer).expect("nobody is inside");
        assert!(now!(late).is_none(), "the writer runs alone");
        let mut other = Box::pin(gate.enter(Kind::Alone, &cancel));
        assert!(now!(other).is_none(), "two writers never meet");
        drop(other);
        drop(writer);
        assert!(now!(late).is_some());
    }

    #[tokio::test]
    async fn a_cancelled_waiter_leaves_no_count_behind() {
        let (gate, cancel) = (ChildGate::default(), CancellationToken::new());
        let inside = gate.enter(THREE, &cancel).await.unwrap();
        let stop = CancellationToken::new();
        // One wait ends by its token, one by being dropped.
        let mut cancelled = Box::pin(gate.enter(Kind::Alone, &stop));
        let mut dropped = Box::pin(gate.enter(Kind::Alone, &cancel));
        assert!(now!(cancelled).is_none() && now!(dropped).is_none());
        let mut shared = Box::pin(gate.enter(THREE, &cancel));
        assert!(now!(shared).is_none());
        stop.cancel();
        assert!(cancelled.await.is_err());
        drop(dropped);
        let shared = now!(shared).expect("no writer waits any more");
        drop((inside, shared));
        let state = lock(&gate.state);
        assert_eq!((state.inside, state.alone_waiting), (0, 0));
    }

    #[tokio::test]
    async fn lowered_lets_one_in_at_a_time() {
        let (gate, cancel) = (ChildGate::default(), CancellationToken::new());
        let first = gate.enter(THREE, &cancel).await.unwrap();
        let second = gate.enter(THREE, &cancel).await.unwrap();
        assert!(gate.lower());
        assert!(!gate.lower(), "said once");
        let mut third = Box::pin(gate.enter(THREE, &cancel));
        assert!(now!(third).is_none());
        drop(first);
        assert!(now!(third).is_none(), "one is still inside");
        drop(second);
        let third = now!(third).expect("the only one");
        let mut fourth = Box::pin(gate.enter(THREE, &cancel));
        assert!(now!(fourth).is_none());
        drop(third);
        assert!(now!(fourth).is_some());
    }
}
