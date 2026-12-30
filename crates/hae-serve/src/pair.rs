//! Pairing (UI.md §3.2, audit A1/A3): one live secret at a time, printed once in a link's
//! fragment, exchanged once with `POST /pair` for a bearer token. Secrets and tokens live in
//! process memory only: never written to a log or a trace, nor to a file but the one `--open`
//! keeps for ten seconds (`run.rs`, T113-002), and all void when the server stops. Comparisons
//! are constant time.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use tokio::time::Instant;

/// A secret works for this long.
pub const SECRET_TTL: Duration = Duration::from_secs(5 * 60);
/// Live tokens (paired browsers) at most; a further pairing is refused.
pub const MAX_TOKENS: usize = 8;

/// Why a `/pair` was refused. The HTTP answer does not say which (no oracle), except
/// [`PairError::TooManyTokens`], reached only with the live secret. Failed attempts never void
/// the link (T44-006, owner's decision 2026-12-19: on loopback a local process could void the
/// owner's link; a 43-character random secret is not guessed in any number of tries).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairError {
    /// No live link: never made, used, expired, or voided.
    NoLink,
    Expired,
    Wrong,
    /// [`MAX_TOKENS`] browsers are paired already.
    TooManyTokens,
}

struct Secret {
    value: String,
    made: Instant,
}

/// The pairing state of one server run.
#[derive(Default)]
pub struct Pairing {
    secret: Option<Secret>,
    tokens: Vec<String>,
}

/// 32 bytes from the OS random source, base64url without padding (43 characters).
pub(crate) fn random_token() -> String {
    let mut bytes = [0u8; 32];
    // Fail closed: without randomness there is no secret worth printing.
    getrandom::fill(&mut bytes).expect("the OS random source failed");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Equal in constant time for equal lengths (the length of a secret is public: 43).
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

impl Pairing {
    /// A new secret; the old one is void. The caller prints
    /// it once as `http://127.0.0.1:PORT/#pair=<secret>`.
    pub fn new_secret(&mut self) -> String {
        let value = random_token();
        self.secret = Some(Secret {
            value: value.clone(),
            made: Instant::now(),
        });
        value
    }

    /// Exchange `secret` for a token. The secret is used up on success.
    pub fn pair(&mut self, secret: &str) -> Result<String, PairError> {
        let live = self.secret.as_ref().ok_or(PairError::NoLink)?;
        if live.made.elapsed() >= SECRET_TTL {
            self.secret = None;
            return Err(PairError::Expired);
        }
        if !same(&live.value, secret) {
            return Err(PairError::Wrong);
        }
        if self.tokens.len() >= MAX_TOKENS {
            return Err(PairError::TooManyTokens);
        }
        self.secret = None;
        let token = random_token();
        self.tokens.push(token.clone());
        Ok(token)
    }

    /// `token` was given by this server run and is live.
    pub fn token_live(&self, token: &str) -> bool {
        self.pairing_of(token).is_some()
    }

    /// The place of a live `token` among this run's: which browser it is, for what belongs to one
    /// (its terminals). Tokens are only added, so the place stays.
    pub(crate) fn pairing_of(&self, token: &str) -> Option<usize> {
        // Every entry is compared, so the time does not tell which one matched.
        (self.tokens.iter().enumerate())
            .fold(None, |found, (i, t)| same(t, token).then_some(i).or(found))
    }

    pub fn tokens(&self) -> usize {
        self.tokens.len()
    }
}
