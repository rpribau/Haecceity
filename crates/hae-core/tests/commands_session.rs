//! CM1 (RS2 PA1): `/status`, `/usage` (`/cost`), `/context` and `/export` through a running
//! engine. `/stop` and `/queue` are the TUI's (`hae-tui` tests).

mod common;

use std::sync::Arc;

use common::*;
use hae_protocol::{AgentEvent, Message, Op};
use hae_tools::builtin::BashTool;
use serde_json::json;

fn command(name: &str, args: &str) -> Op {
    Op::Command {
        name: name.into(),
        args: args.into(),
    }
}

async fn reply(h: &mut Harness) -> (String, String, bool) {
    loop {
        if let AgentEvent::CommandReply {
            name,
            text,
            is_error,
            ..
        } = recv(&mut h.handle).await
        {
            return (name, text, is_error);
        }
    }
}

async fn ask(h: &mut Harness, name: &str, args: &str) -> (String, bool) {
    h.send(command(name, args)).await;
    let (_, text, error) = reply(h).await;
    (text, error)
}

#[tokio::test]
async fn status_usage_and_context_answer_while_a_turn_runs() {
    let wait = Arc::new(WaitTool::default());
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![
        text("warm"),
        calls(&[("w1", "wait", "{}")]),
        text("done"),
    ]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        registry(vec![wait.clone()]),
        json!({}),
    );
    let mut h = Harness::from_deps(deps, provider, dir).await;
    // usage is reported after a step: the first turn gives the numbers the second one shows
    let warm = h.turn("warm up").await;
    let window = warm
        .iter()
        .find_map(|e| match e {
            AgentEvent::UsageUpdated { context_window, .. } => Some(*context_window),
            _ => None,
        })
        .unwrap();
    h.send(Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    })
    .await;
    loop {
        if let AgentEvent::ToolCallStarted { .. } = recv(&mut h.handle).await {
            break;
        }
    }
    // the turn is blocked in `wait`: the info commands still answer
    let (text, error) = ask(&mut h, "status", "").await;
    assert!(!error, "{text}");
    assert!(
        text.starts_with(&format!("session: {}\n", h.session_id)),
        "{text}"
    );
    assert!(text.contains("\nmode: auto\n"), "{text}");
    // the status line's number: 100 tokens of the last step
    let gauge = format!("100 / {window} tokens ({}%)", 100 * 100 / window);
    assert!(text.contains(&format!("\ncontext: {gauge}\n")), "{text}");
    let (text, error) = ask(&mut h, "context", "").await;
    assert!(
        !error && text.starts_with(&format!("context: {gauge}\nby part (estimated:")),
        "{text}"
    );
    let (text, error) = ask(&mut h, "cost", "").await;
    assert!(!error, "{text}");
    assert!(
        text.starts_with("session: 50 in, 50 out (0 reasoning), 100 total\n"),
        "{text}"
    );
    assert!(text.ends_with("cost not available (no price table for the provider yet)"));
    h.send(Op::Interrupt).await;
    h.collect(&mut |_| Vec::new()).await;
    h.shutdown().await;
}

#[tokio::test]
async fn usage_adds_up_the_session() {
    let mut h = Harness::start(vec![text("a"), text("b")], fake_tools(), json!({})).await;
    h.turn("one").await;
    h.turn("two").await;
    let (text, error) = ask(&mut h, "usage", "").await;
    assert!(!error);
    assert!(
        text.starts_with(
            "session: 100 in, 100 out (0 reasoning), 200 total\nlast step: 50 in, 50 out"
        ),
        "{text}"
    );
    h.shutdown().await;
}

#[tokio::test]
async fn export_writes_once_inside_the_working_directory() {
    let mut h = Harness::start(vec![text("the answer")], fake_tools(), json!({})).await;
    h.turn("the question").await;
    let file = h.project().join(format!("hae-{}.md", h.session_id));
    let (text, error) = ask(&mut h, "export", "").await;
    assert!(!error, "{text}");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(written.contains("## User\n\nthe question\n"), "{written}");
    assert!(
        written.contains("## Assistant\n\nthe answer\n"),
        "{written}"
    );
    // never overwritten
    let (text, error) = ask(&mut h, "export", "").await;
    assert!(error && text.contains("exists"), "{text}");
    // a relative path may not leave the working directory
    let (text, error) = ask(&mut h, "export", "../out.md").await;
    assert!(
        error && text.contains("outside the working directory"),
        "{text}"
    );
    assert!(!h.dir.path().join("out.md").exists());
    // json is the session as saved
    let (text, error) = ask(&mut h, "export", "json").await;
    assert!(!error, "{text}");
    let json = h.project().join(format!("hae-{}.json", h.session_id));
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap();
    assert_eq!(value["id"], h.session_id.as_str());
    h.shutdown().await;
}

