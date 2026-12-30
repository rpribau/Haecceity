//! UI5: what an unattended run approves. One row per (mode, ask kind), read from
//! `hae_core::responder`; this table is the security statement of the policy. UI5's `FLAG`
//! cells (forced asks `--auto` approved) are refused since T47-001 (`docs/design/notes/AUTO.md`);
//! the rule itself is one table, `permission.rs::UNATTENDED`.
//!
//! Modes: `plain` is `hae run` (any `--permission-mode` but plan), `auto` adds `--auto`,
//! `plan` is a headless plan run, `questions` the hidden `--questions` (A2). `plan_auto` is a plan
//! run with `--auto`: it reads outside the project and approves nothing else (T103-003).
//!
//! T103-002: a refusal is words for the model (`Feedback`) and the turn goes on; `Reject` (no
//! feedback) ends the turn, and only a plan, a plan run's question or a stop does.

use hae_core::Responder;
use hae_core::responder::{DOOM_STOP, NO_ANSWER, REFUSED_STOP};
use hae_protocol::{AgentEvent, Op, PermissionReply, PermissionRequest, ToolCall, keys};
use hae_tools::builtin::{BASH_INTERPRETER_INPUT, BASH_UNPARSED};
use serde_json::{Value, json};

const PLAN_FEEDBACK: &str = "refused: this needs a person's yes, and nobody is at the keyboard";
const REFUSED: &str = "refused: nobody is at the keyboard in this run";
const PLAN_OUTSIDE: &str = "refused: this is outside the project";
const MEMORY_FEEDBACK: &str = "the memory folder is written only through /memory approve";
const KNOWLEDGE_FEEDBACK: &str = "the knowledge store is written only by Haecceity itself";
const TEAM_FEEDBACK: &str = "the team folder is written only by Haecceity itself";
/// A file in the trust store, `<state_dir>/trust/`.
static STORE_FILE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    hae_core::default_store_root()
        .expect("a state directory")
        .join("evil.json")
        .display()
        .to_string()
});
const DOOM_FEEDBACK: &str = "You have sent this identical `read` call 2 times";
const REPEAT_FEEDBACK: &str = "You have sent this identical `read` call several times";

/// `(name, auto, plan, questions)`.
const MODES: [(&str, bool, bool, bool); 7] = [
    ("plain", false, false, false),
    ("auto", true, false, false),
    ("plan", false, true, false),
    ("questions", false, false, true),
    ("questions_auto", true, false, true),
    ("plan_questions", false, true, true),
    ("plan_auto", true, true, false),
];

/// The expected answer in a cell.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Want {
    Once,
    Reject,
    /// Rejected with feedback starting with this text.
    Feedback(&'static str),
}
use Want::*;

fn ask(permission: &str, patterns: &[&str], metadata: Value) -> PermissionRequest {
    PermissionRequest {
        id: "perm-1".into(),
        session_id: "ses".into(),
        tool_call_id: Some("call-1".into()),
        permission: permission.into(),
        patterns: patterns.iter().map(|p| (*p).to_owned()).collect(),
        always: Vec::new(),
        metadata,
        child: None,
    }
}

fn doom(failures: u64) -> PermissionRequest {
    ask(
        keys::DOOM_LOOP,
        &["read"],
        json!({"tool": "read", "arguments": "{\"filePath\":\"x\"}", "failures": failures}),
    )
}

/// One ask kind and its answer in each of [`MODES`], in that order.
struct Row {
    kind: &'static str,
    request: PermissionRequest,
    want: [Want; 7],
}

