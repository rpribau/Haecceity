mod common;

use common::{Fixture, read};
use hae_protocol::keys;
use hae_tools::ToolError;
use hae_tools::builtin::{EditTool, WriteTool};
use serde_json::json;

#[tokio::test]
async fn write_creates_parents_and_asks_edit() {
    let fx = Fixture::new();
    let path = fx.path("a/b/c.txt");
    let out = fx
        .run(&WriteTool, json!({"filePath": path, "content": "hello\n"}))
        .await
        .unwrap();
    assert_eq!(out.output, "Wrote file successfully.");
    assert_eq!(read(&path), "hello\n");
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].permission, keys::EDIT);
    assert_eq!(asks[0].patterns, ["a/b/c.txt"]);
    assert_eq!(asks[0].metadata["filepath"], json!(path));
    assert!(
        asks[0].metadata["diff"]
            .as_str()
            .unwrap()
            .contains("+hello")
    );
}

#[tokio::test]
async fn write_rejected_leaves_file_alone() {
    let fx = Fixture::new();
    fx.gate.reject.lock().unwrap().push(keys::EDIT.into());
    let err = fx
        .run(&WriteTool, json!({"filePath": "x.txt", "content": "x"}))
        .await
        .unwrap_err();
    assert_eq!(err, ToolError::Rejected { feedback: None });
    assert!(!fx.path("x.txt").exists());
}

#[tokio::test]
async fn write_preserves_bom_and_crlf() {
    let fx = Fixture::new();
    let path = fx.write("w.txt", "\u{feff}old\r\n");
    fx.run(
        &WriteTool,
        json!({"filePath": path, "content": "new\nline\n"}),
    )
    .await
    .unwrap();
    assert_eq!(read(&path), "\u{feff}new\r\nline\r\n");
}

#[tokio::test]
async fn write_outside_project_asks_external_directory_first() {
    let fx = Fixture::new();
    let outside = fx.tmp.path().join("elsewhere/out.txt");
    fx.run(&WriteTool, json!({"filePath": outside, "content": "x"}))
        .await
        .unwrap();
    assert_eq!(
        fx.gate.permissions(),
        [keys::EXTERNAL_DIRECTORY, keys::EDIT]
    );
    let real_tmp = fx.tmp.path().canonicalize().unwrap();
    assert_eq!(
        fx.gate.asks()[0].patterns,
        [format!("{}/*", real_tmp.join("elsewhere").display())]
    );

    // Rejecting external_directory stops before the edit ask and the write.
    let fx = Fixture::new();
    fx.gate
        .reject
        .lock()
        .unwrap()
        .push(keys::EXTERNAL_DIRECTORY.into());
    let outside = fx.tmp.path().join("out.txt");
    assert!(
        fx.run(&WriteTool, json!({"filePath": outside, "content": "x"}))
            .await
            .is_err()
    );
    assert_eq!(fx.gate.permissions(), [keys::EXTERNAL_DIRECTORY]);
    assert!(!outside.exists());
}

/// RW1 (REWIND.md §11.4): the raw bytes, BOM and line endings as they were.
#[tokio::test]
async fn write_and_edit_hand_over_the_bytes_they_replace_after_the_ask_and_before_the_write() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fixture::new();
    let path = fx.write("w.txt", "\u{feff}old\r\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    let edit = json!({"filePath": path, "oldString": "new", "newString": "newer"});
    fx.run(&WriteTool, json!({"filePath": path, "content": "new\n"}))
        .await
        .unwrap();
    fx.run(&EditTool, edit).await.unwrap();
    fx.run(
        &WriteTool,
        json!({"filePath": "made/x.txt", "content": "x"}),
    )
    .await
    .unwrap();
    assert_eq!(
        *fx.gate.writes.lock().unwrap(),
        [
            "before w.txt existed=true mode=640 linked=false asks=1 \"\\u{feff}old\\r\\n\" disk=\"\\u{feff}old\\r\\n\"",
            "after w.txt \"\\u{feff}new\\r\\n\" disk=\"\\u{feff}new\\r\\n\"",
            "before w.txt existed=true mode=640 linked=false asks=2 \"\\u{feff}new\\r\\n\" disk=\"\\u{feff}new\\r\\n\"",
            "after w.txt \"\\u{feff}newer\\r\\n\" disk=\"\\u{feff}newer\\r\\n\"",
            "before x.txt existed=false mode=0 linked=false asks=3 \"\" disk=\"\"",
            "after x.txt \"x\" disk=\"x\"",
        ]
    );
}

