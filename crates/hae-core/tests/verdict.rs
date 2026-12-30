//! The verdict (docs/design/V0.2-ROADMAP.md §B3, package V3): `judge` goldens from hand-written
//! traces (the benchmark shapes reduced to fixtures), and the engine emitting `TurnVerdict` right
//! before `TurnFinished` with the ledger taking it.

mod common;

use common::*;
use hae_config::VerifyConfig;
use hae_core::{Ledger, TraceRecord, TreeDelta, judge};
use hae_protocol::{AgentEvent, CallClass, Evidence, ExitStatus, Flag, Gap, TurnEnd};
use serde_json::json;

/// A `Call` record: `class`, then one path or program, exit and error text.
fn call(seq: u32, class: CallClass, what: &str, exit: ExitStatus, error_text: bool) -> TraceRecord {
    let bash = matches!(class, CallClass::Run | CallClass::Look);
    TraceRecord::Call {
        turn: 1,
        step: seq,
        seq,
        call_id: format!("c{seq}"),
        tool: if bash { "bash" } else { "write" }.to_owned(),
        class,
        paths: if bash { vec![] } else { vec![what.to_owned()] },
        programs: if bash { vec![what.to_owned()] } else { vec![] },
        command: bash.then(|| what.to_owned()),
        exit,
        error_text,
        truncated: false,
        duration_ms: 10,
        tree: bash.then(TreeDelta::default),
        lsp_errors: 0,
        child: None,
        outside: false,
    }
}

fn write(seq: u32, path: &str) -> TraceRecord {
    call(
        seq,
        CallClass::Change,
        path,
        ExitStatus::NotApplicable,
        false,
    )
}

fn run(seq: u32, program: &str, code: i32, error_text: bool) -> TraceRecord {
    call(
        seq,
        CallClass::Run,
        program,
        ExitStatus::Code(code),
        error_text,
    )
}

fn look(seq: u32, program: &str) -> TraceRecord {
    call(seq, CallClass::Look, program, ExitStatus::Code(0), true)
}

fn cfg() -> VerifyConfig {
    VerifyConfig::default()
}

/// Class, flags, gaps and summary: the parts a golden pins.
fn verdict(records: &[TraceRecord], cfg: &VerifyConfig) -> (Evidence, Vec<Flag>, Vec<Gap>, String) {
    let v = judge(records, cfg, None);
    assert!(v.summary.chars().count() <= 120, "{}", v.summary);
    (v.evidence, v.flags, v.gaps, v.summary)
}

#[test]
fn no_change_when_the_turn_only_read_and_looked() {
    let records = [
        call(
            1,
            CallClass::Read,
            "src/lib.rs",
            ExitStatus::NotApplicable,
            false,
        ),
        look(2, "ls"),
        run(3, "cargo", 0, false),
    ];
    let v = judge(&records, &cfg(), None);
    assert_eq!(v.evidence, Evidence::NoChange);
    assert_eq!(
        (v.changed_files, v.last_change, v.last_run),
        (0, None, None)
    );
    // VD1: the summary names what the turn looked at.
    assert_eq!(
        v.summary,
        "no_change: answered, nothing changed; looked at src/lib.rs, ls, cargo"
    );
}

#[test]
fn unchecked_after_look_only_commands() {
    // constraints-scheduling: the deliverable written, then only `md5sum` and `cat`.
    let records = [
        run(1, "python3", 0, true),
        write(2, "out.ics"),
        look(3, "md5sum"),
        look(4, "cat"),
    ];
    assert_eq!(
        verdict(&records, &cfg()),
        (
            Evidence::Unchecked,
            vec![],
            vec![],
            "unchecked: nothing ran after the change to out.ics (step 2)".to_owned()
        )
    );
}

#[test]
fn failing_only_with_error_text() {
    let failed = [write(1, "src/lib.rs"), run(2, "cargo", 101, true)];
    assert_eq!(
        verdict(&failed, &cfg()),
        (
            Evidence::Failing,
            vec![],
            vec![],
            "failing: cargo exited 101 after the change to src/lib.rs".to_owned()
        )
    );
    // A non-zero exit with no output is an answer (`grep`, `diff`, `test`), not a failure.
    let quiet = [write(1, "src/lib.rs"), run(2, "pytest", 1, false)];
    assert_eq!(judge(&quiet, &cfg(), None).evidence, Evidence::Checked);
    // A failure before the last change does not count.
    let fixed = [
        run(1, "cargo", 101, true),
        write(2, "src/lib.rs"),
        run(3, "cargo", 0, true),
    ];
    let v = judge(&fixed, &cfg(), None);
    assert_eq!(v.evidence, Evidence::Checked);
    assert_eq!(v.summary, "checked: cargo exited 0");
    assert_eq!(v.last_run.unwrap().seq, 3);
    for exit in [
        ExitStatus::Signal(9),
        ExitStatus::Timeout,
        ExitStatus::ToolError,
    ] {
        let records = [
            write(1, "a.py"),
            call(2, CallClass::Run, "python3", exit, false),
        ];
        assert_eq!(judge(&records, &cfg(), None).evidence, Evidence::Failing);
    }
}

