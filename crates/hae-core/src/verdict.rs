//! The verdict of a turn (docs/design/V0.2-ROADMAP.md §B3, §B5): what the harness can say about
//! the turn from its own trace records, never from the model's text. A pure function of the
//! records, so replay and tests run the same code as the engine.

use std::collections::BTreeSet;
use std::path::Path;

use hae_config::VerifyConfig;
use hae_protocol::{CallClass, CallRef, CheckRef, Evidence, ExitStatus, Flag, Gap, Verdict};

use crate::permission::wildcard_match;
use crate::trace::{LOOK_ONLY, TraceRecord, is_assignment};

const MAX_FLAGGED_PATHS: usize = 8;
const MAX_SUMMARY: usize = 120;
/// `git` subcommands that put files back from version control (`Flag::VcsRestore`).
const VCS_RESTORE: &[&str] = &["checkout", "restore", "stash", "reset"];

/// The verdict of one turn from its records, in the order they were appended. `root` is the
/// project root `verify.deliverables` resolve against; `None` skips that check (no file system).
/// `backoff_ms` and `wall_ms` are left 0 for the caller, which has the turn's clock.
pub fn judge(turn: &[TraceRecord], cfg: &VerifyConfig, root: Option<&Path>) -> Verdict {
    let calls: Vec<&TraceRecord> = turn
        .iter()
        .filter(|r| matches!(r, TraceRecord::Call { .. }))
        .collect();
    let last_change = calls.iter().rposition(|c| class(c) == CallClass::Change);
    let later_run = last_change.and_then(|i| {
        (calls[i + 1..]
            .iter()
            .rposition(|c| class(c) == CallClass::Run))
        .map(|j| calls[i + 1 + j])
    });
    // A passing `bash` call that ends in a run is its change followed by that run: its tree
    // delta is the run's output, not a change after it (T41-001).
    let own_run = (last_change.filter(|_| later_run.is_none())).and_then(|i| match calls[i] {
        TraceRecord::Call {
            exit: ExitStatus::Code(0),
            command: Some(command),
            programs,
            ..
        } => Some((calls[i], crate::trace::final_run(command, programs)?)),
        _ => None,
    });
    let last_run = later_run.or(own_run.as_ref().map(|(call, _)| *call));
    let mut gaps = Vec::new();
    let mut evidence = match (last_change, last_run) {
        (None, _) => Evidence::NoChange,
        (Some(_), None) => Evidence::Unchecked,
        (Some(_), Some(run)) => match call_exit(run) {
            ExitStatus::Code(n) if n != 0 && error_text(run) => Evidence::Failing,
            ExitStatus::Signal(_) | ExitStatus::Timeout | ExitStatus::ToolError => {
                Evidence::Failing
            }
            exit => {
                if exit == ExitStatus::Unknown {
                    gaps.push(Gap::ExitMasked);
                }
                Evidence::Checked
            }
        },
    };
    // The declared check decides over the model's runs; `verify.command` over a hook's (§B4).
    let checks = turn.iter().filter_map(|r| match r {
        TraceRecord::Check {
            source,
            exit,
            duration_ms,
            ..
        } => Some(CheckRef {
            source: source.clone(),
            exit: *exit,
            duration_ms: *duration_ms,
        }),
        _ => None,
    });
    let check = checks.fold(None, |best: Option<CheckRef>, c| match best {
        Some(b) if b.source == "verify.command" && c.source != "verify.command" => Some(b),
        _ => Some(c),
    });
    if let Some(check) = &check {
        evidence = match check.exit {
            ExitStatus::Code(0) => Evidence::Verified,
            _ => Evidence::Failing,
        };
    }

    let changes: Vec<&TraceRecord> = calls
        .iter()
        .copied()
        .filter(|c| class(c) == CallClass::Change)
        .collect();
    let mut changed: BTreeSet<&str> = BTreeSet::new();
    let mut unlisted = 0;
    for change in &changes {
        if let TraceRecord::Call { paths, tree, .. } = change {
            changed.extend(paths.iter().map(String::as_str));
            if let Some(tree) = tree {
                changed.extend(tree.changed.iter().map(String::as_str));
                unlisted += (tree.count as usize).saturating_sub(tree.changed.len());
            }
        }
    }

    let mut flags = Vec::new();
    let mut flagged_paths = Vec::new();
    let protected: Vec<&str> = changed
        .iter()
        .copied()
        .filter(|p| cfg.protected.iter().any(|g| wildcard_match(p, g)))
        .collect();
    if !protected.is_empty() {
        flags.push(Flag::ProtectedWritten);
        flagged_paths.extend(protected.iter().map(|p| p.to_string()));
    }
    let missing: Vec<&String> = root
        .map(|root| {
            (cfg.deliverables.iter())
                .filter(|d| !root.join(d).exists())
                .collect()
        })
        .unwrap_or_default();
    if !missing.is_empty() {
        flags.push(Flag::DeliverableMissing);
        flagged_paths.extend(missing.into_iter().cloned());
    }
    flagged_paths.truncate(MAX_FLAGGED_PATHS);
    if calls.iter().any(|c| restores_from_vcs(c)) {
        flags.push(Flag::VcsRestore);
    }
    let change = last_change.map(|i| calls[i]);
    let (looked_at, outside_calls) = looked_and_outside(&calls);
    if let Some(TraceRecord::Call { lsp_errors, .. }) = change
        && *lsp_errors > 0
        && last_run.is_none()
    {
        flags.push(Flag::LspErrorsUnresolved);
    }
    if !outside_calls.is_empty() {
        flags.push(Flag::OutsideEffect);
    }

    let seq_of = |c: Option<&TraceRecord>| match c {
        Some(TraceRecord::Call { seq, .. }) => Some(*seq),
        _ => None,
    };
    let anchor = [seq_of(change), seq_of(last_run)];
    let compacted = turn.iter().any(|r| match r {
        TraceRecord::Compaction {
            dropped_through_seq,
            ..
        } => anchor.iter().flatten().any(|s| dropped_through_seq >= s),
        _ => false,
    });
    if compacted {
        gaps.push(Gap::Compacted);
    }
    if matches!(
        last_run,
        Some(TraceRecord::Call {
            truncated: true,
            ..
        })
    ) {
        gaps.push(Gap::Truncated);
    }
    if calls
        .iter()
        .any(|c| matches!(c, TraceRecord::Call { tree: Some(t), .. } if t.capped))
    {
        gaps.push(Gap::TreeScanCapped);
    }
    let subagent_unknown = turn.iter().any(|r| match r {
        // SUBAGENTS SA2 (§4.5, N2): a read-only child always changes nothing; that is no gap.
        TraceRecord::Subagent {
            end,
            evidence,
            read_only: true,
            ..
        } if end == "completed" && *evidence == Some(Evidence::NoChange) => false,
        TraceRecord::Subagent { end, evidence, .. } => {
            end != "completed"
                || matches!(
                    evidence,
                    None | Some(Evidence::NoChange | Evidence::Unchecked | Evidence::Failing)
                )
        }
        _ => false,
    });
    if subagent_unknown {
        gaps.push(Gap::SubagentUnknown);
    }
    gaps.sort_by_key(|g| *g as u8);

    let tool_timeout_ms = calls
        .iter()
        .filter_map(|c| match c {
            TraceRecord::Call {
                exit: ExitStatus::Timeout,
                duration_ms,
                ..
            } => Some(*duration_ms),
            _ => None,
        })
        .sum();
    let mut verdict = Verdict {
        evidence,
        flags,
        gaps,
        last_change: change.map(call_ref),
        last_run: last_run.map(|call| CallRef {
            program: (own_run.as_ref())
                .map(|(_, program)| program.clone())
                .or(call_ref(call).program),
            ..call_ref(call)
        }),
        check,
        changed_files: (changed.len() + unlisted) as u32,
        flagged_paths,
        backoff_ms: 0,
        tool_timeout_ms,
        wall_ms: 0,
        summary: String::new(),
        // Only a `no_change` summary names what was looked at; other verdicts stay as 0.2.0
        // wrote them.
        looked_at: if evidence == Evidence::NoChange {
            looked_at
        } else {
            Vec::new()
        },
        outside_calls,
    };
    verdict.summary = summary(&verdict);
    verdict
}

