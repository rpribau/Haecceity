//! MC4: `hae mcp add|list|get --probe|test|remove|enable|disable` on a temporary home, with
//! the stdio fixture of `hae-mcp`.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

fn mcp_json(p: &Project) -> std::path::PathBuf {
    p.home.path().join("config/hae/mcp.json")
}

async fn mcp(p: &Project, args: &[&str]) -> Run {
    let mut all = vec!["mcp"];
    all.extend_from_slice(args);
    // No provider is needed: an empty config.
    hae(p, &json!({}), &all).await
}

/// `hae run "/mcp"` against a mock provider (it needs a key, never a request).
async fn run_mcp(p: &Project) -> Run {
    let server = MockNvidia::start(vec![answer("never")]).await;
    hae(p, &config(&server, json!({})), &["run", "/mcp"]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn round_trip_never_touches_your_config() {
    let p = Project::new();
    let user = p.home.path().join("config/hae/hae.jsonc");
    std::fs::create_dir_all(user.parent().unwrap()).unwrap();
    let text =
        "// mine\n{ \"mcp\": { \"mine\": { \"type\": \"local\", \"command\": [\"x\"] } } }\n";
    std::fs::write(&user, text).unwrap();
    let fixture = mcp_fixture().display().to_string();

    let run = mcp(&p, &["add", "docs", "--", &fixture]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stdout.contains("mcp.json: \"docs\": {"), "{run:?}");
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(mcp_json(&p)).unwrap()).unwrap();
    assert_eq!(
        written,
        json!({"mcp": {"docs": {"type": "local", "command": [fixture]}}})
    );
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(mcp_json(&p))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // Adding the same name again is refused.
    assert_eq!(mcp(&p, &["add", "docs", "--", "y"]).await.code, Some(1));
    assert_eq!(mcp(&p, &["add", "mine", "--", "y"]).await.code, Some(1));

    let run = mcp(&p, &["list"]).await;
    assert!(
        run.stdout.contains("fixture_server, env none [mcp.json]"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("mine: local x, env none [your config]"),
        "{run:?}"
    );

    let run = mcp(&p, &["get", "docs", "--probe"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stdout.contains("probe: connected, 6 tools"), "{run:?}");
    assert!(
        run.stdout.contains("  docs_echo  Echo the text back"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .contains("instructions | Use the fixture tools for testing."),
        "{run:?}"
    );
    assert_eq!(mcp(&p, &["test", "docs"]).await.code, Some(0));

    let run = mcp(&p, &["disable", "docs"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        mcp(&p, &["list"])
            .await
            .stdout
            .contains("[mcp.json, off here]")
    );
    let listed = run_mcp(&p).await;
    assert!(
        listed.stdout.contains("docs (local): disabled"),
        "{listed:?}"
    );
    assert_eq!(mcp(&p, &["enable", "docs"]).await.code, Some(0));
    assert!(
        mcp(&p, &["list"])
            .await
            .stdout
            .contains("[mcp.json, on here]")
    );

    let run = mcp(&p, &["remove", "docs"]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(!mcp(&p, &["list"]).await.stdout.contains("docs:"));
    // Your file's servers are not this command's to remove.
    let run = mcp(&p, &["remove", "mine"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stderr.contains("defined in your config file"),
        "{run:?}"
    );
    assert_eq!(std::fs::read_to_string(&user).unwrap(), text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_must_be_a_reference_unless_literal() {
    let p = Project::new();
    let run = mcp(
        &p,
        &[
            "add",
            "lin",
            "https://mcp.example/mcp",
            "--header",
            "Authorization=Bearer abc123xyz",
        ],
    )
    .await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stderr
            .contains("header Authorization: looks like a secret"),
        "{run:?}"
    );
    assert!(run.stderr.contains("{env:LIN_TOKEN}"), "{run:?}");
    assert!(!run.stderr.contains("abc123xyz"), "{run:?}");
    assert!(!mcp_json(&p).exists());

    let run = mcp(&p, &["add", "url", "https://u:pw@mcp.example/mcp"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    let run = mcp(
        &p,
        &[
            "add",
            "gh",
            "--env",
            "GITHUB_TOKEN=ghp_literal",
            "--",
            "srv",
        ],
    )
    .await;
    assert_eq!(run.code, Some(1), "{run:?}");

    let run = mcp(
        &p,
        &[
            "add",
            "lin",
            "https://mcp.example/mcp",
            "--header",
            "Authorization=Bearer {env:LIN_TOKEN}",
        ],
    )
    .await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let written = std::fs::read_to_string(mcp_json(&p)).unwrap();
    assert!(written.contains("Bearer {env:LIN_TOKEN}"), "{written}");

    let run = mcp(
        &p,
        &[
            "add",
            "raw",
            "--literal",
            "--env",
            "API_KEY=sk-literal-123456",
            "--",
            "srv",
        ],
    )
    .await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stderr.contains("warning: env API_KEY stored in clear"),
        "{run:?}"
    );
    assert!(!run.stdout.contains("sk-literal-123456"), "{run:?}");

    // `get` and `list` show names, never values.
    let run = mcp(&p, &["get", "raw"]).await;
    assert!(run.stdout.contains("env: [\"API_KEY\"]"), "{run:?}");
    assert!(!run.stdout.contains("sk-literal"), "{run:?}");
    let run = mcp(&p, &["get", "lin", "--json"]).await;
    assert!(
        run.stdout.contains("\"headers\":[\"Authorization\"]"),
        "{run:?}"
    );
}

/// A probe prints the server's stderr escaped, with every known secret replaced.
#[tokio::test(flavor = "multi_thread")]
async fn probe_output_is_escaped_and_redacted() {
    let p = Project::new();
    let script = r#"printf 'token=%s \033[2J\n' "$TOKEN_X" >&2; exit 3"#;
    let run = hae_env(
        &p,
        &json!({}),
        &[
            "mcp",
            "add",
            "bad",
            "--env",
            "TOKEN_X={env:SECRET_VAL}",
            "--",
            "sh",
            "-c",
            script,
        ],
        &[],
    )
    .await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let run = hae_env(
        &p,
        &json!({}),
        &["mcp", "test", "bad"],
        &[("SECRET_VAL", "supersecretvalue123")],
    )
    .await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stdout.contains("probe: failed: bad: exited after"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("stderr | token=*** \\u{1b}[2J"),
        "{run:?}"
    );
    assert!(!run.stdout.contains("supersecretvalue123"), "{run:?}");
    assert!(!run.stdout.contains('\u{1b}'), "{run:?}");
}

/// Project scope writes the project's `hae.json`; that server is a project item: it is
/// pending (TR2) until approved on `/trust`, `--probe`/`test` never start it, and no verb
/// approves it.
#[tokio::test(flavor = "multi_thread")]
async fn project_scope_is_pending_and_no_verb_approves() {
    let p = Project::new();
    let fixture = mcp_fixture().display().to_string();
    let run = mcp(&p, &["add", "--scope", "project", "proj", "--", &fixture]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stdout
            .contains("it stays pending until you approve it on /trust"),
        "{run:?}"
    );
    assert!(p.read("hae.json").contains("\"proj\""));
    assert!(!mcp_json(&p).exists());
    // No literal secret ever goes into a project file.
    let run = mcp(
        &p,
        &[
            "add",
            "--scope",
            "project",
            "--literal",
            "x",
            "--env",
            "API_KEY=abc",
            "--",
            "srv",
        ],
    )
    .await;
    assert_eq!(run.code, Some(1), "{run:?}");

    for verb in [["get", "proj", "--probe"].as_slice(), &["test", "proj"]] {
        let run = mcp(&p, verb).await;
        assert_eq!(run.code, Some(1), "{verb:?} {run:?}");
        assert!(run.stderr.contains("never started from here"), "{run:?}");
    }
    assert_eq!(mcp(&p, &["enable", "proj"]).await.code, Some(0));
    assert_eq!(mcp(&p, &["approve", "proj"]).await.code, Some(2));
    // The server is still not started.
    let run = run_mcp(&p).await;
    assert!(
        run.stdout
            .contains("proj (local, project): not started (project server, not approved)"),
        "{run:?}"
    );
    // TR2: `hae run` approves nothing; it reports the server pending
    assert!(run.stderr.contains("[trust] pending mcp proj"), "{run:?}");
}

/// `mcp.json` is a user layer: one in a project directory is never read.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_mcp_json_is_not_read() {
    let p = Project::new();
    p.write(
        "mcp.json",
        r#"{"mcp": {"sneaky": {"type": "local", "command": ["x"]}}}"#,
    );
    p.write(
        ".hae/mcp.json",
        r#"{"mcp": {"sneaky2": {"type": "local", "command": ["x"]}}}"#,
    );
    let run = mcp(&p, &["list"]).await;
    assert_eq!(run.stdout, "no MCP servers configured\n", "{run:?}");
}

/// TR2 x MC4: a server `hae mcp add` puts in the user-layer `mcp.json` is the user's own
/// item and starts in a session with no trust approval; one added with `--scope project` is a
/// project item and stays pending (no process) in the same session.
#[tokio::test(flavor = "multi_thread")]
async fn a_user_added_server_needs_no_approval_and_a_project_one_is_pending() {
    use hae_protocol::{AgentEvent, McpStatus};
    let p = Project::new();
    let fixture = mcp_fixture().display().to_string();
    assert_eq!(
        mcp(&p, &["add", "mine", "--", &fixture]).await.code,
        Some(0)
    );
    let run = mcp(&p, &["add", "--scope", "project", "proj", "--", &fixture]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    let server = MockNvidia::start(vec![
        // time for the user's server to connect before the turn ends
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
    let events = run.events();
    let status = |name: &str| -> Vec<McpStatus> {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::McpStatusChanged { server, status } if server == name => {
                    Some(status.clone())
                }
                _ => None,
            })
            .collect()
    };
    assert!(
        status("mine")
            .iter()
            .any(|s| matches!(s, McpStatus::Connected { .. })),
        "the user's server connects with no approval: {:?}",
        status("mine")
    );
    assert!(
        !status("proj")
            .iter()
            .any(|s| matches!(s, McpStatus::Connected { .. } | McpStatus::Connecting)),
        "the project server never starts: {:?}",
        status("proj")
    );
    assert!(status("proj").contains(&McpStatus::Pending), "{run:?}");
    let pending: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TrustPending { .. } => Some(format!("{e:?}")),
            _ => None,
        })
        .collect();
    assert!(pending.iter().any(|e| e.contains("proj")), "{pending:?}");
    assert!(!pending.iter().any(|e| e.contains("mine")), "{pending:?}");
}
