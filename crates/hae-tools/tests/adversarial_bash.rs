//! `bash` under stress: timeouts, background processes, large output, interactive commands,
//! exit codes and process-group cleanup. Unix only (`sh`, `kill`).
#![cfg(unix)]

mod common;

use std::time::{Duration, Instant};

use common::Fixture;
use hae_tools::builtin::BashTool;
use hae_tools::{ToolError, ToolOutput};
use serde_json::json;

async fn bash(fx: &Fixture, command: &str, timeout: Option<u64>) -> Result<ToolOutput, ToolError> {
    fx.run(&BashTool, json!({"command": command, "timeout": timeout}))
        .await
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[tokio::test]
async fn timeout_kills_and_reports() {
    let fx = Fixture::new();
    let start = Instant::now();
    let out = bash(&fx, "echo before; sleep 30; echo NEVER_PRINTED", Some(300))
        .await
        .unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    assert!(
        out.output.contains("before") && !out.output.contains("NEVER_PRINTED"),
        "{}",
        out.output
    );
    assert!(
        out.output.contains("exceeding timeout 300 ms"),
        "{}",
        out.output
    );
    assert_eq!(out.metadata["timedOut"], true);
}

#[tokio::test]
async fn non_zero_exit_keeps_both_streams() {
    let fx = Fixture::new();
    let out = bash(&fx, "echo out; echo err >&2; exit 3", None)
        .await
        .unwrap();
    assert!(
        out.output.contains("out") && out.output.contains("err"),
        "{}",
        out.output
    );
    assert_eq!(out.metadata["exit"], 3);
    let out = bash(&fx, "false", None).await.unwrap();
    assert_eq!(out.output, "(no output)\n<exit code 1>");
    assert_eq!(out.metadata["exit"], 1);
}

#[tokio::test]
async fn interactive_commands_get_eof_instead_of_hanging() {
    let fx = Fixture::new();
    let start = Instant::now();
    let out = bash(
        &fx,
        "read -r name; echo \"got[$name]\"; cat; echo end",
        Some(5000),
    )
    .await
    .unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(
        out.output.contains("got[]") && out.output.contains("end"),
        "{}",
        out.output
    );
}

#[tokio::test]
async fn large_output_is_tail_truncated_with_full_spill() {
    let fx = Fixture::new();
    let out = bash(
        &fx,
        "i=0; while [ $i -lt 30000 ]; do echo line$i; i=$((i+1)); done",
        None,
    )
    .await
    .unwrap();
    assert!(out.output.len() < 60 * 1024, "{}", out.output.len());
    assert!(out.output.contains("line29999"), "tail must be kept");
    assert!(!out.output.contains("line0\n"));
    assert_eq!(out.metadata["truncated"], true);
    let spill = std::fs::read_dir(fx.tmp.path().join("spill"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let full = std::fs::read_to_string(spill).unwrap();
    assert_eq!(full.lines().count(), 30_000);
}

#[tokio::test]
async fn single_huge_line_is_truncated() {
    let fx = Fixture::new();
    let out = bash(&fx, "head -c 300000 /dev/zero | tr '\\0' 'x'", None)
        .await
        .unwrap();
    assert!(out.output.len() < 60 * 1024, "{}", out.output.len());
}

#[tokio::test]
async fn cancel_kills_the_whole_process_group() {
    let fx = Fixture::new();
    let pidfile = fx.path("pid.txt");
    let cancel = fx.ctx.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancel.cancel();
    });
    let start = Instant::now();
    let result = bash(&fx, "sleep 31 & echo $! > pid.txt; wait", None).await;
    assert!(matches!(result, Err(ToolError::Cancelled)), "{result:?}");
    assert!(start.elapsed() < Duration::from_secs(3));
    let pid = std::fs::read_to_string(pidfile).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!alive(&pid), "background child {pid} survived the cancel");
}

#[tokio::test]
async fn timeout_kills_detached_grandchildren_in_the_group() {
    let fx = Fixture::new();
    let out = bash(&fx, "(sleep 32 & echo $! > pid.txt); sleep 30", Some(300))
        .await
        .unwrap();
    assert_eq!(out.metadata["timedOut"], true);
    let pid = std::fs::read_to_string(fx.path("pid.txt")).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!alive(&pid), "grandchild {pid} survived the timeout");
}

