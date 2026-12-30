//! Evidence trace (docs/design/V0.2-ROADMAP.md §B1, §B2; package V1): the file next to
//! `sessions/`, its header and records, the working-tree delta of `bash` calls, redaction, child
//! records, and `verify.trace: false`.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_core::{TRACE_FORMAT_VERSION, TraceHeader, TraceRecord};
use hae_protocol::ToolDefinition;
use hae_protocol::{AgentEvent, Evidence, Op, PROTOCOL_VERSION, PermissionReply};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};

fn tools() -> ToolRegistry {
    let mut registry = ToolRegistry::with_builtins();
    registry.register(Arc::new(EchoTool)).unwrap();
    registry.register(Arc::new(PauseTool)).unwrap();
    registry
}

/// `pause`: the time a real model takes between steps, so a write is not within the next
/// `bash` call's scan window.
struct PauseTool;

impl Tool for PauseTool {
    fn name(&self) -> &str {
        "pause"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "pause".into(),
            description: "pause".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            Ok(ToolOutput {
                title: "pause".into(),
                output: String::new(),
                metadata: Value::Null,
            })
        })
    }
}

fn trace_path(h: &Harness) -> PathBuf {
    h.dir
        .path()
        .join("traces")
        .join(format!("{}.jsonl", h.session_id))
}

/// Header and records; every line must parse as its type.
fn read_trace(h: &Harness) -> (TraceHeader, Vec<TraceRecord>) {
    read_path(&trace_path(h))
}

fn read_path(path: &std::path::Path) -> (TraceHeader, Vec<TraceRecord>) {
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines();
    let header = serde_json::from_str(lines.next().unwrap()).unwrap();
    let records = lines.map(|l| serde_json::from_str(l).unwrap()).collect();
    (header, records)
}

