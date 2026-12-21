use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

/// Delay before retry `attempt` (1-based): `2 s * 2^(attempt-1)`, +0–25 % jitter, capped at 30 s.
pub fn backoff_delay(attempt: u32) -> Duration {
    let exponent = attempt.saturating_sub(1).min(16);
    let base = 2_000.0 * f64::from(1u32 << exponent);
    let jitter = (random_u64() % 10_001) as f64 / 10_000.0 * 0.25;
    Duration::from_millis(((base * (1.0 + jitter)).ceil() as u64).min(30_000))
}

/// Cheap non-cryptographic randomness (jitter, ids) without a `rand` dependency.
pub(crate) fn random_u64() -> u64 {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays() {
        for (attempt, base) in [(0, 2_000), (1, 2_000), (2, 4_000), (3, 8_000), (4, 16_000)] {
            let ms = backoff_delay(attempt).as_millis() as u64;
            assert!((base..=base * 5 / 4).contains(&ms), "{attempt}: {ms}");
        }
        for attempt in [5, 6, 40, u32::MAX] {
            assert_eq!(backoff_delay(attempt), Duration::from_secs(30));
        }
    }
}