/// `(text, data)` of `/context`.
async fn context(h: &mut Harness) -> (String, serde_json::Value) {
    with_data(h, "context", "").await
}

/// `(text, data)` of a command's reply.
async fn with_data(h: &mut Harness, name: &str, args: &str) -> (String, serde_json::Value) {
    h.send(command(name, args)).await;
    loop {
        if let AgentEvent::CommandReply { text, data, .. } = recv(&mut h.handle).await {
            return (text, data);
        }
    }
}

/// A chat with an attached file, an MCP server's tools, two tool results and a picture the model
/// cannot see here (a scripted model reads none).
async fn a_full_chat() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let long = "word ".repeat(400);
    let provider = ScriptedProvider::new(vec![
        calls(&[
            (
                "e1",
                "echo",
                &json!({"text": long, "path": format!("src/{}\u{202e}.rs\nsecond line", "a".repeat(80))})
                    .to_string(),
            ),
            (
                "e2",
                "echo",
                r#"{"text":"the content of a file","command":"curl -H token=ghp_aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3"}"#,
            ),
        ]),
        text("done, and this is my answer"),
    ]);
    let fixture = mcp_fixture().display().to_string();
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        fake_tools(),
        json!({"mcp": {"fx": {"type": "local", "command": [fixture], "timeout_ms": 10000}}}),
    );
    deps.start_mcp = true;
    std::fs::write(deps.cwd.join("notes.txt"), "attached words\n".repeat(100)).unwrap();
    let mut h = Harness::from_deps(deps, provider, dir).await;
    loop {
        if let AgentEvent::McpStatusChanged {
            status: hae_protocol::McpStatus::Connected { .. },
            ..
        } = recv(&mut h.handle).await
        {
            break;
        }
    }
    h
}

#[tokio::test]
async fn context_names_each_part_of_the_last_request() {
    let mut h = a_full_chat().await;
    let (text, data) = context(&mut h).await;
    assert!(text.starts_with("context: no model step yet"), "{text}");
    assert!(!text.contains('\n') && data["parts"] == json!([]), "{text}");

    h.turn("look at @notes.txt please").await;
    let (text, data) = context(&mut h).await;
    let requests = h.provider.requests();
    let last = requests.last().unwrap();
    let part = |id: &str| {
        let parts = data["parts"].as_array().unwrap();
        (parts.iter().find(|p| p["id"] == id))
            .unwrap_or_else(|| panic!("no part {id}: {data}"))
            .clone()
    };
    let tokens = |id: &str| part(id)["tokens"].as_u64().unwrap();
    let estimate = |text: &str| (text.len() as u64 + 2) / 4;
    let Message::System { content: system } = &last.messages[0] else {
        panic!("{:?}", last.messages[0]);
    };
    assert_eq!(tokens("system"), estimate(system));
    let results: u64 = tool_results(last).iter().map(|(_, r)| estimate(r)).sum();
    assert_eq!(tokens("tool_results"), results);
    // the person's words and what they attached are two parts
    assert_eq!(tokens("user"), estimate("look at @notes.txt please"));
    assert!(tokens("attached") > 300, "{data}");
    assert!(
        tokens("assistant") > 500,
        "the calls of its answers: {data}"
    );
    assert_eq!(part("tools")["count"], last.tools.len());
    let mcp = part("mcp_tools");
    assert!(mcp["count"].as_u64().unwrap() > 0, "{data}");
    assert!(mcp["tokens"].as_u64() < Some(tokens("tools")), "{data}");
    for words in [
        "\n  system prompt ",
        &format!("\n  tools ({})", last.tools.len()),
        "\n    of it: MCP (",
        "\n  your messages ",
        "\n  attached ",
        "\n  answers and thinking ",
        "\n  tool results ",
    ] {
        assert!(text.contains(words), "{words:?} in {text}");
    }

    // another chat: nothing was built for it yet
    h.send(Op::NewSession).await;
    while !matches!(recv(&mut h.handle).await, AgentEvent::SessionStarted { .. }) {}
    let (_, data) = context(&mut h).await;
    assert_eq!(data["parts"], json!([]));
    h.shutdown().await;
}