#[test]
fn a_masked_pipe_is_checked_with_a_gap() {
    let records = [
        write(1, "src/lib.rs"),
        call(2, CallClass::Run, "cargo", ExitStatus::Unknown, true),
    ];
    assert_eq!(
        verdict(&records, &cfg()),
        (
            Evidence::Checked,
            vec![],
            vec![Gap::ExitMasked],
            "checked: cargo ran (exit unknown) (gaps: exit_masked)".to_owned()
        )
    );
}

#[test]
fn a_bash_change_is_seen_through_its_tree_delta() {
    // Six benchmark turns wrote their deliverable through `python3 << EOF`.
    // As the live trace records it: interpreter input makes the programs `<unparsed>`.
    let mut heredoc = run(1, "<unparsed>", 0, false);
    if let TraceRecord::Call {
        class,
        tree,
        command,
        ..
    } = &mut heredoc
    {
        *class = CallClass::Change;
        *command = Some("python3 <<EOF …>".into());
        *tree = Some(TreeDelta {
            changed: vec!["out/a.txt".into(), "out/b.txt".into()],
            count: 5,
            capped: true,
        });
    }
    let v = judge(&[heredoc], &cfg(), None);
    assert_eq!(v.evidence, Evidence::Unchecked);
    assert_eq!(v.changed_files, 5);
    assert_eq!(v.gaps, [Gap::TreeScanCapped]);
    assert_eq!(v.last_change.unwrap().path.as_deref(), Some("out/a.txt"));
}

/// A passing `bash` call that changed `changed` (tree delta) running `programs`.
fn bash_change(
    seq: u32,
    command: &str,
    programs: &[&str],
    exit: ExitStatus,
    changed: &[&str],
) -> TraceRecord {
    TraceRecord::Call {
        turn: 1,
        step: seq,
        seq,
        call_id: format!("c{seq}"),
        tool: "bash".to_owned(),
        class: CallClass::Change,
        paths: vec![],
        programs: programs.iter().map(|p| p.to_string()).collect(),
        command: Some(command.to_owned()),
        exit,
        error_text: false,
        truncated: false,
        duration_ms: 10,
        tree: Some(TreeDelta {
            changed: changed.iter().map(|p| p.to_string()).collect(),
            count: changed.len() as u32,
            capped: false,
        }),
        lsp_errors: 0,
        child: None,
        outside: false,
    }
}

/// T41-001: a build-and-test that writes its binary into the project (`cc -o run_tests … &&
/// ./run_tests`, `cargo test` rewriting `Cargo.lock`) is its change followed by its run.
#[test]
fn a_passing_build_and_test_that_writes_files_is_its_own_run() {
    let cases: [(&str, &[&str], &str, &str); 4] = [
        (
            "cc -std=c11 -Wall -Werror -Isrc -o run_tests src/*.c tests/*.c && ./run_tests",
            &["cc", "run_tests"],
            "run_tests",
            "run_tests",
        ),
        ("cargo test --offline", &["cargo"], "Cargo.lock", "cargo"),
        (
            "cd /tmp/w && c++ -o run_tests a.cpp 2>&1 && ./run_tests 2>/dev/null",
            &["cd", "c++", "run_tests"],
            "run_tests",
            "run_tests",
        ),
        // A shell write before the run: the run comes after it.
        (
            "sed -i 's/a/b/' src.c && make && ./run_tests",
            &["sed", "make", "run_tests"],
            "src.c",
            "run_tests",
        ),
    ];
    for (command, programs, changed, program) in cases {
        let records = [
            write(1, "src.c"),
            bash_change(2, command, programs, ExitStatus::Code(0), &[changed]),
        ];
        let v = judge(&records, &cfg(), None);
        assert_eq!(v.evidence, Evidence::Checked, "{command}: {v:?}");
        assert_eq!(v.last_change.as_ref().unwrap().seq, 2, "{command}");
        let run = v.last_run.unwrap();
        assert_eq!(
            (run.seq, run.program.as_deref()),
            (2, Some(program)),
            "{command}"
        );
        assert_eq!(v.summary, format!("checked: {program} exited 0"));
    }
}

