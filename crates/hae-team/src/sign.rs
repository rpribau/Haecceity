//! Signatures (docs/design/KNOWLEDGE-CORE-2.md §3.5, §5.2; audit F4): `sshsig` over a file's
//! bytes by an Ed25519 publishing key (`ssh-key` 0.6, `PrivateKey::sign` / `PublicKey::verify`),
//! the armored signature in `<file>.sig`. Signatures: TK0, FROZEN; bodies and the vouching rule:
//! TK2.
//!
//! A key is generated from 32 bytes of `getrandom` (`Ed25519Keypair::from_seed`), the private
//! half written OpenSSH-encoded to `TeamPaths::publish_key` with mode 0600.

pub use ssh_key::{PrivateKey, PublicKey};

/// The `sshsig` namespace of every team file (a signature made for git or another tool never
/// verifies here, and the reverse).
pub const NAMESPACE: &str = "hae-team";
/// The hash `sshsig` signs (`ssh-keygen -Y sign`'s default).
pub const HASH: ssh_key::HashAlg = ssh_key::HashAlg::Sha512;
/// The signature file of `<path>`.
pub const SIG_SUFFIX: &str = ".sig";

/// A new Ed25519 publishing key: 32 bytes of `getrandom` as the seed.
pub fn generate() -> crate::Result<PrivateKey> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed)
        .map_err(|e| crate::TeamError::Invalid(format!("no randomness for a key: {e}")))?;
    let pair = ssh_key::private::Ed25519Keypair::from_seed(&seed);
    PrivateKey::new(
        ssh_key::private::KeypairData::Ed25519(pair),
        "hae publishing key",
    )
    .map_err(invalid)
}

/// The armored `sshsig` of `bytes`.
pub fn sign(key: &PrivateKey, bytes: &[u8]) -> crate::Result<String> {
    key.sign(NAMESPACE, HASH, bytes)
        .and_then(|sig| sig.to_pem(ssh_key::LineEnding::LF))
        .map_err(invalid)
}

/// `Ok` when `signature` (armored) is `key`'s `sshsig` of `bytes` in [`NAMESPACE`].
pub fn verify(key: &PublicKey, bytes: &[u8], signature: &str) -> crate::Result<()> {
    let sig = ssh_key::SshSig::from_pem(signature).map_err(invalid)?;
    key.verify(NAMESPACE, bytes, &sig).map_err(invalid)
}

/// The public key an armored signature names (sshsig carries it). Trusting it is the vouching
/// rule's job ([`vouched_at`]); this only says which key to look up.
pub fn signer(signature: &str) -> crate::Result<PublicKey> {
    let sig = ssh_key::SshSig::from_pem(signature).map_err(invalid)?;
    Ok(PublicKey::from(sig.public_key().clone()))
}

/// The private half, OpenSSH-encoded, written with mode 0600 (never logged).
pub fn save_key(path: &std::path::Path, key: &PrivateKey) -> crate::Result<()> {
    let pem = key.to_openssh(ssh_key::LineEnding::LF).map_err(invalid)?;
    let io = |source| crate::TeamError::Io {
        path: path.to_owned(),
        source,
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    use std::io::Write;
    let mut file = options.open(path).map_err(io)?;
    file.write_all(pem.as_bytes()).map_err(io)
}

/// This machine's publishing key, when it has one.
pub fn load_key(path: &std::path::Path) -> crate::Result<Option<PrivateKey>> {
    match std::fs::read(path) {
        Ok(bytes) => PrivateKey::from_openssh(&bytes).map(Some).map_err(invalid),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(crate::TeamError::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

fn invalid(e: ssh_key::Error) -> crate::TeamError {
    crate::TeamError::Invalid(format!("signature: {e}"))
}

/// `SHA256:…`, the fingerprint form identity files, rosters and packets use.
pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(ssh_key::HashAlg::Sha256).to_string()
}

/// Which route vouched a key (§3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vouch {
    /// (a) the forge lists it among the account's signing keys.
    Forge,
    /// (b) the roster signed by a lead lists it.
    Roster,
}

/// The vouching rule of §3.5 for one key of `login` at the file's own time `at`: (a) the forge's
/// signing-key list for the login (`forge`, cached by the caller; no `since`/`until`), else (b)
/// a roster entry of the login (lead or member) listing the fingerprint with a window holding
/// `at`. A key the person's verified identity file lists counts as theirs once one of its keys
/// is vouched (rotation, a second machine): the caller passes those entries in `identity`, and
/// they are checked for their own window too.
pub fn vouched_at(
    fingerprint: &str,
    at: u64,
    forge: &[String],
    roster: &[crate::identity::KeyEntry],
    identity: &[crate::identity::KeyEntry],
) -> Option<Vouch> {
    // A window the identity file states for this key always applies (a retired key).
    if let Some(own) = identity.iter().find(|k| k.fingerprint == fingerprint)
        && !own.valid_at(at)
    {
        return None;
    }
    if let Some(entry) = roster.iter().find(|k| k.fingerprint == fingerprint) {
        // The roster's window wins over the forge's list (a lead retired the key).
        return entry.valid_at(at).then_some(Vouch::Roster);
    }
    if forge.iter().any(|f| f == fingerprint) {
        return Some(Vouch::Forge);
    }
    None
}
