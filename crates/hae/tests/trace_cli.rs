//! `hae trace show|replay` (docs/design/V0.2-ROADMAP.md §B1 "Replay"; package V4): no config,
//! no API key, no network.

const BIN: &str = env!("CARGO_BIN_EXE_hae");

/// A trace file of two turns: a change, a look and a run, a subagent call, a verdict, and RETR's note.
const TRACE: &str = r#"{"v":1,"session":"ses_t","model":"m","agent":"build","protocol_version":4,"started_at":0}
{"kind":"turn","turn":1,"ts":0,"child":null}
{"kind":"call","turn":1,"step":1,"seq":1,"call_id":"w","tool":"write","class":"change","paths":["src/a.rs"],"programs":[],"command":null,"exit":"not_applicable","error_text":false,"truncated":false,"duration_ms":0,"tree":null,"lsp_errors":0,"child":null}
{"kind":"call","turn":1,"step":2,"seq":2,"call_id":"l","tool":"bash","class":"look","paths":[],"programs":["ls"],"command":"ls -la","exit":{"code":0},"error_text":true,"truncated":false,"duration_ms":0,"tree":{"changed":[],"count":0,"capped":false},"lsp_errors":0,"child":null}
{"kind":"call","turn":1,"step":3,"seq":3,"call_id":"c","tool":"bash","class":"run","paths":[],"programs":["cargo"],"command":"cargo test\n  --quiet","exit":{"code":101},"error_text":true,"truncated":false,"duration_ms":0,"tree":{"changed":[],"count":0,"capped":false},"lsp_errors":0,"child":"ses_c"}
{"kind":"verdict","turn":1,"end":"completed","verdict":{"evidence":"failing","flags":[],"gaps":[],"last_change":{"seq":1,"step":1,"path":"src/a.rs","program":null,"exit":"not_applicable"},"last_run":{"seq":3,"step":3,"path":null,"program":"cargo","exit":{"code":101}},"check":null,"changed_files":1,"flagged_paths":[],"backoff_ms":0,"tool_timeout_ms":0,"wall_ms":5,"summary":"failing: cargo exited 101 after the change to src/a.rs"}}
{"kind":"turn","turn":2,"ts":0,"child":null}
{"kind":"note","turn":2,"text":"knowledge: 1 hits attached (602 bytes, 3 ms)"}
{"kind":"call","turn":2,"step":1,"seq":4,"call_id":"t","tool":"bash","class":"change","paths":[],"programs":["sh"],"command":"sh gen.sh","exit":"timeout","error_text":true,"truncated":false,"duration_ms":0,"tree":{"changed":["out.txt"],"count":1,"capped":false},"lsp_errors":0,"child":null}
"#;

fn hae(args: &[&str], dir: &std::path::Path) -> std::process::Output {
    assert_cmd::Command::new(BIN)
        .args(args)
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir.join("data"))
        .env_remove("NVIDIA_API_KEY")
        .output()
        .unwrap()
}

