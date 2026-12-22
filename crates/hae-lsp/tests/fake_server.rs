//! `LspManager` against `examples/fake_server.rs` (built by `cargo test`).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use hae_lsp::{Approve, LspConfig, LspManager, LspServerConfig, LspStatus};
use tokio_util::sync::CancellationToken;

/// `target/<profile>/examples/fake_server`, built by `cargo test`.
fn fake_command() -> Vec<String> {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join("examples").join("fake_server");
    assert!(path.exists(), "build the fake first: {}", path.display());
    vec![path.display().to_string()]
}

fn approve_all() -> Approve {
    Arc::new(|_: &str, _: &[String]| -> BoxFuture<'static, bool> { Box::pin(async { true }) })
}

fn config(mode: &str) -> LspConfig {
    let mut server = LspServerConfig {
        command: Some(fake_command()),
        extensions: Some(vec!["fk".into()]),
        ..Default::default()
    };
    server.env.insert("FAKE_LSP_MODE".into(), mode.into());
    let mut config = LspConfig::default();
    config.servers.insert("fake".into(), server);
    config
}

fn status(m: &LspManager) -> LspStatus {
    m.statuses()["fake"].clone()
}

/// First write starts the server; wait until it leaves `Starting`.
async fn started(m: &LspManager, root: &Path) -> LspStatus {
    std::fs::write(root.join("start.fk"), "").unwrap();
    let none = m
        .diagnostics_after_write(Path::new("start.fk"), &CancellationToken::new())
        .await;
    assert_eq!(none, None, "the starting write gets nothing");
    let deadline = Instant::now() + Duration::from_secs(60);
    while status(m) == LspStatus::Starting && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    status(m)
}

async fn write(m: &LspManager, root: &Path, name: &str, text: &str) -> Option<String> {
    std::fs::write(root.join(name), text).unwrap();
    m.diagnostics_after_write(&root.join(name), &CancellationToken::new())
        .await
}

#[tokio::test]
async fn workspace_configuration_is_answered() {
    // The fake exits before answering `initialize` unless `workspace/configuration` got
    // `[null, null]`.
    let dir = tempfile::tempdir().unwrap();
    let m = LspManager::new(config(""), dir.path(), approve_all());
    assert_eq!(status(&m), LspStatus::Available);
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    m.shutdown().await;
}

#[tokio::test]
async fn errors_are_reported_after_a_write() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("my dir ñ")).unwrap();
    let m = LspManager::new(config(""), dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);

    let text = "fine\nWARN only a warning\n  let x = ERROR one\nNOSEV no severity\nERROR two\n";
    let block = write(&m, dir.path(), "my dir ñ/a.fk", text).await.unwrap();
    assert_eq!(
        block,
        "Errors reported by fake for this file after the edit (fix the ones your change caused):\n\
         <diagnostics file=\"my dir ñ/a.fk\">\n\
         ERROR [3:11] let x = ERROR one\n\
         ERROR [5:1] ERROR two\n\
         </diagnostics>"
    );
    // didChange of the same document: no errors, no block.
    assert_eq!(
        write(&m, dir.path(), "my dir ñ/a.fk", "fixed\n").await,
        None
    );
    let block = write(&m, dir.path(), "my dir ñ/a.fk", "ERROR back\n")
        .await
        .unwrap();
    assert!(block.contains("ERROR [1:1] ERROR back"), "{block}");
    // Not a file this server handles.
    assert_eq!(write(&m, dir.path(), "b.txt", "ERROR").await, None);
    m.shutdown().await;
}

