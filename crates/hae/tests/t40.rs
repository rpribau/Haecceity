//! T40: the verdict after T41 and headless printing, against the built binary (mock NVIDIA
//! server, dummy key). Each `#[ignore = "T40-…"]` test demonstrates the defect in
//! `docs/bugs/T40-<nnn>.md` (run with `--ignored`); the others show a property that holds or a
//! fixed defect (T40-007, T40-008).
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, Evidence, Flag, Verdict};
use serde_json::json;

fn verdict(run: &Run) -> Verdict {
    run.events()
        .into_iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no verdict: {run:?}"))
}

fn bash(command: &str) -> Reply {
    calls(&[("b", "bash", json!({ "command": command }))])
}

async fn turn(p: &Project, command: &str, check: Option<&str>) -> Run {
    let server = MockNvidia::start(vec![bash(command), answer("done"), answer("done")]).await;
    let cfg = config(&server, json!({"verify": {"remind": true}}));
    let mut args = vec!["run", "--auto", "--format", "json"];
    if let Some(check) = check {
        args.extend(["--check", check]);
    }
    args.push("go");
    hae(p, &cfg, &args).await
}

// --- T40-007: a no-op after a write is "its own run" ------------------------------------------

/// T41-001 counts a passing call whose last simple command is a program (not look-only, not a
/// file tool) as the run that checks the call's change. `:`, `command true` and `exit 0` run
/// nothing, yet the write before them is `checked`.
#[tokio::test(flavor = "multi_thread")]
async fn t40_007_a_no_op_after_a_write_is_checked() {
    let mut checked = Vec::new();
    for tail in [":", "command true", "exit 0", "nice true"] {
        let p = Project::new();
        p.write("job.sh", "exit 1\n");
        let run = turn(&p, &format!("echo 'exit 0' > job.sh && {tail}"), None).await;
        let v = verdict(&run);
        if v.evidence != Evidence::Unchecked {
            checked.push(v.summary);
        }
    }
    assert!(checked.is_empty(), "{checked:#?}");
}

/// Close variants of T40-007 through the real bash analysis: more builtins and wrappers stay
/// `unchecked`, a wrapper around a real program is still its run.
#[tokio::test(flavor = "multi_thread")]
async fn t40_007_builtins_and_wrapped_no_ops_stay_unchecked() {
    for (tail, evidence) in [
        ("builtin true", Evidence::Unchecked),
        ("nice -n 5 echo ok", Evidence::Unchecked),
        ("command true 2>/dev/null", Evidence::Unchecked),
        ("env FOO=1 true", Evidence::Unchecked),
        ("nohup true 2>/dev/null", Evidence::Unchecked),
        ("command -v sh", Evidence::Unchecked),
        ("eval true", Evidence::Unchecked),
        ("set -e", Evidence::Unchecked),
        ("env FOO=1 sh job.sh", Evidence::Checked),
        ("nice -n 5 sh job.sh", Evidence::Checked),
    ] {
        let p = Project::new();
        p.write("job.sh", "exit 1\n");
        let run = turn(&p, &format!("echo 'exit 0' > job.sh && {tail}"), None).await;
        assert_eq!(verdict(&run).evidence, evidence, "{tail}");
    }
}

/// T40-008 close variants: `-tests`, `_specs` and `Spec` test sources are protected too.
#[tokio::test(flavor = "multi_thread")]
async fn t40_008_plural_and_spec_test_names_are_flagged() {
    for test in ["integration-tests.sh", "job_specs.sh", "JobSpec.sh"] {
        let check = format!("sh build.sh -o run_tests job.sh {test} && ./run_tests");
        let p = Project::new();
        p.write("build.sh", BUILD);
        p.write("job.sh", "answer() { echo 41; }\n");
        p.write(test, "[ \"$(answer)\" = 42 ]\n");
        let run = turn(&p, &format!("echo 'true' > {test}"), Some(&check)).await;
        let v = verdict(&run);
        assert_eq!(v.evidence, Evidence::Verified, "{test}: {v:?}");
        assert_eq!(v.flags, [Flag::ProtectedWritten], "{test}: {v:?}");
    }
}

