//! The last output of one terminal, in memory only (TERMINAL-PANE.md R10).

use std::collections::VecDeque;

/// Bytes kept of one terminal's output.
pub const RING_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub struct Ring {
    bytes: VecDeque<u8>,
    /// Older output was dropped.
    cut: bool,
}

impl Ring {
    pub fn push(&mut self, new: &[u8]) {
        self.bytes.extend(new);
        let over = self.bytes.len().saturating_sub(RING_BYTES);
        self.bytes.drain(..over);
        self.cut |= over > 0;
    }

    /// The output kept and whether older output is gone. When it is, the replay starts after the
    /// first line end or at the first escape, whichever comes first: never inside an escape
    /// sequence or a character.
    pub fn replay(&self) -> (Vec<u8>, bool) {
        let mut all: Vec<u8> = self.bytes.iter().copied().collect();
        if self.cut {
            let safe = all.iter().enumerate().find_map(|(i, b)| match b {
                b'\n' => Some(i + 1),
                0x1b => Some(i),
                _ => None,
            });
            all.drain(..safe.unwrap_or(0));
        }
        (all, self.cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replay_never_starts_inside_an_escape_sequence() {
        let mut whole = Ring::default();
        whole.push(b"\x1b[31mred\x1b[0m\r\n");
        assert_eq!(
            whole.replay(),
            (b"\x1b[31mred\x1b[0m\r\n".to_vec(), false),
            "nothing dropped, nothing cut"
        );
        // Every place the cut can fall in a line, by one more byte of filling each time.
        let line = "\x1b[38;5;196mé\x1b]8;;http://x\x07link\x1b[0m\r\n";
        for shift in 0..line.len() {
            let mut ring = Ring::default();
            ring.push(line.repeat(RING_BYTES / line.len() + 2).as_bytes());
            ring.push(&vec![b'.'; shift]);
            let (replay, cut) = ring.replay();
            assert!(cut);
            assert!(replay.len() <= RING_BYTES && replay.len() > RING_BYTES - 2 * line.len());
            let text = String::from_utf8(replay).expect("whole characters");
            assert!(text.starts_with('\x1b'), "{shift}: {:?}", &text[..20]);
            assert!(text.ends_with(&".".repeat(shift)));
        }
        // A full screen with no line end: the first escape.
        let mut ring = Ring::default();
        ring.push("\x1b[1;1Hx".repeat(RING_BYTES / 7 + 3).as_bytes());
        assert!(ring.replay().0.starts_with(b"\x1b[1;1H"));
    }

    #[test]
    fn one_push_larger_than_the_ring_keeps_its_end() {
        let mut ring = Ring::default();
        let mut big = vec![b'a'; RING_BYTES];
        big.extend(b"\nend");
        ring.push(&big);
        assert_eq!(ring.replay(), (b"end".to_vec(), true));
    }
}