#[tokio::test]
async fn later_publish_within_the_debounce_wins() {
    let dir = tempfile::tempdir().unwrap();
    let m = LspManager::new(config("twice"), dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    let block = write(&m, dir.path(), "a.fk", "ERROR 1\nERROR 2\nERROR 3\n")
        .await
        .unwrap();
    assert_eq!(block.matches("ERROR [").count(), 3, "{block}");
    m.shutdown().await;
}

#[tokio::test]
async fn publish_for_another_version_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let m = LspManager::new(config("stale"), dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    let block = write(&m, dir.path(), "a.fk", "ERROR real\n").await.unwrap();
    assert!(!block.contains("STALE"), "{block}");
    assert!(block.contains("ERROR real"), "{block}");
    m.shutdown().await;
}

#[tokio::test]
async fn no_publish_times_out_at_wait_ms() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config("silent");
    config.wait_ms = 300;
    let m = LspManager::new(config, dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    let t = Instant::now();
    assert_eq!(write(&m, dir.path(), "a.fk", "ERROR\n").await, None);
    let elapsed = t.elapsed();
    assert!(elapsed >= Duration::from_millis(300), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(30), "{elapsed:?}");

    // A cancelled call returns at once.
    m.shutdown().await;
    // (The wait is 60 s here, so "at once" is "not the wait", however busy the host is.)
    let mut config = self::config("silent");
    config.wait_ms = 60_000;
    let m = LspManager::new(config, dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let t = Instant::now();
    let path = dir.path().join("a.fk");
    assert_eq!(m.diagnostics_after_write(&path, &cancel).await, None);
    assert!(t.elapsed() < Duration::from_secs(30), "{:?}", t.elapsed());
    m.shutdown().await;
}

#[tokio::test]
async fn server_crash_marks_it_failed() {
    let dir = tempfile::tempdir().unwrap();
    let m = LspManager::new(config("crash"), dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    assert_eq!(write(&m, dir.path(), "a.fk", "ERROR\n").await, None);
    let failed = LspStatus::Failed {
        error: "server exited".into(),
    };
    // The exit is seen when the reader task runs: wait for the status, not a fixed time.
    let deadline = Instant::now() + Duration::from_secs(60);
    while status(&m) != failed && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(status(&m), failed);
    // Not restarted.
    assert_eq!(write(&m, dir.path(), "a.fk", "ERROR\n").await, None);
    assert_eq!(status(&m), failed);
}

#[tokio::test]
async fn failed_initialize_marks_it_failed() {
    let dir = tempfile::tempdir().unwrap();
    let m = LspManager::new(config("badinit"), dir.path(), approve_all());
    let status = started(&m, dir.path()).await;
    assert_eq!(
        status,
        LspStatus::Failed {
            error: "initialize failed: boom".into()
        }
    );
}

#[tokio::test]
async fn configured_command_is_asked_before_start() {
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let approve: Approve = Arc::new(
        move |id: &str, command: &[String]| -> BoxFuture<'static, bool> {
            seen.lock()
                .unwrap()
                .push((id.to_string(), command.to_vec()));
            Box::pin(async { false })
        },
    );
    let m = LspManager::new(config(""), dir.path(), approve);
    assert_eq!(
        started(&m, dir.path()).await,
        LspStatus::Failed {
            error: "start not approved".into()
        }
    );
    assert_eq!(
        *asked.lock().unwrap(),
        [("fake".to_string(), fake_command())]
    );
}

#[tokio::test]
async fn hidden_env_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let with_report = |hidden: Vec<String>| {
        let mut config = config("");
        config
            .servers
            .get_mut("fake")
            .unwrap()
            .env
            .insert("FAKE_LSP_REPORT_ENV".into(), "HOME".into());
        config.hidden_env = hidden;
        config
    };
    let m = LspManager::new(with_report(vec![]), dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    let block = write(&m, dir.path(), "a.fk", "ok\n").await.unwrap();
    assert!(block.contains("HOME is set"), "{block}");
    m.shutdown().await;

    let m = LspManager::new(with_report(vec!["HOME".into()]), dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    assert_eq!(write(&m, dir.path(), "a.fk", "ok\n").await, None);
    m.shutdown().await;
}

#[tokio::test]
async fn shutdown_kills_a_server_that_ignores_exit() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("pid");
    let mut config = config("hang");
    config
        .servers
        .get_mut("fake")
        .unwrap()
        .env
        .insert("FAKE_LSP_PID".into(), pid_file.display().to_string());
    let m = LspManager::new(config, dir.path(), approve_all());
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(alive());
    let t = Instant::now();
    m.shutdown().await;
    assert!(t.elapsed() < Duration::from_secs(30), "{:?}", t.elapsed());
    assert!(!alive(), "server {pid} still running after shutdown");
    // No restart after shutdown.
    assert_eq!(write(&m, dir.path(), "a.fk", "ERROR\n").await, None);
}

/// T33: `stop` ends one running server (its process is gone) and drops its slot, so the next
/// write of its file type starts it again only after `approve` answers again.
#[tokio::test]
async fn stop_ends_one_server_and_its_next_start_asks_again() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("pid");
    let mut config = config("");
    config
        .servers
        .get_mut("fake")
        .unwrap()
        .env
        .insert("FAKE_LSP_PID".into(), pid_file.display().to_string());
    let asked = Arc::new(Mutex::new(0));
    let seen = asked.clone();
    let approve: Approve = Arc::new(move |_: &str, _: &[String]| -> BoxFuture<'static, bool> {
        *seen.lock().unwrap() += 1;
        Box::pin(async { true })
    });
    let m = LspManager::new(config, dir.path(), approve);
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    assert!(m.stop("fake").await);
    let alive = std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(!alive, "server {pid} still running after stop");
    assert_ne!(status(&m), LspStatus::Running);
    assert!(!m.stop("fake").await, "stopped twice");
    assert_eq!(started(&m, dir.path()).await, LspStatus::Running);
    assert_eq!(*asked.lock().unwrap(), 2, "restarted without asking");
    m.shutdown().await;
}