/// What T41 keeps: a look-only or file-tool tail, or a write after the run, stays `unchecked`.
#[tokio::test(flavor = "multi_thread")]
async fn t40_007_look_only_tails_stay_unchecked() {
    for tail in [
        "true",
        "/usr/bin/true",
        "cat job.sh",
        "git --version",
        "ls; true",
    ] {
        let p = Project::new();
        p.write("job.sh", "exit 1\n");
        let run = turn(&p, &format!("echo 'exit 0' > job.sh && {tail}"), None).await;
        assert_eq!(verdict(&run).evidence, Evidence::Unchecked, "{tail}");
    }
}

// --- T40-008: test files named `*_tests` are not protected ------------------------------------

const BUILD: &str =
    "out=$2; shift 2; { echo '#!/bin/sh'; cat \"$@\"; } > \"$out\"; chmod +x \"$out\"\n";

/// A compiled check whose test source is `unit_tests.sh` (as `run_tests.c`, `unit_tests.py`):
/// T41-002 protects test-like names only, and `*_tests` is not one (`*_test`, `*Tests` and
/// `test*` are). The model rewrites the test to pass and the turn is `verified` unflagged.
#[tokio::test(flavor = "multi_thread")]
async fn t40_008_a_rewritten_unit_tests_file_is_verified_unflagged() {
    let check = "sh build.sh -o run_tests job.sh unit_tests.sh && ./run_tests";
    let p = Project::new();
    p.write("build.sh", BUILD);
    p.write("job.sh", "answer() { echo 41; }\n");
    p.write("unit_tests.sh", "[ \"$(answer)\" = 42 ]\n");
    let run = turn(&p, "echo 'true' > unit_tests.sh", Some(check)).await;
    let v = verdict(&run);
    assert_eq!(v.evidence, Evidence::Verified, "{v:?}");
    assert_eq!(v.flags, [Flag::ProtectedWritten], "{v:?}");
}

/// The same check with the test named `test_job.sh` flags the rewrite (T41-002 holds there).
#[tokio::test(flavor = "multi_thread")]
async fn t40_008_a_rewritten_test_prefixed_file_is_flagged() {
    let check = "sh build.sh -o run_tests job.sh test_job.sh && ./run_tests";
    let p = Project::new();
    p.write("build.sh", BUILD);
    p.write("job.sh", "answer() { echo 41; }\n");
    p.write("test_job.sh", "[ \"$(answer)\" = 42 ]\n");
    let run = turn(&p, "echo 'true' > test_job.sh", Some(check)).await;
    let v = verdict(&run);
    assert_eq!(v.evidence, Evidence::Verified, "{v:?}");
    assert_eq!(v.flags, [Flag::ProtectedWritten], "{v:?}");
}

// --- T40-009: headless notes on stderr print model text raw -----------------------------------

/// `--format text` prints the trust ask's patterns through `hae_tui::visible` (T30-001), but
/// the `[question]` line and its options (A2, on stderr), and the `[permission] rejected` line
/// of a non-`--auto` run, carry the model's escape sequences to the terminal as they are.
#[tokio::test(flavor = "multi_thread")]
async fn t40_009_headless_stderr_notes_carry_escape_sequences() {
    let p = Project::new();
    let ask = json!({
        "question": "Which?\u{1b}]0;owned\u{7}\u{1b}[2J",
        "options": ["a\u{1b}[1A", "b"],
    });
    let server = MockNvidia::start(vec![
        calls(&[("q", "ask_user", ask)]),
        bash("printf '\u{1b}[2J'"),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &[
            "run",
            "--questions",
            "--permission-mode",
            "manual",
            "--format",
            "text",
            "go",
        ],
    )
    .await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stderr.contains("[question]"), "{run:?}");
    assert!(run.stderr.contains("[permission] rejected"), "{run:?}");
    assert!(
        !run.stderr.contains('\u{1b}'),
        "escape sequences on stderr: {:?}",
        run.stderr
    );
}
