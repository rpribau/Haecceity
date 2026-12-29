mod common;

use std::time::{Duration, Instant};

use common::Fixture;
use hae_protocol::keys;
use hae_tools::builtin::BashTool;
use hae_tools::{OutputLimits, ToolError};
use serde_json::json;

#[tokio::test]
async fn bash_merged_output_and_exit_code() {
    let fx = Fixture::new();
    let out = fx
        .run(
            &BashTool,
            json!({"command": "echo out; echo err 1>&2; exit 3"}),
        )
        .await
        .unwrap();
    assert!(out.output.contains("out\n"), "{}", out.output);
    assert!(out.output.contains("err\n"), "{}", out.output);
    assert_eq!(out.metadata["exit"], 3);
    assert_eq!(out.title, "echo out; echo err 1>&2; exit 3");

    let out = fx
        .run(
            &BashTool,
            json!({"command": "true", "description": "Nothing"}),
        )
        .await
        .unwrap();
    assert_eq!(out.output, "(no output)");
    assert_eq!(out.title, "Nothing");
    assert_eq!(out.metadata["exit"], 0);
}

#[tokio::test]
async fn bash_exit_code_in_output() {
    let fx = Fixture::new();
    let out = fx
        .run(&BashTool, json!({"command": "echo boom; exit 2"}))
        .await
        .unwrap();
    assert_eq!(out.output, "boom\n\n<exit code 2>");
    let out = fx
        .run(&BashTool, json!({"command": "exit 1"}))
        .await
        .unwrap();
    assert_eq!(out.output, "(no output)\n<exit code 1>");
    assert_eq!(out.metadata["exit"], 1);

    let out = fx
        .run(&BashTool, json!({"command": "echo fine"}))
        .await
        .unwrap();
    assert_eq!(out.output, "fine\n");

    let out = fx
        .run(&BashTool, json!({"command": "kill -9 $$"}))
        .await
        .unwrap();
    assert!(
        out.output.ends_with("\n<killed by signal 9>"),
        "{}",
        out.output
    );
}

#[tokio::test]
async fn bash_workdir() {
    let fx = Fixture::new();
    std::fs::create_dir_all(fx.path("sub")).unwrap();
    let out = fx
        .run(&BashTool, json!({"command": "pwd", "workdir": "sub"}))
        .await
        .unwrap();
    assert!(
        out.output.trim_end().ends_with("project/sub"),
        "{}",
        out.output
    );
    assert!(
        fx.run(&BashTool, json!({"command": "pwd", "workdir": "missing"}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn bash_timeout_kills_process_group() {
    let fx = Fixture::new();
    // A distinctive duration so the orphan check below cannot match unrelated processes.
    let command = "echo started; sleep 31.4159 & sleep 31.4159";
    let start = Instant::now();
    let out = fx
        .run(&BashTool, json!({"command": command, "timeout": 500}))
        .await
        .unwrap();
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "{:?}",
        start.elapsed()
    );
    assert!(out.output.starts_with("started\n"), "{}", out.output);
    assert!(
        out.output
            .contains("shell tool terminated command after exceeding timeout 500 ms")
    );
    assert_eq!(out.metadata["timedOut"], true);
    // The timeout note is the last word; no exit or signal line follows it.
    assert!(out.output.ends_with("</shell_metadata>"), "{}", out.output);

    // Killed processes may take a moment to be reaped; a real orphan would live 31 s.
    let mut survivors = String::new();
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let ps = std::process::Command::new("pgrep")
            .args(["-xf", "sleep 31.4159"])
            .output()
            .unwrap();
        survivors = String::from_utf8_lossy(&ps.stdout).into_owned();
        if survivors.is_empty() {
            break;
        }
    }
    assert!(survivors.is_empty(), "orphans left: {survivors}");
}

#[tokio::test]
async fn bash_cancel() {
    let fx = Fixture::new();
    let cancel = fx.ctx.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        cancel.cancel();
    });
    let start = Instant::now();
    let err = fx
        .run(&BashTool, json!({"command": "sleep 27.1828"}))
        .await
        .unwrap_err();
    assert_eq!(err, ToolError::Cancelled);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn bash_tail_truncation() {
    let mut fx = Fixture::new();
    fx.ctx.limits = OutputLimits {
        max_lines: 5,
        max_bytes: 1024,
    };
    let out = fx
        .run(&BashTool, json!({"command": "seq 1 100"}))
        .await
        .unwrap();
    assert!(
        out.output.starts_with("...96 lines truncated...\n\n"),
        "{}",
        out.output
    );
    assert!(
        out.output.ends_with("\n\n97\n98\n99\n100\n"),
        "{}",
        out.output
    );
    assert_eq!(out.metadata["truncated"], true);
}

#[tokio::test]
async fn bash_permission_patterns() {
    let fx = Fixture::new();
    fx.gate.reject.lock().unwrap().push(keys::BASH.into());
    let err = fx
        .run(
            &BashTool,
            json!({"command": "git status && rm -rf x | cat"}),
        )
        .await
        .unwrap_err();
    assert_eq!(err, ToolError::Rejected { feedback: None });
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].permission, keys::BASH);
    assert_eq!(asks[0].patterns, ["git status", "rm -rf x", "cat"]);
    // T10-004: "always" only for allowlisted programs; `rm` is not one.
    assert_eq!(asks[0].always, ["git status *", "cat *"]);
}

