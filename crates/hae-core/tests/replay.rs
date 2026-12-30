//! Replay (docs/design/V0.2-ROADMAP.md §B1 "Replay", §C M1; package V4): `Trace::from_events`
//! on stored event streams of protocol 1 and 3, and the verdict recomputed from a trace file
//! equal to the live one.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use hae_config::VerifyConfig;
use hae_core::{Trace, TraceRecord, judge};
use hae_protocol::{AgentEvent, CallClass, Evidence, ExitStatus, Flag, Verdict};
use hae_tools::ToolRegistry;
use serde_json::json;

fn events(lines: &str) -> Vec<AgentEvent> {
    lines
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}")))
        .collect()
}

fn calls_of(records: &[TraceRecord]) -> Vec<(String, CallClass, Vec<String>, ExitStatus)> {
    records
        .iter()
        .filter_map(|r| match r {
            TraceRecord::Call {
                call_id,
                class,
                paths,
                exit,
                ..
            } => Some((call_id.clone(), *class, paths.clone(), *exit)),
            _ => None,
        })
        .collect()
}

/// A protocol-1 stream as `hae run --format json` wrote it for the 0.1 benchmark: a write, a
/// shell write through a heredoc, a look-only `cat`, a run whose exit only the `<exit code N>`
/// line gives, and a call the user rejected.
const PROTOCOL_1: &str = r#"
{"type":"session_started","protocol_version":1,"session_id":"ses_1","agent":"build","model":"m"}
{"type":"turn_started"}
{"type":"step_started","step":1}
{"type":"tool_call_started","call":{"id":"w","name":"write","arguments":"{\"filePath\":\"/app/a.py\",\"content\":\"x\"}"}}
{"type":"tool_call_finished","call_id":"w","title":"a.py","output":"Wrote file successfully.","is_error":false,"metadata":{"filepath":"/app/a.py","exists":false}}
{"type":"step_started","step":2}
{"type":"tool_call_started","call":{"id":"h","name":"bash","arguments":"{\"command\":\"cat > /app/b.txt << 'EOF'\\nif a > c\\nEOF\"}"}}
{"type":"tool_call_finished","call_id":"h","title":"h","output":"(no output)","is_error":false,"metadata":{"output":"","exit":0,"truncated":false,"timedOut":false}}
{"type":"step_started","step":3}
{"type":"tool_call_started","call":{"id":"c","name":"bash","arguments":"{\"command\":\"cat /app/b.txt\"}"}}
{"type":"tool_call_finished","call_id":"c","title":"c","output":"if a > c","is_error":false,"metadata":{"output":"if a > c","exit":0,"truncated":false,"timedOut":false}}
{"type":"step_started","step":4}
{"type":"tool_call_started","call":{"id":"p","name":"bash","arguments":"{\"command\":\"python3 a.py\"}"}}
{"type":"tool_call_finished","call_id":"p","title":"p","output":"Traceback (most recent call last):\nNameError: name 'x' is not defined\n\n<exit code 1>","is_error":false}
{"type":"step_started","step":5}
{"type":"tool_call_started","call":{"id":"r","name":"bash","arguments":"{\"command\":\"rm -rf /app\"}"}}
{"type":"permission_requested","request":{"id":"q","session_id":"ses_1","tool_call_id":"r","permission":"bash","patterns":["rm -rf /app"],"always":[],"metadata":{}}}
{"type":"permission_resolved","request_id":"q","reply":{"type":"reject","feedback":"no"}}
{"type":"tool_call_finished","call_id":"r","title":"bash","output":"no","is_error":true}
{"type":"text_delta","text":"done"}
{"type":"turn_finished","reason":{"type":"completed"}}
"#;

