//! T18: the "marked commands always ask" rule (`96cc351`, docs/research/bash-markers.md), end to
//! end: `BashTool` asks the real `PermissionManager`, under each kind of rule set, for each marker,
//! and for an unmarked command. A reply loop stands in for the user: it rejects every ask
//! (`hae run` without `--auto`) or answers "once" (`hae run --auto`). See docs/bugs/T18-summary.md.
#![cfg(unix)]

use std::sync::{Arc, Mutex};

use hae_core::{PermissionManager, default_ruleset};
use hae_protocol::{
    AgentEvent, PermissionAction, PermissionReply, PermissionRequest, PermissionRule, Ruleset,
};
use hae_tools::builtin::{BASH_INTERPRETER_INPUT, BASH_UNPARSED, BashTool};
use hae_tools::{OutputLimits, Tool, ToolContext, ToolError};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use PermissionAction::{Allow, Ask, Deny};

/// The marker file the interpreter command creates when it runs.
const MARKER: &str = "pwned";
/// Unparsed: arithmetic that reads a variable (T7-004); runs nothing.
const UNPARSED_COMMAND: &str = "i=$((i+1)); ls";
const UNPARSED_PATTERNS: &[&str] = &["i=$((i+1))", "ls", BASH_UNPARSED];
/// Interpreter input: code piped into `sh`.
const INTERPRETER_COMMAND: &str = "echo 'touch pwned' | sh";
const INTERPRETER_PATTERNS: &[&str] = &["echo 'touch pwned'", "sh", BASH_INTERPRETER_INPUT];
const PLAIN_COMMAND: &str = "ls -a";

fn rule(permission: &str, pattern: &str, action: PermissionAction) -> PermissionRule {
    PermissionRule {
        permission: permission.into(),
        pattern: pattern.into(),
        action,
    }
}

/// What happened to one `bash` call.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// Run without an ask.
    Ran,
    /// Asked once with these patterns and "always" rules; the reply loop decided the rest.
    Asked {
        patterns: Vec<String>,
        always: Vec<String>,
        ran: bool,
    },
    /// Denied by a rule, on this pattern.
    Denied(String),
}

