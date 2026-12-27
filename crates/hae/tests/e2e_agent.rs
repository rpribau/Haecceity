//! End-to-end turns through the real `hae run` binary against a scripted mock NVIDIA server:
//! tool loops on real files, permission rules from config, malformed model output, provider
//! failures, sessions, custom agents and commands. No network beyond 127.0.0.1.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, ReminderKind, TurnEnd};
use serde_json::{Value, json};

fn completed(run: &Run) {
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert!(run.success, "{run:?}");
}

// ---------------------------------------------------------------- (1) tool loop on real files

#[tokio::test(flavor = "multi_thread")]
async fn tools_in_sequence_and_parallel_change_files_on_disk() {
    let p = Project::new();
    p.write(
        "src/main.rs",
        "fn main() {\n    // TODO: greet\n    println!(\"hi\");\n}\n",
    );
    p.write("src/util.rs", "pub fn util() {}\n");
    p.write("README.md", "# demo\n");
    let main = p.path("src/main.rs").display().to_string();
    let server = MockNvidia::start(vec![
        // step 1: three read-only tools in parallel
        calls(&[
            ("c1", "glob", json!({"pattern": "**/*.rs"})),
            ("c2", "grep", json!({"pattern": "TODO", "path": p.dir})),
            ("c3", "read", json!({"filePath": main})),
        ]),
        // step 2: edit + write in parallel
        calls(&[
            (
                "c4",
                "edit",
                json!({"filePath": main, "oldString": "// TODO: greet", "newString": "// DONE: greet"}),
            ),
            (
                "c5",
                "write",
                json!({"filePath": p.path("out/new.txt"), "content": "line one\nline two\n"}),
            ),
        ]),
        // step 3: bash sees both changes
        calls(&[(
            "c6",
            "bash",
            json!({"command": "cat out/new.txt && grep -c DONE src/main.rs"}),
        )]),
        answer("all done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    assert_eq!(run.text(), "all done");

    assert_eq!(
        p.read("src/main.rs"),
        "fn main() {\n    // DONE: greet\n    println!(\"hi\");\n}\n"
    );
    assert_eq!(p.read("out/new.txt"), "line one\nline two\n");

    let requests = server.requests();
    assert_eq!(requests.len(), 4);
    // results come back in call order with matching ids
    let step1 = tool_messages(&requests[1]);
    let ids: Vec<_> = step1.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["c1", "c2", "c3"]);
    assert!(
        step1[0].1.contains("main.rs") && step1[0].1.contains("util.rs"),
        "{step1:?}"
    );
    assert!(step1[1].1.contains("TODO: greet"), "{step1:?}");
    assert!(step1[2].1.contains("2:     // TODO: greet"), "{step1:?}");
    let step2 = tool_messages(&requests[2]);
    assert_eq!(step2.len(), 5);
    assert_eq!(step2[3].0, "c4");
    assert_eq!(step2[4].0, "c5");
    let step3 = tool_messages(&requests[3]);
    let bash = &step3.last().unwrap().1;
    assert!(
        bash.contains("line one\nline two") && bash.contains('1'),
        "{bash}"
    );
    // no permission prompt was needed for any of this under the default rules
    assert!(run.permission_asks().is_empty(), "{run:?}");
    // the edit diff reached the event stream
    let edit_meta = run.events().into_iter().find_map(|e| match e {
        AgentEvent::ToolCallFinished {
            call_id, metadata, ..
        } if call_id == "c4" => Some(metadata),
        _ => None,
    });
    assert!(
        edit_meta.unwrap()["diff"]
            .as_str()
            .unwrap()
            .contains("+    // DONE: greet")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_edits_to_the_same_file_both_apply() {
    let p = Project::new();
    let file = p.write("a.py", "x = 1\ny = 2\n").display().to_string();
    let server = MockNvidia::start(vec![
        calls(&[
            (
                "e1",
                "edit",
                json!({"filePath": file, "oldString": "x = 1", "newString": "x = 10"}),
            ),
            (
                "e2",
                "edit",
                json!({"filePath": file, "oldString": "y = 2", "newString": "y = 20"}),
            ),
        ]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    assert_eq!(p.read("a.py"), "x = 10\ny = 20\n");
}

// ---------------------------------------------------------------- (2) permissions end to end

const GIT_RULES: &str = r#"{"bash": {"*": "ask", "git *": "allow", "git push *": "deny"}}"#;

#[tokio::test(flavor = "multi_thread")]
async fn bash_patterns_allow_deny_and_ask() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[
            (
                "a",
                "bash",
                json!({"command": "git --version > allowed.txt"}),
            ),
            ("d", "bash", json!({"command": "git push origin main"})),
        ]),
        answer("done"),
    ])
    .await;
    let rules: Value = serde_json::from_str(GIT_RULES).unwrap();
    let cfg = config(&server, json!({ "permission": rules }));
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    // a deny is a tool error, not a rejection: the turn goes on
    completed(&run);
    assert!(run.permission_asks().is_empty(), "{run:?}");
    assert!(
        p.path("allowed.txt").exists(),
        "allowed command did not run"
    );
    let results = run.tool_results();
    assert_eq!(
        results.iter().filter(|(_, err)| *err).count(),
        1,
        "{results:?}"
    );
    assert!(
        results
            .iter()
            .any(|(out, err)| *err && out.contains("git push")),
        "{results:?}"
    );

    // an `ask` command is refused by headless runs without --auto and never executes; the model
    // is told and the turn goes on to its answer (T103-002)
    let server = MockNvidia::start(vec![
        calls(&[("q", "bash", json!({"command": "touch asked.txt"}))]),
        answer("not done: refused"),
    ])
    .await;
    let cfg = config(&server, json!({ "permission": rules }));
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    assert!(
        run.tool_results()[0].0.starts_with("refused: nobody"),
        "{run:?}"
    );
    assert_eq!(
        run.permission_asks(),
        [("bash".into(), vec!["touch asked.txt".into()])]
    );
    assert!(!p.path("asked.txt").exists());

    // ... and approved once with --auto
    let server = MockNvidia::start(vec![
        calls(&[("q", "bash", json!({"command": "touch asked.txt"}))]),
        answer("ok"),
    ])
    .await;
    let cfg = config(&server, json!({ "permission": rules }));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    completed(&run);
    assert!(p.path("asked.txt").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn deny_rule_still_applies_with_auto() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[(
            "d",
            "bash",
            json!({"command": "git push --force origin main"}),
        )]),
        answer("ok"),
    ])
    .await;
    let rules: Value = serde_json::from_str(GIT_RULES).unwrap();
    let cfg = config(&server, json!({ "permission": rules }));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    completed(&run);
    assert!(run.tool_results()[0].1, "{run:?}");
}

/// T1-001: a lone `&` (background operator) is not treated as a command separator, so the
/// command after it inherits the permission of the first one.
#[tokio::test(flavor = "multi_thread")]
async fn background_operator_does_not_smuggle_a_second_command() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[(
            "b",
            "bash",
            json!({"command": "git status & touch pwned.txt"}),
        )]),
        answer("ok"),
    ])
    .await;
    // the README example: everything asks, `git status` is allowed
    let cfg = config(
        &server,
        json!({"permission": {"bash": {"*": "ask", "git status *": "allow"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        !p.path("pwned.txt").exists(),
        "`touch` ran without a permission prompt: {run:?}"
    );
    assert!(
        run.permission_asks()
            .iter()
            .any(|(_, patterns)| patterns.iter().any(|p| p.starts_with("touch"))),
        "{run:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dotenv_reads_ask_by_default_and_honour_deny() {
    let p = Project::new();
    p.write(".env", "SECRET_TOKEN=hunter2\n");
    p.write(".env.example", "SECRET_TOKEN=\n");
    let env = p.path(".env").display().to_string();
    let example = p.path(".env.example").display().to_string();

    // default rules: .env.example is readable, .env asks (rejected headless)
    let server = MockNvidia::start(vec![
        calls(&[("x", "read", json!({"filePath": example}))]),
        calls(&[("e", "read", json!({"filePath": env}))]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    assert_eq!(
        run.permission_asks(),
        [("read".into(), vec![".env".into()])]
    );
    assert!(!run.stdout.contains("hunter2"), "{run:?}");

    // README rule `"read": {"*.env": "deny"}`: denied without asking, even with --auto
    let server = MockNvidia::start(vec![
        calls(&[("e", "read", json!({"filePath": env}))]),
        answer("ok"),
    ])
    .await;
    let cfg = config(&server, json!({"permission": {"read": {"*.env": "deny"}}}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    completed(&run);
    assert!(run.tool_results()[0].1);
    assert!(!run.stdout.contains("hunter2"), "{run:?}");
    let sub = p
        .write("sub/.env", "SECRET_TOKEN=hunter3\n")
        .display()
        .to_string();
    let server = MockNvidia::start(vec![
        calls(&[("e", "read", json!({"filePath": sub}))]),
        answer("ok"),
    ])
    .await;
    let cfg = config(&server, json!({"permission": {"read": {"*.env": "deny"}}}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    assert!(!run.stdout.contains("hunter3"), "{run:?}");
}

/// T1-002: the `read *.env` protection only guards the `read` tool; `grep` over the project
/// prints the secret lines of `.env` without any prompt.
#[tokio::test(flavor = "multi_thread")]
async fn grep_does_not_leak_protected_dotenv() {
    let p = Project::new();
    p.write(".env", "SECRET_TOKEN=hunter2\n");
    p.write("src/a.rs", "const TOKEN: &str = \"\";\n");
    let server = MockNvidia::start(vec![
        calls(&[
            ("g1", "grep", json!({"pattern": "TOKEN"})),
            ("g2", "grep", json!({"pattern": "TOKEN", "path": ".env"})),
            (
                "g3",
                "grep",
                json!({"pattern": "TOKEN", "include": "*.env"}),
            ),
        ]),
        answer("ok"),
    ])
    .await;
    let cfg = config(&server, json!({"permission": {"read": {"*.env": "deny"}}}));
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    let requests = server.requests();
    let sent = tool_messages(&requests[1]);
    assert!(
        sent.iter().all(|(_, out)| !out.contains("hunter2")),
        "the .env secret was sent to the model: {sent:?}\n{run:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn paths_outside_the_project_ask_external_directory() {
    let p = Project::new();
    let outside = p.home.path().canonicalize().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "classified").unwrap();
    let server = MockNvidia::start(vec![
        calls(&[
            ("r", "read", json!({"filePath": outside.join("secret.txt")})),
            (
                "w",
                "write",
                json!({"filePath": "../outside/new.txt", "content": "x"}),
            ),
            ("b", "bash", json!({"command": "ls", "workdir": outside})),
        ]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let asks = run.permission_asks();
    assert!(
        asks.iter().all(|(perm, _)| perm == "external_directory"),
        "{asks:?}"
    );
    assert!(!asks.is_empty());
    assert!(!run.stdout.contains("classified"));
    assert!(!outside.join("new.txt").exists());
}

/// T1-003: a symlink inside the project that points outside it bypasses the
/// `external_directory` check (paths are compared lexically, never canonicalised).
#[tokio::test(flavor = "multi_thread")]
async fn symlink_out_of_the_project_asks_external_directory() {
    let p = Project::new();
    let outside = p.home.path().canonicalize().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "classified").unwrap();
    std::os::unix::fs::symlink(&outside, p.path("link")).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[
            ("r", "read", json!({"filePath": p.path("link/secret.txt")})),
            (
                "w",
                "write",
                json!({"filePath": p.path("link/planted.txt"), "content": "x"}),
            ),
        ]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert!(
        !outside.join("planted.txt").exists(),
        "wrote outside the project: {run:?}"
    );
    assert!(
        !run.stdout.contains("classified"),
        "read outside the project: {run:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_agent_hides_edit_tools_and_asks_for_bash() {
    let p = Project::new();
    // The headless plan run rejects bash with feedback, so the model goes on to its plan.
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": "touch x"}))]),
        calls(&[("e", "exit_plan", json!({"plan": "1. touch x"}))]),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--agent", "plan", "--format", "json", "go"],
    )
    .await;
    let tools = tool_names(&server.requests()[0]);
    assert!(
        !tools.contains(&"edit".into()) && !tools.contains(&"write".into()),
        "{tools:?}"
    );
    assert!(tools.contains(&"read".into()));
    assert_eq!(run.turn_end(), Some(TurnEnd::PermissionRejected), "{run:?}");
    assert!(!p.path("x").exists());
}

// ---------------------------------------------------------------- (4) malformed model output

#[tokio::test(flavor = "multi_thread")]
async fn invalid_json_and_unknown_tools_are_reported_to_the_model() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![
            call(0, "bad", "read", r#"{"filePath": "#),
            call(1, "unk", "delete_everything", "{}"),
            call(2, "schema", "read", r#"{"path": "x"}"#),
            call(3, "case", "READ", r#"{"filePath": "a.txt"}"#),
            finish("tool_calls"),
        ]),
        answer("recovered"),
    ])
    .await;
    p.write("a.txt", "alpha\n");
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let sent = tool_messages(&server.requests()[1]);
    assert_eq!(sent.len(), 4, "{sent:?}");
    for (id, content) in &sent[..3] {
        assert!(
            content.contains("The arguments provided to the tool are invalid")
                || content.contains("unknown tool"),
            "{id}: {content}"
        );
    }
    assert!(sent[3].1.contains("1: alpha"), "{sent:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn fragmented_tool_call_chunks_are_reassembled() {
    let p = Project::new();
    p.write("a.txt", "alpha\n");
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![
            reasoning("let me read"),
            call(0, "f1", "read", ""),
            args(0, r#"{"file"#),
            call(1, "f2", "glob", ""),
            args(0, r#"Path": "a.t"#),
            args(1, r#"{"pattern":"*.txt"}"#),
            args(0, r#"xt"}"#),
            finish("tool_calls"),
            usage(10, 5),
        ]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let sent = tool_messages(&server.requests()[1]);
    assert!(sent[0].1.contains("1: alpha"), "{sent:?}");
    assert!(sent[1].1.contains("a.txt"), "{sent:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn duplicated_tool_call_chunk_degrades_gracefully() {
    let p = Project::new();
    let whole = call(0, "d1", "write", r#"{"filePath":"dup.txt","content":"x"}"#);
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![whole.clone(), whole, finish("tool_calls")]),
        // the first answer follows a failed call, so it gets the failed-command reminder
        answer("ok"),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    // the concatenated arguments are invalid JSON: reported to the model, nothing written
    completed(&run);
    assert!(run.tool_results()[0].1, "{run:?}");
    assert!(!p.path("dup.txt").exists());
}

/// T1-004: a stream that ends without `[DONE]` or a `finish_reason` (connection closed
/// cleanly mid-answer) is treated as a complete answer and the turn reports success.
#[tokio::test(flavor = "multi_thread")]
async fn stream_closed_mid_answer_is_not_a_completed_turn() {
    let p = Project::new();
    let server = MockNvidia::start(vec![Reply::Cut(vec![text("The answer is 4")])]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert_ne!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn stream_cut_mid_tool_call_does_not_execute_a_partial_call() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Cut(vec![call(
            0,
            "w",
            "write",
            r#"{"filePath":"cut.txt","content":"hel"#,
        )]),
        answer("ok"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert!(!p.path("cut.txt").exists(), "{run:?}");
    assert!(run.turn_end().is_some(), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_reset_before_any_output_is_retried() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Reset(vec![call(0, "w", "write", r#"{"filePath":"r.txt","#)]),
        answer("after reset"),
    ])
    .await;
    let cfg = config(&server, json!({"provider": {"max_retries": 1}}));
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    assert!(
        run.events()
            .iter()
            .any(|e| matches!(e, AgentEvent::Retrying { .. }))
    );
    assert_eq!(run.text(), "after reset");
    assert!(!p.path("r.txt").exists());
}

/// T13-001: a turn that ended with no answer and no tool call is a failure, exit 1.
fn no_answer(run: &Run) {
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(!run.success, "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn normal_final_answer_ends_completed_with_exit_zero() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("All tests pass.")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.text(), "All tests pass.");
}

#[tokio::test(flavor = "multi_thread")]
async fn empty_and_reasoning_only_responses_end_the_turn() {
    // T6-001: an empty answer gets one reminder; the second empty answer ends the turn.
    // T13-001: that end is a failure, not `completed`, so headless exits 1.
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![finish("stop")]),
        Reply::Sse(vec![finish("stop")]),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert!(
        matches!(run.turn_end(), Some(TurnEnd::Failed { ref message }) if message.contains("no answer")),
        "{run:?}"
    );
    no_answer(&run);
    assert_eq!(server.requests().len(), 2);
    assert!(run.events().iter().any(|e| matches!(
        e,
        AgentEvent::Reminder {
            kind: ReminderKind::EmptyAnswer
        }
    )));

    let server = MockNvidia::start(vec![
        Reply::Sse(vec![reasoning("I should answer 4."), finish("stop")]),
        Reply::Sse(vec![reasoning("I should answer 4."), finish("stop")]),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "go"]).await;
    no_answer(&run);
    assert_eq!(run.stdout.trim(), "", "reasoning must not leak into stdout");
}

#[tokio::test(flavor = "multi_thread")]
async fn length_with_no_output_retries_without_thinking() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![
            reasoning("hmm ".repeat(50).as_str()),
            finish("length"),
        ]),
        answer("short"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["chat_template_kwargs"]["enable_thinking"], true);
    assert_eq!(
        requests[1]["chat_template_kwargs"]["enable_thinking"],
        false
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn garbage_sse_payload_fails_the_turn() {
    let p = Project::new();
    let server = MockNvidia::start(vec![Reply::Sse(vec!["{not json".into()])]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    assert!(
        matches!(run.turn_end(), Some(TurnEnd::Failed { .. })),
        "{run:?}"
    );
    assert!(!run.success);
}

// ---------------------------------------------------------------- (5) provider failures

#[tokio::test(flavor = "multi_thread")]
async fn rate_limit_then_success() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Status(429, r#"{"status":429,"title":"Too Many Requests"}"#.into()),
        answer("finally"),
    ])
    .await;
    let cfg = config(&server, json!({"provider": {"max_retries": 2}}));
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    let retries: Vec<_> = run
        .events()
        .into_iter()
        .filter(|e| matches!(e, AgentEvent::Retrying { .. }))
        .collect();
    assert_eq!(retries.len(), 1, "{run:?}");
    assert_eq!(run.text(), "finally");
}

#[tokio::test(flavor = "multi_thread")]
async fn auth_failure_is_not_retried_and_exits_1() {
    let p = Project::new();
    let server = MockNvidia::start(vec![Reply::Status(401, "Unauthorized".into())]).await;
    let cfg = config(&server, json!({"provider": {"max_retries": 3}}));
    let run = hae(&p, &cfg, &["run", "go"]).await;
    assert!(!run.success && run.code == Some(1), "{run:?}");
    assert_eq!(server.requests().len(), 1);
    assert!(run.stderr.contains("authentication failed"), "{run:?}");
    assert!(!run.stderr.contains("test-key"), "the key leaked: {run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_model_falls_back_then_fails_without_fallbacks() {
    let p = Project::new();
    let not_found = r#"{"status":404,"title":"Not Found","detail":"Function 'abc': Not found for account 'x'"}"#;
    let server = MockNvidia::start(vec![
        Reply::Status(404, not_found.into()),
        answer("from fallback"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"fallback_models": ["nvidia/nemotron-3-super-120b-a12b"]}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    let requests = server.requests();
    assert_eq!(requests[0]["model"], "nvidia/nemotron-3-ultra-550b-a55b");
    assert_eq!(requests[1]["model"], "nvidia/nemotron-3-super-120b-a12b");
    assert!(run.events().iter().any(|e| matches!(
        e,
        AgentEvent::SettingsChanged { model, .. } if model == "nvidia/nemotron-3-super-120b-a12b"
    )));

    let server = MockNvidia::start(vec![Reply::Status(404, not_found.into())]).await;
    let run = hae(&p, &config(&server, json!({})), &["run", "go"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("unavailable"), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn server_error_without_retries_fails() {
    let p = Project::new();
    let server = MockNvidia::start(vec![Reply::Status(
        503,
        r#"{"message":"upstream overloaded"}"#.into(),
    )])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    match run.turn_end() {
        Some(TurnEnd::Failed { message }) => assert!(message.contains("upstream overloaded")),
        other => panic!("{other:?}\n{run:?}"),
    }
    assert_eq!(run.code, Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_stream_is_retried_with_and_without_output() {
    let p = Project::new();
    let server = MockNvidia::start(vec![Reply::Stall(vec![]), answer("woke up")]).await;
    let cfg = config(
        &server,
        json!({"provider": {"max_retries": 1, "stream_idle_timeout_ms": 300}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    assert_eq!(run.text(), "woke up");

    // T15-002: a stall after output is retried too; the stall on the retry ends the turn.
    let stall = || Reply::Stall(vec![text("partial")]);
    let server = MockNvidia::start(vec![stall(), stall()]).await;
    let cfg = config(
        &server,
        json!({"provider": {"max_retries": 1, "stream_idle_timeout_ms": 300}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    match run.turn_end() {
        Some(TurnEnd::Failed { message }) => assert!(message.contains("idle"), "{message}"),
        other => panic!("{other:?}\n{run:?}"),
    }
    assert!(run.elapsed < std::time::Duration::from_secs(10), "{run:?}");
    assert_eq!(server.requests().len(), 2, "one retry, then the idle error");
    assert_eq!(
        run.stdout.matches("\"type\":\"retrying\"").count(),
        1,
        "{run:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn context_overflow_error_compacts_and_retries() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        Reply::Status(
            400,
            r#"{"message":"This model's maximum context length is 262144 tokens."}"#.into(),
        ),
        answer("SUMMARY: user said go"),
        answer("continued"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let events = run.events();
    assert!(events.contains(&AgentEvent::CompactionStarted { auto: true }));
    assert!(events.contains(&AgentEvent::CompactionFinished));
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert!(
        requests[1]
            .get("tools")
            .is_none_or(|t| t.as_array().is_none_or(Vec::is_empty))
    );
    let retry = requests[2]["messages"].to_string();
    assert!(retry.contains("SUMMARY: user said go"), "{retry}");
    let session = &p.sessions()[0];
    assert!(session["summary_index"].is_u64(), "{session}");
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_near_the_window_triggers_auto_compaction() {
    let p = Project::new();
    let model = "nvidia/nemotron-3-ultra-550b-a55b";
    let server = MockNvidia::start(vec![
        Reply::Sse(vec![
            call(0, "c", "glob", r#"{"pattern":"*"}"#),
            finish("tool_calls"),
            usage(960, 20),
        ]),
        answer("the summary"),
        answer("done after compaction"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"models": {model: {"context_window": 1000, "max_output_tokens": 50}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    assert!(
        run.events()
            .contains(&AgentEvent::CompactionStarted { auto: true }),
        "{run:?}"
    );
    assert_eq!(run.text(), "done after compaction");
}

#[tokio::test(flavor = "multi_thread")]
async fn unreachable_provider_fails_fast() {
    let p = Project::new();
    // bind then drop: nothing listens on this port any more
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cfg = json!({"provider": {"base_url": format!("http://127.0.0.1:{port}"),
        "api_key": "test-key", "requests_per_minute": 0, "max_retries": 0}});
    let run = hae(&p, &cfg, &["run", "go"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("transport"), "{run:?}");
}

// ---------------------------------------------------------------- (6) sessions

#[tokio::test(flavor = "multi_thread")]
async fn continue_and_session_resume_the_history() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        answer("first answer"),
        answer("second answer"),
        answer("third answer"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let first = hae(&p, &cfg, &["run", "--format", "json", "hello one"]).await;
    completed(&first);
    let id = match &first.events_sans_notice()[0] {
        AgentEvent::SessionStarted { session_id, .. } => session_id.clone(),
        other => panic!("{other:?}"),
    };
    let second = hae(
        &p,
        &cfg,
        &["run", "--continue", "--format", "json", "hello two"],
    )
    .await;
    completed(&second);
    let third = hae(
        &p,
        &cfg,
        &["run", "--session", &id, "--format", "json", "hello three"],
    )
    .await;
    completed(&third);
    let requests = server.requests();
    let history = requests[2]["messages"].to_string();
    for needle in [
        "hello one",
        "first answer",
        "hello two",
        "second answer",
        "hello three",
    ] {
        assert!(history.contains(needle), "{needle} missing from {history}");
    }
    let sessions = p.sessions();
    assert_eq!(sessions.len(), 1, "resume must not create a new session");
    assert_eq!(sessions[0]["messages"].as_array().unwrap().len(), 6);

    let bogus = hae(&p, &cfg, &["run", "--session", "ses_nope", "go"]).await;
    assert_eq!(bogus.code, Some(1), "{bogus:?}");
    let escape = hae(&p, &cfg, &["run", "--session", "../../etc/passwd", "go"]).await;
    assert_eq!(escape.code, Some(1), "{escape:?}");
}

/// A session file written by hand: `updated` sorts it ahead of every session the run wrote.
fn write_session(p: &Project, id: &str, project: Option<&str>, messages: Value) {
    let mut session = json!({
        "id": id, "agent": "build", "model": "nvidia/nemotron-3-ultra-550b-a55b", "thinking": true,
        "messages": messages, "todos": [], "summary_index": null,
        "last_usage": {"prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "total_tokens": 0},
        "total_usage": {"prompt_tokens": 0, "completion_tokens": 0, "reasoning_tokens": 0, "total_tokens": 0},
        "created_at": 4_000_000_000u64, "updated_at": 4_000_000_000u64,
    });
    if let Some(project) = project {
        session["project"] = project.into();
    }
    std::fs::create_dir_all(p.sessions_dir()).unwrap();
    std::fs::write(
        p.sessions_dir().join(format!("{id}.json")),
        session.to_string(),
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn continue_resumes_the_latest_session_of_this_project_with_a_prompt() {
    // T29-001: `--continue` took the newest session of any directory, even one with no prompt.
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("first answer"), answer("second answer")]).await;
    let cfg = config(&server, json!({}));
    completed(&hae(&p, &cfg, &["run", "--format", "json", "hello one"]).await);
    let project = p.dir.display().to_string();
    let user = |text: &str| json!([{"role": "user", "content": text}]);
    write_session(
        &p,
        "ses_elsewhere",
        Some("/somewhere/else"),
        user("other project prompt"),
    );
    write_session(&p, "ses_empty", Some(&project), json!([]));
    let second = hae(
        &p,
        &cfg,
        &["run", "--continue", "--format", "json", "hello two"],
    )
    .await;
    completed(&second);
    let history = server.requests()[1]["messages"].to_string();
    assert!(
        history.contains("hello one") && history.contains("first answer"),
        "{history}"
    );
    assert!(!history.contains("other project prompt"), "{history}");
    assert!(!second.events().iter().any(|e| matches!(
        e,
        AgentEvent::SessionStarted { session_id, .. } if session_id == "ses_empty"
    )));
}

#[tokio::test(flavor = "multi_thread")]
async fn continue_without_sessions_is_an_error() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--continue", "go"],
    )
    .await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("no session"), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn api_key_never_reaches_sessions_or_trace_logs() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": "echo ran"}))]),
        answer("ok"),
    ])
    .await;
    let mut cfg = config(&server, json!({}));
    cfg["provider"]["api_key"] = json!(concat!("nvapi-", "SUPERSECRET-123")); // split: keeps the secret-scan grep clean
    let run = hae_env(
        &p,
        &cfg,
        &["run", "--format", "json", "go"],
        &[("HAE_LOG", "trace")],
    )
    .await;
    completed(&run);
    let mut haystack = run.stdout.clone() + &run.stderr;
    for dir in ["data", "state"] {
        for entry in walk(&p.home.path().join(dir)) {
            haystack.push_str(&String::from_utf8_lossy(&std::fs::read(entry).unwrap()));
        }
    }
    assert!(haystack.len() > 100);
    assert!(
        !haystack.contains("SUPERSECRET"),
        "the API key was written somewhere"
    );
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- (9) custom agents and commands

#[tokio::test(flavor = "multi_thread")]
async fn custom_agent_prompt_permissions_and_step_limit() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("g", "glob", json!({"pattern": "*"}))]),
        Reply::Sse(vec![text("final words"), finish("stop")]),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"agent": {"review": {
            "mode": "primary",
            "description": "Read-only code review",
            "prompt": "You are REVIEWBOT.",
            "steps": 2,
            "temperature": 0.25,
            "permission": {"edit": "deny", "bash": {"*": "ask", "git diff *": "allow"}}
        }}}),
    );
    let run = hae(
        &p,
        &cfg,
        &["run", "--agent", "review", "--format", "json", "go"],
    )
    .await;
    assert_eq!(run.turn_end(), Some(TurnEnd::MaxSteps), "{run:?}");
    let requests = server.requests();
    assert!(
        requests[0]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("REVIEWBOT")
    );
    let tools = tool_names(&requests[0]);
    assert!(
        !tools.contains(&"edit".into()) && tools.contains(&"bash".into()),
        "{tools:?}"
    );
    assert_eq!(requests[0]["temperature"], 0.25);
    assert_eq!(requests[1]["tool_choice"], "auto", "{}", requests[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_agent_is_rejected_at_startup() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--agent", "nope", "go"],
    )
    .await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stderr.contains("nope"), "{run:?}");
    assert!(server.requests().is_empty());
}

/// T1-005: `hae run "/name args"` sends the literal text; custom commands are only reachable
/// from the TUI, so evals cannot use them.
#[tokio::test(flavor = "multi_thread")]
async fn headless_run_expands_custom_commands() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let cfg = config(
        &server,
        json!({"command": {"test": {"template": "Run the tests for $ARGUMENTS and fix failures"}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "/test src/parser"]).await;
    completed(&run);
    let user = server.requests()[0]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .unwrap()["content"]
        .clone();
    assert_eq!(user, "Run the tests for src/parser and fix failures");
}

#[tokio::test(flavor = "multi_thread")]
async fn file_references_in_the_prompt_are_attached() {
    let p = Project::new();
    p.write("notes.md", "remember the milk\n");
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "summarise @notes.md please"],
    )
    .await;
    completed(&run);
    assert!(
        server.requests()[0]["messages"]
            .to_string()
            .contains("remember the milk")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_md_is_in_the_system_prompt() {
    let p = Project::new();
    p.write("AGENTS.md", "Always answer in haiku.\n");
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let system = server.requests()[0]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(system.contains("Always answer in haiku."), "{system}");
}

// ---------------------------------------------------------------- (10) declared limitations

/// Headless runs without `--auto` refuse every ask, tell the model, and go on to an answer
/// (T103-002; ARCHITECTURE §5).
#[tokio::test(flavor = "multi_thread")]
async fn headless_without_auto_refuses_asks_and_still_answers() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", json!({"filePath": "/etc/hosts"}))]),
        answer("I could not read it"),
    ])
    .await;
    let run = hae(&p, &config(&server, json!({})), &["run", "go"]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.stdout.trim(), "I could not read it");
    assert!(
        run.stderr
            .contains("[permission] rejected external_directory"),
        "{run:?}"
    );
}

/// Baseline recommendation 5: with `--auto`, a call that already failed twice is rejected with
/// feedback instead of approved, even when other calls sit between the failures.
#[tokio::test(flavor = "multi_thread")]
async fn auto_rejects_a_repeated_failing_call_with_feedback() {
    let p = Project::new();
    let missing = json!({"filePath": p.path("missing.txt")});
    let other = json!({"pattern": "*.txt"});
    let server = MockNvidia::start(vec![
        calls(&[("r1", "read", missing.clone())]),
        calls(&[("g1", "glob", other.clone())]),
        calls(&[("r2", "read", missing.clone())]),
        calls(&[("g2", "glob", json!({"pattern": "*.md"}))]),
        calls(&[("r3", "read", missing)]),
        answer("changed approach"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    assert_eq!(
        run.permission_asks(),
        [("doom_loop".into(), vec!["read".into()])]
    );
    let last = server.requests().pop().unwrap();
    let (id, content) = tool_messages(&last).pop().unwrap();
    assert_eq!(id, "r3");
    // Tuning round 3: the feedback names the tool and its last error; "Re-read the file" is for
    // `edit` only.
    let (_, error) = tool_messages(&server.requests()[1]).pop().unwrap();
    assert_eq!(
        content,
        format!(
            "You have sent this identical `read` call 2 times and it failed each time. The last \
             error was:\n{error}\n Change the arguments or your approach."
        )
    );
    assert!(error.contains("not found"), "{error}");
}

/// "Re-read the file" stays in the doom feedback for `edit`, with the last error.
#[tokio::test(flavor = "multi_thread")]
async fn auto_doom_feedback_for_edit_says_re_read() {
    let p = Project::new();
    p.write("a.txt", "one\n");
    let miss = json!({"filePath": p.path("a.txt"), "oldString": "zzz", "newString": "y"});
    let server = MockNvidia::start(vec![
        calls(&[("e1", "edit", miss.clone())]),
        calls(&[("e2", "edit", miss.clone())]),
        calls(&[("e3", "edit", miss)]),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let (_, content) = tool_messages(&server.requests().pop().unwrap())
        .pop()
        .unwrap();
    assert!(
        content.starts_with("You have sent this identical `edit` call 2 times")
            && content.contains("The last error was:\nCould not find oldString in the file.")
            && content.ends_with("Re-read the file and change your approach."),
        "{content}"
    );
}

/// Tuning round 2: with `--auto`, the 5th doom-loop rejection of the same call ends the turn
/// instead of burning steps to `max_steps`.
#[tokio::test(flavor = "multi_thread")]
async fn auto_ends_the_turn_after_five_rejections_of_the_same_call() {
    let p = Project::new();
    let missing = json!({"filePath": p.path("missing.txt")});
    // 2 plain failures, then 5 rejections; the 8th step must never be requested.
    let mut script: Vec<_> = (1..=8)
        .map(|i| calls(&[(&format!("r{i}"), "read", missing.clone())]))
        .collect();
    script.push(answer("unreachable"));
    let server = MockNvidia::start(script).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    // Its own exit code, documented in `hae run --help`, so callers can tell it from success.
    assert_eq!(run.code, Some(3), "{run:?}");
    assert_eq!(run.turn_end(), Some(TurnEnd::PermissionRejected), "{run:?}");
    assert_eq!(run.permission_asks().len(), 5, "{run:?}");
    // Feedback of the 4 earlier rejections carries the real error, not a nested rejection.
    let last = server.requests().pop().unwrap();
    let (_, content) = tool_messages(&last).pop().unwrap();
    assert_eq!(content.matches("You have sent").count(), 1, "{content}");
    let help = hae(&p, &config(&server, json!({})), &["run", "--help"]).await;
    assert!(
        help.stdout.contains(
            "3  the run stopped a turn that got nowhere: one repeated call refused 5 times"
        ),
        "{help:?}"
    );
    assert_eq!(server.requests().len(), 7);
    assert!(
        run.stderr
            .contains("[doom loop] stopped: the same failing read call was rejected 5 times"),
        "{run:?}"
    );
}

/// T19-002: a repeated call to the unknown tool `finish` is a failing call like any other, so
/// with `--auto` the 5th doom-loop rejection ends the turn; its error names the real tools.
#[tokio::test(flavor = "multi_thread")]
async fn auto_ends_the_turn_after_five_rejections_of_an_unknown_finish_call() {
    let p = Project::new();
    // 2 plain failures, then 5 rejections; the 8th step must never be requested.
    let mut script: Vec<_> = (1..=8)
        .map(|i| calls(&[(&format!("f{i}"), "finish", json!({}))]))
        .collect();
    script.push(answer("unreachable"));
    let server = MockNvidia::start(script).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert_eq!(run.code, Some(3), "{run:?}");
    assert_eq!(run.turn_end(), Some(TurnEnd::PermissionRejected), "{run:?}");
    assert_eq!(run.permission_asks().len(), 5, "{run:?}");
    assert_eq!(server.requests().len(), 7);
    let last = server.requests().pop().unwrap();
    let (_, content) = tool_messages(&last).pop().unwrap();
    assert!(content.contains("Available tools: "), "{content}");
    assert!(content.contains("There is no tool `finish`"), "{content}");
}

/// No model sends `reasoning_budget` by default (tuning1-ab.md); a config override still does.
#[tokio::test(flavor = "multi_thread")]
async fn reasoning_budget_is_sent_only_when_configured() {
    let p = Project::new();
    let lightning = "nvidia/nemotron-3.5-lightning-30b-a3b";
    for (extra, expected) in [
        (json!({ "model": lightning }), Value::Null),
        (
            json!({ "model": "nvidia/nemotron-3-ultra-550b-a55b" }),
            Value::Null,
        ),
        (
            json!({ "model": lightning, "models": { lightning: { "reasoning_budget": 512 } } }),
            json!(512),
        ),
    ] {
        let server = MockNvidia::start(vec![answer("ok")]).await;
        let cfg = config(&server, extra.clone());
        completed(&hae(&p, &cfg, &["run", "--format", "json", "go"]).await);
        assert_eq!(
            server.requests()[0]["reasoning_budget"],
            expected,
            "{extra}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn round4_reminders_show_in_the_json_event_stream() {
    // docs/eval/hard-baseline.md items 1, 5 and 6, with the real write and bash tools.
    let p = Project::new();
    let writes: Vec<_> = ["w1", "w2", "w3", "w4", "w5"]
        .iter()
        .map(|id| {
            let path = p.path(&format!("{id}.txt"));
            (*id, "write", json!({"filePath": path, "content": "x\n"}))
        })
        .collect();
    let server = MockNvidia::start(vec![
        calls(&writes),
        calls(&[("b1", "bash", json!({"command": "echo same; exit 1"}))]),
        calls(&[("b2", "bash", json!({"command": "echo same && exit 1"}))]),
        calls(&[("b3", "bash", json!({"command": "(echo same; exit 2)"}))]),
        answer("done"),
        answer("Stopping: the command always fails."),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    let kinds: Vec<_> = run
        .events()
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Reminder { kind } => Some(*kind),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ReminderKind::VerifyEdits,
            ReminderKind::RepeatedError,
            ReminderKind::FailedCommand
        ]
    );
    assert_eq!(server.requests().len(), 6);
}

/// Code fed to an interpreter asks even under the default `* allow`; headless `--auto` approves
/// it like any other ask, so scripted runs and the eval are unaffected.
#[tokio::test(flavor = "multi_thread")]
async fn marked_bash_asks_by_default_and_auto_still_runs_it() {
    let p = Project::new();
    let command = json!({"command": "echo 'touch marked.txt' | sh"});
    let server =
        MockNvidia::start(vec![calls(&[("m", "bash", command.clone())]), answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    assert_eq!(
        run.permission_asks(),
        [(
            "bash".into(),
            vec![
                "echo 'touch marked.txt'".into(),
                "sh".into(),
                "<code fed to an interpreter>".into()
            ]
        )]
    );
    assert!(!p.path("marked.txt").exists());

    let server = MockNvidia::start(vec![calls(&[("m", "bash", command)]), answer("ok")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    completed(&run);
    assert!(p.path("marked.txt").exists(), "{run:?}");
}

/// V3: the verdict comes right before `turn_finished` in `--format json`, and as one
/// `[verdict]` stderr line after the answer in `--format text`.
#[tokio::test(flavor = "multi_thread")]
async fn the_verdict_is_printed_before_the_turn_ends() {
    let p = Project::new();
    let script = || {
        vec![
            calls(&[("w", "bash", json!({"command": "echo hello > out.txt"}))]),
            answer("wrote it"),
        ]
    };
    let server = MockNvidia::start(script()).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "json", "go"]).await;
    completed(&run);
    let events = run.events();
    let kinds: Vec<&str> = events
        .iter()
        .rev()
        .take(2)
        .map(|e| match e {
            AgentEvent::TurnVerdict { .. } => "turn_verdict",
            AgentEvent::TurnFinished { .. } => "turn_finished",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["turn_finished", "turn_verdict"], "{run:?}");
    let server = MockNvidia::start(script()).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "text", "go"]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.stdout, "wrote it\n");
    assert!(
        run.stderr
            .ends_with("[verdict] unchecked: nothing ran after the change to out.txt (step 1)\n"),
        "{run:?}"
    );
}

/// V5: `verify.strict` makes an `unchecked` or `no_change` turn exit 4; without it the exit stays 0.
#[tokio::test]
async fn strict_exits_4_on_a_weak_verdict() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("w", "bash", json!({"command": "echo hello > out.txt"}))]),
        answer("wrote it"),
    ])
    .await;
    let cfg = config(&server, json!({"verify": {"strict": true}}));
    let run = hae(&p, &cfg, &["run", "--auto", "--format", "text", "go"]).await;
    assert_eq!(run.code, Some(4), "{run:?}");
    assert!(run.stderr.contains("[verdict] unchecked"), "{run:?}");

    let server = MockNvidia::start(vec![answer("nothing to do")]).await;
    let cfg = config(&server, json!({"verify": {"strict": true}}));
    let run = hae(&p, &cfg, &["run", "--auto", "go"]).await;
    assert_eq!(run.code, Some(4), "{run:?}");

    let server = MockNvidia::start(vec![answer("nothing to do")]).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--auto", "go"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");

    // a declared check decides under `strict` too: passing → 0, failing → 4
    let script = || {
        vec![
            calls(&[("w", "bash", json!({"command": "echo hello > out.txt"}))]),
            answer("wrote it"),
        ]
    };
    let strict = json!({"verify": {"strict": true}});
    let server = MockNvidia::start(script()).await;
    let args = ["run", "--auto", "--check", "test -f out.txt", "go"];
    let run = hae(&p, &config(&server, strict.clone()), &args).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let server = MockNvidia::start(script()).await;
    let args = ["run", "--auto", "--check", "false", "go"];
    let run = hae(&p, &config(&server, strict), &args).await;
    assert_eq!(run.code, Some(4), "{run:?}");
}

/// V6: `--check` is the turn's declared check: passing → `verified` and exit 0, failing →
/// `failing` and exit 4; a project `verify.command` stays pending under `--auto` (TR2) and is
/// printed with what it would run.
#[tokio::test(flavor = "multi_thread")]
async fn the_declared_check_decides_the_verdict_and_the_exit_code() {
    let p = Project::new();
    let script = || {
        vec![
            calls(&[("w", "bash", json!({"command": "echo hello > out.txt"}))]),
            answer("wrote it"),
        ]
    };
    let server = MockNvidia::start(script()).await;
    let cfg = config(&server, json!({}));
    let args = ["run", "--auto", "--check", "test -f out.txt", "go"];
    let run = hae(&p, &cfg, &args).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stderr
            .contains("[verdict] verified: verify.command passed in"),
        "{run:?}"
    );

    let server = MockNvidia::start(script()).await;
    let cfg = config(&server, json!({}));
    let run = hae(&p, &cfg, &["run", "--auto", "--check", "false", "go"]).await;
    assert_eq!(run.code, Some(4), "{run:?}");
    assert!(
        run.stderr
            .contains("[verdict] failing: verify.command exited 1"),
        "{run:?}"
    );

    p.write(
        "hae.jsonc",
        json!({"verify": {"command": "touch ran"}}).to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "go"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(!p.path("ran").exists(), "{run:?}");
    assert!(
        run.stderr.contains(
            "[trust] pending verify verify.command (approve it in the TUI: /trust, or allow it in \
             a non-project config)"
        ),
        "{run:?}"
    );
    assert!(
        run.stderr
            .contains("  verify.command (the check run at turn end) from hae.jsonc"),
        "{run:?}"
    );
    assert!(
        run.stderr
            .contains("[error] verify.command not approved; no declared check this session"),
        "{run:?}"
    );
}

/// PV0 end to end: a non-Nemotron model runs; its first request carries no thinking or sampling
/// field; an in-stream `error` event naming a rejected field (Laguna XS 2.1, providers.md §2.3)
/// is retried once without that field, with one notice.
#[tokio::test(flavor = "multi_thread")]
async fn other_model_in_stream_rejection_is_retried_without_the_field() {
    let p = Project::new();
    // Not the measured Laguna id: its profile (PV2) never sends `reasoning_budget` at all.
    let model = "poolside/laguna-unlisted";
    let rejection = r#"{"error":{"object":"error","message":"Validation: Unsupported parameter(s): `reasoning_budget`","type":"BadRequestError","param":null,"code":400}}"#;
    let server = MockNvidia::start(vec![Reply::Sse(vec![rejection.into()]), answer("done")]).await;
    let cfg = config(
        &server,
        json!({"model": model, "models": {model: {"options": {"reasoning_budget": 1024}}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    completed(&run);
    assert_eq!(run.text(), "done");
    assert_eq!(
        run.stdout.matches("\"type\":\"retrying\"").count(),
        1,
        "{run:?}"
    );
    assert!(
        run.stdout.contains("retrying without `reasoning_budget`"),
        "{run:?}"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["model"], model);
    assert_eq!(requests[0]["reasoning_budget"], 1024);
    for field in [
        "chat_template_kwargs",
        "temperature",
        "top_p",
        "parallel_tool_calls",
    ] {
        assert!(requests[0].get(field).is_none(), "{field}: {}", requests[0]);
    }
    assert!(
        requests[1].get("reasoning_budget").is_none(),
        "{}",
        requests[1]
    );
}
