//! The rename on first run (`hae_config::legacy`): the old user directories move once, with a
//! line each on stderr, and an old `SENTINEL_*` variable is named in a notice. HOME and every XDG
//! directory are the test's temp dir.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn old_directories_move_once_and_old_variables_are_named() {
    let p = Project::new();
    let home = p.home.path();
    std::fs::remove_dir_all(home.join("data/hae")).unwrap();
    for dir in [
        "config/sentinel",
        "data/sentinel/sessions",
        "state/sentinel/trust",
    ] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    std::fs::write(home.join("config/sentinel/sentinel.jsonc"), "{}").unwrap();

    let run = hae_env(
        &p,
        &json!({}),
        &["extensions"],
        &[("SENTINEL_LOG", "debug")],
    )
    .await;
    assert!(run.success, "{run:?}");
    for moved in ["config/sentinel", "data/sentinel", "state/sentinel"] {
        assert!(
            run.stderr
                .contains(&format!("moved {}", home.join(moved).display())),
            "{run:?}"
        );
        assert!(!home.join(moved).exists());
    }
    assert!(run.stderr.contains("renamed"), "{run:?}");
    assert!(home.join("config/hae/hae.jsonc").is_file());
    assert!(home.join("data/hae/sessions").is_dir() && home.join("state/hae/trust").is_dir());
    assert!(run.stderr.contains("SENTINEL_LOG read as HAE_*"), "{run:?}");

    let again = hae(&p, &json!({}), &["extensions"]).await;
    assert!(again.success, "{again:?}");
    assert!(
        !again.stderr.contains("moved") && !again.stderr.contains("SENTINEL_"),
        "{again:?}"
    );
}