/// By hand, with `rust-analyzer` on `PATH`:
/// `cargo test -p hae-lsp -- --ignored real_rust_analyzer --nocapture`.
/// Prints the time to the first block and checks the type error is reported.
#[tokio::test]
#[ignore]
async fn real_rust_analyzer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    let source = "pub fn f() -> f64 {\n    let x: f64 = \"a\";\n    x\n}\n";
    std::fs::write(root.join("src/lib.rs"), source).unwrap();
    let config = LspConfig {
        wait_ms: 30_000,
        ..Default::default()
    };
    let m = LspManager::new(config, root, approve_all());
    assert_eq!(
        m.statuses()["rust-analyzer"],
        LspStatus::Available,
        "rust-analyzer not on PATH"
    );

    let path = root.join("src/lib.rs");
    let cancel = CancellationToken::new();
    let t = Instant::now();
    assert_eq!(m.diagnostics_after_write(&path, &cancel).await, None);
    let block = loop {
        assert!(
            t.elapsed() < Duration::from_secs(120),
            "no diagnostics in 120 s"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
        let status = m.statuses()["rust-analyzer"].clone();
        assert!(!matches!(status, LspStatus::Failed { .. }), "{status:?}");
        let call = Instant::now();
        if let Some(block) = m.diagnostics_after_write(&path, &cancel).await {
            eprintln!(
                "call took {:?}; {:?} since the first write",
                call.elapsed(),
                t.elapsed()
            );
            break block;
        }
        eprintln!("no block yet (call took {:?})", call.elapsed());
    };
    eprintln!("{block}");
    assert!(
        block.contains("<diagnostics file=\"src/lib.rs\">"),
        "{block}"
    );
    assert!(block.contains("ERROR [2:"), "{block}");
    assert!(block.contains("mismatched types"), "{block}");
    m.shutdown().await;
}

/// T35-006: `stop` acts only on a `Running` slot. A server whose approval is dropped while it is
/// still starting (approved, process spawned, `initialize` not answered yet: here a wrapper that
/// waits 1 s first) is not stopped (`stop` says false, so no `Error` is sent either) and runs
/// once its start finishes.
#[tokio::test]
async fn t35_stop_during_the_start_stops_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config("");
    let fake = fake_command().join(" ");
    config.servers.get_mut("fake").unwrap().command = Some(vec![
        "sh".into(),
        "-c".into(),
        format!("sleep 30; exec {fake}"),
    ]);
    let m = LspManager::new(config, dir.path(), approve_all());
    std::fs::write(dir.path().join("start.fk"), "").unwrap();
    let _ = m
        .diagnostics_after_write(Path::new("start.fk"), &CancellationToken::new())
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(status(&m), LspStatus::Starting);
    let stopped = m.stop("fake").await;
    let deadline = Instant::now() + Duration::from_secs(60);
    while status(&m) == LspStatus::Starting && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let after = status(&m);
    m.shutdown().await;
    assert!(
        stopped && after != LspStatus::Running,
        "stop said {stopped}; the server is {after:?}"
    );
}
