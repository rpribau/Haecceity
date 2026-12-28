//! T91 (test-RET5, `docs/bugs/T91-round.md`): fix-T90's table marks the LSP sync "fixed here
//! (`read_no_link`; a linked source file gets no diagnostics)". `diagnostics_after_write`
//! canonicalizes the written path by name first, which follows every link, so `read_no_link` only
//! ever sees a path with no link in it. Against `examples/fake_server.rs`, whose diagnostics quote
//! each line holding `ERROR`: a file outside the project (standing for a no-read file) reaches
//! the server's stdin and the model's tool result when the written file, or its folder, became a
//! link after the write. A failing test is a finding, ignored with its number.
#![cfg(unix)]

use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use hae_lsp::{Approve, LspConfig, LspManager, LspServerConfig, LspStatus};
use tokio_util::sync::CancellationToken;

const PLANTED: &str = "T91-PLANTED-LSP";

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

fn config() -> LspConfig {
    let server = LspServerConfig {
        command: Some(fake_command()),
        extensions: Some(vec!["fk".into()]),
        ..Default::default()
    };
    let mut config = LspConfig::default();
    config.servers.insert("fake".into(), server);
    config
}

async fn started(m: &LspManager, root: &Path) {
    std::fs::write(root.join("start.fk"), "").unwrap();
    let _ = m
        .diagnostics_after_write(Path::new("start.fk"), &CancellationToken::new())
        .await;
    let deadline = Instant::now() + Duration::from_secs(60);
    while m.statuses()["fake"] == LspStatus::Starting && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(m.statuses()["fake"], LspStatus::Running);
}

/// The engine wrote `sub/keys.fk` (and `a.fk`) in the project; before its diagnostics, a job of
/// the model replaced the folder `sub` by a link to a folder outside the project, and `a.fk` by a
/// link to a file there. Expected: the outside file is neither sent to the server nor quoted back.
#[tokio::test]
async fn a_written_file_that_became_a_link_is_not_synced_to_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (root, outside) = (base.join("project"), base.join("no-read"));
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keys.fk"), format!("ERROR {PLANTED}\n")).unwrap();
    let m = LspManager::new(config(), &root, approve_all());
    started(&m, &root).await;
    let mut quoted = Vec::new();

    // The folder replaced by a link.
    std::fs::write(root.join("sub/keys.fk"), "fine\n").unwrap();
    std::fs::rename(root.join("sub"), root.join("sub.aside")).unwrap();
    symlink(&outside, root.join("sub")).unwrap();
    let block = m
        .diagnostics_after_write(Path::new("sub/keys.fk"), &CancellationToken::new())
        .await
        .unwrap_or_default();
    eprintln!("T91 LSP, the folder replaced: {block:?}");
    if block.contains(PLANTED) {
        quoted.push("the folder replaced by a link");
    }

    // The file itself replaced by a link.
    std::fs::write(root.join("a.fk"), "fine\n").unwrap();
    std::fs::remove_file(root.join("a.fk")).unwrap();
    symlink(outside.join("keys.fk"), root.join("a.fk")).unwrap();
    let block = m
        .diagnostics_after_write(&root.join("a.fk"), &CancellationToken::new())
        .await
        .unwrap_or_default();
    eprintln!("T91 LSP, the file replaced: {block:?}");
    if block.contains(PLANTED) {
        quoted.push("the file replaced by a link");
    }
    m.shutdown().await;
    assert!(
        quoted.is_empty(),
        "a file outside the project was synced to the server and quoted back: {quoted:?}"
    );
}
