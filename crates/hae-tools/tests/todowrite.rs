mod common;

use common::Fixture;
use hae_protocol::{Todo, TodoPriority, TodoStatus, keys};
use hae_tools::builtin::TodoWriteTool;
use serde_json::json;

#[tokio::test]
async fn todowrite_replaces_list() {
    let fx = Fixture::new();
    fx.ctx.todos.lock().unwrap().push(Todo {
        content: "stale".into(),
        status: TodoStatus::Pending,
        priority: TodoPriority::Low,
    });
    let todos = json!([
        {"content": "a", "status": "completed", "priority": "high"},
        {"content": "b", "status": "in_progress", "priority": "medium"},
        {"content": "c", "status": "pending", "priority": "low"},
    ]);
    let out = fx
        .run(&TodoWriteTool, json!({"todos": todos}))
        .await
        .unwrap();
    assert_eq!(out.title, "2 todos");
    let parsed: serde_json::Value = serde_json::from_str(&out.output).unwrap();
    assert_eq!(parsed, todos);
    assert!(
        out.output.starts_with("[\n  {\n    \"content\": \"a\""),
        "{}",
        out.output
    );
    let stored = fx.ctx.todos.lock().unwrap().clone();
    assert_eq!(stored.len(), 3);
    assert_eq!(stored[1].content, "b");
    assert_eq!(stored[1].status, TodoStatus::InProgress);
    assert_eq!(fx.gate.permissions(), [keys::TODOWRITE]);
}