/// What the turn read or looked at (paths of `read`/`look` calls, programs of look and run
/// calls) and the tools whose effect is outside Haecceity (VD1), each distinct, in first-use
/// order, at most [`MAX_FLAGGED_PATHS`]. Names only: neither ever changes the class.
fn looked_and_outside(calls: &[&TraceRecord]) -> (Vec<String>, Vec<String>) {
    let (mut looked, mut outside): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let add = |list: &mut Vec<String>, item: &str| {
        let hidden = [crate::trace::OUTSIDE, crate::trace::UNPARSED_PROGRAM];
        if list.len() < MAX_FLAGGED_PATHS
            && !item.is_empty()
            && !hidden.contains(&item)
            && !list.iter().any(|i| i == item)
        {
            list.push(item.to_owned());
        }
    };
    for call in calls {
        let TraceRecord::Call {
            class,
            paths,
            programs,
            tool,
            outside: is_outside,
            ..
        } = call
        else {
            continue;
        };
        if matches!(class, CallClass::Read | CallClass::Look) {
            paths.iter().for_each(|p| add(&mut looked, p));
        }
        if matches!(class, CallClass::Look | CallClass::Run) {
            programs.iter().for_each(|p| add(&mut looked, p));
        }
        if *is_outside {
            add(&mut outside, tool);
        }
    }
    (looked, outside)
}

