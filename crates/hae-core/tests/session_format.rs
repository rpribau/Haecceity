//! Session file format versioning (C6): files written before `format_version` existed still
//! resume; files from a newer `hae` are refused whole.

use std::path::Path;

use hae_core::{
    CoreError, SESSION_FORMAT_VERSION, SESSION_FORMAT_WENT_BACK, Session, SessionStore,
};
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

/// REWIND.md D23: 3 is a chat the person went back in, so the first format refused is 4.
#[test]
fn this_build_refuses_format_4() {
    let dir = tempfile::tempdir().unwrap();
    let mut file: serde_json::Value = serde_json::from_slice(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ses_v1.json"))
            .unwrap(),
    )
    .unwrap();
    file["format_version"] = (SESSION_FORMAT_WENT_BACK + 1).into();
    std::fs::write(dir.path().join("ses_v1.json"), file.to_string()).unwrap();
    let store = SessionStore {
        dir: dir.path().to_path_buf(),
    };
    let err = store.load("ses_v1").unwrap_err();
    assert!(matches!(err, CoreError::SessionFormat { found, .. } if found == 4));
    assert!(err.to_string().contains("upgrade hae"), "{err}");
    // `--continue` skips it rather than failing the listing.
    assert!(store.list().unwrap().is_empty());
}

/// A saved chat with `went_back`, its file as JSON.
fn saved(went_back: u32) -> (tempfile::TempDir, SessionStore, serde_json::Value) {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().to_path_buf(),
    };
    let session = Session {
        id: "ses_1".into(),
        messages: vec![Message::user("hi")],
        went_back,
        ..Session::default()
    };
    store.save(&session).unwrap();
    assert_eq!(store.load("ses_1").unwrap(), session);
    let bytes = std::fs::read(dir.path().join("ses_1.json")).unwrap();
    (dir, store, serde_json::from_slice(&bytes).unwrap())
}

#[test]
fn a_chat_nobody_went_back_in_is_written_as_format_2() {
    let (_dir, _, file) = saved(0);
    assert_eq!(file["format_version"], 2);
    for key in ["went_back", "summaries"] {
        assert!(file.get(key).is_none(), "{key}");
    }
}

#[test]
fn a_chat_with_went_back_is_written_as_format_3() {
    let (_dir, store, file) = saved(1);
    assert_eq!(file["format_version"], 3);
    assert_eq!(file["went_back"], 1);
    // It is listed and resumed like any other.
    assert_eq!(store.list().unwrap().len(), 1);
}

/// SB0 (SIDEBAR.md §7.2): the line of a move is an additive key: the file stays 2, and a save keeps it.
#[test]
fn a_moved_chat_keeps_format_2_and_its_move() {
    let (dir, store, file) = saved(0);
    assert!(file.get("moved").is_none());
    let mut session = store.load("ses_1").unwrap();
    session.moved = Some(hae_protocol::wire::Moved {
        after: 1,
        name: "field-notes".into(),
        path: "~/Documents/field-notes".into(),
    });
    store.save(&session).unwrap();
    assert_eq!(store.load("ses_1").unwrap(), session);
    let bytes = std::fs::read(dir.path().join("ses_1.json")).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(file["format_version"], 2);
    assert_eq!(
        file["moved"],
        serde_json::json!({"after": 1, "name": "field-notes", "path": "~/Documents/field-notes"})
    );
}

/// A redo counts up too; whatever is saved after it, the file stays 3.
#[test]
fn format_3_stays_after_redo() {
    let (dir, store, _) = saved(2);
    let mut session = store.load("ses_1").unwrap();
    session.messages.push(Message::user("more"));
    store.save_synced(&session).unwrap();
    let bytes = std::fs::read(dir.path().join("ses_1.json")).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(file["format_version"], 3);
    assert_eq!(store.load("ses_1").unwrap(), session);
}

/// The check of 0.3.1 (`v0.3.1` crates/hae-core/src/session.rs, `load`), copied: it parses the
/// file and returns before it makes a session of it, so it has nothing to save over it.
#[test]
fn a_0_3_1_load_refuses_format_3_and_leaves_the_file_as_it_was() {
    const KNOWN_TO_0_3_1: u32 = 2;
    let load = |path: &Path| -> Result<(), u64> {
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let found = match value.get("format_version") {
            None => 1,
            Some(v) => v.as_u64().unwrap_or(u64::MAX),
        };
        if found > u64::from(KNOWN_TO_0_3_1) {
            return Err(found);
        }
        Ok(())
    };
    let (dir, _, _) = saved(1);
    let path = dir.path().join("ses_1.json");
    let before = std::fs::read(&path).unwrap();
    assert_eq!(load(&path), Err(3));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let (dir, _, _) = saved(0);
    assert_eq!(load(&dir.path().join("ses_1.json")), Ok(()));
}
