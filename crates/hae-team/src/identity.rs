//! A person: `people/<login>/identity.json` (+ `.sig`), written by `hae team join`
//! (docs/design/KNOWLEDGE-CORE-2.md §3.5; audit F4, F7, F11, F19). Types: TK0, FROZEN; reading,
//! verification and rotation: TK2.

use serde::{Deserialize, Serialize};

/// `display` (characters).
pub const DISPLAY_MAX: usize = 60;
/// Accounts besides the primary one.
pub const ACCOUNTS_MAX: usize = 10;
/// Publishing keys ever listed (one per machine, rotations included).
pub const KEYS_MAX: usize = 32;
pub const EMAIL_HASHES_MAX: usize = 10;
pub const IDENTITY_FILE: &str = "identity.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// [`crate::FILE_VERSION`].
    pub v: u32,
    /// The directory name under `people/`: the primary account's login.
    pub login: String,
    /// `acct:<host>/<login>` of the primary account.
    pub primary: String,
    /// Other accounts (`acct:<host>/<login>`).
    #[serde(default)]
    pub accounts: Vec<String>,
    /// At most [`DISPLAY_MAX`].
    pub display: String,
    /// Every publishing key the person ever used, the newest machine's appended; the file is
    /// signed by any live key of the person.
    pub keys: Vec<KeyEntry>,
    /// SHA-256 (hex) of each git author email the person uses: a pseudonym, not a secret.
    #[serde(default)]
    pub email_hashes: Vec<String>,
}

/// A publishing key with its validity (§3.5): a file verifies against a key valid at the file's
/// own time (`built_at` of a packet, `created` of a directive).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEntry {
    /// `SHA256:…` (the OpenSSH fingerprint form).
    pub fingerprint: String,
    /// The OpenSSH public key line (`ssh-ed25519 AAAA…`); the roster may name a member's key by
    /// fingerprint only (`roster add <login> --key <fingerprint>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<String>,
    /// Unix seconds.
    pub since: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

impl KeyEntry {
    /// Valid at `at`: `since <= at` and before `until`, if any.
    pub fn valid_at(&self, at: u64) -> bool {
        self.since <= at && self.until.is_none_or(|u| at < u)
    }

    /// The 8 hex of the fingerprint that name the person's `cards.<key8>.jsonl` (audit F11):
    /// the first 8 hex digits of the SHA-256 of the fingerprint text.
    pub fn key8(&self) -> String {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(self.fingerprint.as_bytes()))[..8].to_owned()
    }
}