#[tokio::test]
async fn context_never_prints_a_tool_results_content() {
    let mut h = a_full_chat().await;
    h.turn("go").await;
    let (text, data) = context(&mut h).await;
    for shown in [text.clone(), data.to_string()] {
        for hidden in [
            "word word",
            "the content of a file",
            "second line",
            "ghp_",
            "\u{202e}",
        ] {
            assert!(!shown.contains(hidden), "{hidden:?} in {shown}");
        }
    }
    let largest = data["largest"].as_array().unwrap();
    assert_eq!(largest.len(), 2, "{data}");
    assert!(largest[0]["tokens"].as_u64() > largest[1]["tokens"].as_u64());
    let arg = largest[0]["arg"].as_str().unwrap();
    assert!(arg.starts_with("src/aaa") && arg.ends_with('…'), "{arg}");
    assert_eq!(arg.chars().count(), 60);
    assert!(
        text.contains("\nlargest tool results: echo src/aaa"),
        "{text}"
    );
    assert!(text.contains(" · echo curl -H token=*** "), "{text}");
    h.shutdown().await;
}

#[tokio::test]
async fn the_parts_are_marked_as_estimates() {
    let mut h = Harness::start(vec![text("a")], fake_tools(), json!({})).await;
    h.turn("one").await;
    let (text, _) = context(&mut h).await;
    let mut lines = text.lines();
    assert!(
        lines.next().unwrap().starts_with("context: 100 / "),
        "{text}"
    );
    assert_eq!(
        lines.next().unwrap(),
        "by part (estimated: characters / 4, so the parts do not add up to the line above):"
    );
    h.shutdown().await;
}

/// `bash` allowed, `wait`, and a subagent `scout` that has both.
async fn with_scout(script: Vec<Reply>) -> Harness {
    let config = json!({
        "permission": {"bash": "allow"},
        "agent": {"scout": {"mode": "subagent", "description": "Searches the codebase."}},
    });
    let tools: Vec<Arc<dyn hae_tools::Tool>> =
        vec![Arc::new(BashTool), Arc::new(WaitTool::default())];
    Harness::start(script, registry(tools), config).await
}

fn scout(id: &str, label: &str) -> Reply {
    let args = json!({"description": label, "subagent_type": "scout", "prompt": format!("{label} in this project, please.")});
    calls(&[(id, "task", &args.to_string())])
}

/// A `bash` call that leaves `sleep 300` running, its pid in `<project>/<file>`.
fn leave(id: &str, file: &str) -> Reply {
    let command = format!("sleep 300 >/dev/null 2>&1 & echo $! > {file}\necho the second line");
    calls(&[(id, "bash", &json!({"command": command}).to_string())])
}

fn pid(h: &Harness, file: &str) -> String {
    let pid = std::fs::read_to_string(h.project().join(file)).unwrap();
    pid.trim().to_owned()
}

fn kill(args: &[&str]) -> bool {
    let mut kill = std::process::Command::new("/bin/kill");
    let kill = kill.args(args).stderr(std::process::Stdio::null());
    kill.status().unwrap().success()
}