fn stdout(out: std::process::Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn show_prints_a_trace_as_a_table_by_session_id_or_path() {
    let dir = tempfile::tempdir().unwrap();
    let traces = dir.path().join("data/hae/traces");
    std::fs::create_dir_all(&traces).unwrap();
    std::fs::write(traces.join("ses_t.jsonl"), TRACE).unwrap();
    let table = "\
turn step class  exit       command or path
1    1    change -          write src/a.rs
1    2    look   0          ls -la
1    3    run    101        [sub] cargo test …
1    verdict  failing: cargo exited 101 after the change to src/a.rs
2    note     knowledge: 1 hits attached (602 bytes, 3 ms)
2    1    change timeout    sh gen.sh
";
    assert_eq!(stdout(hae(&["trace", "show", "ses_t"], dir.path())), table);
    let path = traces.join("ses_t.jsonl");
    let path = path.to_str().unwrap();
    assert_eq!(stdout(hae(&["trace", "show", path], dir.path())), table);
    assert!(
        !hae(&["trace", "show", "ses_none"], dir.path())
            .status
            .success()
    );
}

/// SUBAGENTS §9.3: a `subagent` record is one row, `[sub explore ro 7 steps 41 s]`; an older
/// record without the fields still reads.
#[test]
fn show_prints_a_row_per_subagent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let trace = r#"{"v":1,"session":"ses_t","model":"m","agent":"build","protocol_version":5,"started_at":0}
{"kind":"subagent","turn":1,"step":2,"call_id":"t","session":"ses_c","end":"completed","evidence":"no_change","agent":"explore","read_only":true,"steps":7,"prompt_tokens":1,"completion_tokens":1,"seconds":41}
{"kind":"subagent","turn":1,"step":3,"call_id":"u","session":"ses_d","end":"max_steps","evidence":null,"agent":"re\u001b[31mview"}
{"kind":"subagent","turn":2,"step":1,"call_id":"v","session":"ses_e","end":"completed","evidence":null}
"#;
    std::fs::write(&path, trace).unwrap();
    let table = stdout(hae(&["trace", "show", path.to_str().unwrap()], dir.path()));
    assert_eq!(
        table,
        "\
turn step class  exit       command or path
1    2    task   completed  [sub explore ro 7 steps 41 s]
1    3    task   max_steps  [sub re\\u{1b}[31mview 0 steps 0 s]
2    1    task   completed  [sub subagent 0 steps 0 s]
"
    );
}

/// 0.3.2 RW2 (REWIND.md §6.2): a turn the person went back over is marked and its rows stay.
#[test]
fn show_marks_a_turn_that_left_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let rewind = r#"{"kind":"rewind","turn":1,"from":2,"cut":2,"what":"chat","turns":1,"back":0,"left":0,"ts":1}"#;
    let show = |trace: String| {
        std::fs::write(&path, trace).unwrap();
        stdout(hae(&["trace", "show", path.to_str().unwrap()], dir.path()))
    };
    let whole = show(TRACE.to_owned());
    let table = show(format!("{TRACE}{rewind}\n"));
    assert!(!whole.contains("left the chat"), "{whole}");
    assert_eq!(table.replace("2    left the chat\n", ""), whole);
    assert_eq!(table.matches("left the chat").count(), 1, "{table}");
}

#[test]
fn replay_recomputes_each_turn_from_a_trace_file_or_an_event_stream() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("t.jsonl");
    std::fs::write(&trace, TRACE).unwrap();
    let text = stdout(hae(
        &["trace", "replay", trace.to_str().unwrap()],
        dir.path(),
    ));
    assert_eq!(
        text,
        format!(
            "{0} turn 1: failing: cargo exited 101 after the change to src/a.rs\n\
             {0} turn 2: unchecked: nothing ran after the change to out.txt (step 1)\n",
            trace.display()
        )
    );

    let events = dir.path().join("events.jsonl");
    std::fs::write(
        &events,
        r#"{"type":"session_started","protocol_version":1,"session_id":"s","agent":"build","model":"m"}
{"type":"turn_started"}
{"type":"step_started","step":1}
{"type":"tool_call_started","call":{"id":"w","name":"write","arguments":"{\"filePath\":\"/w/tests/t.py\"}"}}
{"type":"tool_call_finished","call_id":"w","title":"t.py","output":"ok","is_error":false,"metadata":{"filepath":"/w/tests/t.py"}}
not an event
{"type":"turn_finished","reason":{"type":"completed"}}
"#,
    )
    .unwrap();
    let out = hae(
        &[
            "trace",
            "replay",
            "--json",
            "--root",
            "/w",
            "--protected",
            "tests/*",
            events.to_str().unwrap(),
        ],
        dir.path(),
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("1 unreadable lines skipped"),
        "{out:?}"
    );
    let verdict: serde_json::Value = serde_json::from_str(stdout(out).trim()).unwrap();
    assert_eq!(verdict["evidence"], "unchecked");
    assert_eq!(verdict["flags"], serde_json::json!(["protected_written"]));
    assert_eq!(verdict["gaps"], serde_json::json!(["tree_unobserved"]));
    assert_eq!(verdict["last_change"]["path"], "tests/t.py");
}
