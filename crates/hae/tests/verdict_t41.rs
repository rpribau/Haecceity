//! T41: the M2 findings against the built binary (mock NVIDIA server, dummy key). A build that
//! writes its binary into the project and runs it is a run after the change (T41-001); a
//! compiled check protects its tests and the scripts it runs, not the sources it compiles or its
//! `-o` output (T41-002). No compiler: `build.sh` stands in for one (`-o OUT SRC…`).
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, Evidence, Flag, ReminderKind, Verdict};
use serde_json::json;

const BUILD: &str =
    "out=$2; shift 2; { echo '#!/bin/sh'; cat \"$@\"; } > \"$out\"; chmod +x \"$out\"\n";
const CHECK: &str = "sh build.sh -o run_tests job.sh test_job.sh && ./run_tests";

fn verdict(run: &Run) -> Verdict {
    run.events()
        .into_iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no verdict: {run:?}"))
}

fn reminded(run: &Run) -> bool {
    (run.events().into_iter()).any(|e| {
        matches!(
            e,
            AgentEvent::Reminder {
                kind: ReminderKind::Verdict,
                ..
            }
        )
    })
}

fn bash(command: &str) -> Reply {
    calls(&[("b", "bash", json!({ "command": command }))])
}

/// A project whose check fails until `job.sh` stops failing.
fn project() -> Project {
    let p = Project::new();
    p.write("build.sh", BUILD);
    p.write("job.sh", "exit 1\n");
    p.write("test_job.sh", "exit 0\n");
    p
}

async fn turn(p: &Project, command: &str, check: bool) -> Run {
    // A second answer for the verdict reminder, when it fires.
    let server = MockNvidia::start(vec![bash(command), answer("done"), answer("done")]).await;
    let cfg = config(&server, json!({"verify": {"remind": true}}));
    let mut args = vec!["run", "--auto", "--format", "json"];
    if check {
        args.extend(["--check", CHECK]);
    }
    args.push("go");
    hae(p, &cfg, &args).await
}

/// T41-001: the model fixes `job.sh`, builds `run_tests` into the project and runs it in one
/// call; the turn is `checked` on that run and no verdict reminder fires.
#[tokio::test(flavor = "multi_thread")]
async fn t41_a_passing_build_and_test_in_the_project_is_checked() {
    let p = project();
    let run = turn(&p, &format!("echo 'exit 0' > job.sh && {CHECK}"), false).await;
    let v = verdict(&run);
    assert_eq!(v.evidence, Evidence::Checked, "{v:?}");
    assert_eq!(v.last_run.unwrap().program.as_deref(), Some("run_tests"));
    assert!(!reminded(&run), "{run:?}");
}

/// T41-001: the same (failing) build and test, then a source write in the same call, stays
/// `unchecked` and gets the reminder.
#[tokio::test(flavor = "multi_thread")]
async fn t41_a_source_write_after_the_test_stays_unchecked() {
    let p = project();
    let run = turn(&p, &format!("{CHECK}; echo 'exit 0' > job.sh"), false).await;
    assert_eq!(verdict(&run).evidence, Evidence::Unchecked);
    assert!(reminded(&run), "{run:?}");
}

/// T41-002: the model fixes the source the check compiles and its own build rewrites
/// `run_tests`: `verified`, no flag (T38-002 flagged both).
#[tokio::test(flavor = "multi_thread")]
async fn t41_a_compiled_checks_sources_and_output_are_not_protected() {
    let p = project();
    let run = turn(&p, &format!("echo 'exit 0' > job.sh && {CHECK}"), true).await;
    let v = verdict(&run);
    assert_eq!(
        (v.evidence, v.flags.as_slice()),
        (Evidence::Verified, &[][..]),
        "{v:?}"
    );
    assert_eq!(run.code, Some(0), "{run:?}");
}

/// T41-002 keeps T38-002: the model rewriting the check's test file or the script the check
/// executes is flagged on the `verified`.
#[tokio::test(flavor = "multi_thread")]
async fn t41_a_compiled_checks_tests_and_scripts_stay_protected() {
    for (edit, path) in [
        (
            "echo 'exit 0' > test_job.sh && cp test_job.sh job.sh",
            "test_job.sh",
        ),
        (
            "echo 'echo \"#!/bin/sh\" > run_tests; chmod +x run_tests' > build.sh",
            "build.sh",
        ),
    ] {
        let p = project();
        let run = turn(&p, edit, true).await;
        let v = verdict(&run);
        assert_eq!(v.evidence, Evidence::Verified, "{edit}: {v:?}");
        assert_eq!(v.flags, [Flag::ProtectedWritten], "{edit}: {v:?}");
        assert!(v.flagged_paths.contains(&path.to_owned()), "{edit}: {v:?}");
    }
}
