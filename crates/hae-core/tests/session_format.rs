//! Session file format versioning (C6): files written before `format_version` existed still
//! resume; files from a newer `hae` are refused whole.

use std::path::Path;

use hae_core::{CoreError, SESSION_FORMAT_VERSION, SessionStore};
use hae_protocol::Message;

/// `tests/fixtures/ses_v1.json` was written by `SessionStore::save` before the key existed.
#[test]
fn unversioned_file_resumes_as_version_1() {
    let fixtures = SessionStore {
        dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"),
    };
    let session = fixtures.load("ses_v1").unwrap();
    assert_eq!(session.title.as_deref(), Some("fixture"));
    assert_eq!(session.messages.len(), 4);
    assert!(
        matches!(&session.messages[1], Message::Assistant { tool_calls, .. } if tool_calls[0].name == "read")
    );
    assert_eq!(session.total_usage.total_tokens, 29);

    // Saved again, it carries the current version and reads back unchanged.
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().to_path_buf(),
    };
    store.save(&session).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("ses_v1.json")).unwrap()).unwrap();
    assert_eq!(saved["format_version"], SESSION_FORMAT_VERSION);
    assert_eq!(store.load("ses_v1").unwrap(), session);
}

#[test]
fn newer_format_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut file: serde_json::Value = serde_json::from_slice(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ses_v1.json"))
            .unwrap(),
    )
    .unwrap();
    file["format_version"] = (SESSION_FORMAT_VERSION + 1).into();
    std::fs::write(dir.path().join("ses_v1.json"), file.to_string()).unwrap();
    let store = SessionStore {
        dir: dir.path().to_path_buf(),
    };
    let err = store.load("ses_v1").unwrap_err();
    assert!(
        matches!(err, CoreError::SessionFormat { found, .. } if found == u64::from(SESSION_FORMAT_VERSION) + 1)
    );
    assert!(err.to_string().contains("upgrade hae"), "{err}");
    // `--continue` skips it rather than failing the listing.
    assert!(store.list().unwrap().is_empty());
}
