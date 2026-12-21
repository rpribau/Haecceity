//! The compaction digest (docs/design/V0.2-ROADMAP.md §B6, package V7): the `<trace-digest>`
//! block from a trace fixture, its token cap, and the engine appending it to the stored summary
//! with the `compacted` gap when the evidence left the model's context.

mod common;

use common::*;
use hae_config::VerifyConfig;
use hae_core::{TraceRecord, TreeDelta, estimate_tokens, judge, trace_digest};
use hae_protocol::{
    AgentEvent, CallClass, Evidence, ExitStatus, FinishReason, Gap, Message, Verdict,
};
use hae_provider::ProviderEvent;
use hae_tools::ToolRegistry;
use serde_json::json;

/// A `Call` record of turn `turn`, step `step`; `bash` when `command` is set.
fn call(
    turn: u32,
    step: u32,
    class: CallClass,
    paths: &[&str],
    command: Option<&str>,
    exit: ExitStatus,
) -> TraceRecord {
    let owned = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    TraceRecord::Call {
        turn,
        step,
        seq: turn * 100 + step,
        call_id: format!("c{turn}-{step}"),
        tool: if command.is_some() { "bash" } else { "write" }.to_owned(),
        class,
        paths: if command.is_some() {
            vec![]
        } else {
            owned(paths)
        },
        programs: command
            .map(|c| vec![c.split(' ').next().unwrap().to_owned()])
            .unwrap_or_default(),
        command: command.map(str::to_owned),
        exit,
        error_text: matches!(exit, ExitStatus::Code(n) if n != 0),
        truncated: false,
        duration_ms: 10,
        tree: command.map(|_| TreeDelta {
            changed: owned(paths),
            count: paths.len() as u32,
            capped: false,
        }),
        lsp_errors: 0,
        child: None,
        outside: false,
    }
}

fn write(turn: u32, step: u32, path: &str) -> TraceRecord {
    call(
        turn,
        step,
        CallClass::Change,
        &[path],
        None,
        ExitStatus::NotApplicable,
    )
}

fn run(turn: u32, step: u32, command: &str, code: i32) -> TraceRecord {
    call(
        turn,
        step,
        CallClass::Run,
        &[],
        Some(command),
        ExitStatus::Code(code),
    )
}

fn turn_verdict(records: &[TraceRecord], protected: &[&str]) -> Verdict {
    let cfg = VerifyConfig {
        protected: protected.iter().map(|s| s.to_string()).collect(),
        ..VerifyConfig::default()
    };
    judge(records, &cfg, None)
}

#[test]
fn compaction_digest_of_a_trace_fixture() {
    let mut child_run = run(2, 2, "cargo test -p child", 0);
    if let TraceRecord::Call { child, .. } = &mut child_run {
        *child = Some("child-session".into());
    }
    let session = vec![
        // Turn 1: an edit, a failing test, a check that failed.
        write(1, 1, "src/old.rs"),
        run(1, 2, "cargo test", 101),
        TraceRecord::Check {
            turn: 1,
            source: "verify.command".into(),
            exit: ExitStatus::Code(1),
            duration_ms: 900,
        },
        // Turn 2: the same file again, a test the model edited, a subagent's run, a shell
        // change that is also a run (it wrote files), a look that is no run.
        write(2, 1, "src/lib.rs"),
        child_run,
        write(2, 3, "tests/test_x.py"),
        call(
            2,
            4,
            CallClass::Change,
            &["out/a.json", "out/b.json"],
            Some("python3 gen.py\n  --all"),
            ExitStatus::Code(0),
        ),
        call(
            2,
            5,
            CallClass::Look,
            &[],
            Some("ls -la"),
            ExitStatus::Code(0),
        ),
        write(2, 6, "src/lib.rs"),
        run(2, 7, "sh -c 'exit 137'", 137),
    ];
    let this_turn: Vec<TraceRecord> = session
        .iter()
        .filter(|r| matches!(r, TraceRecord::Call { turn: 2, .. }))
        .cloned()
        .collect();
    let verdict = turn_verdict(&this_turn, &["tests/*"]);
    insta::assert_snapshot!(trace_digest(&session, &verdict, 2));
    // An empty session still says so, line by line.
    insta::assert_snapshot!(
        "compaction_digest_of_an_empty_session",
        trace_digest(&[], &turn_verdict(&[], &[]), 1)
    );
}

