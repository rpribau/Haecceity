mod common;

use common::{Fixture, read};
use hae_protocol::keys;
use hae_tools::ToolError;
use hae_tools::builtin::WriteTool;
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
