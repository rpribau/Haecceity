//! §12 row Signing (docs/design/KNOWLEDGE-CORE-2.md §3.5; audit F4): `sshsig` round trip with
//! `ssh-key`, refusals, the key file, and the vouching rule with key windows. The roster chain
//! and key rotation end to end are in `store.rs`.

use hae_team::KeyEntry;
use hae_team::sign::{self, Vouch};

fn entry(fp: &str, since: u64, until: Option<u64>) -> KeyEntry {
    KeyEntry {
        fingerprint: fp.into(),
        public: None,
        since,
        until,
    }
}

#[test]
fn sign_and_verify_round_trip_and_refusals() {
    let alice = sign::generate().unwrap();
    let mallory = sign::generate().unwrap();
    assert_ne!(
        sign::fingerprint(alice.public_key()),
        sign::fingerprint(mallory.public_key())
    );
    let bytes = br#"{"v":1,"id":"019b"}"#;
    let sig = sign::sign(&alice, bytes).unwrap();
    assert!(sig.starts_with("-----BEGIN SSH SIGNATURE-----"));
    sign::verify(alice.public_key(), bytes, &sig).unwrap();
    // A changed byte, another key, garbage: refused.
    assert!(sign::verify(alice.public_key(), br#"{"v":1,"id":"019c"}"#, &sig).is_err());
    assert!(sign::verify(mallory.public_key(), bytes, &sig).is_err());
    assert!(sign::verify(alice.public_key(), bytes, "not a signature").is_err());
    // The signature names its key; trusting it is the vouching rule's job.
    assert_eq!(
        sign::fingerprint(&sign::signer(&sig).unwrap()),
        sign::fingerprint(alice.public_key())
    );
    // A signature in another namespace (git's) never verifies here.
    let git_sig = alice
        .sign("git", sign::HASH, bytes)
        .unwrap()
        .to_pem(ssh_key::LineEnding::LF)
        .unwrap();
    assert!(sign::verify(alice.public_key(), bytes, &git_sig).is_err());
}

#[test]
fn the_key_file_is_private_and_reloads() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("team/0123456789abcdef/publish.key");
    assert!(sign::load_key(&path).unwrap().is_none());
    let key = sign::generate().unwrap();
    sign::save_key(&path, &key).unwrap();
    assert_eq!(
        sign::load_key(&path).unwrap().unwrap().public_key(),
        key.public_key()
    );
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // Never overwritten in place.
    assert!(sign::save_key(&path, &sign::generate().unwrap()).is_err());
}

#[test]
fn the_vouching_rule_and_key_windows() {
    let forge = vec!["SHA256:f".to_owned()];
    let roster = vec![entry("SHA256:r", 100, Some(200))];
    // (a) the forge's list; (b) the roster within its window.
    assert_eq!(
        sign::vouched_at("SHA256:f", 5, &forge, &[], &[]),
        Some(Vouch::Forge)
    );
    assert_eq!(
        sign::vouched_at("SHA256:r", 150, &[], &roster, &[]),
        Some(Vouch::Roster)
    );
    // A key the roster retired is not rescued by the forge's list.
    let retired = vec![entry("SHA256:f", 0, Some(10))];
    assert_eq!(
        sign::vouched_at("SHA256:f", 50, &forge, &retired, &[]),
        None
    );
    assert_eq!(sign::vouched_at("SHA256:r", 250, &[], &roster, &[]), None);
    assert_eq!(sign::vouched_at("SHA256:r", 99, &[], &roster, &[]), None);
    // The identity file's own window applies too (a rotated key).
    let identity = vec![entry("SHA256:f", 0, Some(40))];
    assert_eq!(
        sign::vouched_at("SHA256:f", 39, &forge, &[], &identity),
        Some(Vouch::Forge)
    );
    assert_eq!(
        sign::vouched_at("SHA256:f", 40, &forge, &[], &identity),
        None
    );
    // Nobody vouches: none.
    assert_eq!(sign::vouched_at("SHA256:x", 1, &forge, &roster, &[]), None);
}