#[tokio::test]
async fn a_rejected_ask_hands_over_nothing() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "old");
    fx.gate.reject.lock().unwrap().push(keys::EDIT.into());
    let write = json!({"filePath": path, "content": "new"});
    let edit = json!({"filePath": path, "oldString": "old", "newString": "new"});
    assert!(fx.run(&WriteTool, write).await.is_err());
    assert!(fx.run(&EditTool, edit).await.is_err());
    assert_eq!(fx.gate.writes.lock().unwrap().len(), 0);
}

/// REWIND.md R2 (a): what was opened is written, wherever its name leads later.
#[test]
fn restore_opened_writes_through_what_was_opened() {
    use hae_tools::builtin::restore_opened;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (file, other) = (base.join("a.txt"), base.join("other.txt"));
    std::fs::write(&file, "two").unwrap();
    std::fs::write(&other, "theirs").unwrap();
    let at = restore_opened(&file).unwrap();
    assert_eq!((at.real(), at.exists(), at.linked()), (&*file, true, false));
    assert_eq!(at.read(2).unwrap(), b"tw");
    std::fs::rename(&file, base.join("moved.txt")).unwrap();
    symlink(&other, &file).unwrap();
    at.write(b"one", Some(0o600)).unwrap();
    assert_eq!(std::fs::read(base.join("moved.txt")).unwrap(), b"one");
    assert_eq!(std::fs::read(&other).unwrap(), b"theirs");
    // One replaced by a safe save is not written.
    let at = restore_opened(&other).unwrap();
    std::fs::rename(base.join("moved.txt"), &other).unwrap();
    assert!(at.write(b"x", None).is_err());
    assert_eq!(std::fs::read(&other).unwrap(), b"one");
    // One that is made has the recorded bits, never set-user-id; a name that appeared is left.
    let new = base.join("sub/new.sh");
    let (first, second) = (restore_opened(&new).unwrap(), restore_opened(&new).unwrap());
    assert!(!first.exists());
    first.write(b"new", Some(0o4711)).unwrap();
    assert_eq!(new.metadata().unwrap().permissions().mode() & 0o7777, 0o711);
    assert!(second.write(b"x", None).is_err());
    // Another name of the file is said.
    std::fs::hard_link(&new, base.join("link")).unwrap();
    assert!(restore_opened(&new).unwrap().linked());
    assert!(restore_opened(&base).is_err(), "a folder");
}

#[test]
fn restore_opened_removes_only_the_file_it_opened() {
    use hae_tools::builtin::restore_opened;
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let sub = base.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let file = sub.join("a.txt");
    std::fs::write(&file, "mine").unwrap();
    restore_opened(&file).unwrap().remove().unwrap();
    assert!(!file.exists());
    assert!(restore_opened(&file).unwrap().remove().is_err(), "no file");
    // Another file has the name now.
    std::fs::write(&file, "mine").unwrap();
    let at = restore_opened(&file).unwrap();
    std::fs::rename(&file, sub.join("moved.txt")).unwrap();
    std::fs::write(&file, "theirs").unwrap();
    assert!(at.remove().is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"theirs");
    // A link has it, to the file itself.
    let at = restore_opened(&file).unwrap();
    std::fs::rename(&file, sub.join("moved.txt")).unwrap();
    symlink(sub.join("moved.txt"), &file).unwrap();
    assert!(at.remove().is_err());
    assert!(file.is_symlink());
    // The folder is another one now, reached through a link.
    std::fs::remove_file(&file).unwrap();
    std::fs::rename(sub.join("moved.txt"), &file).unwrap();
    let at = restore_opened(&file).unwrap();
    std::fs::rename(&sub, base.join("away")).unwrap();
    symlink(base.join("away"), &sub).unwrap();
    // The kernel says where the opened file is only when it is opened.
    assert!(at.remove().is_err());
    assert_eq!(std::fs::read(base.join("away/a.txt")).unwrap(), b"theirs");
}
