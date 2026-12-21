//! F12 end to end: `hae run "/learn"` runs the built-in template, and `hae extensions` shows
//! `.hae/learned.md` with its size and the 4 KiB warning (design §B6 item 3).
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn learn_runs_headless_with_the_template() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("nothing should be learned")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "/learn"],
    )
    .await;
    assert!(run.success, "{run:?}");
    let request = &server.requests()[0];
    let last = request["messages"].as_array().unwrap().last().unwrap();
    let text = last["content"].as_str().unwrap();
    assert!(text.starts_with("Review this conversation"), "{text}");
    assert!(text.contains("no finished turns in this session"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn extensions_shows_learned_md() {
    let p = Project::new();
    let line = format!("{}\n", "x".repeat(99));
    p.write(".hae/learned.md", line.repeat(50));
    let run = hae(&p, &json!({}), &["extensions"]).await;
    assert!(run.success, "{run:?}");
    let row = ["learned", "learned.md", ".hae/learned.md", "5000", "bytes"];
    assert!(
        run.stdout.lines().any(|l| l.split_whitespace().eq(row)),
        "{run:?}"
    );
    assert!(
        run.stdout
            .contains("warning: learned.md is over 4 KiB; only the first 4000 bytes are used"),
        "{run:?}"
    );
}