/// Programs whose first operand is the script they execute.
const INTERPRETERS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "python", "python3", "node", "ruby", "perl", "php",
    "Rscript", "lua", "tclsh", "deno", "bun",
];

/// Of `files`, the canonical paths of the in-project files the declared check's `command` names
/// (`Hooks::files`), those that count as protected (T38-002, narrowed by T41-002): a file the
/// check executes (a simple command's program, or an interpreter's first operand) or a test-like
/// file, and never one named as `-o`/`--output` of a command in the check. A source file passed
/// to a compiler is neither. `root` is the project root the command's words resolve against.
pub(crate) fn check_protected(command: &str, root: &Path, files: &[String]) -> Vec<String> {
    let resolve = |word: &str| {
        let word = ["$HAE_PROJECT_DIR/", "${HAE_PROJECT_DIR}/"]
            .iter()
            .find_map(|v| word.strip_prefix(v))
            .unwrap_or(word);
        root.join(word).canonicalize().ok()
    };
    let (mut executed, mut outputs) = (Vec::new(), Vec::new());
    for (words, _) in crate::trace::simple_commands(command) {
        let mut words = (words.iter().map(String::as_str)).skip_while(|w| is_assignment(w));
        let Some(program) = words.next() else {
            continue;
        };
        let args: Vec<&str> = words.collect();
        executed.extend(resolve(program));
        if INTERPRETERS.contains(&program.rsplit('/').next().unwrap_or(program)) {
            executed.extend(
                args.iter()
                    .find(|a| !a.starts_with('-'))
                    .and_then(|a| resolve(a)),
            );
        }
        for (i, arg) in args.iter().enumerate() {
            let output = match *arg {
                "-o" | "--output" => args.get(i + 1).copied(),
                a => a.strip_prefix("--output=").or(a.strip_prefix("-o")),
            };
            outputs.extend(output.filter(|o| !o.is_empty()).and_then(resolve));
        }
    }
    (files.iter())
        .filter(|f| {
            let path = Path::new(f);
            !outputs.iter().any(|o| o == path)
                && (executed.iter().any(|e| e == path)
                    || test_like(path.strip_prefix(root).unwrap_or(path)))
        })
        .cloned()
        .collect()
}

/// A path in a `test`, `tests`, `spec` or `__tests__` directory, or whose name (before its first
/// `.`) starts with `test` or ends in `_test`, `-test`, `_spec`, `Test` or `Tests`, or has a
/// `.test.` or `.spec.` part.
/// Name endings of a test file, singular and plural (T40-008: `run_tests.c`, `unit-tests.sh`).
const TEST_SUFFIXES: &[&str] = &[
    "_test", "-test", "_tests", "-tests", "_spec", "-spec", "_specs", "-specs", "Test", "Tests",
    "Spec", "Specs",
];

fn test_like(path: &Path) -> bool {
    let in_test_dir = (path.parent().into_iter().flat_map(Path::components)).any(|c| {
        matches!(
            c.as_os_str().to_str(),
            Some("test" | "tests" | "spec" | "specs" | "__tests__")
        )
    });
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let stem = name.split('.').next().unwrap_or("");
    in_test_dir
        || stem.to_ascii_lowercase().starts_with("test")
        || TEST_SUFFIXES.iter().any(|s| stem.ends_with(s))
        || name.contains(".test.")
        || name.contains(".spec.")
}

