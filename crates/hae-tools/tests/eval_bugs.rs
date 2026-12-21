//! Defects found by the Nemotron eval (docs/bugs/T2-*.md). Ignored until fixed.

mod common;

use common::{Fixture, read};
use hae_tools::ToolError;
use hae_tools::builtin::EditTool;
use serde_json::json;

#[tokio::test]
async fn fuzzy_edit_keeps_indentation_of_matched_lines() {
    // Real Bolt call (eval/results/bolt/py-fix): oldString starts mid-line and has a
    // 5-space indent on its second line; line_trimmed matches the two whole lines.
    let fx = Fixture::new();
    let path = fx.write(
        "textutil.py",
        "def slugify(title):\n    words = find(title)\n    return \"_\".join(words)\n",
    );
    let args = json!({
        "filePath": fx.path("textutil.py"),
        "oldString": "words = find(title)\n     return \"_\".join(words)",
        "newString": "return \"-\".join(find(title.lower()))",
    });
    fx.run(&EditTool, args).await.unwrap();
    assert_eq!(
        read(&path),
        "def slugify(title):\n    return \"-\".join(find(title.lower()))\n"
    );
}

#[tokio::test]
async fn not_found_hint_ignores_unrelated_occurrence_of_new_string() {
    // Real Bolt call (eval/results/bolt/py-fix step 7): "hello-world" only occurs in a docstring.
    let fx = Fixture::new();
    fx.write(
        "textutil.py",
        "def slugify(title):\n    \"\"\"'Hello, World!' -> 'hello-world'\"\"\"\n    return title\n",
    );
    let args = json!({
        "filePath": fx.path("textutil.py"),
        "oldString": "ello_orld",
        "newString": "hello-world",
    });
    match fx.run(&EditTool, args).await {
        Err(ToolError::Failed(msg)) => assert!(!msg.contains("may already be applied"), "{msg}"),
        other => panic!("expected Failed, got {other:?}"),
    }
}