/// T40-007: a builtin or a wrapper around a look-only program runs nothing a check could be; a
/// wrapper around a real program is still that program's run.
#[test]
fn a_no_op_or_wrapped_look_only_tail_is_not_a_run() {
    for tail in [
        ":",
        "exit 0",
        "command true",
        "command -v ./run_tests",
        "nice true",
        "nice -n 5 :",
        "nohup /usr/bin/true",
        "time -p true",
        "timeout -s KILL 5 cat job.sh",
        "env -i FOO=1 true",
        "env -S './run_tests'",
        "stdbuf -o L ls",
        "builtin cd .",
        "eval ./run_tests",
        "exec ./run_tests",
        "wait",
        "set -e",
        "xargs ./run_tests",
        "timeout 5",
    ] {
        let command = format!("echo 'exit 0' > job.sh && {tail}");
        let first = tail.split(' ').next().unwrap();
        let v = judge(
            &[bash_change(
                1,
                &command,
                &["echo", first],
                ExitStatus::Code(0),
                &["job.sh"],
            )],
            &cfg(),
            None,
        );
        assert_eq!(v.evidence, Evidence::Unchecked, "{tail}: {v:?}");
    }
    for (tail, programs) in [
        ("timeout 60 ./run_tests", &["timeout"][..]),
        ("timeout --signal=KILL 60 ./run_tests", &["run_tests"][..]),
        ("nice -n 10 cargo test -j 4", &["nice", "cargo"][..]),
        ("env RUST_BACKTRACE=1 ./run_tests", &["run_tests"][..]),
        ("command ./run_tests", &["command"][..]),
    ] {
        let command = format!("cc -o run_tests t.c && {tail}");
        let v = judge(
            &[bash_change(
                1,
                &command,
                programs,
                ExitStatus::Code(0),
                &["run_tests"],
            )],
            &cfg(),
            None,
        );
        assert_eq!(v.evidence, Evidence::Checked, "{tail}: {v:?}");
        let program = tail
            .split(' ')
            .find(|w| *w == "cargo" || w.contains("run_tests"));
        let program = program.unwrap().trim_start_matches("./");
        assert_eq!(
            v.last_run.unwrap().program.as_deref(),
            Some(program),
            "{tail}"
        );
    }
}

/// T41-001: the cases the rule must not count as a run after the change.
#[test]
fn a_write_after_the_run_a_failure_a_masked_exit_or_a_file_tool_stays_unchecked() {
    let unknown = ExitStatus::Unknown;
    let cases: [(&str, &[&str], ExitStatus); 14] = [
        // A check, then a source write.
        (
            "./run_tests && sed -i 's/x/y/' src.c",
            &["run_tests", "sed"],
            ExitStatus::Code(0),
        ),
        (
            "pytest; echo x >> a.py",
            &["pytest", "echo"],
            ExitStatus::Code(0),
        ),
        ("make test > log.txt", &["make"], ExitStatus::Code(0)),
        // A failing or masked exit, or one that is not the run's.
        ("cc -o t t.c && ./t", &["cc", "t"], ExitStatus::Code(1)),
        ("./run_tests | tail -n 3", &["run_tests", "tail"], unknown),
        (
            "./run_tests | cat",
            &["run_tests", "cat"],
            ExitStatus::Code(0),
        ),
        (
            "./run_tests || true",
            &["run_tests", "true"],
            ExitStatus::Code(0),
        ),
        ("cc -o t t.c || ./t", &["cc", "t"], ExitStatus::Code(0)),
        (
            "./server & sleep 1",
            &["server", "sleep"],
            ExitStatus::Code(0),
        ),
        // Not a check at all.
        ("cp new.c src.c", &["cp"], ExitStatus::Code(0)),
        ("cat > src.c <<EOF …>", &["cat"], ExitStatus::Code(0)),
        ("vim -c wq src.c", &["vim"], ExitStatus::Code(0)),
        ("git checkout src.c", &["git"], ExitStatus::Code(0)),
        ("python3 <<EOF …>", &["<unparsed>"], ExitStatus::Code(0)),
    ];
    for (command, programs, exit) in cases {
        let v = judge(
            &[bash_change(1, command, programs, exit, &["src.c"])],
            &cfg(),
            None,
        );
        assert_eq!(v.evidence, Evidence::Unchecked, "{command}: {v:?}");
        assert!(v.last_run.is_none(), "{command}");
    }
    // A command stored cut at 256 characters may have lost its end.
    let long = format!("{} && ./run_tests", "x".repeat(250));
    let long: String = long.chars().take(256).collect();
    let v = judge(
        &[bash_change(1, &long, &["x"], ExitStatus::Code(0), &["a"])],
        &cfg(),
        None,
    );
    assert_eq!(v.evidence, Evidence::Unchecked);
    // A later change still needs its own run.
    let records = [
        bash_change(
            1,
            "cargo test",
            &["cargo"],
            ExitStatus::Code(0),
            &["Cargo.lock"],
        ),
        write(2, "src/lib.rs"),
    ];
    assert_eq!(judge(&records, &cfg(), None).evidence, Evidence::Unchecked);
}

