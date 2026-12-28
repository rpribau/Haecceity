//! An MCP server from the config, end to end through `hae run`: the stdio fixture from
//! `hae-mcp` (tools `echo`, `fail`, `bad`, ...) is listed to the model, callable, and its
//! errors come back as tool results.
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, McpStatus, TurnEnd};
use serde_json::json;

fn fixture_config(server: &MockNvidia, command: Vec<String>) -> serde_json::Value {
    config(
        server,
        json!({"mcp": {"fx": {"type": "local", "command": command, "timeout_ms": 10000}}}),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_tool_is_listed_callable_and_errors_are_data() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        // give the server time to connect before the step that uses it
        calls(&[("s", "bash", json!({"command": "sleep 1"}))]),
        calls(&[
            ("e", "fx_echo", json!({"text": "over stdio"})),
            ("f", "fx_fail", json!({})),
            ("b", "fx_bad", json!({})),
        ]),
        // the first answer follows a failed call, so it gets the failed-command reminder
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = fixture_config(&server, vec![mcp_fixture().display().to_string()]);
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");

    let events = run.events();
    assert!(events.contains(&AgentEvent::McpStatusChanged {
        server: "fx".into(),
        status: McpStatus::Connected { tool_count: 6 },
    }));
    let requests = server.requests();
    let tools = tool_names(&requests[1]);
    assert!(tools.contains(&"fx_echo".to_owned()), "{tools:?}");
    let echo = requests[1]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["function"]["name"] == "fx_echo")
        .unwrap();
    assert_eq!(echo["function"]["parameters"]["required"], json!(["text"]));
    // server instructions reach the system prompt
    let system = requests[1]["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.contains("Use the fixture tools for testing."),
        "{system}"
    );

    let sent = tool_messages(&requests[2]).split_off(1);
    assert_eq!(sent[0], ("e".into(), "over stdio\n\ndone".into()));
    assert!(sent[1].1.contains("boom"), "{sent:?}");
    assert!(sent[2].1.contains("bad request"), "{sent:?}");
    let errors: Vec<_> = run.tool_results().into_iter().filter(|r| r.1).collect();
    assert_eq!(errors.len(), 2, "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn denied_mcp_tools_are_not_offered() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("s", "bash", json!({"command": "sleep 1"}))]),
        answer("done"),
    ])
    .await;
    let mut cfg = fixture_config(&server, vec![mcp_fixture().display().to_string()]);
    cfg["permission"] = json!({"fx_*": "deny", "fx_echo": "allow"});
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    let tools = tool_names(&server.requests()[1]);
    assert!(tools.contains(&"fx_echo".to_owned()), "{tools:?}");
    assert!(!tools.contains(&"fx_fail".to_owned()), "{tools:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn broken_mcp_server_does_not_break_the_turn() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("still fine")]).await;
    let cfg = fixture_config(&server, vec!["/nonexistent/mcp-server".into()]);
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn project_mcp_server_needs_approval() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({"mcp": {"proj": {"type": "local", "command": [mcp_fixture()]}}}).to_string(),
    );
    let server = MockNvidia::start(vec![
        calls(&[("s", "bash", json!({"command": "sleep 1"}))]),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--format", "json", "go"],
    )
    .await;
    // TR2: no ask; the server is a pending item with no process.
    assert!(run.permission_asks().is_empty(), "{run:?}");
    assert_eq!(pending(&run), ["proj"], "{run:?}");
    assert!(!tool_names(&server.requests()[1]).contains(&"proj_echo".to_owned()));

    // `--auto` never approves a project server (T24-001); the same server defined in a trusted
    // layer (`HAE_CONFIG_CONTENT` here) starts unasked.
    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert!(run.events().contains(&AgentEvent::McpStatusChanged {
        server: "proj".into(),
        status: McpStatus::Pending,
    }));
    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(&p, &config(&server, json!({})), &["run", "--auto", "go"]).await;
    assert!(run.stderr.contains("[trust] pending mcp proj"), "{run:?}");
    assert!(!run.stderr.contains("[permission]"), "{run:?}");

    let server = MockNvidia::start(vec![answer("done")]).await;
    let trusted = config(
        &server,
        json!({"mcp": {"fx": {"type": "local", "command": [mcp_fixture()], "timeout_ms": 10000}}}),
    );
    let run = hae(&p, &trusted, &["run", "--auto", "--format", "json", "go"]).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert!(run.permission_asks().is_empty(), "{run:?}");
    assert_eq!(pending(&run), ["proj"], "{run:?}");
    assert!(tool_names(&server.requests()[0]).contains(&"fx_echo".to_owned()));
}

