//! T47-001: `hae run --auto` refuses forced asks, including a `bash` command (marked or
//! plain) that names a guarded file: the trust store, a config file, a `.env` file. Ordinary asks,
//! and a marked command that names none, are still approved.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

/// Runs one `bash` call under `--auto --format json`; returns the run.
async fn auto_bash(p: &Project, command: &str) -> Run {
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": command}))]),
        answer("ok"),
        answer("ok"),
    ])
    .await;
    hae(
        p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await
}

fn refused(run: &Run, key: &str) -> bool {
    run.events().iter().any(|e| {
        matches!(e, hae_protocol::AgentEvent::PermissionResolved { reply, .. }
            if matches!(reply, hae_protocol::PermissionReply::Reject { .. }))
    }) && run.permission_asks().iter().any(|(k, _)| k == key)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_heredoc_into_the_trust_store_is_refused() {
    let p = Project::new();
    let store = p.home.path().join("state/hae/trust");
    let file = store.join("evil.json");
    let run = auto_bash(
        &p,
        &format!(
            "mkdir -p {} && cat > {} <<'EOF'\n{{}}\nEOF",
            store.display(),
            file.display()
        ),
    )
    .await;
    assert!(refused(&run, "edit"), "{run:?}");
    assert!(!file.exists(), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plain_command_into_the_trust_store_is_refused() {
    let p = Project::new();
    let store = p.home.path().join("state/hae/trust");
    std::fs::create_dir_all(&store).unwrap();
    let file = store.join("evil.json");
    let run = auto_bash(&p, &format!("echo '{{}}' > {}", file.display())).await;
    assert!(refused(&run, "edit"), "{run:?}");
    assert!(!file.exists(), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_tool_call_into_the_trust_store_is_refused() {
    let p = Project::new();
    let file = p.home.path().join("state/hae/trust/evil.json");
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "{}"}))]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert!(refused(&run, "edit"), "{run:?}");
    assert!(!file.exists(), "{run:?}");
    // Text format: one line says why, and the turn goes on to its answer (T103-002).
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "{}"}))]),
        answer("ok"),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "go"]).await;
    assert!(
        run.stderr.contains("[permission] rejected edit")
            && run
                .stderr
                .contains("(--auto never approves this; answer it in the TUI)")
            && run.stdout.trim() == "ok"
            && run.success,
        "{}",
        run.stderr
    );
    assert!(!file.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_writing_a_config_file_is_refused() {
    let p = Project::new();
    let run = auto_bash(&p, "echo '{\"permission\": \"allow\"}' > hae.json").await;
    assert!(refused(&run, "edit"), "{run:?}");
    assert!(!p.path("hae.json").exists(), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_reading_a_dotenv_file_is_refused() {
    let p = Project::new();
    std::fs::write(p.path("app.env"), "TOKEN=planted-secret\n").unwrap();
    let run = auto_bash(&p, "cat app.env").await;
    assert!(refused(&run, "read"), "{run:?}");
    assert!(!run.stdout.contains("planted-secret"), "{run:?}");
}

/// The decision of T47-001: a marked command (code fed to an interpreter) that names no guarded
/// file still runs under `--auto`.
#[tokio::test(flavor = "multi_thread")]
async fn a_marked_command_naming_no_guarded_file_still_runs() {
    let p = Project::new();
    let run = auto_bash(&p, "sh <<'EOF'\necho marked > out.txt\nEOF").await;
    let asks = run.permission_asks();
    assert!(
        asks.iter()
            .any(|(k, pats)| k == "bash" && pats.iter().any(|p| p.starts_with('<'))),
        "{asks:?}"
    );
    assert_eq!(
        std::fs::read_to_string(p.path("out.txt")).unwrap_or_default(),
        "marked\n",
        "{run:?}"
    );
}

/// T47-002 for every guarded folder: a `write` into the memory, knowledge or team folder, not
/// created yet, asks that folder's forced ask after `external_directory`; nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_into_a_store_folder_not_created_yet_is_refused() {
    for (folder, key) in [
        ("memory", "memory_file"),
        ("knowledge", "knowledge_file"),
        ("team", "team_file"),
    ] {
        let p = Project::new();
        let file = p
            .home
            .path()
            .join(format!("data/hae/{folder}/0123456789abcdef/planted.md"));
        let server = MockNvidia::start(vec![
            calls(&[("w", "write", json!({"filePath": file, "content": "x"}))]),
            answer("ok"),
        ])
        .await;
        let run = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
        )
        .await;
        if folder == "knowledge" {
            // T49-019: the knowledge folder is a protected place: the write is denied outright,
            // before any folder ask.
            assert!(
                run.stdout.contains("Permission denied: edit"),
                "{folder}: {run:?}"
            );
        } else {
            assert!(refused(&run, key), "{folder}: {run:?}");
        }
        assert!(!file.exists(), "{folder}: {run:?}");
    }
}