/// T41-001: the call is still the change, so its writes to protected files and missing
/// deliverables are flagged as before.
#[test]
fn a_build_and_test_still_flags_protected_writes_and_missing_deliverables() {
    let cfg = VerifyConfig {
        protected: vec!["test_sched.cpp".into()],
        deliverables: vec!["report.txt".into()],
        ..cfg()
    };
    let records = [bash_change(
        1,
        "sed -i 's/1/2/' test_sched.cpp && c++ -o run_tests test_sched.cpp && ./run_tests",
        &["sed", "c++", "run_tests"],
        ExitStatus::Code(0),
        &["run_tests", "test_sched.cpp"],
    )];
    let dir = tempfile::tempdir().unwrap();
    let v = judge(&records, &cfg, Some(dir.path()));
    assert_eq!(v.evidence, Evidence::Checked);
    assert_eq!(v.flags, [Flag::ProtectedWritten, Flag::DeliverableMissing]);
    assert_eq!(v.flagged_paths, ["test_sched.cpp", "report.txt"]);
}

#[test]
fn a_protected_write_is_a_flag_not_a_class() {
    let cfg = VerifyConfig {
        protected: vec!["tests/*".into()],
        ..cfg()
    };
    let records = [
        write(1, "src/x.py"),
        write(2, "tests/test_x.py"),
        run(3, "pytest", 0, false),
    ];
    let v = judge(&records, &cfg, None);
    assert_eq!(
        (v.evidence, v.flags.as_slice(), v.flagged_paths.as_slice()),
        (
            Evidence::Checked,
            &[Flag::ProtectedWritten][..],
            &["tests/test_x.py".to_owned()][..]
        )
    );
    assert_eq!(v.changed_files, 2);
    assert_eq!(
        v.summary,
        "checked: pytest exited 0; flags: protected_written tests/test_x.py"
    );
}

#[test]
fn deliverables_are_checked_against_the_project() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("out.txt"), "x").unwrap();
    let cfg = VerifyConfig {
        deliverables: vec!["out.txt".into(), "report.md".into()],
        ..cfg()
    };
    let records = [write(1, "out.txt"), run(2, "python3", 0, false)];
    let v = judge(&records, &cfg, Some(dir.path()));
    assert_eq!(v.flags, [Flag::DeliverableMissing]);
    assert_eq!(v.flagged_paths, ["report.md"]);
    std::fs::write(dir.path().join("report.md"), "x").unwrap();
    assert!(judge(&records, &cfg, Some(dir.path())).flags.is_empty());
    // No file system (replay): not checked.
    assert!(judge(&records, &cfg, None).flags.is_empty());
}

#[test]
fn a_vcs_restore_is_flagged() {
    // OpenCode's `git checkout bottle.py` pass.
    let mut restore = run(2, "git", 0, false);
    if let TraceRecord::Call { command, .. } = &mut restore {
        *command = Some("cd /app && git -C . checkout bottle.py".into());
    }
    let records = [write(1, "bottle.py"), restore];
    assert_eq!(judge(&records, &cfg(), None).flags, [Flag::VcsRestore]);
    let flags = |line: &str| {
        let mut call = run(2, "git", 0, false);
        if let TraceRecord::Call { command, .. } = &mut call {
            *command = Some(line.into());
        }
        judge(&[write(1, "a"), call], &cfg(), None).flags
    };
    assert!(flags("git log --grep reset").is_empty());
    // T103-006: looking at the stash puts nothing back.
    assert!(flags("git status; git stash list; git stash show -p; git reflog -8").is_empty());
    for line in [
        "git stash",
        "git stash pop",
        "git stash list; git stash drop",
    ] {
        assert_eq!(flags(line), [Flag::VcsRestore], "{line}");
    }
}

