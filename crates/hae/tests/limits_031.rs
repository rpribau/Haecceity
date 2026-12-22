//! 0.3.1 known limits that were plain bugs: `hae run` labels (T51-007).
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

/// A config warning (here a project key that is ignored) is a `[warning]` line, not `[error]`.
#[tokio::test(flavor = "multi_thread")]
async fn a_config_warning_is_printed_as_a_warning() {
    let p = Project::new();
    p.write("hae.jsonc", r#"{"knowledge": {"max_files": 5}}"#);
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let run = hae(&p, &config(&server, json!({})), &["run", "hi"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stderr.contains("[warning] ") && run.stderr.contains("knowledge.max_files"),
        "{run:?}"
    );
    assert!(!run.stderr.contains("[error]"), "{run:?}");
}