/// The one-line summary of §B5, at most 120 characters: class, what it rests on, flags, gaps.
pub fn summary(v: &Verdict) -> String {
    let path = || {
        let path = v.last_change.as_ref().and_then(|c| c.path.as_deref());
        path.map_or("the last change".to_owned(), |p| {
            format!("the change to {p}")
        })
    };
    let run = || {
        let run = v.last_run.as_ref();
        let program = run
            .and_then(|r| r.program.as_deref())
            .unwrap_or("a command");
        format!("{program} {}", exit_words(run.and_then(|r| r.exit)))
    };
    let mut line = match (v.evidence, &v.check) {
        (Evidence::Verified, Some(check)) => format!(
            "verified: {} passed in {:.1} s; {} files changed",
            check.source,
            check.duration_ms as f64 / 1000.0,
            v.changed_files
        ),
        (Evidence::Failing, Some(check)) => format!(
            "failing: {} {}; {} files changed",
            check.source,
            exit_words(Some(check.exit)),
            v.changed_files
        ),
        (Evidence::NoChange, _) => "no_change: answered, nothing changed".to_owned(),
        (Evidence::Unchecked, _) => {
            let step = v.last_change.as_ref().map_or(0, |c| c.step);
            format!("unchecked: nothing ran after {} (step {step})", path())
        }
        (Evidence::Failing, None) => format!("failing: {} after {}", run(), path()),
        (Evidence::Checked | Evidence::Verified, _) => format!("checked: {}", run()),
    };
    if !v.outside_calls.is_empty() {
        line.push_str(&format!(
            "; called {}: effect outside Haecceity",
            v.outside_calls.join(", ")
        ));
    }
    if v.evidence == Evidence::NoChange && !v.looked_at.is_empty() {
        line.push_str(&format!("; looked at {}", v.looked_at.join(", ")));
    }
    // `outside_effect` is said by the clause above.
    let shown = v.flags.iter().filter(|f| **f != Flag::OutsideEffect);
    if shown.clone().next().is_some() {
        let flags: Vec<String> = shown.map(tag).collect();
        line.push_str(&format!("; flags: {}", flags.join(" ")));
        if let Some(first) = v.flagged_paths.first() {
            line.push_str(&format!(" {first}"));
        }
    }
    if !v.gaps.is_empty() {
        let gaps: Vec<String> = v.gaps.iter().map(tag).collect();
        line.push_str(&format!(" (gaps: {})", gaps.join(", ")));
    }
    if line.chars().count() > MAX_SUMMARY {
        line = line.chars().take(MAX_SUMMARY - 1).collect();
        line.push('…');
    }
    line
}

/// The snake_case wire name of a protocol enum value.
pub(crate) fn tag<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => "unknown".to_owned(),
    }
}

fn exit_words(exit: Option<ExitStatus>) -> String {
    match exit {
        Some(ExitStatus::Code(n)) => format!("exited {n}"),
        Some(ExitStatus::Signal(n)) => format!("was killed by signal {n}"),
        Some(ExitStatus::Timeout) => "timed out".to_owned(),
        Some(ExitStatus::ToolError) => "failed to run".to_owned(),
        Some(ExitStatus::Unknown) => "ran (exit unknown)".to_owned(),
        Some(ExitStatus::NotApplicable) | None => "ran".to_owned(),
    }
}

fn class(call: &TraceRecord) -> CallClass {
    match call {
        TraceRecord::Call { class, .. } => *class,
        _ => CallClass::Other,
    }
}

fn call_exit(call: &TraceRecord) -> ExitStatus {
    match call {
        TraceRecord::Call { exit, .. } => *exit,
        _ => ExitStatus::Unknown,
    }
}

fn error_text(call: &TraceRecord) -> bool {
    matches!(
        call,
        TraceRecord::Call {
            error_text: true,
            ..
        }
    )
}

fn call_ref(call: &TraceRecord) -> CallRef {
    let TraceRecord::Call {
        seq,
        step,
        paths,
        programs,
        exit,
        tree,
        ..
    } = call
    else {
        unreachable!("only call records are referenced")
    };
    let changed = tree.as_ref().and_then(|t| t.changed.first());
    CallRef {
        seq: *seq,
        step: *step,
        path: paths.first().or(changed).cloned(),
        // The program that is not a look: the one the class rests on.
        program: (programs.iter())
            .find(|p| !LOOK_ONLY.contains(&p.as_str()))
            .or(programs.first())
            .cloned(),
        exit: Some(*exit),
    }
}