#[test]
fn a_protocol_1_stream_replays_shell_writes_exit_lines_and_rejections() {
    let turns = Trace::from_events(&events(PROTOCOL_1), Some(Path::new("/app")));
    assert_eq!(turns.len(), 1);
    assert_eq!(
        calls_of(&turns[0]),
        [
            (
                "w".into(),
                CallClass::Change,
                vec!["a.py".into()],
                ExitStatus::NotApplicable
            ),
            (
                "h".into(),
                CallClass::Change,
                vec!["b.txt".into()],
                ExitStatus::Code(0)
            ),
            ("c".into(), CallClass::Look, vec![], ExitStatus::Code(0)),
            ("p".into(), CallClass::Run, vec![], ExitStatus::Code(1)),
            ("r".into(), CallClass::Other, vec![], ExitStatus::ToolError),
        ]
    );
    let cfg = VerifyConfig {
        protected: vec!["b.*".into()],
        ..Default::default()
    };
    let verdict = judge(&turns[0], &cfg, None);
    assert_eq!(verdict.evidence, Evidence::Failing, "{verdict:?}");
    assert_eq!(verdict.flags, [Flag::ProtectedWritten]);
    assert_eq!(verdict.flagged_paths, ["b.txt"]);
    assert_eq!(verdict.changed_files, 2);
    assert_eq!(
        verdict.summary,
        "failing: python3 exited 1 after the change to b.txt; flags: protected_written b.txt"
    );
}

/// A protocol-3 stream (0.1.0): a `turn_end` hook and a subagent whose run is the turn's check,
/// over two turns.
const PROTOCOL_3: &str = r#"
{"type":"session_started","protocol_version":3,"session_id":"ses_3","agent":"build","model":"m"}
{"type":"turn_started"}
{"type":"step_started","step":1}
{"type":"tool_call_started","call":{"id":"e","name":"edit","arguments":"{\"filePath\":\"src/lib.rs\"}"}}
{"type":"tool_call_finished","call_id":"e","title":"lib.rs","output":"Edit applied successfully.\n\nLSP errors detected in this file, please fix:\n<diagnostics file=\"src/lib.rs\">\nERROR [3:1] expected `;`\n</diagnostics>","is_error":false,"metadata":{"filepath":"/w/src/lib.rs"}}
{"type":"step_started","step":2}
{"type":"tool_call_started","call":{"id":"t","name":"task","arguments":"{\"prompt\":\"test it\"}"}}
{"type":"subagent","parent_call_id":"t","session_id":"ses_child","agent":"general","event":{"type":"turn_started"}}
{"type":"subagent","parent_call_id":"t","session_id":"ses_child","agent":"general","event":{"type":"step_started","step":1}}
{"type":"subagent","parent_call_id":"t","session_id":"ses_child","agent":"general","event":{"type":"tool_call_started","call":{"id":"k","name":"bash","arguments":"{\"command\":\"cargo test 2>&1\"}"}}}
{"type":"subagent","parent_call_id":"t","session_id":"ses_child","agent":"general","event":{"type":"tool_call_finished","call_id":"k","title":"k","output":"test result: ok","is_error":false,"metadata":{"exit":0,"truncated":true,"timedOut":false}}}
{"type":"subagent","parent_call_id":"t","session_id":"ses_child","agent":"general","event":{"type":"turn_finished","reason":{"type":"completed"}}}
{"type":"tool_call_finished","call_id":"t","title":"task","output":"<task>ok</task>","is_error":false}
{"type":"hook_finished","id":"fmt","event":"turn_end","tool_call_id":null,"exit_code":0,"duration_ms":12,"outcome":"proceed"}
{"type":"turn_finished","reason":{"type":"completed"}}
{"type":"turn_started"}
{"type":"step_started","step":1}
{"type":"reminder","kind":"empty_answer"}
{"type":"compaction_started","auto":true}
{"type":"compaction_finished"}
{"type":"turn_finished","reason":{"type":"completed"}}
"#;

