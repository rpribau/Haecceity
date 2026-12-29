//! API keys (§3.13 "Auth", \[A18\]): the server keeps only SHA-256 hashes; a presented key is hashed and compared with
//! every stored hash without an early exit or a branch on a byte. A unit test counts that every byte of every hash is
//! visited whatever was presented; the time itself is not measured, and what the compiler and the processor make of the
//! loop is not proven. What a difference could tell is about a SHA-256 of the guess, not about the key. Limits, all in memory:
//! per key, `per_minute` requests in a fixed one-minute window (`429` + `Retry-After`); per source address (an IPv6
//! address counts by its /64), 10 refused requests a minute before any index work; per key, 100 seeds a day.

use std::collections::HashMap;
use std::net::IpAddr;
use std::ops::BitXor;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::Context;
use sha2::{Digest, Sha256};

const WINDOW: Duration = Duration::from_secs(60);
/// Refused requests per source address and minute (\[A18\]).
pub const UNAUTH_PER_MINUTE: u32 = 10;
/// Seeds per key and day (\[A18\]).
pub const SEEDS_PER_DAY: u32 = 100;
/// Source addresses tracked at once; when full and none expired, refused requests are all limited.
const MAX_ADDRS: usize = 10_000;

#[derive(Clone)]
pub struct Key {
    pub name: String,
    hash: [u8; 32],
    pub per_minute: u32,
    /// May `POST /v1/seed`.
    pub seed: bool,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Key")
            .field("name", &self.name)
            .field("per_minute", &self.per_minute)
            .field("seed", &self.seed)
            .finish_non_exhaustive()
    }
}

impl Key {
    /// `sha256`: 64 hex characters, either case.
    pub fn new(name: String, sha256: &str, per_minute: u32, seed: bool) -> anyhow::Result<Key> {
        let s = sha256.trim();
        anyhow::ensure!(
            s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            "key {name:?}: sha256 must be 64 hex characters"
        );
        let mut hash = [0u8; 32];
        for (i, b) in hash.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).context("hex")?;
        }
        Ok(Key {
            name,
            hash,
            per_minute,
            seed,
        })
    }
}

fn digest(presented: &str) -> [u8; 32] {
    Sha256::digest(presented.as_bytes()).into()
}

/// Visits all 32 bytes, whatever they are (`B` is `u8`; the test's one counts).
fn same<B: Copy + BitXor<Output = u8>>(a: &[B; 32], b: &[B; 32]) -> bool {
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (*x ^ *y));
    std::hint::black_box(diff) == 0
}

/// The first of `stored` equal to `d`; every one is compared, whatever matched first.
fn position<'a, B: Copy + BitXor<Output = u8> + 'a>(
    stored: impl Iterator<Item = &'a [B; 32]>,
    d: &[B; 32],
) -> Option<usize> {
    let mut found = None;
    for (i, hash) in stored.enumerate() {
        if same(hash, d) && found.is_none() {
            found = Some(i);
        }
    }
    found
}

/// What the client may still do in this window (the `X-RateLimit-*` headers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub limit: u32,
    pub remaining: u32,
    /// Seconds until the window resets (`Retry-After` when exhausted).
    pub reset: u64,
}

#[derive(Clone, Copy)]
struct Window {
    start: Instant,
    used: u32,
}

impl Window {
    /// Counts one request; `Err` with the quota when the window is full.
    fn take(&mut self, limit: u32, now: Instant) -> Result<Quota, Quota> {
        if now.duration_since(self.start) >= WINDOW {
            *self = Window {
                start: now,
                used: 0,
            };
        }
        let reset = (WINDOW
            .saturating_sub(now.duration_since(self.start))
            .as_millis() as u64)
            .div_ceil(1000)
            .max(1);
        if self.used >= limit {
            return Err(Quota {
                limit,
                remaining: 0,
                reset,
            });
        }
        self.used += 1;
        Ok(Quota {
            limit,
            remaining: limit - self.used,
            reset,
        })
    }
}

pub struct Keys {
    keys: Vec<Key>,
    state: Mutex<State>,
}

struct State {
    windows: Vec<Option<Window>>,
    /// Per key: (UTC day, seeds that day).
    seeds: Vec<(String, u32)>,
    unauth: HashMap<IpAddr, Window>,
}

