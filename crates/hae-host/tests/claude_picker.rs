//! T73: the picker of `claude-subscription` offers the account's live models, never waits for
//! the CLI, and says why when it shows the built-in list. Only the fake CLI ever starts.
mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use hae_host::Host;

fn host(extra: &[(&str, &str)]) -> (tempfile::TempDir, Host) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let script = format!(
        "{}/../hae-provider/tests/fixtures/claude_code/fake_claude.py",
        env!("CARGO_MANIFEST_DIR")
    );
    let claude = bin.join("claude");
    hae_testkit::write_program(
        &claude,
        format!("#!/bin/sh\nexec python3 -I '{script}' \"$@\"\n"),
    )
    .unwrap();
    // T120: macOS checks a new program at its first start (11 to 23 s measured when many are
    // new). Pay that here, so the waits below time the picker and not the system's check.
    // T139-001: Linux may refuse that first start too (`start` retries only that error).
    let warm = hae_testkit::start(|| {
        std::process::Command::new(&claude)
            .arg("--version")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .output()
    })
    .unwrap();
    assert!(warm.status.success(), "the fake CLI does not start");
    let home = dir.path().display().to_string();
    let mut env = BTreeMap::from([
        (
            "CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND".to_owned(),
            claude.display().to_string(),
        ),
        ("HOME".to_owned(), home.clone()),
        ("XDG_CONFIG_HOME".to_owned(), home.clone()),
        ("XDG_DATA_HOME".to_owned(), home.clone()),
        ("XDG_STATE_HOME".to_owned(), home.clone()),
        ("XDG_CACHE_HOME".to_owned(), home),
        (
            "PATH".to_owned(),
            format!("{}:/usr/bin:/bin", bin.display()),
        ),
        ("USER".to_owned(), "tester".to_owned()),
        ("HAE_NO_REAL_CLAUDE".to_owned(), "1".to_owned()),
        (
            "CLAUDE_CODE_OAUTH_TOKEN".to_owned(),
            "sk-ant-oat01-fake".to_owned(),
        ),
    ]);
    env.extend(
        extra
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    );
    let loaded = hae_config::LoadedConfig {
        project_root: dir.path().to_owned(),
        ..Default::default()
    };
    let host = Host::from_parts(
        loaded,
        common::Scripted::new(Vec::new()),
        dir.path().to_owned(),
        Vec::new(),
        dir.path().join("data"),
        None,
    )
    .unwrap()
    .with_claude(&env);
    (dir, host)
}

fn claude_rows(host: &Host) -> Vec<hae_host::ModelChoice> {
    host.models()
        .into_iter()
        .filter(|m| m.provider == hae_config::CLAUDE_SUBSCRIPTION)
        .collect()
}

async fn until(
    host: &Host,
    wanted: impl Fn(&[hae_host::ModelChoice]) -> bool,
) -> Vec<hae_host::ModelChoice> {
    for _ in 0..200 {
        let rows = claude_rows(host);
        if wanted(&rows) {
            return rows;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the picker never changed: {:?}", claude_rows(host));
}

/// The rows of the pinned table.
fn pinned() -> usize {
    hae_provider::claude_code::catalog::picker_routes().len()
}

const NEW: &str =
    r#"[{"value": "opus", "resolvedModel": "claude-opus-9-9", "displayName": "Opus 9.9"}]"#;

#[tokio::test]
async fn a_live_model_the_table_does_not_know_is_offered_after_the_answer() {
    let (_dir, host) = host(&[("FAKE_MODELS", NEW)]);
    let first = claude_rows(&host);
    assert_eq!(
        first.len(),
        pinned(),
        "the pinned table until the handshake answers"
    );
    let rows = until(&host, |rows| rows.iter().any(|m| m.id.contains("opus-9-9"))).await;
    let new = rows.iter().find(|m| m.id.contains("opus-9-9")).unwrap();
    assert_eq!(new.id, "claude-subscription/claude-opus-9-9");
    assert_eq!(new.shown(), "Opus 9.9");
    assert!(
        new.context_window > 0,
        "sized by the rule for an unpinned id"
    );
    assert!(
        rows.iter().any(|m| m.shown() == "Sonnet 5.5"),
        "pinned rows stay"
    );
    assert!(host.claude_routes().iter().any(|r| r == "claude-opus-9-9"));
}

#[tokio::test]
async fn a_signed_out_account_shows_the_built_in_list_and_says_why() {
    let (_dir, host) = host(&[("FAKE_AUTH", r#"{"loggedIn": false}"#)]);
    let _ = claude_rows(&host);
    let rows = until(&host, |rows| rows.first().is_some_and(|m| m.note.is_some())).await;
    assert_eq!(rows.len(), pinned());
    assert_eq!(
        rows[0].note.as_deref(),
        Some("built-in list: Claude Code is signed out")
    );
}

#[tokio::test]
async fn the_first_answer_does_not_wait_for_a_slow_handshake() {
    let (_dir, host) = host(&[("FAKE_MODELS", NEW), ("FAKE_INIT_DELAY", "3")]);
    let started = Instant::now();
    let rows = claude_rows(&host);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the picker waited"
    );
    assert_eq!(rows.len(), pinned());
    assert!(rows.iter().all(|m| m.note.is_none()), "nothing to say yet");
}
