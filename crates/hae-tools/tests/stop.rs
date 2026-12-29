//! T114: stopping a command stops it. Every process writes `tick` while it lives; after the stop its
//! pid is gone (within a bound) and the file stops growing.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::Fixture;
use hae_tools::Tool;
use hae_tools::builtin::{BashTool, stop_background_jobs};
use serde_json::json;

/// A shell loop that records its pid and then writes for as long as it lives (30 s at most).
const WRITER: &str =
    "echo $$ >> pids; i=0; while [ $i -lt 300 ]; do echo x >> tick; sleep 0.1; i=$((i+1)); done";

fn script(root: &Path, name: &str, body: &str) {
    std::fs::write(root.join(name), body).unwrap();
}

/// `true` while `pid` runs (a zombie does not).
fn runs(pid: &str) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

fn pids(root: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join("pids")).unwrap_or_default();
    text.split_whitespace().map(str::to_owned).collect()
}

/// Waits until `count` writers have said their pid.
async fn started(root: &Path, count: usize) {
    let start = Instant::now();
    while pids(root).len() < count {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{:?}",
            pids(root)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn gone(root: &Path) {
    let start = Instant::now();
    loop {
        let alive: Vec<String> = pids(root).into_iter().filter(|p| runs(p)).collect();
        if alive.is_empty() {
            break;
        }
        if start.elapsed() > Duration::from_secs(8) {
            for pid in &alive {
                let _ = std::process::Command::new("kill")
                    .args(["-9", pid])
                    .status();
            }
            panic!("still running: {alive:?}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let size = || std::fs::metadata(root.join("tick")).map_or(0, |m| m.len());
    let before = size();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(size(), before, "something still writes");
}

/// A child and a grandchild that write, the shell waiting for them.
fn family(root: &Path) -> &'static str {
    script(root, "writer.sh", WRITER);
    script(root, "child.sh", "sh writer.sh & sh writer.sh & wait");
    "sh child.sh & wait"
}

/// Runs `command` and drops the call when `count` writers run: what the engine does on Esc, on a
/// Steer and at a session's end (`run.rs`: the cancel arm drops the tool's future).
async fn dropped(fx: &Fixture, command: &str, count: usize) {
    let call = BashTool.execute(json!({"command": command}), fx.ctx.clone());
    tokio::select! {
        out = call => panic!("ended by itself: {out:?}"),
        () = started(&fx.root, count) => {}
    }
}

#[tokio::test]
async fn a_dropped_call_stops_the_whole_tree() {
    let fx = Fixture::new();
    let command = family(&fx.root);
    dropped(&fx, command, 2).await;
    gone(&fx.root).await;
}

#[tokio::test]
async fn a_cancelled_call_stops_the_whole_tree() {
    let fx = Fixture::new();
    let command = family(&fx.root);
    let call = BashTool.execute(json!({"command": command}), fx.ctx.clone());
    let cancel = async {
        started(&fx.root, 2).await;
        fx.ctx.cancel.cancel();
    };
    let (out, ()) = tokio::join!(call, cancel);
    assert_eq!(out.unwrap_err(), hae_tools::ToolError::Cancelled);
    gone(&fx.root).await;
}

#[tokio::test]
async fn a_process_that_ignores_term_is_killed() {
    let fx = Fixture::new();
    script(&fx.root, "stubborn.sh", &format!("trap '' TERM; {WRITER}"));
    dropped(&fx, "trap '' TERM; sh stubborn.sh & wait", 1).await;
    gone(&fx.root).await;
}

/// The job leaves the group and the session while its parent lives: found by parentage.
#[tokio::test]
async fn a_setsid_child_is_stopped() {
    let fx = Fixture::new();
    script(&fx.root, "writer.sh", WRITER);
    dropped(
        &fx,
        "python3 -c 'import os; os.setsid(); os.execvp(\"sh\", [\"sh\", \"writer.sh\"])' & wait",
        1,
    )
    .await;
    gone(&fx.root).await;
}

#[tokio::test]
async fn a_timeout_stops_the_whole_tree() {
    let fx = Fixture::new();
    let command = family(&fx.root);
    let start = Instant::now();
    let out = fx
        .run(&BashTool, json!({"command": command, "timeout": 1500}))
        .await
        .unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(out.metadata["timedOut"], true);
    assert!(!out.output.contains("left its group"), "{}", out.output);
    gone(&fx.root).await;
}

/// Forked twice out of the session, its output sent elsewhere (the pipe kept at 3, which the stop
/// does not read as its own, T117-006): nobody can tell it was the command's, so the person is told.
#[tokio::test]
async fn a_process_that_escaped_is_named() {
    let fx = Fixture::new();
    let command = "python3 -c 'import os,time\nif os.fork(): os._exit(0)\nos.setsid()\nif os.fork(): os._exit(0)\nos.dup2(1,3); n=os.open(\"/dev/null\",2); os.dup2(n,1); os.dup2(n,2)\nopen(\"pids\",\"w\").write(str(os.getpid()))\ntime.sleep(6)' & sleep 20";
    let out = fx
        .run(&BashTool, json!({"command": command, "timeout": 2000}))
        .await
        .unwrap();
    assert!(out.output.contains("left its group"), "{}", out.output);
    for pid in pids(&fx.root) {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid])
            .status();
    }
}

/// `server &` outlives its command and ends with `hae`, with what it started.
#[tokio::test]
async fn background_jobs_stop_with_hae() {
    let fx = Fixture::new();
    script(&fx.root, "writer.sh", WRITER);
    script(&fx.root, "server.sh", "trap '' TERM; sh writer.sh & wait");
    fx.run(
        &BashTool,
        json!({"command": "sh server.sh > /dev/null 2>&1 &"}),
    )
    .await
    .unwrap();
    started(&fx.root, 1).await;
    stop_background_jobs().await;
    gone(&fx.root).await;
}