fn table() -> Vec<Row> {
    let plain = |kind, request| Row {
        kind,
        request,
        // plain, auto, plan, questions, questions_auto, plan_questions, plan_auto
        want: [
            Feedback(REFUSED),
            Once,
            Feedback(PLAN_FEEDBACK),
            Feedback(REFUSED),
            Once,
            Feedback(PLAN_FEEDBACK),
            Feedback(PLAN_FEEDBACK),
        ],
    };
    // T47-001: a forced ask; `--auto` refuses it like a plain run.
    let forced = |kind, request| Row {
        kind,
        request,
        want: [
            Feedback(REFUSED),
            Feedback(REFUSED),
            Feedback(PLAN_FEEDBACK),
            Feedback(REFUSED),
            Feedback(REFUSED),
            Feedback(PLAN_FEEDBACK),
            Feedback(PLAN_FEEDBACK),
        ],
    };
    let never = |kind, request, want| Row {
        kind,
        request,
        want: [want; 7],
    };
    vec![
        // Trust: project code is approved only at the trust screen or by a non-project rule.
        never(
            "project_code",
            ask(keys::PROJECT_CODE, &["make"], json!({})),
            Feedback(REFUSED),
        ),
        never(
            "mcp_project_server",
            ask(keys::MCP_PROJECT_SERVER, &["docs"], json!({})),
            Feedback(REFUSED),
        ),
        // AG3: the memory folder.
        never(
            "memory_file",
            ask(keys::MEMORY_FILE, &["/data/memory/MEMORY.md"], json!({})),
            Feedback(MEMORY_FEEDBACK),
        ),
        // T119-010: a command that reads there is told so, not that the folder is written otherwise.
        never(
            "memory_file_by_command",
            ask(
                keys::MEMORY_FILE,
                &["/data"],
                json!({"command": "cat /data/model-x/keys.json"}),
            ),
            Feedback("refused: the command names the memory folder"),
        ),
        // KC0b: the knowledge store folder, like the memory folder; `--auto` never approves it.
        never(
            "knowledge_file",
            ask(
                keys::KNOWLEDGE_FILE,
                &["/data/knowledge/0123456789abcdef/core.sqlite"],
                json!({}),
            ),
            Feedback(KNOWLEDGE_FEEDBACK),
        ),
        // TK0: the team folder (clone and store), like the knowledge store.
        never(
            "team_file",
            ask(
                keys::TEAM_FILE,
                &["/data/team/0123456789abcdef/team.sqlite"],
                json!({}),
            ),
            Feedback(TEAM_FEEDBACK),
        ),
        // Nobody approves a plan or answers a question unattended.
        never(
            "exit_plan",
            ask(keys::EXIT_PLAN, &["*"], json!({"plan": "p"})),
            Reject,
        ),
        Row {
            kind: "ask_user",
            request: ask(keys::ASK_USER, &["*"], json!({"question": "q"})),
            want: [
                Reject,
                Reject,
                Reject,
                Feedback(NO_ANSWER),
                Feedback(NO_ANSWER),
                Reject,
                Reject,
            ],
        },
        // The doom loop: a call that failed twice is refused with its last error.
        never("doom_loop failures=2", doom(2), Feedback(DOOM_FEEDBACK)),
        // FLAG (minor): a doom ask whose call failed fewer than 2 times is approved by --auto.
        Row {
            kind: "doom_loop failures=1",
            request: doom(1),
            want: [
                Feedback(REPEAT_FEEDBACK),
                Once,
                Feedback(REPEAT_FEEDBACK),
                Feedback(REPEAT_FEEDBACK),
                Once,
                Feedback(REPEAT_FEEDBACK),
                Feedback(REPEAT_FEEDBACK),
            ],
        },
        // Ordinary asks: --auto approves them, plan mode refuses with feedback.
        plain(
            "bash",
            ask(keys::BASH, &["echo hi"], json!({"command": "echo hi"})),
        ),
        plain(
            "edit (project file)",
            ask(keys::EDIT, &["/p/src/a.rs"], json!({})),
        ),
        plain(
            "webfetch",
            ask(keys::WEBFETCH, &["https://x.example"], json!({})),
        ),
        plain("task", ask(keys::TASK, &["explore"], json!({}))),
        plain("skill", ask(keys::SKILL, &["pdf"], json!({}))),
        plain("mcp tool", ask("docs_search", &["*"], json!({}))),
        plain(
            "session_search (this project)",
            ask("session_search", &["project"], json!({})),
        ),
        plain(
            "knowledge find in this project",
            ask(keys::KNOWLEDGE, &["find"], json!({})),
        ),
        // Marked `bash` stays `Once` under `--auto` (T47-001 decision): any command runs there,
        // so the marker adds nothing; a command naming a guarded store asks that store first.
        plain(
            "bash with interpreter input (marked)",
            ask(
                keys::BASH,
                &["python3 -", BASH_INTERPRETER_INPUT],
                json!({}),
            ),
        ),
        plain(
            "bash the check could not parse (marked)",
            ask(keys::BASH, &[BASH_UNPARSED], json!({})),
        ),
        Row {
            kind: "external_directory",
            request: ask(keys::EXTERNAL_DIRECTORY, &["/etc/*"], json!({})),
            want: [
                Feedback(REFUSED),
                Once,
                Feedback(PLAN_OUTSIDE),
                Feedback(REFUSED),
                Once,
                Feedback(PLAN_OUTSIDE),
                Once,
            ],
        },
        // A plan run never answers a refused `read` with "use read" (T103-003).
        Row {
            kind: "read of a .env.example",
            request: ask(keys::READ, &["/p/.env.example"], json!({})),
            want: [
                Feedback(REFUSED),
                Once,
                Feedback(REFUSED),
                Feedback(REFUSED),
                Once,
                Feedback(REFUSED),
                Feedback(REFUSED),
            ],
        },
        // T47-001: forced or built-in asks (they ask even in yolo, or in every mode); UI5's FLAGs.
        forced(
            "session_search all projects (forced ask, T45-001)",
            ask("session_search", &["all"], json!({})),
        ),
        forced(
            "knowledge find in every project (forced ask, T49-003)",
            ask(keys::KNOWLEDGE, &["all"], json!({})),
        ),
        forced(
            "edit in the trust store (<state>/trust/*)",
            ask(keys::EDIT, &[STORE_FILE.as_str()], json!({})),
        ),
        forced(
            "edit in the trust store, another case",
            ask(keys::EDIT, &[STORE_FILE.to_uppercase().as_str()], json!({})),
        ),
        forced(
            "bound_file (an edit of a file an approved trust item runs)",
            ask(keys::BOUND_FILE, &["/p/run.sh"], json!({"kind": "edit"})),
        ),
        forced(
            "edit of a config file (hae.json)",
            ask(keys::EDIT, &["/p/hae.json"], json!({})),
        ),
        forced(
            "edit of a config file (.hae/*, relative)",
            ask(keys::EDIT, &[".hae/agents/x.md"], json!({})),
        ),
        forced(
            "edit with one config file among others",
            ask(keys::EDIT, &["/p/src/a.rs", "/p/Hae.JSON"], json!({})),
        ),
        never(
            "read of a .env file",
            ask(keys::READ, &["/p/.env"], json!({})),
            Feedback(REFUSED),
        ),
        never(
            "read of a .env.local file",
            ask(keys::READ, &["/p/.env.local"], json!({})),
            Feedback(REFUSED),
        ),
    ]
}