/// T1-011: a command that starts a background job holding stdout (`server &`) is reported as
/// a timeout even though the shell exited at once, and the tool blocks for the full timeout
/// (120 s by default) before killing the job.
#[tokio::test]
async fn background_job_does_not_block_until_timeout() {
    let fx = Fixture::new();
    let start = Instant::now();
    let out = bash(&fx, "sleep 20 & echo started", Some(3000))
        .await
        .unwrap();
    let took = start.elapsed();
    assert!(out.output.contains("started"), "{}", out.output);
    assert_eq!(out.metadata["timedOut"], false, "{}", out.output);
    assert!(took < Duration::from_secs(2), "blocked for {took:?}");
}

/// T3-003: sealing starts when the call returns, so output written while it runs is still returned.
#[tokio::test]
async fn output_written_during_the_call_is_returned() {
    let fx = Fixture::new();
    let out = bash(&fx, "echo first; sleep 0.3; echo second", None)
        .await
        .unwrap();
    assert!(out.output.contains("first"), "{}", out.output);
    assert!(out.output.contains("second"), "{}", out.output);
}

/// T3-003: a job that keeps its pipes after the call returns is still running (not SIGPIPEd).
#[tokio::test]
async fn background_job_is_still_running_after_return() {
    let fx = Fixture::new();
    bash(
        &fx,
        &format!(
            "sleep 30 >/dev/null 2>&1 & echo $! > {}",
            fx.path("bg.pid").display()
        ),
        None,
    )
    .await
    .unwrap();
    let pid = std::fs::read_to_string(fx.path("bg.pid")).unwrap();
    let pid = pid.trim().to_owned();
    std::thread::sleep(Duration::from_millis(300));
    let running = alive(&pid);
    let _ = std::process::Command::new("kill").arg(&pid).status();
    assert!(running, "background job {pid} is gone");
}

#[tokio::test]
async fn missing_workdir_is_an_error() {
    let fx = Fixture::new();
    let err = fx
        .run(
            &BashTool,
            json!({"command": "pwd", "workdir": "nope/deeper"}),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("workdir"), "{err}");
}

#[tokio::test]
async fn invalid_utf8_output_is_lossy_not_an_error() {
    let fx = Fixture::new();
    let out = bash(&fx, "printf 'ok \\377\\376 end'", None).await.unwrap();
    assert!(
        out.output.starts_with("ok ") && out.output.ends_with(" end"),
        "{}",
        out.output
    );
}

#[tokio::test]
async fn permission_patterns_split_every_sub_command() {
    let fx = Fixture::new();
    bash(
        &fx,
        "echo a; echo b || echo c && echo d | cat\necho e",
        None,
    )
    .await
    .unwrap();
    let asks = fx.gate.asks();
    assert_eq!(
        asks[0].patterns,
        ["echo a", "echo b", "echo c", "echo d", "cat", "echo e"]
    );
}

/// T1-001 (unit level): a lone `&` separates commands too.
#[tokio::test]
async fn background_operator_splits_permission_patterns() {
    let fx = Fixture::new();
    bash(&fx, "git status & touch x", None).await.unwrap();
    let asks = fx.gate.asks();
    assert_eq!(asks[0].patterns, ["git status", "touch x"]);
}

/// T3-001 at the tool: a quote the shell cannot close is refused, so nothing after it runs.
#[tokio::test]
async fn unterminated_quote_runs_nothing() {
    let fx = Fixture::new();
    let err = bash(&fx, "touch pwned; echo 'a", None).await.unwrap_err();
    assert!(err.to_string().contains("unterminated quote"), "{err}");
    assert!(fx.gate.asks().is_empty());
    assert!(!fx.path("pwned").exists());
}

/// T3-001 at the tool: each quoting form ends where POSIX sh ends it, so the patterns split there.
#[tokio::test]
async fn permission_patterns_follow_posix_quoting() {
    let fx = Fixture::new();
    bash(
        &fx,
        r#"echo "a\\" ; echo $'\'' ; echo 'x"' & echo "b;c""#,
        None,
    )
    .await
    .unwrap();
    let asks = fx.gate.asks();
    assert_eq!(
        asks[0].patterns,
        [
            r#"echo "a\\""#,
            r"echo $'\''",
            r#"echo 'x"'"#,
            r#"echo "b;c""#,
            // T8-004: `\'` in `$'…'` ends the word elsewhere for shells without `$'…'`.
            "<command the permission check cannot parse>"
        ]
    );
}