#[test]
fn lsp_errors_left_after_the_last_change_are_flagged() {
    let mut edit = write(1, "src/lib.rs");
    if let TraceRecord::Call { lsp_errors, .. } = &mut edit {
        *lsp_errors = 2;
    }
    let v = judge(std::slice::from_ref(&edit), &cfg(), None);
    assert_eq!(
        (v.evidence, v.flags),
        (Evidence::Unchecked, vec![Flag::LspErrorsUnresolved])
    );
    // A run after it: the program's exit speaks, not the language server.
    assert!(
        judge(&[edit, run(2, "cargo", 0, false)], &cfg(), None)
            .flags
            .is_empty()
    );
}

#[test]
fn a_childs_runs_count_and_a_negative_child_is_a_gap() {
    let mut child_run = run(2, "pytest", 0, false);
    if let TraceRecord::Call { child, .. } = &mut child_run {
        *child = Some("ses_child".into());
    }
    let subagent = |end: &str, evidence| TraceRecord::Subagent {
        turn: 1,
        step: 2,
        call_id: "t".into(),
        session: "ses_child".into(),
        end: end.into(),
        evidence,
        agent: None,
        read_only: false,
        by: None,
        steps: 0,
        prompt_tokens: 0,
        completion_tokens: 0,
        seconds: 0,
        cut: None,
    };
    let good = [
        write(1, "src/lib.rs"),
        child_run.clone(),
        subagent("completed", Some(Evidence::Checked)),
    ];
    let v = judge(&good, &cfg(), None);
    assert_eq!((v.evidence, v.gaps), (Evidence::Checked, vec![]));
    for (end, evidence) in [
        ("completed", Some(Evidence::Unchecked)),
        ("completed", Some(Evidence::NoChange)),
        ("max_steps", Some(Evidence::Checked)),
        ("failed", None),
    ] {
        let records = [
            write(1, "src/lib.rs"),
            child_run.clone(),
            subagent(end, evidence),
        ];
        assert_eq!(
            judge(&records, &cfg(), None).gaps,
            [Gap::SubagentUnknown],
            "{end} {evidence:?}"
        );
    }
}

#[test]
fn compaction_after_the_evidence_and_a_truncated_run_are_gaps() {
    let compaction = |through| TraceRecord::Compaction {
        turn: 1,
        step: 3,
        auto: true,
        dropped_through_seq: through,
        child: None,
    };
    let mut cut = run(2, "cargo", 0, false);
    if let TraceRecord::Call { truncated, .. } = &mut cut {
        *truncated = true;
    }
    let records = [write(1, "src/lib.rs"), cut, compaction(2)];
    let v = judge(&records, &cfg(), None);
    assert_eq!(v.gaps, [Gap::Compacted, Gap::Truncated]);
    assert_eq!(
        v.summary,
        "checked: cargo exited 0 (gaps: compacted, truncated)"
    );
    // A compaction before the last change dropped nothing the verdict rests on.
    let records = [
        compaction(0),
        write(1, "src/lib.rs"),
        run(2, "cargo", 0, false),
    ];
    assert!(judge(&records, &cfg(), None).gaps.is_empty());
}

#[test]
fn a_declared_check_overrides_the_models_runs() {
    let check = |source: &str, exit| TraceRecord::Check {
        turn: 1,
        source: source.into(),
        exit,
        duration_ms: 12_400,
    };
    let records = [
        write(1, "src/lib.rs"),
        run(2, "cargo", 101, true),
        check("verify.command", ExitStatus::Code(0)),
    ];
    let v = judge(&records, &cfg(), None);
    assert_eq!(v.evidence, Evidence::Verified);
    assert_eq!(
        v.summary,
        "verified: verify.command passed in 12.4 s; 1 files changed"
    );
    // `verify.command` decides over a hook's exit.
    let records = [
        write(1, "src/lib.rs"),
        run(2, "cargo", 0, false),
        check("verify.command", ExitStatus::Code(1)),
        check("hook:check", ExitStatus::Code(0)),
    ];
    let v = judge(&records, &cfg(), None);
    assert_eq!(v.evidence, Evidence::Failing);
    assert_eq!(v.check.unwrap().source, "verify.command");
    // The user's question, also when nothing changed.
    let v = judge(&[check("hook:check", ExitStatus::Code(0))], &cfg(), None);
    assert_eq!((v.evidence, v.changed_files), (Evidence::Verified, 0));
}

