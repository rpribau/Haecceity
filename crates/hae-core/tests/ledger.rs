//! Failure ledger (F11): one line of counts per finished turn, nothing when it is off.

mod common;

use common::*;
use hae_core::Ledger;
use serde_json::json;

#[tokio::test]
async fn ledger_gets_one_line_per_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/learn/ledger.jsonl");
    let provider = ScriptedProvider::new(vec![
        calls(&[("a", "echo", r#"{"text": "hi"}"#), ("b", "finish", "{}")]),
        // the failed `finish` call earns a failed-command reminder, so a third step
        text("done"),
        text("done"),
    ]);
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), json!({}));
    deps.ledger = Some(Ledger {
        path: path.clone(),
        mode: "run".into(),
    });
    let mut h = Harness::from_deps(deps, provider, tempfile::tempdir().unwrap()).await;
    h.turn("go").await;
    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert_eq!(line["v"], 2);
    assert_eq!(line["verdict"], "no_change");
    assert_eq!(line["mode"], "run");
    assert_eq!(line["session"], h.session_id.as_str());
    assert_eq!(line["agent"], "build");
    assert_eq!(line["end"], "completed");
    assert_eq!(line["steps"], 3);
    assert_eq!(line["tool_calls"], json!({"echo": 1}));
    assert_eq!(line["tool_errors"], json!({}));
    assert_eq!(line["unknown_tools"], json!(["finish"]));
    assert_eq!(line["reminders"], json!({"failed_command": 1}));
    assert_eq!(line["prompt_tokens"], 150);
    assert_eq!(line["completion_tokens"], 150);
    // The script is used up: a failed turn is recorded too.
    h.turn("again").await;
    let text = std::fs::read_to_string(&path).unwrap();
    let last: serde_json::Value = serde_json::from_str(text.lines().nth(1).unwrap()).unwrap();
    assert_eq!(last["end"], "failed");
}

#[tokio::test]
async fn ledger_off_writes_nothing() {
    let mut h = Harness::start(vec![text("done")], fake_tools(), json!({})).await;
    h.turn("go").await;
    let files: Vec<_> = walk(h.dir.path());
    assert!(
        !files.iter().any(|f| f.ends_with("ledger.jsonl")),
        "{files:?}"
    );
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|e| {
            let path = e.path();
            if path.is_dir() {
                walk(&path)
            } else {
                vec![path.display().to_string()]
            }
        })
        .collect()
}
