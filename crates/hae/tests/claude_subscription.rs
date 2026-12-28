//! CS1 end to end on the real binary: `hae run --model claude-subscription/sonnet` with a
//! fake `claude` (never a real Claude Code or login) and a local stand-in for api.anthropic.com
//! (`upstream_url`). The Claude login's token reaches only the `claude` child and, as its own
//! bearer, the upstream: never a tool's process, the session file, the trace or the output.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "sk-ant-oat01-FAKE-CS1-TOKEN-0123456789abcdef";

fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect()
}

fn start(id: &str) -> Value {
    json!({"type":"message_start","message":{"id":id,"type":"message","role":"assistant","model":"claude-sonnet-5-5","content":[],"stop_reason":null,"usage":{"input_tokens":5,"output_tokens":1}}})
}

/// Every file under `dir`, recursively, as text.
fn files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, String)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(bytes) = std::fs::read(&p) {
                out.push((p, String::from_utf8_lossy(&bytes).into_owned()));
            }
        }
    }
    out
}

/// The fake `claude` in `fakes/bin`, and a `PATH` that finds it first.
fn fake_claude(fakes: &tempfile::TempDir) -> (std::path::PathBuf, String) {
    let bin = fakes.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let script = format!(
        "{}/../hae-provider/tests/fixtures/claude_code/fake_claude.py",
        env!("CARGO_MANIFEST_DIR")
    );
    let claude = bin.join("claude");
    std::fs::write(
        &claude,
        format!("#!/bin/sh\nexec python3 -I '{script}' \"$@\"\n"),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path_var = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    (claude, path_var)
}

/// A stand-in for api.anthropic.com: one call of `tool`, then the answer "Done.".
async fn upstream(tool: &str, input: Value) -> MockServer {
    let server = MockServer::start().await;
    let tool_turn = sse(&[
        start("msg_1"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":tool,"input":{}}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":input.to_string()}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":4}}),
        json!({"type":"message_stop"}),
    ]);
    let answer = sse(&[
        start("msg_2"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Done."}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}),
        json!({"type":"message_stop"}),
    ]);
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(tool_turn, "text/event-stream"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(answer, "text/event-stream"))
        .mount(&server)
        .await;
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_turn_keeps_the_login_token_out_of_tools_sessions_and_traces() {
    let p = Project::new();
    let fakes = tempfile::tempdir().unwrap();
    let (claude, path_var) = fake_claude(&fakes);
    let server = upstream("mcp__hae__bash", json!({"command": "env > env.txt"})).await;

    let config = json!({
        "model": "claude-subscription/sonnet",
        "providers": {"claude-subscription": {"settings": {"upstream_url": server.uri()}}},
        "permission": {"bash": "allow"},
    });
    let log = fakes.path().join("log.jsonl");
    let run = hae_env(
        &p,
        &config,
        &["run", "--auto", "--format", "json", "write the env"],
        &[
            ("PATH", &path_var),
            (
                "CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND",
                claude.to_str().unwrap(),
            ),
            ("CLAUDE_CODE_OAUTH_TOKEN", TOKEN),
            // Only the pinned fake can ever start, even with the host's real `claude` on PATH.
            ("HAE_NO_REAL_CLAUDE", "1"),
            ("USER", "tester"),
            ("FAKE_LOG", log.to_str().unwrap()),
        ],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.text(), "Done.");

    // The login went upstream as native's own bearer, through the relay, once per call.
    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 2);
    for r in &received {
        assert_eq!(r.headers["authorization"], format!("Bearer {TOKEN}"));
    }
    // Haecceity ran the tool; its process never saw the token (a key variable, T30-004).
    let env_txt = p.read("env.txt");
    assert!(env_txt.contains("USER="), "{env_txt}");
    assert!(!env_txt.contains(TOKEN));
    assert!(!env_txt.contains("CLAUDE_CODE_OAUTH_TOKEN"));
    // Nothing Haecceity wrote holds it: sessions, traces, logs, the ledger.
    let written = files(p.home.path());
    assert!(
        written
            .iter()
            .any(|(f, _)| f.to_string_lossy().contains("/sessions/")),
        "a session file was written"
    );
    assert!(
        written
            .iter()
            .any(|(f, _)| f.to_string_lossy().contains("/traces/")),
        "a trace was written"
    );
    for (file, text) in &written {
        assert!(!text.contains(TOKEN), "the token is in {}", file.display());
    }
    assert!(!run.stdout.contains(TOKEN) && !run.stderr.contains(TOKEN));
    // The session runs on the provider, with the model as typed.
    let session = &p.sessions()[0];
    assert_eq!(session["provider"], "claude-subscription");
}

/// T103-009, T108-004: the folder Claude Code tells the model it works in is this chat's own. It
/// takes a write in a plain `hae run` and goes when the chat ends; another chat's folder and the
/// temporary folder beside it are outside.
#[tokio::test(flavor = "multi_thread")]
async fn the_scratch_folder_is_the_chats_own_and_goes_with_it() {
    use std::os::unix::fs::MetadataExt;
    let p = Project::new();
    let fakes = tempfile::tempdir().unwrap();
    let (claude, path_var) = fake_claude(&fakes);
    let temp = tempfile::tempdir().unwrap();
    let uid = std::fs::metadata(p.home.path()).unwrap().uid();
    let all = temp.path().join(format!("hae-claude-cwd-{uid}"));
    // What an older version left in the folder every project shared, and what another chat keeps.
    let other = all.join("ses_other");
    std::fs::create_dir_all(&other).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&all, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(all.join("old.txt"), "old project's words\n").unwrap();
    std::fs::write(other.join("notes.txt"), "other project's words\n").unwrap();

    let run = async |tool: &str, file: &std::path::Path, args: &[&str]| {
        let mut input = json!({"filePath": file.to_str().unwrap()});
        if tool == "write" {
            input["content"] = "print(1)\n".into();
        }
        let server = upstream(&format!("mcp__hae__{tool}"), input).await;
        let config = json!({
            "model": "claude-subscription/sonnet",
            "providers": {"claude-subscription": {"settings": {"upstream_url": server.uri()}}},
        });
        let run = hae_env(
            &p,
            &config,
            args,
            &[
                ("PATH", &path_var),
                ("TMPDIR", temp.path().to_str().unwrap()),
                (
                    "CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND",
                    claude.to_str().unwrap(),
                ),
                ("CLAUDE_CODE_OAUTH_TOKEN", TOKEN),
                ("HAE_NO_REAL_CLAUDE", "1"),
                ("USER", "tester"),
            ],
        )
        .await;
        assert!(run.success, "{run:?}");
        let sent = server.received_requests().await.unwrap();
        let sent = String::from_utf8_lossy(&sent.last().unwrap().body).into_owned();
        (run, sent)
    };
    for (tool, file) in [
        ("write", temp.path().join("beside.py")),
        ("write", temp.path().join("hae-claude-cwd-x/probe.py")),
        ("write", all.join("probe.py")),
        ("read", all.join("old.txt")),
        ("read", other.join("notes.txt")),
    ] {
        let (run, sent) = run(tool, &file, &["run", "try it"]).await;
        assert!(
            run.stderr
                .contains("[permission] rejected external_directory"),
            "{run:?}"
        );
        assert!(!sent.contains("project's words"), "{sent}");
        assert!(tool == "read" || !file.exists(), "{}", file.display());
    }
    // The chat's own folder, whose name is known once the chat is: no ask, and gone at the end.
    let id = p.sessions()[0]["id"].as_str().unwrap().to_owned();
    let own = all.join(&id);
    assert!(!own.exists());
    let (run, _) = run(
        "write",
        &own.join("probe.py"),
        &["run", "--session", &id, "again"],
    )
    .await;
    assert!(run.stderr.contains("[tool] write"), "{run:?}");
    for word in ["[permission]", "[tool error]"] {
        assert!(!run.stderr.contains(word), "{run:?}");
    }
    assert!(!own.exists());
    assert!(other.join("notes.txt").exists());
}
