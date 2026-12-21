//! A slot's replay buffer (WIRE-V1 §6): the newest entries up to a byte and a count budget,
//! oldest dropped first. `seq` is the slot's; entries are kept in `seq` order.

use std::collections::VecDeque;

use crate::slots::Notice;

/// 32 MiB of serialized JSON.
pub const RING_BYTES: usize = 32 * 1024 * 1024;
/// At most this many entries whatever their size.
pub const RING_EVENTS: usize = 100_000;

pub(crate) struct Ring {
    entries: VecDeque<(Notice, usize)>,
    bytes: usize,
    max_bytes: usize,
    max_entries: usize,
}

/// What the ring can give for `after_seq` (WIRE §4.3).
#[derive(Debug, PartialEq)]
pub(crate) enum Replay {
    /// Entries `after_seq + 1 ..= last` (empty when `after_seq` is the last `seq`).
    Entries(Vec<Notice>),
    /// Older than the ring, or newer than the slot (another server run): send a snapshot.
    Snapshot,
}

impl Ring {
    pub(crate) fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            max_bytes,
            max_entries,
        }
    }

    pub(crate) fn push(&mut self, notice: Notice) {
        let size = notice.size();
        self.entries.push_back((notice, size));
        self.bytes += size;
        while self.entries.len() > 1
            && (self.bytes > self.max_bytes || self.entries.len() > self.max_entries)
        {
            if let Some((_, size)) = self.entries.pop_front() {
                self.bytes -= size;
            }
        }
    }

    /// `last` is the slot's last `seq` (0 before any).
    pub(crate) fn after(&self, after_seq: u64, last: u64) -> Replay {
        if after_seq > last {
            return Replay::Snapshot;
        }
        if after_seq == last {
            return Replay::Entries(Vec::new());
        }
        match self.entries.front() {
            Some((first, _)) if first.seq() <= after_seq + 1 => Replay::Entries(
                self.entries
                    .iter()
                    .filter(|(n, _)| n.seq() > after_seq)
                    .map(|(n, _)| n.clone())
                    .collect(),
            ),
            _ => Replay::Snapshot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_protocol::AgentEvent;

    fn event(seq: u64, text: &str) -> Notice {
        Notice::Event {
            seq,
            event: AgentEvent::TextDelta { text: text.into() },
        }
    }

    #[test]
    fn replays_what_it_holds_and_asks_for_a_snapshot_otherwise() {
        let mut ring = Ring::new(RING_BYTES, 3);
        for seq in 1..=5 {
            ring.push(event(seq, "x"));
        }
        // Holds 3, 4, 5.
        assert_eq!(
            ring.after(2, 5),
            Replay::Entries(vec![event(3, "x"), event(4, "x"), event(5, "x")])
        );
        assert_eq!(ring.after(4, 5), Replay::Entries(vec![event(5, "x")]));
        assert_eq!(ring.after(5, 5), Replay::Entries(Vec::new()));
        assert_eq!(ring.after(1, 5), Replay::Snapshot, "older than the ring");
        assert_eq!(ring.after(9, 5), Replay::Snapshot, "another server run");
    }

    #[test]
    fn the_byte_budget_drops_the_oldest_but_keeps_the_newest() {
        let one = event(1, "a").size();
        let mut ring = Ring::new(one * 2, RING_EVENTS);
        ring.push(event(1, "a"));
        ring.push(event(2, "b"));
        ring.push(event(3, "c"));
        assert_eq!(
            ring.after(1, 3),
            Replay::Entries(vec![event(2, "b"), event(3, "c")])
        );
        // One entry over the budget alone is still kept: the last event is always replayable.
        let mut tiny = Ring::new(1, RING_EVENTS);
        tiny.push(event(1, "big"));
        assert_eq!(tiny.after(0, 1), Replay::Entries(vec![event(1, "big")]));
    }
}
