//! Deterministic synthetic text: every page body is a pure function of a seed, so two runs serve the same
//! bytes. All words and sentences are written for this crate (no third-party text).

const WORDS: &[&str] = &[
    "anchor", "buffer", "channel", "cursor", "daemon", "ledger", "lantern", "harbor", "kernel",
    "lattice", "meadow", "orbit", "packet", "quartz", "relay", "signal", "socket", "tensor",
    "thread", "token", "vector", "window", "beacon", "bridge", "cobalt", "delta", "ember",
    "fabric", "glacier", "gossip", "helix", "island", "juniper", "kestrel", "limit", "marble",
    "needle", "oxide", "pivot", "quiver", "ripple", "summit", "timber", "umbra", "valley",
    "willow", "yarrow", "zephyr", "async", "borrow", "cache", "deadline", "encode", "fetch",
    "guard", "handle", "index", "join", "keyring", "lease", "mutex", "notify", "permit", "queue",
    "runtime", "schedule", "timeout", "unwind", "verify", "worker",
];

const VERBS: &[&str] = &[
    "holds",
    "returns",
    "waits for",
    "releases",
    "measures",
    "records",
    "rejects",
    "sorts",
    "joins",
    "splits",
    "checks",
    "carries",
    "guards",
    "names",
    "drops",
    "resumes",
];

/// Topics of the documentation host (one directory each).
pub const TOPICS: &[&str] = &[
    "install",
    "config",
    "runtime",
    "channels",
    "semaphore",
    "streams",
    "errors",
    "testing",
    "logging",
    "plugins",
];

/// FNV-1a: a stable seed from a string.
pub fn seed(s: &str) -> u64 {
    seed_bytes(s.as_bytes())
}

pub fn seed_bytes(b: &[u8]) -> u64 {
    b.iter().copied().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// A small deterministic generator (splitmix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn word(&mut self) -> &'static str {
        WORDS[self.below(WORDS.len())]
    }

    /// One sentence of 8-14 words, capitalised, ending with a full stop.
    pub fn sentence(&mut self) -> String {
        let n = 8 + self.below(7);
        let mut words: Vec<&str> = (0..n).map(|_| self.word()).collect();
        words[2] = VERBS[self.below(VERBS.len())];
        let mut s = words.join(" ");
        s[..1].make_ascii_uppercase();
        s.push('.');
        s
    }

    pub fn paragraph(&mut self, sentences: usize) -> String {
        (0..sentences)
            .map(|_| self.sentence())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// `n` paragraphs as `<p>` elements.
pub fn paragraphs(rng: &mut Rng, n: usize) -> String {
    (0..n)
        .map(|_| {
            let n = 3 + rng.below(3);
            format!("<p>{}</p>\n", rng.paragraph(n))
        })
        .collect()
}

/// A date `days` after 2026-01-01, as `YYYY-MM-DD` (proleptic, enough for a fixture).
pub fn date(days: u32) -> String {
    const MONTHS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let (mut y, mut d) = (2026, days);
    loop {
        let len = if y % 4 == 0 { 366 } else { 365 };
        if d < len {
            break;
        }
        d -= len;
        y += 1;
    }
    let mut m = 0;
    loop {
        let len = MONTHS[m] + u32::from(m == 1 && y % 4 == 0);
        if d < len {
            break;
        }
        d -= len;
        m += 1;
    }
    format!("{y:04}-{:02}-{:02}", m + 1, d + 1)
}

/// Escape text for HTML and XML.
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_dated() {
        assert_eq!(Rng::new(7).paragraph(3), Rng::new(7).paragraph(3));
        assert_ne!(Rng::new(7).sentence(), Rng::new(8).sentence());
        assert_eq!(date(0), "2026-01-01");
        assert_eq!(date(59), "2026-03-01");
        assert_eq!(date(365), "2027-01-01");
        assert_eq!(date(365 + 365 + 59), "2028-02-29");
    }
}