impl Keys {
    pub fn new(keys: Vec<Key>) -> Keys {
        let n = keys.len();
        Keys {
            keys,
            state: Mutex::new(State {
                windows: vec![None; n],
                seeds: vec![(String::new(), 0); n],
                unauth: HashMap::new(),
            }),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn get(&self, i: usize) -> &Key {
        &self.keys[i]
    }

    /// The key whose hash matches `presented`; every stored hash is compared, whatever matched first.
    pub fn find(&self, presented: &str) -> Option<usize> {
        position(self.keys.iter().map(|k| &k.hash), &digest(presented))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One request of key `i`.
    pub fn take(&self, i: usize, now: Instant) -> Result<Quota, Quota> {
        let limit = self.keys[i].per_minute;
        let mut st = self.state();
        st.windows[i]
            .get_or_insert(Window {
                start: now,
                used: 0,
            })
            .take(limit, now)
    }

    /// One refused request (no key or a wrong one) from `addr`; `Err(seconds)` when that address is over its limit.
    pub fn take_unauth(&self, addr: IpAddr, now: Instant) -> Result<(), u64> {
        let addr = bucket(addr);
        let mut st = self.state();
        if !st.unauth.contains_key(&addr) && st.unauth.len() >= MAX_ADDRS {
            st.unauth
                .retain(|_, w| now.duration_since(w.start) < WINDOW);
            if st.unauth.len() >= MAX_ADDRS {
                return Err(WINDOW.as_secs());
            }
        }
        st.unauth
            .entry(addr)
            .or_insert(Window {
                start: now,
                used: 0,
            })
            .take(UNAUTH_PER_MINUTE, now)
            .map(|_| ())
            .map_err(|q| q.reset)
    }

    /// Counts `n` seeds of key `i` on `day` (UTC `YYYY-MM-DD`); false, counting nothing, when that passes 100.
    pub fn take_seeds(&self, i: usize, n: u32, day: &str) -> bool {
        let mut st = self.state();
        let (d, used) = &mut st.seeds[i];
        if d != day {
            *d = day.to_string();
            *used = 0;
        }
        if *used + n > SEEDS_PER_DAY {
            return false;
        }
        *used += n;
        true
    }
}

/// An IPv6 client usually holds a whole /64: count it as one address.
fn bucket(addr: IpAddr) -> IpAddr {
    match addr {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: [u8; 32]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn keys() -> Keys {
        Keys::new(vec![
            Key::new("a".into(), &hex(digest("key-a")), 2, false).unwrap(),
            Key::new("b".into(), &hex(digest("key-b")), 60, true).unwrap(),
        ])
    }

    #[test]
    fn hashes_match_exactly() {
        let k = keys();
        assert_eq!(k.find("key-a"), Some(0));
        assert_eq!(k.find("key-b"), Some(1));
        for wrong in ["", "key-", "key-a ", "KEY-A", "key-c"] {
            assert_eq!(k.find(wrong), None, "{wrong:?}");
        }
        // sha256("test"), the vector every implementation agrees on.
        assert_eq!(
            hex(digest("test")),
            "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
        );
        assert!(!format!("{:?}", k.get(0)).contains(&hex(digest("key-a"))));
    }

    /// WE14 row 19: the shape of the compare, not its time (a measurement would be flaky and prove little more).
    #[test]
    fn every_byte_of_every_hash_is_compared() {
        use std::cell::Cell;
        thread_local!(static COMPARED: Cell<usize> = const { Cell::new(0) });
        #[derive(Clone, Copy)]
        struct Counted(u8);
        impl BitXor for Counted {
            type Output = u8;
            fn bitxor(self, other: Counted) -> u8 {
                COMPARED.set(COMPARED.get() + 1);
                self.0 ^ other.0
            }
        }
        let stored = ["a", "b", "c", "b", "e"].map(|k| digest(k).map(Counted));
        let mut first_byte = digest("a");
        first_byte[0] ^= 1;
        let mut last_byte = digest("e");
        last_byte[31] ^= 0x80;
        for (what, d, want) in [
            ("the first", digest("a"), Some(0)),
            ("twice there", digest("b"), Some(1)),
            ("the last", digest("e"), Some(4)),
            ("none", digest("x"), None),
            ("wrong in the first byte", first_byte, None),
            ("wrong in the last byte", last_byte, None),
        ] {
            COMPARED.set(0);
            assert_eq!(position(stored.iter(), &d.map(Counted)), want, "{what}");
            assert_eq!(COMPARED.get(), stored.len() * 32, "{what}");
        }
    }

    #[test]
    fn per_key_window() {
        let k = keys();
        let t = Instant::now();
        assert_eq!(
            k.take(0, t),
            Ok(Quota {
                limit: 2,
                remaining: 1,
                reset: 60
            })
        );
        assert!(k.take(0, t).is_ok());
        let over = k.take(0, t + Duration::from_secs(20)).unwrap_err();
        assert_eq!((over.remaining, over.reset), (0, 40));
        // The other key has its own window; the first resets after a minute.
        assert!(k.take(1, t).is_ok());
        assert!(k.take(0, t + Duration::from_secs(60)).is_ok());
    }

    #[test]
    fn refused_requests_per_address() {
        let k = keys();
        let t = Instant::now();
        let a: IpAddr = "2001:db8:1:2:3:4:5:6".parse().unwrap();
        let same_64: IpAddr = "2001:db8:1:2:ffff::1".parse().unwrap();
        for _ in 0..UNAUTH_PER_MINUTE {
            assert!(k.take_unauth(a, t).is_ok());
        }
        assert!(k.take_unauth(same_64, t).is_err(), "one /64 is one address");
        assert!(k.take_unauth("192.0.2.1".parse().unwrap(), t).is_ok());
        assert!(k.take_unauth(a, t + WINDOW).is_ok());
    }

    #[test]
    fn seeds_per_day() {
        let k = keys();
        assert!(k.take_seeds(1, 60, "2026-12-19"));
        assert!(!k.take_seeds(1, 41, "2026-12-19"));
        assert!(k.take_seeds(1, 40, "2026-12-19"));
        assert!(!k.take_seeds(1, 1, "2026-12-19"));
        assert!(k.take_seeds(1, 100, "2026-12-20"));
        assert!(k.take_seeds(0, 1, "2026-12-19"), "per key");
    }
}
