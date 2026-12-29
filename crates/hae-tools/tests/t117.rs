//! T117 (test-RT117): the independent retest of fix-T114 by trying to break the stop of a `bash`
//! call (Esc and a Steer drop it, a timeout ends it, a cancel cuts it): processes that leave the
//! session while the stop runs, a stopped member, and processes next to the command that are not
//! its own, which must never be signalled. Every survivor is killed by its pid at the end.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::Fixture;
use hae_tools::Tool;
use hae_tools::builtin::BashTool;
use serde_json::json;

/// Records its pid, then writes for 12 s at most.
const WRITER: &str =
    "echo $$ >> pids; i=0; while [ $i -lt 120 ]; do echo x >> tick; sleep 0.1; i=$((i+1)); done";

fn script(root: &Path, name: &str, body: &str) {
    std::fs::write(root.join(name), body).unwrap();
}

fn pids(root: &Path) -> Vec<i32> {
    let text = std::fs::read_to_string(root.join("pids")).unwrap_or_default();
    text.split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect()
}

/// `true` while `pid` runs (a zombie does not; a stopped process does).
fn runs(pid: i32) -> bool {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

fn kill_all(list: &[i32]) {
    for pid in list {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(*pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
}

async fn started(root: &Path, count: usize) {
    let start = Instant::now();
    while pids(root).len() < count {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{:?}",
            pids(root)
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The recorded pids still running `limit` after the stop began; each is killed.
async fn survivors(root: &Path, limit: Duration) -> Vec<i32> {
    let start = Instant::now();
    loop {
        let alive: Vec<i32> = pids(root).into_iter().filter(|p| runs(*p)).collect();
        if alive.is_empty() || start.elapsed() > limit {
            kill_all(&alive);
            return alive;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Runs `command` and drops the call (Esc, a Steer) once `count` pids are recorded.
async fn dropped(fx: &Fixture, command: &str, count: usize) {
    let call = BashTool.execute(json!({"command": command}), fx.ctx.clone());
    tokio::select! {
        out = call => panic!("ended by itself: {out:?}"),
        () = started(&fx.root, count) => {}
    }
}

/// T117-006: a process that ignores TERM and starts a child into a session of its own every
/// 10 ms. The stop TERMs, then KILLs it after the grace: a child started after the stop's last
/// look and before that KILL has its parent killed under it, has no group, session or parent left
/// that names the command, and goes on. One fork, no daemon: `T114-001`'s limit says a double
/// fork before the first look.
#[tokio::test]
async fn children_a_stubborn_parent_starts_during_the_stop_are_stopped() {
    let mut left = Vec::new();
    for _ in 0..3 {
        let fx = Fixture::new();
        script(&fx.root, "writer.sh", WRITER);
        script(
            &fx.root,
            "forker.sh",
            "trap '' TERM; n=0; while [ $n -lt 150 ]; do \
             perl -MPOSIX -e 'POSIX::setsid(); exec q(sh), q(writer.sh)' & \
             sleep 0.01; n=$((n+1)); done; wait",
        );
        dropped(&fx, "sh forker.sh", 3).await;
        left.extend(survivors(&fx.root, Duration::from_secs(6)).await);
    }
    assert!(left.is_empty(), "outlived the stop: {left:?}");
}

/// T117-006, the second shape: a TERM handler that makes a daemon (fork, `setsid`, fork). The
/// stop's own TERM starts it, after the first look.
#[tokio::test]
async fn a_term_handler_that_makes_a_daemon_is_stopped() {
    let fx = Fixture::new();
    script(&fx.root, "writer.sh", WRITER);
    script(
        &fx.root,
        "stubborn.sh",
        "trap \"perl -MPOSIX -e 'fork and exit; POSIX::setsid(); fork and exit; \
         exec q(sh), q(writer.sh)' &\" TERM; echo $$ >> pids; \
         i=0; while [ $i -lt 120 ]; do sleep 0.05; i=$((i+1)); done",
    );
    dropped(&fx, "sh stubborn.sh", 1).await;
    let left = survivors(&fx.root, Duration::from_secs(6)).await;
    assert!(left.is_empty(), "outlived the stop: {left:?}");
}

/// A member that is stopped (SIGSTOP) is killed with the rest.
#[tokio::test]
async fn a_stopped_member_is_killed() {
    let fx = Fixture::new();
    script(&fx.root, "writer.sh", WRITER);
    script(
        &fx.root,
        "frozen.sh",
        "echo $$ >> pids; kill -STOP $$; sleep 30",
    );
    dropped(&fx, "sh frozen.sh & sh writer.sh & wait", 2).await;
    let left = survivors(&fx.root, Duration::from_secs(6)).await;
    assert!(left.is_empty(), "outlived the stop: {left:?}");
}

/// Processes that are not the command's, with pids next to its own (started just before and just
/// after it), in groups of their own and in this program's group (as an MCP server of the engine
/// is): none is signalled by a dropped call, a cancel or a timeout.
#[tokio::test]
async fn no_process_next_to_the_command_is_signalled() {
    use std::os::unix::process::CommandExt;
    let stranger = |own_group: bool| {
        let mut sleep = std::process::Command::new("/bin/sleep");
        sleep.arg("60");
        if own_group {
            sleep.process_group(0);
        }
        sleep.spawn().unwrap()
    };
    for how in ["dropped", "cancelled", "timed out"] {
        let fx = Fixture::new();
        script(&fx.root, "writer.sh", WRITER);
        let command = "sh writer.sh & sh writer.sh & wait";
        let mut strangers = vec![stranger(true), stranger(false)];
        let call = BashTool.execute(json!({"command": command, "timeout": 2000}), fx.ctx.clone());
        let during = async {
            started(&fx.root, 2).await;
            let after = vec![stranger(true), stranger(false)];
            if how == "cancelled" {
                fx.ctx.cancel.cancel();
            }
            after
        };
        match how {
            "dropped" => {
                tokio::select! {
                    out = call => panic!("ended by itself: {out:?}"),
                    after = during => strangers.extend(after),
                }
            }
            _ => {
                let (_out, after) = tokio::join!(call, during);
                strangers.extend(after);
            }
        }
        let left = survivors(&fx.root, Duration::from_secs(8)).await;
        assert!(
            left.is_empty(),
            "{how}: the command outlived the stop: {left:?}"
        );
        // The stop is over (its 2.5 s bound): every stranger still runs.
        tokio::time::sleep(Duration::from_millis(500)).await;
        for s in &mut strangers {
            assert_eq!(
                s.try_wait().unwrap(),
                None,
                "{how}: a stranger was signalled"
            );
            let _ = s.kill();
            let _ = s.wait();
        }
    }
}
