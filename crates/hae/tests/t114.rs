//! T114: no command outlives `hae`, whether a turn ends it or a signal does.
#![cfg(unix)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

async fn still(tick: &std::path::Path) {
    let size = || std::fs::metadata(tick).unwrap().len();
    let start = Instant::now();
    loop {
        let before = size();
        tokio::time::sleep(Duration::from_millis(400)).await;
        if size() == before {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "still writing");
    }
}

/// `hae run`, from the parent of a command's shell up. On macOS that parent is `hae`; on Linux
/// it is the isolation's supervisor, which blocks every signal, under the process that waits for
/// it, under `hae` (T115-008).
fn hae_above(shell_parent: &str) -> String {
    let mut pid = shell_parent.to_owned();
    for _ in 0..4 {
        let out = std::process::Command::new("ps")
            .args(["-ww", "-o", "ppid=,command=", "-p", &pid])
            .output()
            .unwrap();
        let line = String::from_utf8_lossy(&out.stdout);
        let (parent, command) = line.trim().split_once(' ').expect("the process is there");
        if command.trim_start().starts_with(&format!("{BIN} run")) {
            return pid;
        }
        pid = parent.to_owned();
    }
    panic!("no `hae run` above {shell_parent}");
}

/// The writer ends by itself after 30 s, so a failure leaves nothing behind.
const WRITER: &str = "i=0; while [ $i -lt 600 ]; do echo x >> tick; sleep 0.05; i=$((i+1)); done";

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_to_hae_stops_the_running_command() {
    for signal in ["TERM", "INT", "HUP"] {
        let p = Project::new();
        p.write("writer.sh", WRITER);
        let command = "echo $PPID > haepid; sh writer.sh & wait";
        let server = MockNvidia::start(vec![
            calls(&[("b", "bash", json!({ "command": command }))]),
            answer("done"),
        ])
        .await;
        let config = config(&server, json!({}));
        let run = hae(&p, &config, &["run", "--auto", "go"]);
        let end = async {
            let (tick, pid) = (p.dir.join("tick"), p.dir.join("haepid"));
            while !tick.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let pid = hae_above(std::fs::read_to_string(pid).unwrap().trim());
            let sent = std::process::Command::new("kill")
                .args([&format!("-{signal}"), pid.trim()])
                .status()
                .unwrap();
            assert!(sent.success(), "{signal}");
        };
        let (run, ()) = tokio::join!(run, end);
        assert!(run.turn_end().is_none(), "{run:?}");
        still(&p.dir.join("tick")).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_background_job_ends_with_hae_run() {
    let p = Project::new();
    p.write("writer.sh", WRITER);
    let command = "sh writer.sh > /dev/null 2>&1 & sleep 0.3";
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({ "command": command }))]),
        answer("done"),
    ])
    .await;
    hae(&p, &config(&server, json!({})), &["run", "--auto", "go"]).await;
    still(&p.dir.join("tick")).await;
}