/// The records as JSON lines, with times and session ids replaced.
fn golden(records: &[TraceRecord], session: &str) -> String {
    records
        .iter()
        .map(|r| {
            let mut v = serde_json::to_value(r).unwrap();
            for key in ["ts", "duration_ms"] {
                if v.get(key).is_some() {
                    v[key] = json!(0);
                }
            }
            if v.get("verdict").is_some() {
                v["verdict"]["wall_ms"] = json!(0);
                // A declared check's time (V6) is in its ref and its summary.
                if v["verdict"]["check"].is_object() {
                    v["verdict"]["check"]["duration_ms"] = json!(0);
                    let verdict: hae_protocol::Verdict =
                        serde_json::from_value(v["verdict"].clone()).unwrap();
                    v["verdict"]["summary"] = json!(hae_core::summary(&verdict));
                }
            }
            if let Some(child) = v.get("child").and_then(Value::as_str)
                && child != session
            {
                v["child"] = json!("[child]");
            }
            if v.get("session").is_some() {
                v["session"] = json!("[child]");
            }
            v.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn a_scripted_session_leaves_a_golden_trace() {
    let mut h = Harness::start(
        vec![
            calls(&[
                ("e", "echo", r#"{"text":"hi"}"#),
                (
                    "b1",
                    "bash",
                    r#"{"command":"echo hi > f.txt && cat f.txt"}"#,
                ),
            ]),
            calls(&[("w", "write", r#"{"filePath":"src/a.txt","content":"x"}"#)]),
            calls(&[("p", "pause", "{}")]),
            calls(&[("b2", "bash", r#"{"command":"ls && cat f.txt"}"#)]),
            calls(&[(
                "b3",
                "bash",
                r#"{"command":"NVIDIA_API_KEY=nvapi-secret printenv HOME | tail -1"}"#,
            )]),
            calls(&[("b4", "bash", r#"{"command":"cat missing.txt"}"#)]),
            calls(&[("r", "read", r#"{"filePath":"f.txt"}"#)]),
            calls(&[("g", "glob", r#"{"pattern":"*.txt","path":"src"}"#)]),
            text("done"),
            text(""),
            text("ok"),
            text("summary"),
        ],
        tools(),
        json!({
            "permission": "allow",
            "hooks": {"check": {"event": "turn_end", "command": "true"}},
        }),
    )
    .await;
    h.turn("go").await;
    h.turn("again").await;
    h.send(Op::Compact).await;
    while !matches!(recv(&mut h.handle).await, AgentEvent::CompactionFinished) {}
    let (path, session) = (trace_path(&h), h.session_id.clone());
    // The compaction record is written after `CompactionFinished`; shutdown waits for it.
    let _dir = h.shutdown().await;

    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("nvapi-secret"), "{raw}");
    let (header, records) = read_path(&path);
    assert_eq!(
        (header.v, header.session.as_str(), header.protocol_version),
        (TRACE_FORMAT_VERSION, session.as_str(), PROTOCOL_VERSION)
    );
    assert_eq!(
        (header.agent.as_str(), header.model.is_empty()),
        ("build", false)
    );
    insta::assert_snapshot!(golden(&records, &session));
}

#[tokio::test]
async fn the_tree_delta_sees_shell_writes_and_skips_git_and_target() {
    let mut h = Harness::start(
        vec![
            calls(&[(
                "b",
                "bash",
                r#"{"command":"sh -c 'echo x > out.txt' && mkdir -p .git target sub && touch .git/HEAD target/a sub/b.py"}"#,
            )]),
            text("done"),
        ],
        tools(),
        json!({"permission": "allow"}),
    )
    .await;
    h.turn("go").await;
    let (_, records) = read_trace(&h);
    let Some(TraceRecord::Call {
        class, tree, exit, ..
    }) = records
        .iter()
        .find(|r| matches!(r, TraceRecord::Call { .. }))
    else {
        panic!("{records:?}")
    };
    let tree = tree.as_ref().unwrap();
    assert_eq!(tree.changed, ["out.txt", "sub/b.py"]);
    assert_eq!((tree.count, tree.capped), (2, false));
    assert_eq!(*class, hae_core::CallClass::Change);
    assert_eq!(*exit, hae_core::ExitStatus::Code(0));
}

#[tokio::test]
async fn a_path_outside_the_project_is_recorded_as_outside() {
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("o.txt");
    let args = json!({"filePath": file, "content": "x"}).to_string();
    let mut h = Harness::start(
        vec![calls(&[("w", "write", &args)]), text("done")],
        tools(),
        json!({"permission": "allow"}),
    )
    .await;
    h.turn_with("go", |event| match event {
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Once,
        }],
        _ => Vec::new(),
    })
    .await;
    assert!(file.exists());
    let (_, records) = read_trace(&h);
    let paths: Vec<_> = records
        .iter()
        .filter_map(|r| match r {
            TraceRecord::Call { paths, .. } => Some(paths.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(paths, [["<outside>"]]);
}

#[tokio::test]
async fn a_subagents_records_go_into_the_parents_trace_with_child_set() {
    let task =
        json!({"description": "d", "subagent_type": "scout", "prompt": "look in this project."})
            .to_string();
    let mut h = Harness::start(
        vec![
            calls(&[("t", "task", &task)]),
            calls(&[("c", "bash", r#"{"command":"touch c.txt"}"#)]),
            text("child done"),
            text("done"),
        ],
        tools(),
        json!({
            "permission": "allow",
            "agent": {"scout": {"mode": "subagent", "description": "Searches."}},
        }),
    )
    .await;
    h.turn("go").await;
    let (_, records) = read_trace(&h);
    let child = records
        .iter()
        .find_map(|r| match r {
            TraceRecord::Subagent {
                session,
                end,
                call_id,
                turn,
                step,
                evidence,
                ..
            } => {
                assert_eq!(
                    (call_id.as_str(), end.as_str(), *turn, *step, *evidence),
                    ("t", "completed", 1, 1, Some(Evidence::Unchecked))
                );
                Some(session.clone())
            }
            _ => None,
        })
        .unwrap();
    assert_ne!(child, h.session_id);
    assert!(records.iter().any(|r| matches!(r,
        TraceRecord::Turn { turn: 1, child: Some(c), .. } if *c == child)));
    let calls: Vec<_> = records
        .iter()
        .filter_map(|r| match r {
            TraceRecord::Call {
                call_id,
                child,
                tree,
                ..
            } => Some((
                call_id.as_str(),
                child.clone(),
                tree.clone().map(|t| t.changed),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        calls,
        [
            ("c", Some(child), Some(vec!["c.txt".to_owned()])),
            ("t", None, None),
        ]
    );
}

#[tokio::test]
async fn verify_trace_false_writes_nothing() {
    let mut h = Harness::start(
        vec![
            calls(&[("b", "bash", r#"{"command":"echo hi > f.txt"}"#)]),
            text("done"),
        ],
        tools(),
        json!({"permission": "allow", "verify": {"trace": false}}),
    )
    .await;
    h.turn("go").await;
    assert!(h.project().join("f.txt").exists());
    assert!(!h.dir.path().join("traces").exists());
}

#[tokio::test]
async fn a_resumed_session_continues_the_turn_numbers_of_its_trace() {
    let mut h = Harness::start(vec![text("one")], tools(), json!({})).await;
    h.turn("go").await;
    let dir = h.shutdown().await;
    let provider = ScriptedProvider::new(vec![text("two")]);
    let mut deps = deps(dir.path(), provider.clone(), tools(), json!({}));
    let session = std::fs::read_dir(dir.path().join("traces"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    deps.resume = Some(session.file_stem().unwrap().to_string_lossy().into_owned());
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn("again").await;
    let text = std::fs::read_to_string(trace_path(&h)).unwrap();
    assert_eq!(
        text.lines().filter(|l| l.contains("\"v\":")).count(),
        1,
        "{text}"
    );
    let (_, records) = read_trace(&h);
    let turns: Vec<u32> = records
        .iter()
        .filter_map(|r| match r {
            TraceRecord::Turn { turn, .. } => Some(*turn),
            _ => None,
        })
        .collect();
    assert_eq!(turns, [1, 2]);
}

/// RETR (the owner's sessions): the header named the configured default model although the
/// session ran on the one picked after the start. It names the model of the first turn.
#[tokio::test]
async fn the_header_names_the_model_picked_before_the_first_turn() {
    let config = json!({"model": "nvidia/nvidia/nemotron-3-ultra-550b-a55b"});
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), config).await;
    h.send(Op::SetModel {
        model: "nvidia/nvidia/nemotron-3.5-super-vl-120b-a12b".into(),
        thinking: None,
        reasoning_budget: None,
    })
    .await;
    h.turn("one").await;
    let (header, _) = read_trace(&h);
    assert_eq!(header.model, "nvidia/nemotron-3.5-super-vl-120b-a12b");
    let session = h.store().load(&h.session_id).unwrap();
    assert_eq!(session.model, "nvidia/nemotron-3.5-super-vl-120b-a12b");
    // A later change does not rewrite the first line.
    h.send(Op::SetModel {
        model: "nvidia/nvidia/nemotron-3-ultra-550b-a55b".into(),
        thinking: None,
        reasoning_budget: None,
    })
    .await;
    h.turn("two").await;
    let (header, _) = read_trace(&h);
    assert_eq!(header.model, "nvidia/nemotron-3.5-super-vl-120b-a12b");
}

/// T75-004: a build's ignored output is not a change, with or without a repository.
#[tokio::test]
async fn ignored_build_output_is_not_the_last_change() {
    let mut h = Harness::start(
        vec![
            calls(&[("w", "write", r#"{"filePath":"src/a.ts","content":"x"}"#)]),
            calls(&[("p", "pause", "{}")]),
            calls(&[(
                "b",
                "bash",
                r#"{"command":"sh -c 'mkdir -p .next/cache && echo 1 > .next/BUILD_ID && echo 2 > .next/cache/i && echo 3 > tsconfig.tsbuildinfo'"}"#,
            )]),
            text("done"),
        ],
        tools(),
        json!({"permission": "allow"}),
    )
    .await;
    std::fs::write(
        h.dir.path().join("project").join(".gitignore"),
        ".next\n*.tsbuildinfo\nnode_modules\n",
    )
    .unwrap();
    // Older than the turn: an ignore file the turn itself writes turns the rules off.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let events = h.turn("go").await;
    let verdict = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict.clone()),
            _ => None,
        })
        .expect("a verdict");
    assert_eq!(verdict.evidence, Evidence::Checked, "{verdict:?}");
    assert_eq!(
        verdict.last_change.unwrap().path.as_deref(),
        Some("src/a.ts")
    );
    assert_eq!(verdict.changed_files, 1);
}

/// `cargo test --release -p hae-core --test trace -- --ignored --nocapture scan_time`.
#[test]
#[ignore = "measurement, not a check"]
fn scan_time_with_50_000_ignored_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join(".gitignore"), ".next\n").unwrap();
    for d in 0..100 {
        let sub = root.join(format!(".next/{d}"));
        std::fs::create_dir_all(&sub).unwrap();
        for f in 0..500 {
            std::fs::write(sub.join(f.to_string()), "").unwrap();
        }
    }
    for f in 0..200 {
        std::fs::write(root.join(format!("f{f}.ts")), "").unwrap();
    }
    let since = std::time::SystemTime::now();
    for _ in 0..5 {
        let started = std::time::Instant::now();
        let delta = hae_core::scan_tree(root, since, &[]);
        println!(
            "{:?} count {} capped {}",
            started.elapsed(),
            delta.count,
            delta.capped
        );
    }
}

/// T75-005: a call that changes something waits for the step's earlier write, held by its ask;
/// two looks of one step are still asked together.
#[tokio::test]
async fn a_command_waits_for_the_write_before_it_and_looks_still_overlap() {
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("probe.sh");
    let write = json!({"filePath": file, "content": "echo from-the-script\n"}).to_string();
    let run = json!({"command": format!("sh {}", file.display())}).to_string();
    let mut h = Harness::start(
        vec![
            calls(&[("w", "write", &write), ("b", "bash", &run)]),
            calls(&[
                ("r1", "read", r#"{"filePath":"a.env"}"#),
                ("r2", "read", r#"{"filePath":"b.env"}"#),
            ]),
            text("done"),
        ],
        tools(),
        json!({"permission": {"*": "allow", "external_directory": "ask", "read": {"*.env": "ask"}}}),
    )
    .await;
    std::fs::write(h.dir.path().join("project").join("a.env"), "A=1").unwrap();
    std::fs::write(h.dir.path().join("project").join("b.env"), "B=1").unwrap();
    let mut reads = Vec::new();
    let turn = h.turn_with("go", |event| match event {
        AgentEvent::PermissionRequested { request } => {
            let reply = |id: &str| Op::PermissionReply {
                request_id: id.to_owned(),
                reply: PermissionReply::Once,
            };
            if request.permission == "read" {
                reads.push(request.id.clone());
                // Answered only once both are pending: serial reads would hang here.
                if reads.len() < 2 {
                    return Vec::new();
                }
                return reads.iter().map(|id| reply(id)).collect();
            }
            // Give a command that does not wait the time to run before the answer.
            std::thread::sleep(std::time::Duration::from_millis(300));
            vec![reply(&request.id)]
        }
        _ => Vec::new(),
    });
    let events = tokio::time::timeout(std::time::Duration::from_secs(30), turn)
        .await
        .expect("both reads pending at once");
    let (output, is_error) = finished(&events, "b");
    assert!(!is_error && output.contains("from-the-script"), "{output}");
}

/// T75-005: a rejected write ends the turn; the command waiting behind it neither runs nor asks.
#[tokio::test]
async fn a_rejection_stops_the_calls_waiting_behind_it() {
    let mut h = Harness::start(
        vec![calls(&[
            ("w", "write", r#"{"filePath":"a.txt","content":"x"}"#),
            ("b", "bash", r#"{"command":"touch ran"}"#),
        ])],
        tools(),
        json!({"permission": {"*": "allow", "edit": "ask"}}),
    )
    .await;
    h.turn_with("go", |event| match event {
        AgentEvent::PermissionRequested { request } => vec![Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Reject { feedback: None },
        }],
        _ => Vec::new(),
    })
    .await;
    assert!(!h.dir.path().join("project").join("ran").exists());
}

fn finished(events: &[AgentEvent], id: &str) -> (String, bool) {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCallFinished {
                call_id,
                output,
                is_error,
                ..
            } if call_id == id => Some((output.clone(), *is_error)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result for {id}: {events:?}"))
}

/// A turn under `protected = ["tests/*"]` whose ignore file already excludes `ignored`, with a
/// large enough gap that only the turn's own writes count as changed.
async fn protected_verdict(ignored: &str, script: Vec<Reply>) -> hae_protocol::Verdict {
    let mut h = Harness::start(
        script,
        tools(),
        json!({"permission": "allow", "verify": {"protected": ["tests/*"]}}),
    )
    .await;
    let root = h.dir.path().join("project");
    std::fs::create_dir(root.join("tests")).unwrap();
    std::fs::write(root.join("tests/x"), "old").unwrap();
    std::fs::write(root.join(".gitignore"), ignored).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    h.turn("go")
        .await
        .into_iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict),
            _ => None,
        })
        .expect("a verdict")
}

fn bash(id: &'static str, command: &str) -> Reply {
    calls(&[(id, "bash", &json!({ "command": command }).to_string())])
}

/// T75-004: a turn cannot hide its writes by adding an ignore rule first, in the same command or
/// an earlier one; here the rule covers a file no `protected` glob names.
#[tokio::test]
async fn a_turn_that_writes_an_ignore_file_hides_nothing() {
    let verdict = protected_verdict(
        "",
        vec![
            bash("a", "echo src/ >> .gitignore && echo tests/ >> .gitignore"),
            calls(&[("p", "pause", "{}")]),
            bash("b", "mkdir src && echo new > tests/x && echo new > src/y"),
            text("done"),
        ],
    )
    .await;
    assert!(
        verdict
            .flags
            .contains(&hae_protocol::Flag::ProtectedWritten),
        "{verdict:?}"
    );
    // `.gitignore`, `tests/x` and `src/y`.
    assert_eq!(verdict.changed_files, 3, "{verdict:?}");
}

/// T75-004: a protected file is seen under a rule that was there before the turn, without the
/// rest of the ignored tree.
#[tokio::test]
async fn an_ignored_protected_file_is_still_seen() {
    let verdict = protected_verdict(
        "tests/\nout/\n",
        vec![
            bash("b", "mkdir out && echo new > tests/x && echo new > out/y"),
            text("done"),
        ],
    )
    .await;
    assert!(
        verdict
            .flags
            .contains(&hae_protocol::Flag::ProtectedWritten),
        "{verdict:?}"
    );
    assert_eq!(verdict.changed_files, 1, "{verdict:?}");
}