/// T21-001: a command that prints far more than the cap is cut to its tail, and the spill file has all of it.
#[tokio::test]
async fn bash_runaway_output_is_cut_to_the_tail_and_saved_in_full() {
    let fx = Fixture::new();
    let out = fx
        .run(
            &BashTool,
            json!({"command": "yes 'a line of output' | head -n 300000"}),
        )
        .await
        .unwrap();
    assert!(
        out.output.starts_with("...") && out.output.contains("truncated..."),
        "{}",
        &out.output[..80]
    );
    assert!(
        out.output.ends_with("a line of output\n"),
        "{}",
        &out.output[out.output.len() - 80..]
    );
    assert_eq!(out.metadata["truncated"], true);
    let preview = out.metadata["output"].as_str().unwrap();
    assert_eq!(preview.chars().count(), 30_000);
    assert!(preview.starts_with("a line of output\n"));
    let marker = "Full output saved to: ";
    let start = out.output.find(marker).unwrap() + marker.len();
    let path = out.output[start..].lines().next().unwrap();
    assert_eq!(std::fs::metadata(path).unwrap().len(), 300_000 * 17);
}

/// CB4: `/tasks` lists what a call left running by its chat; a command that ended leaves nothing.
#[cfg(unix)]
#[tokio::test]
async fn a_background_job_is_listed_with_its_chat_and_first_line() {
    use hae_tools::builtin::{adopt_background_jobs, background_jobs, stop_background_job};
    let mut fx = Fixture::new();
    fx.ctx.session_id = "ses_child".into();
    fx.run(&BashTool, json!({"command": "echo nothing left"}))
        .await
        .unwrap();
    let command = "\n sleep 300 >/dev/null 2>&1 &\necho second";
    fx.run(&BashTool, json!({"command": command}))
        .await
        .unwrap();
    assert!(background_jobs("ses_other", &[]).is_empty());
    assert!(stop_background_job("ses_other", &[], 1).is_none());
    // A subagent's while it runs, and its chat's once it ended, under one number.
    let working = background_jobs("ses_chat", &["ses_child".to_owned()]);
    adopt_background_jobs("ses_child", "ses_chat");
    let jobs = background_jobs("ses_chat", &[]);
    assert_eq!(jobs, working);
    assert!(background_jobs("ses_child", &[]).is_empty());
    let [job] = &jobs[..] else {
        panic!("{jobs:?}");
    };
    assert_eq!(job.number, 1);
    assert_eq!(job.command, "sleep 300 >/dev/null 2>&1 &");
    assert!(job.started.elapsed() < Duration::from_secs(60));
    let (stopped, left) = stop_background_job("ses_chat", &[], 1).unwrap();
    assert_eq!((&stopped, &left[..]), (job, &[][..]));
    assert!(background_jobs("ses_chat", &[]).is_empty());
}