/// Waits (within a bound) until the process ended; a reaped or reparented one takes a moment.
async fn gone(pid: &str) -> bool {
    for _ in 0..100 {
        if !kill(&["-0", pid]) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn tasks_lists_running_and_finished_children() {
    let mut h = with_scout(vec![
        scout("t1", "callers of \u{202e}parse"),
        text("src/a.rs:1"),
        text("done"),
        scout("t2", "find the users table"),
        leave("b", "job.pid"),
        calls(&[("w", "wait", "{}")]),
    ])
    .await;
    let nothing = "nothing is running for this chat, and no subagent has worked in it";
    assert_eq!(ask(&mut h, "tasks", "").await, (nothing.to_owned(), false));

    h.turn("one").await;
    let (text, data) = with_data(&mut h, "tasks", "").await;
    assert!(
        text.starts_with(
            "subagents of this chat (1 run, 100 tokens):\n  scout \"callers of \\u{202e}parse\""
        ),
        "{text}"
    );
    assert!(text.contains(" completed · 1 step · "), "{text}");
    assert!(text.ends_with(" · 100 tokens"), "{text}");
    assert_eq!(data["running"], json!([]));
    assert_eq!(data["background"], json!([]));
    assert_eq!(data["subagents"]["last"][0]["status"], "completed");

    h.send(Op::UserInput {
        text: "two".into(),
        attachments: Vec::new(),
    })
    .await;
    loop {
        if let AgentEvent::Subagent { event, .. } = recv(&mut h.handle).await
            && matches!(&*event, AgentEvent::ToolCallStarted { call } if call.name == "wait")
        {
            break;
        }
    }
    // While it works: the child, what the child's own bash left, and the one that ended.
    let (text, data) = with_data(&mut h, "tasks", "").await;
    let row = "running now:\n  scout \"find the users table\"        started 0:0";
    assert!(text.starts_with(row), "{text}");
    assert!(
        text.contains("\nbackground commands (left running by bash):\n  1  sleep 300 >"),
        "{text}"
    );
    assert!(text.contains("\nsubagents of this chat (1 run"), "{text}");
    assert!(
        text.ends_with(
            "\nstop a background command with /tasks stop <n>; Esc stops the running turn and \
             its subagents"
        ),
        "{text}"
    );
    assert_eq!(data["running"][0]["agent"], "scout");

    // The child was cut and its command goes on: it is this chat's, under the same number.
    h.send(Op::Interrupt).await;
    h.collect(&mut |_| Vec::new()).await;
    let (text, data) = with_data(&mut h, "tasks", "").await;
    assert!(!text.contains("running now"), "{text}");
    assert_eq!(data["background"][0]["n"], 1, "{data}");
    let (text, error) = ask(&mut h, "tasks", "stop 1").await;
    assert!(!error && text.starts_with("stopped: sleep 300"), "{text}");
    assert!(gone(&pid(&h, "job.pid")).await);
    h.shutdown().await;
}

#[tokio::test]
async fn a_background_command_of_another_chat_is_not_listed() {
    let mut one = with_scout(vec![leave("b", "one.pid"), text("done")]).await;
    let mut other = with_scout(vec![leave("b", "other.pid"), text("done")]).await;
    one.turn("go").await;
    let (text, _) = with_data(&mut other, "tasks", "").await;
    assert!(text.starts_with("nothing is running"), "{text}");
    let (text, error) = ask(&mut other, "tasks", "stop 1").await;
    assert!(
        error && text.starts_with("no background command 1 "),
        "{text}"
    );
    other.turn("go").await;
    for h in [&mut one, &mut other] {
        // Each counts its own from 1.
        let (text, data) = with_data(h, "tasks", "").await;
        assert_eq!(data["background"].as_array().unwrap().len(), 1, "{text}");
        assert_eq!(data["background"][0]["n"], 1);
    }
    let (_, error) = ask(&mut one, "tasks", "stop 1").await;
    assert!(!error && gone(&pid(&one, "one.pid")).await);
    assert!(kill(&["-0", &pid(&other, "other.pid")]), "the wrong one");
    // A new chat of the same window does not name the old one's.
    other.send(Op::NewSession).await;
    while !matches!(
        recv(&mut other.handle).await,
        AgentEvent::SessionStarted { .. }
    ) {}
    let (text, _) = with_data(&mut other, "tasks", "").await;
    assert!(text.starts_with("nothing is running"), "{text}");
    kill(&[&pid(&other, "other.pid")]);
    one.shutdown().await;
    other.shutdown().await;
}

#[tokio::test]
async fn tasks_stop_ends_the_group_and_only_a_person_may() {
    let dir = tempfile::tempdir().unwrap();
    // The job starts one of its own, and neither ends at the first asking.
    let command = "GH_TOKEN=s3cr3t sh -c 'trap \"\" TERM; sleep 300 & echo $! > in.pid; echo $$ > \
                   out.pid; wait; sleep 300' >/dev/null 2>&1 & sleep 1";
    let bash = calls(&[("b", "bash", &json!({"command": command}).to_string())]);
    let provider = ScriptedProvider::new(vec![bash, text("done"), calls(&[("w", "wait", "{}")])]);
    let tools: Vec<Arc<dyn hae_tools::Tool>> =
        vec![Arc::new(BashTool), Arc::new(WaitTool::default())];
    let config = json!({"permission": {"bash": "allow"}});
    let mut deps = deps(dir.path(), provider.clone(), registry(tools), config);
    deps.config_write = false;
    // Outlives the first engine's folder.
    let sessions = tempfile::tempdir().unwrap();
    let store = hae_core::SessionStore {
        dir: sessions.path().into(),
    };
    deps.store = store.clone();
    let mut h = Harness::from_deps(deps, provider, dir).await;
    h.turn("go").await;
    let (text, data) = with_data(&mut h, "tasks", "").await;
    assert!(text.contains("\n  1  GH_TOKEN=<redacted> sh -c "), "{text}");
    assert!(!text.contains("s3cr3t") && !data.to_string().contains("s3cr3t"));
    let shown = data["background"][0]["command"].as_str().unwrap();
    assert_eq!(shown.chars().count(), 80, "{shown}");
    // `hae run`, an editor, an automatic slot
    let (text, error) = ask(&mut h, "tasks", "stop 1").await;
    assert!(error && text.contains("only a person can use it"), "{text}");
    let pids = [pid(&h, "in.pid"), pid(&h, "out.pid")];
    assert!(pids.iter().all(|p| kill(&["-0", p])));

    // The same chat with a person at it.
    let session = h.session_id.clone();
    h.shutdown().await;
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![calls(&[("w", "wait", "{}")])]);
    let tools: Vec<Arc<dyn hae_tools::Tool>> = vec![Arc::new(WaitTool::default())];
    let mut deps = common::deps(dir.path(), provider.clone(), registry(tools), json!({}));
    deps.resume = Some(session);
    deps.store = store;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    for wrong in ["stop", "stop 1 2", "end 1"] {
        let (text, error) = ask(&mut h, "tasks", wrong).await;
        assert!(error && text.starts_with("usage: "), "{wrong}: {text}");
    }
    let (text, error) = ask(&mut h, "tasks", "stop 0").await;
    assert!(error, "{text}");
    // Also while a turn runs, which goes on.
    h.send(Op::UserInput {
        text: "wait".into(),
        attachments: Vec::new(),
    })
    .await;
    while !matches!(
        recv(&mut h.handle).await,
        AgentEvent::ToolCallStarted { .. }
    ) {}
    let (text, data) = with_data(&mut h, "tasks", "stop 1").await;
    assert_eq!(data, json!({"stopped": [{"n": 1, "text": text}]}), "{text}");
    assert_eq!(text, format!("stopped: {shown}"));
    for pid in &pids {
        assert!(gone(pid).await, "{pid} survived");
    }
    let (text, error) = ask(&mut h, "tasks", "stop 1").await;
    assert!(
        error && text.starts_with("no background command 1 "),
        "{text}"
    );
    h.send(Op::Interrupt).await;
    h.collect(&mut |_| Vec::new()).await;
    h.shutdown().await;
}

/// `[B10]`. That a number the system gave to another program is not signalled is
/// `a_reused_group_number_is_never_signalled` (`hae-config`).
#[tokio::test]
async fn a_job_that_ended_is_not_listed_and_not_signalled() {
    let mut h = with_scout(vec![
        leave("a", "first.pid"),
        leave("b", "second.pid"),
        text("done"),
        leave("c", "third.pid"),
        text("done"),
    ])
    .await;
    h.turn("go").await;
    let numbers = |data: &serde_json::Value| -> Vec<u64> {
        let jobs = data["background"].as_array().unwrap();
        jobs.iter().map(|j| j["n"].as_u64().unwrap()).collect()
    };
    let (_, data) = with_data(&mut h, "tasks", "").await;
    assert_eq!(numbers(&data), [1, 2]);
    let first = pid(&h, "first.pid");
    assert!(kill(&[&first]) && gone(&first).await);
    let (_, data) = with_data(&mut h, "tasks", "").await;
    assert_eq!(numbers(&data), [2], "the other keeps its number");
    let (text, error) = ask(&mut h, "tasks", "stop 1").await;
    assert!(
        error && text.starts_with("no background command 1 "),
        "{text}"
    );
    // Ended between the list and the stop.
    let second = pid(&h, "second.pid");
    assert!(kill(&[&second]) && gone(&second).await);
    let (text, error) = ask(&mut h, "tasks", "stop 2").await;
    assert!(error, "{text}");
    // A number is not given again.
    h.turn("again").await;
    let (_, data) = with_data(&mut h, "tasks", "").await;
    assert_eq!(numbers(&data), [3]);
    let (text, error) = ask(&mut h, "tasks", "stop 3").await;
    assert!(!error && gone(&pid(&h, "third.pid")).await, "{text}");
    h.shutdown().await;
}