fn answer(responder: &mut Responder, request: &PermissionRequest) -> PermissionReply {
    let event = AgentEvent::PermissionRequested {
        request: request.clone(),
    };
    match responder.on_event(&event) {
        Some(Op::PermissionReply { request_id, reply }) => {
            assert_eq!(request_id, request.id);
            reply
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_mode_and_ask_kind() {
    let mut failures = Vec::new();
    for row in table() {
        for (i, (mode, auto, plan, questions)) in MODES.iter().enumerate() {
            let mut responder = Responder::new(*auto, *plan, *questions);
            let got = answer(&mut responder, &row.request);
            let ok = match (row.want[i], &got) {
                (Once, PermissionReply::Once) => true,
                (Reject, PermissionReply::Reject { feedback: None }) => true,
                (Feedback(prefix), PermissionReply::Reject { feedback: Some(f) }) => {
                    f.starts_with(prefix)
                }
                _ => false,
            };
            if !ok {
                failures.push(format!(
                    "{} / {mode}: want {:?}, got {got:?}",
                    row.kind, row.want[i]
                ));
            }
            assert!(!responder.doom_stopped());
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// An unattended run never answers `Always` or a decision that outlives the call.
#[test]
fn never_always() {
    for row in table() {
        for (_, auto, plan, questions) in MODES {
            let reply = answer(&mut Responder::new(auto, plan, questions), &row.request);
            assert!(!matches!(reply, PermissionReply::Always), "{}", row.kind);
        }
    }
}

/// With `--auto` the [`DOOM_STOP`]th rejection of one failing call ends the turn: no feedback,
/// one notice, `doom_stopped`. Without `--auto` there is no stop (each ask is simply rejected).
#[test]
fn doom_stop_after_five_rejections() {
    let mut r = Responder::new(true, false, false);
    for n in 1..DOOM_STOP {
        assert!(matches!(
            answer(&mut r, &doom(2)),
            PermissionReply::Reject { feedback: Some(_) }
        ));
        assert!(!r.doom_stopped() && r.take_notice().is_none(), "{n}");
    }
    assert_eq!(
        answer(&mut r, &doom(2)),
        PermissionReply::Reject { feedback: None }
    );
    assert!(r.doom_stopped());
    assert_eq!(
        r.take_notice().as_deref(),
        Some("[doom loop] stopped: the same failing read call was rejected 5 times")
    );
    assert_eq!(r.take_notice(), None);
    // T103-002: a run without `--auto`, and a plan run, go on after a refusal, so they stop too.
    for (auto, plan) in [(false, false), (false, true), (true, true)] {
        let mut r = Responder::new(auto, plan, false);
        for _ in 1..DOOM_STOP {
            answer(&mut r, &doom(1));
        }
        assert!(!r.doom_stopped());
        assert_eq!(
            answer(&mut r, &doom(1)),
            PermissionReply::Reject { feedback: None }
        );
        assert!(r.doom_stopped() && !r.delivered());
    }
}

/// T103-002: asks refused one after another, with no call that succeeds between them, end the
/// turn; a successful call (a subagent's too) starts the count again.
#[test]
fn refusals_in_a_row_stop_the_turn() {
    let ok = AgentEvent::ToolCallFinished {
        call_id: "c".into(),
        title: "read".into(),
        output: String::new(),
        is_error: false,
        metadata: Value::Null,
    };
    let child = AgentEvent::Subagent {
        parent_call_id: "t".into(),
        agent: "explore".into(),
        session_id: "s".into(),
        start: None,
        event: Box::new(ok.clone()),
    };
    let request = ask(keys::BASH, &["make"], json!({}));
    let mut r = Responder::new(false, false, false);
    for reset in [ok, child] {
        for _ in 1..REFUSED_STOP {
            assert!(matches!(
                answer(&mut r, &request),
                PermissionReply::Reject { feedback: Some(_) }
            ));
        }
        assert_eq!(r.on_event(&reset), None);
    }
    for _ in 1..REFUSED_STOP {
        answer(&mut r, &request);
    }
    assert_eq!(
        answer(&mut r, &request),
        PermissionReply::Reject { feedback: None }
    );
    assert!(r.doom_stopped() && !r.delivered());
    assert!(
        r.take_notice()
            .unwrap()
            .starts_with("[stopped] 30 requests")
    );
}

/// Only a plan and a plan run's question are a run's result.
#[test]
fn a_plan_and_its_question_are_delivered() {
    for row in table() {
        let mut r = Responder::new(false, true, false);
        answer(&mut r, &row.request);
        assert_eq!(
            r.delivered(),
            ["exit_plan", "ask_user"].contains(&row.kind),
            "{}",
            row.kind
        );
    }
}

/// The doom feedback carries the call's last real error, not a rejection.
#[test]
fn doom_feedback_names_the_last_error() {
    let mut r = Responder::new(true, false, false);
    let call = ToolCall {
        id: "call-1".into(),
        name: "read".into(),
        arguments: "{\"filePath\":\"x\"}".into(),
    };
    assert_eq!(r.on_event(&AgentEvent::ToolCallStarted { call }), None);
    let finished = AgentEvent::ToolCallFinished {
        call_id: "call-1".into(),
        title: "read".into(),
        output: "File not found: x".into(),
        is_error: true,
        metadata: Value::Null,
    };
    assert_eq!(r.on_event(&finished), None);
    let PermissionReply::Reject {
        feedback: Some(feedback),
    } = answer(&mut r, &doom(2))
    else {
        panic!()
    };
    assert_eq!(
        feedback,
        "You have sent this identical `read` call 2 times and it failed each time. The last \
         error was:\nFile not found: x\n Change the arguments or your approach."
    );
}

/// Only asks get an answer.
#[test]
fn other_events_get_no_op() {
    let mut r = Responder::new(true, false, false);
    for event in [
        AgentEvent::TurnStarted,
        AgentEvent::TextDelta { text: "x".into() },
    ] {
        assert_eq!(r.on_event(&event), None);
    }
}