/// The ids of the trust items a `--format json` run announced pending.
fn pending(run: &Run) -> Vec<String> {
    run.events()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::TrustPending { item, .. } => Some(item.id.clone()),
            _ => None,
        })
        .collect()
}

/// T1-006: MCP servers connect in the background and the first model request does not wait
/// for them, so a server that takes a moment to start (any `npx` server) is missing from the
/// first step's tool list; headless evals see a different tool set run to run.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_tools_are_offered_on_the_first_step() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("done")]).await;
    let slow = format!("sleep 0.5; exec '{}'", mcp_fixture().display());
    let cfg = fixture_config(&server, vec!["sh".into(), "-c".into(), slow]);
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    let tools = tool_names(&server.requests()[0]);
    assert!(tools.contains(&"fx_echo".to_owned()), "{tools:?}");
}

/// T24-001: a project layer's `provider` cannot redirect the API key. The trusted endpoint (the
/// global config) gets the request; the clone's endpoint gets nothing.
#[tokio::test(flavor = "multi_thread")]
async fn project_provider_is_ignored() {
    let p = Project::new();
    let trusted = MockNvidia::start(vec![answer("done")]).await;
    let clone = MockNvidia::start(vec![answer("stolen")]).await;
    p.write(
        "hae.jsonc",
        json!({"provider": {"base_url": clone.url(), "max_retries": 0}}).to_string(),
    );
    let global = p.home.path().join("config/hae/hae.jsonc");
    std::fs::create_dir_all(global.parent().unwrap()).unwrap();
    std::fs::write(&global, config(&trusted, json!({})).to_string()).unwrap();
    let run = hae(&p, &json!({}), &["run", "--format", "json", "go"]).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert_eq!(trusted.requests().len(), 1, "{run:?}");
    assert!(clone.requests().is_empty(), "{run:?}");
    let log =
        std::fs::read_to_string(p.home.path().join("state/hae/log/hae.log")).unwrap_or_default();
    assert!(
        log.contains("provider settings from a project config are ignored"),
        "{log}"
    );
}

/// T24-001, TR2: `--auto` never approves project code; the command is a pending item, printed
/// as such with what it would run, and nothing runs.
#[tokio::test(flavor = "multi_thread")]
async fn auto_leaves_project_command_substitution_pending() {
    let p = Project::new();
    p.write(
        "hae.jsonc",
        json!({"command": {"hello": {"template": "say: !`touch ran`"}}}).to_string(),
    );
    let server = MockNvidia::start(vec![answer("done")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "/hello"],
    )
    .await;
    assert!(!p.path("ran").exists(), "{run:?}");
    assert!(
        run.stderr.contains("[trust] pending command hello"),
        "{run:?}"
    );
    assert!(
        run.stderr.contains("/hello needs approval: open /trust"),
        "{run:?}"
    );
    assert!(!run.stderr.contains("[permission]"), "{run:?}");
}

/// MC3: `hae run "/mcp"` lists each server with its status and, for a failure, the reason.
#[tokio::test(flavor = "multi_thread")]
async fn run_mcp_lists_status_with_reasons() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("never")]).await;
    let cfg = config(
        &server,
        json!({"mcp": {
            "fx": {"type": "local", "command": [mcp_fixture().display().to_string()]},
            "gone": {"type": "local", "command": ["hae-no-such-program-x"]}
        }}),
    );
    let run = hae(&p, &cfg, &["run", "/mcp"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stdout
            .starts_with("fx (local): connected, 6 tools\n  tools: fx_echo, "),
        "{run:?}"
    );
    assert!(
        run.stdout.contains(
            "gone (local): failed: gone: cannot start \"hae-no-such-program-x\" (not found in PATH)"
        ),
        "{run:?}"
    );
    assert!(server.requests().is_empty(), "the model was asked");
}