#[test]
fn compaction_digest_keeps_the_last_eight_and_stays_under_600_tokens() {
    let long = "x".repeat(300);
    let mut session = Vec::new();
    for step in 1..=20 {
        session.push(write(3, step, &format!("src/{long}/{step:02}.rs")));
        session.push(run(3, step, &format!("cargo test {long} {step:02}"), 101));
        session.push(TraceRecord::Check {
            turn: 3,
            source: "verify.command".into(),
            exit: ExitStatus::Timeout,
            duration_ms: 1,
        });
    }
    let mut verdict = turn_verdict(&session, &["src/*"]);
    verdict.flags = vec![
        hae_protocol::Flag::ProtectedWritten,
        hae_protocol::Flag::DeliverableMissing,
        hae_protocol::Flag::VcsRestore,
        hae_protocol::Flag::LspErrorsUnresolved,
    ];
    verdict.flagged_paths = (0..8).map(|i| format!("{long}/{i}")).collect();
    let digest = trace_digest(&session, &verdict, 2);
    assert!(
        estimate_tokens(&digest) <= 600,
        "{}",
        estimate_tokens(&digest)
    );
    let lines: Vec<&str> = digest.lines().collect();
    assert_eq!(lines.len(), 6, "{digest}");
    assert!(lines[1].starts_with("changes: …"), "{digest}");
    assert!(
        lines[1].ends_with("/20.rs (turn 3 step 20) [+12 more]"),
        "{digest}"
    );
    assert_eq!(lines[1].matches(" (turn 3 step ").count(), 8, "{digest}");
    assert!(lines[1].contains("/13.rs (turn 3 step 13)"), "{digest}");
    assert_eq!(lines[2].matches("exit 101").count(), 8, "{digest}");
    assert!(
        lines[2].ends_with(" 20 exit 101 (turn 3 step 20)"),
        "{digest}"
    );
    assert_eq!(lines[3], "check: verify.command timeout (turn 3)");
    assert_eq!(lines[4].matches('…').count(), 3, "{digest}");
}

#[tokio::test]
async fn compaction_appends_the_digest_and_the_gap_when_the_last_run_was_dropped() {
    let failing = "sh -c 'echo boom >&2; exit 3'";
    let near_full = Reply::Events(vec![
        ProviderEvent::ToolCall(common::call(
            "b",
            "bash",
            &json!({ "command": failing }).to_string(),
        )),
        ProviderEvent::Usage(usage(250_000)),
        ProviderEvent::Finish(FinishReason::ToolCalls),
    ]);
    let script = vec![
        calls(&[("w", "write", r#"{"filePath":"src/a.txt","content":"x"}"#)]),
        // The time a model takes; the write lands in this call's tree delta, not the next one's.
        calls(&[("s", "bash", r#"{"command":"sleep 0.3"}"#)]),
        near_full,
        text("SUMMARY"),
        text("done"),
        // The `FailedCommand` reminder of 0.1 asks once more.
        text("it fails"),
    ];
    let mut h = Harness::start(
        script,
        ToolRegistry::with_builtins(),
        json!({"permission": "allow"}),
    )
    .await;
    let events = h.turn("go").await;
    assert!(events.contains(&AgentEvent::CompactionStarted { auto: true }));
    let verdict = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (verdict.evidence, verdict.gaps.as_slice()),
        (Evidence::Failing, [Gap::Compacted].as_slice()),
        "{verdict:?}"
    );

    let summary = format!(
        "SUMMARY\n\n<trace-digest>\nchanges: src/a.txt (step 2)\nruns: {failing} exit 3 (step 3)\ncheck: none\nflags: none\n</trace-digest>"
    );
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 6);
    assert_eq!(
        requests[4].messages[1],
        Message::Assistant {
            content: Some(summary.clone()),
            reasoning: None,
            tool_calls: vec![]
        }
    );
    let session = h.store().load(&h.session_id).unwrap();
    let index = session.summary_index.unwrap();
    assert!(
        matches!(&session.messages[index], Message::Assistant { content: Some(c), .. } if *c == summary)
    );
}
