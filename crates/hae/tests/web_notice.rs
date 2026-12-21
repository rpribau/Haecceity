//! WE9 (docs/design/WEB-ENGINE.md §1.5): the web engine's first-use notice, from the real binary: shown once
//! for a data directory where it was never shown, never again after, and not at all with `web.enabled: false`.

mod common;

use common::*;
use serde_json::json;

const START: &str = "Web tools are on. A search sends your query";

#[tokio::test(flavor = "multi_thread")]
async fn first_use_notice_once() {
    let p = Project::new();
    // `Project::new` marks the notice as seen for every other test; this one starts fresh.
    let marker = p.home.path().join("data/hae/web/notice-shown");
    std::fs::remove_file(&marker).unwrap();
    let server = MockNvidia::start(vec![answer("one"), answer("two")]).await;
    let first = hae(&p, &config(&server, json!({})), &["run", "go"]).await;
    let all = format!("{}{}", first.stdout, first.stderr);
    assert_eq!(all.matches(START).count(), 1, "{all}");
    assert!(marker.exists());
    let second = hae(&p, &config(&server, json!({})), &["run", "go"]).await;
    assert!(!format!("{}{}", second.stdout, second.stderr).contains(START));

    let off = Project::new();
    std::fs::remove_file(off.home.path().join("data/hae/web/notice-shown")).unwrap();
    let server = MockNvidia::start(vec![answer("one")]).await;
    let run = hae(
        &off,
        &config(&server, json!({"web": {"enabled": false}})),
        &["run", "go"],
    )
    .await;
    assert!(!format!("{}{}", run.stdout, run.stderr).contains(START));
}