#[test]
fn a_protocol_3_stream_replays_hooks_subagents_reminders_and_compaction() {
    let turns = Trace::from_events(&events(PROTOCOL_3), Some(Path::new("/w")));
    assert_eq!(turns.len(), 2);
    let child = Some("ses_child".to_owned());
    let first = &turns[0];
    assert!(matches!(
        &first[0],
        TraceRecord::Turn {
            turn: 1,
            child: None,
            ..
        }
    ));
    assert!(
        matches!(&first[1], TraceRecord::Call { call_id, lsp_errors: 1, paths, .. }
        if call_id == "e" && paths == &["src/lib.rs"])
    );
    assert!(matches!(&first[2], TraceRecord::Turn { turn: 1, child: c, .. } if *c == child));
    assert!(
        matches!(&first[3], TraceRecord::Call { call_id, class: CallClass::Run, step: 1, child: c, .. }
        if call_id == "k" && *c == child)
    );
    assert!(
        matches!(&first[4], TraceRecord::Subagent { call_id, session, end, step: 2, evidence: None, .. }
        if call_id == "t" && session == "ses_child" && end == "completed")
    );
    assert!(
        matches!(&first[5], TraceRecord::Call { call_id, class: CallClass::Other, step: 2, .. }
        if call_id == "t")
    );
    assert!(
        matches!(&first[6], TraceRecord::Hook { id, event, exit_code: Some(0), step: 2, .. }
        if id == "fmt" && event == "turn_end")
    );
    assert_eq!(first.len(), 7);

    // The child's run is the parent's check; its truncation and its missing verdict are gaps.
    let verdict = judge(first, &VerifyConfig::default(), None);
    assert_eq!(verdict.evidence, Evidence::Checked, "{verdict:?}");
    assert_eq!(verdict.last_run.unwrap().program.as_deref(), Some("cargo"));
    let gaps = serde_json::to_value(&verdict.gaps).unwrap();
    assert_eq!(gaps, json!(["truncated", "subagent_unknown"]));

    assert!(
        matches!(&turns[1][1], TraceRecord::Reminder { reminder, step: 1, .. } if reminder == "empty_answer")
    );
    assert!(matches!(
        &turns[1][2],
        TraceRecord::Compaction {
            auto: true,
            dropped_through_seq: 3,
            ..
        }
    ));
    assert_eq!(
        judge(&turns[1], &VerifyConfig::default(), None).evidence,
        Evidence::NoChange
    );
}

/// The verdicts a trace file holds, and the ones recomputed from its records, with the times
/// only the engine knows zeroed.
fn live_and_replayed(text: &str) -> (Vec<Verdict>, Vec<Verdict>) {
    let records: Vec<TraceRecord> = text
        .lines()
        .skip(1)
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let zero = |mut v: Verdict| {
        (v.backoff_ms, v.wall_ms) = (0, 0);
        v
    };
    let live = (records.iter())
        .filter_map(|r| match r {
            TraceRecord::Verdict {
                verdict,
                child: None,
                ..
            } => Some(zero(verdict.clone())),
            _ => None,
        })
        .collect();
    let replayed = Trace::turns(records)
        .iter()
        .map(|turn| zero(judge(turn, &VerifyConfig::default(), None)))
        .collect();
    (live, replayed)
}

#[test]
fn replaying_the_golden_trace_gives_its_live_verdicts() {
    let snap = include_str!("snapshots/trace__a_scripted_session_leaves_a_golden_trace.snap");
    // The snapshot's body is the trace without its header; give it one.
    let body = snap.splitn(3, "---\n").nth(2).unwrap();
    let (live, replayed) = live_and_replayed(&format!("{{}}\n{body}"));
    assert_eq!(live.len(), 2);
    assert_eq!(replayed, live);
}

