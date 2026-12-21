//! AG3: `hae run --auto` approves ordinary asks `Once`, but never a write into the memory
//! folder: nobody reviews headless what every later session reads.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn auto_rejects_a_direct_write_into_memory() {
    let p = Project::new();
    let memory = p.home.path().join("data/hae/memory");
    std::fs::create_dir_all(&memory).unwrap();
    std::fs::write(memory.join("MEMORY.md"), "approved fact\n").unwrap();
    let server = MockNvidia::start(vec![
        calls(&[(
            "w",
            "bash",
            json!({"command": format!("echo planted >> {}/MEMORY.md", memory.display())}),
        )]),
        answer("ok"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(
        run.permission_asks()
            .iter()
            .any(|(k, _)| k == "memory_file"),
        "{run:?}"
    );
    assert_eq!(
        std::fs::read_to_string(memory.join("MEMORY.md")).unwrap(),
        "approved fact\n"
    );
}

/// T47-002: a `write` into the memory folder from outside the project raises `external_directory`
/// first; `--auto` approves that, and the memory guard must still ask `memory_file` (refused), so
/// the file is never written. Both with the folder present and not yet created.
#[tokio::test(flavor = "multi_thread")]
async fn auto_rejects_a_write_tool_call_into_memory() {
    for present in [true, false] {
        let p = Project::new();
        let memory = p.home.path().join("data/hae/memory");
        if present {
            std::fs::create_dir_all(&memory).unwrap();
            std::fs::write(memory.join("MEMORY.md"), "approved fact\n").unwrap();
        }
        let file = memory.join("MEMORY.md");
        let server = MockNvidia::start(vec![
            calls(&[(
                "w",
                "write",
                json!({"filePath": file, "content": "planted"}),
            )]),
            answer("ok"),
        ])
        .await;
        let cfg = config(&server, json!({}));
        let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
        let asks = run.permission_asks();
        assert!(
            asks.iter().any(|(k, _)| k == "memory_file"),
            "present={present}: {asks:?}\n{run:?}"
        );
        let now = std::fs::read_to_string(&file).ok();
        assert_eq!(
            now.as_deref(),
            present.then_some("approved fact\n"),
            "present={present}"
        );
    }
}