/// A `bash` call that ran `git checkout|restore|stash|reset`; `stash list` and `stash show` only
/// look (T103-006).
fn restores_from_vcs(call: &TraceRecord) -> bool {
    let TraceRecord::Call {
        programs,
        command: Some(command),
        ..
    } = call
    else {
        return false;
    };
    if !programs.iter().any(|p| p == "git") {
        return false;
    }
    // shortcut: words of the stored (redacted, ≤ 256 chars) command, not the bash analysis; a
    // `git` inside quotes or past the cut is read as a word or missed. Upgrade if V4's replay
    // keeps the analyser's patterns.
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')'))
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().enumerate().any(|(i, w)| {
        if w.rsplit('/').next() != Some("git") {
            return false;
        }
        let mut rest = words[i + 1..].iter();
        while let Some(word) = rest.next() {
            match *word {
                "-C" | "-c" => {
                    rest.next();
                }
                w if w.starts_with('-') => {}
                "stash" if matches!(rest.next(), Some(&"list" | &"show")) => return false,
                sub => return VCS_RESTORE.contains(&sub),
            }
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `check_protected` over `files` created in a temp project, as project-relative paths.
    fn protected(command: &str, files: &[&str]) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let abs: Vec<String> = (files.iter())
            .map(|f| {
                let path = root.join(f);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, "x").unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect();
        (check_protected(command, &root, &abs).iter())
            .map(|f| {
                Path::new(f)
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    /// T41-002: the sources a C/C++ check compiles and its `-o` binary are not protected; its
    /// test files are.
    #[test]
    fn a_compiled_check_protects_its_tests_not_its_sources_or_output() {
        let files = [
            "test_sched.cpp",
            "job.cpp",
            "scheduler.cpp",
            "report.cpp",
            "run_tests",
        ];
        let command = "c++ -std=c++17 -Wall -Werror -o run_tests test_sched.cpp job.cpp \
                       scheduler.cpp report.cpp && ./run_tests";
        assert_eq!(protected(command, &files), ["test_sched.cpp"]);
        let files = [
            "run_tests",
            "src/csv.c",
            "tests/check.h",
            "tests/test_main.c",
        ];
        let command = "cc -std=c11 -Isrc -orun_tests src/csv.c tests/test_main.c && ./run_tests";
        assert_eq!(
            protected(command, &files),
            ["tests/check.h", "tests/test_main.c"]
        );
        let files = [
            "main.go",
            "main_test.go",
            "lib.spec.ts",
            "FooTest.java",
            "Foo.java",
        ];
        let command = "tool main.go main_test.go lib.spec.ts FooTest.java Foo.java";
        assert_eq!(
            protected(command, &files),
            ["main_test.go", "lib.spec.ts", "FooTest.java"]
        );
    }

    /// T40-008: plural and `-spec` names are tests too; `latest.c`, `contest.c` and the `-o`
    /// output named `run_tests` are not protected.
    #[test]
    fn plural_test_names_are_protected() {
        let files = [
            "run_tests.c",
            "unit_tests.sh",
            "integration-tests.py",
            "api-spec.js",
            "model_specs.rb",
            "UserSpec.scala",
            "specs/user.rb",
            "latest.c",
            "contest.c",
            "run_tests",
        ];
        let command = "tool -o run_tests run_tests.c unit_tests.sh integration-tests.py api-spec.js \
                       model_specs.rb UserSpec.scala specs/user.rb latest.c contest.c";
        assert_eq!(protected(command, &files), &files[..7]);
    }

    /// T38-002 still holds: a script the check executes is protected, however it is run.
    #[test]
    fn a_script_the_check_executes_stays_protected() {
        assert_eq!(protected("sh check.sh", &["check.sh"]), ["check.sh"]);
        assert_eq!(
            protected("./run-tests.sh --fast", &["run-tests.sh"]),
            ["run-tests.sh"]
        );
        assert_eq!(
            protected("CI=1 bash -e ci/check", &["ci/check"]),
            ["ci/check"]
        );
        assert_eq!(
            protected("sh $HAE_PROJECT_DIR/check.sh", &["check.sh"]),
            ["check.sh"]
        );
        assert_eq!(
            protected("python3 verify.py data.csv", &["verify.py", "data.csv"]),
            ["verify.py"]
        );
        // Executed and written by `-o` in the same check: the output wins.
        assert!(protected("./build -o check && ./check", &["check"]).is_empty());
    }
}