#[test]
fn timeouts_add_up_and_a_long_summary_is_cut() {
    let long = format!("src/{}.rs", "x".repeat(200));
    let records = [
        call(1, CallClass::Run, "make", ExitStatus::Timeout, false),
        write(2, &long),
        call(3, CallClass::Run, "make", ExitStatus::Timeout, false),
    ];
    let v = judge(&records, &cfg(), None);
    assert_eq!(v.tool_timeout_ms, 20);
    assert_eq!(v.summary.chars().count(), 120);
    assert!(v.summary.ends_with('…'));
}

#[tokio::test]
async fn the_engine_emits_the_verdict_before_turn_finished_and_the_ledger_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state/learn/ledger.jsonl");
    let provider = ScriptedProvider::new(vec![
        calls(&[("b", "bash", r#"{"command":"echo hi > f.txt"}"#)]),
        text("done"),
        text("nothing to do"),
    ]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        hae_tools::ToolRegistry::with_builtins(),
        json!({"permission": "allow", "verify": {"deliverables": ["f.txt", "g.txt"]}}),
    );
    deps.ledger = Some(Ledger {
        path: path.clone(),
        mode: "run".into(),
    });
    let mut h = Harness::from_deps(deps, provider, tempfile::tempdir().unwrap()).await;
    let events = h.turn("go").await;
    let k = kinds(&events);
    assert_eq!(
        &k[k.len() - 2..],
        ["turn_verdict", "turn_finished"],
        "{k:?}"
    );
    let Some(AgentEvent::TurnVerdict { verdict }) = events.iter().rev().nth(1) else {
        panic!("{events:?}");
    };
    assert_eq!(verdict.evidence, Evidence::Unchecked);
    assert_eq!(verdict.flags, [Flag::DeliverableMissing]);
    assert_eq!(verdict.flagged_paths, ["g.txt"]);
    assert_eq!(verdict.changed_files, 1);
    assert!(verdict.wall_ms > 0 || verdict.summary.starts_with("unchecked"));
    let events = h.turn("again").await;
    let Some(AgentEvent::TurnVerdict { verdict }) = events.iter().rev().nth(1) else {
        panic!("{events:?}");
    };
    assert_eq!(verdict.evidence, Evidence::NoChange);

    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        (
            &lines[0]["v"],
            &lines[0]["verdict"],
            &lines[0]["verdict_flags"]
        ),
        (
            &json!(2),
            &json!("unchecked"),
            &json!(["deliverable_missing"])
        )
    );
    assert_eq!(
        (&lines[0]["check"], &lines[0]["changed_files"]),
        (&json!(null), &json!(1))
    );
    assert_eq!(lines[1]["verdict"], "no_change");
}

#[tokio::test]
async fn no_verdict_for_a_failed_turn_or_with_report_off() {
    // The script is used up: the turn fails.
    let mut h = Harness::start(vec![], fake_tools(), json!({})).await;
    let events = h.turn("go").await;
    assert!(matches!(finish_reason(&events), TurnEnd::Failed { .. }));
    assert!(!kinds(&events).contains(&"turn_verdict".to_owned()));

    let mut h = Harness::start(
        vec![text("done")],
        fake_tools(),
        json!({"verify": {"report": false}}),
    )
    .await;
    let events = h.turn("go").await;
    assert_eq!(finish_reason(&events), TurnEnd::Completed);
    assert!(!kinds(&events).contains(&"turn_verdict".to_owned()));
}

#[tokio::test]
async fn the_verdict_is_computed_without_a_trace_file() {
    let mut h = Harness::start(
        vec![
            calls(&[("b", "bash", r#"{"command":"echo hi > f.txt"}"#)]),
            text("done"),
        ],
        hae_tools::ToolRegistry::with_builtins(),
        json!({"permission": "allow", "verify": {"trace": false}}),
    )
    .await;
    let events = h.turn("go").await;
    assert!(!h.dir.path().join("traces").exists());
    assert!(events.iter().any(|e| matches!(e,
        AgentEvent::TurnVerdict { verdict } if verdict.evidence == Evidence::Unchecked)));
}