/// Runs `command` through `BashTool` with `ruleset`; `auto` answers every ask with "once" (as
/// `hae run --auto` does), otherwise every ask is rejected (as `hae run` without it does).
async fn run(ruleset: Ruleset, command: &str, auto: bool) -> Outcome {
    let dir = tempfile::tempdir().unwrap();
    let (tx, mut rx) = mpsc::channel(8);
    let manager = Arc::new(PermissionManager::new("s".into(), ruleset, tx));
    let asked: Arc<Mutex<Vec<PermissionRequest>>> = Arc::default();
    let replier = tokio::spawn({
        let (manager, asked) = (manager.clone(), asked.clone());
        async move {
            while let Some(event) = rx.recv().await {
                if let AgentEvent::PermissionRequested { request } = event {
                    let reply = if auto {
                        PermissionReply::Once
                    } else {
                        PermissionReply::Reject { feedback: None }
                    };
                    asked.lock().unwrap().push(request.clone());
                    manager.reply(&request.id, reply);
                }
            }
        }
    });
    let ctx = ToolContext {
        session_id: "s".into(),
        call_id: "c".into(),
        project_root: dir.path().to_path_buf(),
        cwd: dir.path().to_path_buf(),
        no_project: false,
        cancel: CancellationToken::new(),
        permissions: manager.clone(),
        todos: Arc::default(),
        limits: OutputLimits::default(),
        spill_dir: dir.path().join("spill"),
    };
    let result = BashTool
        .execute(json!({ "command": command, "timeout": 5000 }), ctx)
        .await;
    replier.abort();
    // For the interpreter command, "ran" means `sh` really ran the code it was fed.
    let created = dir.path().join(MARKER).exists();
    let asked = asked.lock().unwrap();
    assert!(asked.len() <= 1, "{command:?}: {asked:?}");
    match (asked.first(), result) {
        (_, Err(ToolError::PermissionDenied { pattern, .. })) => Outcome::Denied(pattern),
        (Some(request), result) => {
            assert_eq!(result.is_ok(), auto, "{command:?}: {result:?}");
            Outcome::Asked {
                patterns: request.patterns.clone(),
                always: request.always.clone(),
                ran: result.is_ok() && (created || command != INTERPRETER_COMMAND),
            }
        }
        (None, Ok(_)) => Outcome::Ran,
        (None, Err(e)) => panic!("{command:?}: {e}"),
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn asked(patterns: &[&str], always: &[&str]) -> Outcome {
    Outcome::Asked {
        patterns: strings(patterns),
        always: strings(always),
        ran: false,
    }
}

/// Each kind of rule set from the brief, for a command with `patterns` and `marker`: the decision
/// docs/research/bash-markers.md states (marked: asks with no "always" unless a deny matches).
#[tokio::test]
async fn marked_commands_ask_under_every_allow_and_deny_still_denies() {
    for (command, patterns, marker) in [
        (UNPARSED_COMMAND, UNPARSED_PATTERNS, BASH_UNPARSED),
        (
            INTERPRETER_COMMAND,
            INTERPRETER_PATTERNS,
            BASH_INTERPRETER_INPUT,
        ),
    ] {
        let exact: Vec<PermissionRule> = patterns[..patterns.len() - 1]
            .iter()
            .map(|p| rule("bash", p, Allow))
            .collect();
        let asks = asked(patterns, &[]);
        let cases: Vec<(&str, Vec<PermissionRule>, Outcome)> = vec![
            ("default", default_ruleset().0, asks),
            (
                "allow on bash",
                vec![rule("bash", "*", Allow)],
                asked(patterns, &[]),
            ),
            (
                "allow on b*h",
                vec![rule("b*h", "*", Allow)],
                asked(patterns, &[]),
            ),
            (
                "allow on the exact command",
                exact.clone(),
                asked(patterns, &[]),
            ),
            (
                "allow on the marker",
                [exact.clone(), vec![rule("bash", marker, Allow)]].concat(),
                asked(patterns, &[]),
            ),
            ("ask", vec![rule("*", "*", Ask)], asked(patterns, &[])),
            (
                "deny on the command",
                vec![rule("*", "*", Allow), rule("bash", patterns[1], Deny)],
                Outcome::Denied(patterns[1].into()),
            ),
            (
                "deny on bash",
                vec![rule("*", "*", Allow), rule("bash", "*", Deny)],
                Outcome::Denied(patterns[0].into()),
            ),
            (
                "deny on the marker",
                vec![rule("*", "*", Allow), rule("bash", marker, Deny)],
                Outcome::Denied(marker.into()),
            ),
        ];
        for (name, rules, expected) in cases {
            let got = run(Ruleset(rules), command, false).await;
            assert_eq!(got, expected, "{command:?} under {name}");
        }
    }
}

/// An unmarked command is unaffected: allowed by every allow, asked with its "always" rule under
/// `* ask`, denied by a deny on it or on bash, and not touched by a deny on a marker.
#[tokio::test]
async fn an_unmarked_command_is_unaffected() {
    for (name, rules, expected) in [
        ("default", default_ruleset().0, Outcome::Ran),
        (
            "allow on bash",
            vec![rule("bash", "*", Allow)],
            Outcome::Ran,
        ),
        (
            "allow on the exact command",
            vec![rule("bash", PLAIN_COMMAND, Allow)],
            Outcome::Ran,
        ),
        (
            "ask",
            vec![rule("*", "*", Ask)],
            asked(&[PLAIN_COMMAND], &["ls *"]),
        ),
        (
            "deny on the command",
            vec![rule("*", "*", Allow), rule("bash", "ls *", Deny)],
            Outcome::Denied(PLAIN_COMMAND.into()),
        ),
        (
            "deny on bash",
            vec![rule("*", "*", Allow), rule("bash", "*", Deny)],
            Outcome::Denied(PLAIN_COMMAND.into()),
        ),
        (
            "deny on the markers",
            vec![
                rule("*", "*", Allow),
                rule("bash", BASH_UNPARSED, Deny),
                rule("bash", BASH_INTERPRETER_INPUT, Deny),
            ],
            Outcome::Ran,
        ),
    ] {
        let got = run(Ruleset(rules), PLAIN_COMMAND, false).await;
        assert_eq!(got, expected, "{name}");
    }
}

/// One marked command anywhere in a pipeline or list marks the whole request: every other command
/// is allowed by its own rule, and the request still asks, with no "always".
#[tokio::test]
async fn a_marked_command_in_an_allowed_pipeline_or_list_marks_the_request() {
    let allowed = || {
        Ruleset(vec![
            rule("bash", "ls*", Allow),
            rule("bash", "echo *", Allow),
            rule("bash", "sh", Allow),
            rule("bash", "i=*", Allow),
            rule("bash", "git status*", Allow),
        ])
    };
    for (command, marker) in [
        ("ls && echo 'touch pwned' | sh", BASH_INTERPRETER_INPUT),
        (
            "ls; git status | ls; echo 'touch pwned' | sh",
            BASH_INTERPRETER_INPUT,
        ),
        ("ls | ls && i=$((i+1)) || git status", BASH_UNPARSED),
        ("git status && (ls; i=$((i+1)))", BASH_UNPARSED),
    ] {
        match run(allowed(), command, false).await {
            Outcome::Asked {
                patterns, always, ..
            } => {
                assert!(
                    patterns.iter().any(|p| p == marker),
                    "{command:?}: {patterns:?}"
                );
                assert!(always.is_empty(), "{command:?}: {always:?}");
            }
            other => panic!("{command:?}: {other:?}"),
        }
    }
}

/// Headless `--auto` answers every ask "once": a marked command runs, under the default rule set
/// as under an allow rule; a deny is not an ask, so it still denies.
#[tokio::test]
async fn headless_auto_runs_a_marked_command_and_a_deny_still_holds() {
    let got = run(default_ruleset(), INTERPRETER_COMMAND, true).await;
    assert_eq!(
        got,
        Outcome::Asked {
            patterns: strings(INTERPRETER_PATTERNS),
            always: vec![],
            ran: true,
        }
    );
    let deny = Ruleset(vec![
        rule("*", "*", Allow),
        rule("bash", BASH_INTERPRETER_INPUT, Deny),
    ]);
    assert_eq!(
        run(deny, INTERPRETER_COMMAND, true).await,
        Outcome::Denied(BASH_INTERPRETER_INPUT.into())
    );
}

/// A session "always" approval never covers a marked command: approving `ls *` (and even `sh`)
/// for the session leaves a marked request with those patterns asking.
#[tokio::test]
async fn session_always_approvals_do_not_cover_a_marked_command() {
    let (tx, mut rx) = mpsc::channel(8);
    let manager = Arc::new(PermissionManager::new(
        "s".into(),
        Ruleset(vec![rule("*", "*", Ask)]),
        tx,
    ));
    let gate: Arc<dyn hae_tools::PermissionGate> = manager.clone();
    let ask = |patterns: &[&str], always: &[&str]| hae_tools::PermissionAsk {
        permission: "bash".into(),
        patterns: strings(patterns),
        always: strings(always),
        metadata: serde_json::Value::Null,
    };
    // Approve `ls *` and `sh *` for the session.
    let first = tokio::spawn({
        let gate = gate.clone();
        let ask = ask(&["ls", "sh"], &["ls *", "sh *"]);
        async move { gate.ask(ask).await }
    });
    let Some(AgentEvent::PermissionRequested { request }) = rx.recv().await else {
        panic!("no request");
    };
    manager.reply(&request.id, PermissionReply::Always);
    assert!(first.await.unwrap().is_ok());
    let _ = rx.recv().await; // PermissionResolved
    // Unmarked: now allowed. Marked: still asks, with no "always".
    assert!(gate.ask(ask(&["ls -l", "sh"], &[])).await.is_ok());
    for marker in [BASH_UNPARSED, BASH_INTERPRETER_INPUT] {
        let waiting = tokio::spawn({
            let gate = gate.clone();
            let ask = ask(&["ls -l", "sh", marker], &["ls *"]);
            async move { gate.ask(ask).await }
        });
        let Some(AgentEvent::PermissionRequested { request }) = rx.recv().await else {
            panic!("{marker}: allowed by a session approval");
        };
        assert!(request.always.is_empty(), "{:?}", request.always);
        manager.reply(&request.id, PermissionReply::Reject { feedback: None });
        assert!(waiting.await.unwrap().is_err());
        let _ = rx.recv().await;
    }
}