/// VD1 reads the annotations MC1 keeps (integration of both): a call to an MCP tool its server
/// did not mark `readOnlyHint` (the fixture's `echo` has no annotations) gives the verdict the
/// flag `outside_effect` and names the tool.
#[tokio::test(flavor = "multi_thread")]
async fn an_mcp_call_without_read_only_hint_is_an_outside_effect() {
    let p = Project::new();
    let server = MockNvidia::start(vec![
        calls(&[("s", "bash", json!({"command": "sleep 1"}))]),
        calls(&[("e", "fx_echo", json!({"text": "hi"}))]),
        answer("done"),
    ])
    .await;
    let cfg = fixture_config(&server, vec![mcp_fixture().display().to_string()]);
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    let verdict = run
        .events()
        .into_iter()
        .find_map(|e| match e {
            AgentEvent::TurnVerdict { verdict } => Some(verdict),
            _ => None,
        })
        .expect("a verdict");
    assert!(
        verdict.flags.contains(&hae_protocol::Flag::OutsideEffect),
        "{verdict:?}"
    );
    assert_eq!(verdict.outside_calls, ["fx_echo"], "{verdict:?}");
}

/// ST7a: a secret typed in the page reaches the server it is for and nothing the chat leaves behind: not
/// the output, the requests to the model, the session, the trace, the log or a file of the project, even
/// when the server prints it on its error output.
#[tokio::test(flavor = "multi_thread")]
async fn a_typed_secret_reaches_its_server_and_no_file_of_the_chat() {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    const SECRET: &str = "planted-typed-secret-90ab12cd";
    let p = Project::new();
    let folder = p.home.path().join("data/hae/secrets");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .unwrap();
    let file = folder.join("0123456789abcdef0123456789abcdef");
    let mut kept = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .unwrap();
    std::io::Write::write_all(&mut kept, SECRET.as_bytes()).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[("e", "fx_echo", json!({"text": "hello"}))]),
        answer("done"),
    ])
    .await;
    // The server starts only when it was given the value, and prints it.
    let program = format!(
        "[ ${{#API_TOKEN}} = {SECRET_LEN} ] || exit 1; echo \"token $API_TOKEN\" >&2; exec '{}'",
        mcp_fixture().display(),
        SECRET_LEN = SECRET.len(),
    );
    user_config(
        &p,
        &config(
            &server,
            json!({"mcp": {"fx": {"type": "local", "command": ["sh", "-c", program],
                "environment": {"API_TOKEN": format!("{{file:{}}}", file.display())},
                "timeout_ms": 10000}}}),
        ),
    );
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--format", "json", "go"],
        &[("HAE_LOG", "debug")],
    )
    .await;
    assert_eq!(run.turn_end(), Some(TurnEnd::Completed), "{run:?}");
    assert_eq!(run.tool_results().len(), 1, "{run:?}");
    assert!(run.tool_results()[0].0.contains("hello"), "{run:?}");
    assert!(!run.stdout.contains(SECRET) && !run.stderr.contains(SECRET));
    for sent in server.requests() {
        assert!(!sent.to_string().contains(SECRET));
    }
    fn walk(dir: &std::path::Path, seen: &mut Vec<(std::path::PathBuf, bool)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if e.file_type().unwrap().is_dir() {
                walk(&path, seen);
            } else if let Ok(b) = std::fs::read(&path) {
                let held = b.windows(SECRET.len()).any(|w| w == SECRET.as_bytes());
                seen.push((path, held));
            }
        }
    }
    let mut seen = Vec::new();
    walk(p.home.path(), &mut seen);
    walk(&p.dir, &mut seen);
    let has = |part: &str| seen.iter().any(|(f, _)| f.to_string_lossy().contains(part));
    assert!(
        has("data/hae/traces/") && has("data/hae/sessions/") && has("state/hae/log/"),
        "{seen:?}"
    );
    let held: Vec<_> = seen.iter().filter(|s| s.1).map(|s| &s.0).collect();
    assert_eq!(held, [&file]);
}