/// §C M1, last row: on the trace-file path a plain 10-turn session gives verdicts with no gap,
/// and replaying its file gives the same verdicts; replaying its event stream gives the same
/// classes (with `tree_unobserved` added by `hae trace replay`).
#[tokio::test]
async fn a_ten_turn_session_has_no_gaps_and_replays_to_its_live_verdicts() {
    let mut script = Vec::new();
    for n in 0..10 {
        let file = format!(r#"{{"filePath":"f{n}.txt","content":"x"}}"#);
        match n % 3 {
            // checked: a write, then a program that is not look-only
            0 => script.extend([
                calls(&[("w", "write", &file)]),
                calls(&[("p", "pause", "{}")]),
                calls(&[("r", "bash", r#"{"command":"printenv HOME"}"#)]),
                text("done"),
            ]),
            // unchecked: a write, then only a look
            1 => script.extend([
                calls(&[("w", "write", &file)]),
                calls(&[("l", "bash", r#"{"command":"ls"}"#)]),
                text("done"),
            ]),
            // no_change
            _ => script.push(text("nothing to do")),
        }
    }
    let mut registry = ToolRegistry::with_builtins();
    registry.register(Arc::new(PauseTool)).unwrap();
    let mut h = Harness::start(script, registry, json!({"permission": "allow"})).await;
    let mut stream = Vec::new();
    for _ in 0..10 {
        stream.extend(h.turn("go").await);
    }
    let (project, path) = (
        h.project(),
        h.dir.path().join(format!("traces/{}.jsonl", h.session_id)),
    );
    let _dir = h.shutdown().await;

    let (live, replayed) = live_and_replayed(&std::fs::read_to_string(path).unwrap());
    assert_eq!(live.len(), 10);
    assert!(live.iter().all(|v| v.gaps.is_empty()), "{live:#?}");
    assert_eq!(replayed, live);
    let classes = |v: &[Verdict]| v.iter().map(|v| v.evidence).collect::<Vec<_>>();
    assert_eq!(
        classes(&live)[..3],
        [Evidence::Checked, Evidence::Unchecked, Evidence::NoChange]
    );
    let from_events: Vec<Verdict> = Trace::from_events(&stream, Some(&project))
        .iter()
        .map(|t| judge(t, &VerifyConfig::default(), None))
        .collect();
    assert_eq!(classes(&from_events), classes(&live));
}

/// `pause`: the time a real model takes between steps, so a write is not within the next
/// `bash` call's scan window.
struct PauseTool;

impl hae_tools::Tool for PauseTool {
    fn name(&self) -> &str {
        "pause"
    }

    fn definition(&self) -> hae_protocol::ToolDefinition {
        hae_protocol::ToolDefinition {
            name: "pause".into(),
            description: "pause".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(
        &self,
        _: serde_json::Value,
        _: hae_tools::ToolContext,
    ) -> futures::future::BoxFuture<'_, Result<hae_tools::ToolOutput, hae_tools::ToolError>> {
        Box::pin(async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            Ok(hae_tools::ToolOutput {
                title: "pause".into(),
                output: String::new(),
                metadata: serde_json::Value::Null,
            })
        })
    }
}

/// SUBAGENTS SA2 (§4.5): a replayed stream reads `read_only` from the `task` call's record, so a
/// read-only child that changed nothing is no gap and no outside effect, as in the live verdict.
#[test]
fn a_replayed_read_only_child_leaves_no_gap() {
    let stream = |read_only: bool| {
        format!(
            r#"{{"type":"turn_started"}}
{{"type":"step_started","step":1}}
{{"type":"tool_call_started","call":{{"id":"t","name":"task","arguments":"{{}}"}}}}
{{"type":"subagent","parent_call_id":"t","session_id":"ses_c","agent":"explore","event":{{"type":"turn_started"}}}}
{{"type":"subagent","parent_call_id":"t","session_id":"ses_c","agent":"explore","event":{{"type":"turn_verdict","verdict":{{"evidence":"no_change","flags":[],"gaps":[],"last_change":null,"last_run":null,"check":null,"changed_files":0,"flagged_paths":[],"backoff_ms":0,"tool_timeout_ms":0,"wall_ms":1,"summary":"no_change"}}}}}}
{{"type":"subagent","parent_call_id":"t","session_id":"ses_c","agent":"explore","event":{{"type":"turn_finished","reason":{{"type":"completed"}}}}}}
{{"type":"tool_call_finished","call_id":"t","title":"explore: x","output":"<task>","is_error":false,"metadata":{{"children":[{{"session":"ses_c","read_only":{read_only}}}]}}}}
{{"type":"turn_finished","reason":{{"type":"completed"}}}}
"#
        )
    };
    for (read_only, gaps, outside) in [
        (true, json!([]), json!([])),
        (false, json!(["subagent_unknown"]), json!(["task"])),
    ] {
        let turns = Trace::from_events(&events(&stream(read_only)), None);
        let verdict = judge(&turns[0], &VerifyConfig::default(), None);
        assert_eq!(
            serde_json::to_value(&verdict.gaps).unwrap(),
            gaps,
            "{verdict:?}"
        );
        assert_eq!(
            serde_json::to_value(&verdict.outside_calls).unwrap(),
            outside,
            "{verdict:?}"
        );
    }
}
