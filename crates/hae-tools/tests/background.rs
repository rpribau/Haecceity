//! Background jobs started by `bash` (`server &`) are stopped by `stop_background_jobs`, which hae
//! calls at exit (T3-008). The registry is process-wide, so these tests take one lock and run in turn.
#![cfg(unix)]

mod common;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::Fixture;
use hae_tools::builtin::{BashTool, stop_background_jobs};
use serde_json::json;

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// Starts `sleep 300` in the background of a `bash` call and returns its pid.
async fn start_job(fx: &Fixture, pidfile: &str) -> String {
    let command = format!(
        "sleep 300 >/dev/null 2>&1 & echo $! > {}",
        fx.path(pidfile).display()
    );
    fx.run(&BashTool, json!({ "command": command }))
        .await
        .unwrap();
    std::fs::read_to_string(fx.path(pidfile))
        .unwrap()
        .trim()
        .to_owned()
}

#[tokio::test]
async fn stop_kills_a_job_left_by_bash() {
    let _serial = SERIAL.lock().await;
    let fx = Fixture::new();
    let pid = start_job(&fx, "bg.pid").await;
    assert!(alive(&pid), "the job did not start");
    stop_background_jobs().await;
    assert!(!alive(&pid), "job {pid} survived stop");
}

/// Jobs from several `bash` calls are all in the registry, not only the last one.
#[tokio::test]
async fn stop_kills_jobs_from_every_call() {
    let _serial = SERIAL.lock().await;
    let fx = Fixture::new();
    let first = start_job(&fx, "first.pid").await;
    let second = start_job(&fx, "second.pid").await;
    stop_background_jobs().await;
    assert!(!alive(&first), "job {first} survived stop");
    assert!(!alive(&second), "job {second} survived stop");
}

/// With no job left, stop does not wait for the grace period.
#[tokio::test]
async fn stop_without_jobs_returns_at_once() {
    let _serial = SERIAL.lock().await;
    let start = Instant::now();
    stop_background_jobs().await;
    assert!(
        start.elapsed() < Duration::from_millis(200),
        "{:?}",
        start.elapsed()
    );
}

/// Stop only signals the groups that `bash` started, never a process it did not start.
#[tokio::test]
async fn stop_leaves_other_processes_alone() {
    let _serial = SERIAL.lock().await;
    let fx = Fixture::new();
    let mut other = Command::new("sleep").arg("300").spawn().unwrap();
    let pid = start_job(&fx, "bg.pid").await;
    stop_background_jobs().await;
    let other_alive = other.try_wait().unwrap().is_none();
    let _ = other.kill();
    let _ = other.wait();
    assert!(!alive(&pid), "job {pid} survived stop");
    assert!(other_alive, "stop killed an unrelated process");
}
