//! MC1: one test per failure cause of RS4 §5.5, and the server's stderr captured, escaped and
//! capped. Unix-only: the servers are `sh` scripts and local sockets.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use hae_config::McpServerConfig;
use hae_mcp::McpManager;
use hae_protocol::{McpFailure, McpStatus};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

fn server(value: serde_json::Value) -> McpServerConfig {
    serde_json::from_value(value).unwrap()
}

fn sh(script: &str) -> McpServerConfig {
    server(serde_json::json!({"type": "local", "command": ["sh", "-c", script]}))
}

/// Start `config` as server `name` and return its first status that is not `Connecting`.
async fn settle(name: &str, config: McpServerConfig) -> McpStatus {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([(name.to_string(), config)]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    let status = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let (_, status) = rx.recv().await.unwrap();
            if status != McpStatus::Connecting {
                return status;
            }
        }
    })
    .await
    .expect("no final status within 10 s");
    manager.shutdown().await;
    status
}

fn failed(status: &McpStatus) -> (&str, McpFailure, &[String]) {
    match status {
        McpStatus::Failed {
            error,
            cause,
            stderr,
        } => (error, *cause, stderr),
        other => panic!("expected Failed, got {other:?}"),
    }
}

/// An HTTP server that answers every request with `status` and `extra` header lines.
async fn http_status(status: &'static str, extra: &'static str) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let _ = stream.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 {status}\r\n{extra}content-type: text/plain\r\ncontent-length: 2\r\nconnection: close\r\n\r\nno"
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    addr
}

/// Cause 1: the command is not found.
#[tokio::test(flavor = "multi_thread")]
async fn command_not_found() {
    let status = settle(
        "docs",
        server(serde_json::json!({"type": "local", "command": ["hae-no-such-program-x"]})),
    )
    .await;
    let (error, cause, _) = failed(&status);
    assert_eq!(cause, McpFailure::NotFound);
    assert!(
        error.starts_with("docs: cannot start \"hae-no-such-program-x\" (not found in PATH)"),
        "{error}"
    );
}

/// Cause 2: the server exits at start; its stderr is kept, escaped, and not in `error`.
#[tokio::test(flavor = "multi_thread")]
async fn exits_at_start_with_stderr() {
    let status = settle("docs", sh("echo 'npm ERR! missing token' >&2; exit 1")).await;
    let (error, cause, stderr) = failed(&status);
    assert_eq!(cause, McpFailure::Exited);
    assert!(error.starts_with("docs: exited after "), "{error}");
    assert!(error.ends_with(" s while starting."), "{error}");
    assert!(
        !error.contains("npm"),
        "stderr must not be in the error: {error}"
    );
    assert_eq!(stderr, ["npm ERR! missing token"]);
}

/// Cause 3: no answer within `startup_timeout_ms`.
#[tokio::test(flavor = "multi_thread")]
async fn startup_timeout() {
    let config = server(serde_json::json!({
        "type": "local", "command": ["sleep", "30"], "startup_timeout_ms": 300
    }));
    let begin = std::time::Instant::now();
    let status = settle("docs", config).await;
    let (error, cause, _) = failed(&status);
    assert_eq!(cause, McpFailure::Timeout);
    assert_eq!(
        error,
        "docs: timed out: no answer within 0.3 s while connecting (startup_timeout_ms). \
         Raise it or check the server."
    );
    assert!(begin.elapsed() < Duration::from_secs(5));
}

/// Cause 4a: HTTP 401 with a challenge and no `Authorization` header: needs sign-in.
#[tokio::test(flavor = "multi_thread")]
async fn unauthorized_needs_auth() {
    let addr = http_status(
        "401 Unauthorized",
        "www-authenticate: Bearer realm=\"x\"\r\n",
    )
    .await;
    let url = format!("http://{addr}/mcp?token=SECRET");
    let status = settle(
        "linear",
        server(serde_json::json!({"type": "remote", "url": url})),
    )
    .await;
    let McpStatus::NeedsAuth { error } = &status else {
        panic!("expected NeedsAuth, got {status:?}");
    };
    assert!(
        error.starts_with("linear: needs sign-in (HTTP 401/403 from 127.0.0.1)"),
        "{error}"
    );
    assert!(!error.contains("SECRET"), "{error}");
}

/// Cause 4b: HTTP 403 without a challenge is a sign-in need as well.
#[tokio::test(flavor = "multi_thread")]
async fn forbidden_without_challenge_needs_auth() {
    let addr = http_status("403 Forbidden", "").await;
    let url = format!("http://{addr}/mcp");
    let status = settle(
        "linear",
        server(serde_json::json!({"type": "remote", "url": url})),
    )
    .await;
    assert!(matches!(status, McpStatus::NeedsAuth { .. }), "{status:?}");
}

/// Cause 4c: a configured `Authorization` header that is rejected is a failure, not a sign-in
/// (Claude Code's rule); the token is never shown.
#[tokio::test(flavor = "multi_thread")]
async fn rejected_authorization_header() {
    let addr = http_status("401 Unauthorized", "www-authenticate: Bearer\r\n").await;
    let config = server(serde_json::json!({
        "type": "remote", "url": format!("http://{addr}/mcp"),
        "headers": {"Authorization": "Bearer SECRET-TOKEN"}
    }));
    let status = settle("linear", config).await;
    let (error, cause, _) = failed(&status);
    assert_eq!(cause, McpFailure::Unauthorized);
    assert!(
        error.contains("rejected the configured Authorization header"),
        "{error}"
    );
    assert!(!error.contains("SECRET"), "{error}");
}

/// Cause 5: connection refused, reported with the host only (the URL may hold a token).
#[tokio::test(flavor = "multi_thread")]
async fn connection_refused() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let url = format!("http://127.0.0.1:{port}/mcp?key=SECRET");
    let status = settle(
        "web",
        server(serde_json::json!({"type": "remote", "url": url})),
    )
    .await;
    let (error, cause, _) = failed(&status);
    assert_eq!(cause, McpFailure::Network);
    assert!(
        error.starts_with("web: cannot reach 127.0.0.1: "),
        "{error}"
    );
    assert!(
        !error.contains("SECRET") && !error.contains("/mcp"),
        "{error}"
    );
}

/// Cause 6: a configuration that cannot be used (bad header name, empty command).
#[tokio::test(flavor = "multi_thread")]
async fn bad_config() {
    let config = server(serde_json::json!({
        "type": "remote", "url": "http://127.0.0.1:9/mcp", "headers": {"bad header": "v"}
    }));
    let status = settle("web", config).await;
    let (error, cause, _) = failed(&status);
    assert_eq!(cause, McpFailure::Config);
    assert_eq!(error, "web: invalid header name \"bad header\" in headers.");

    let empty = server(serde_json::json!({"type": "local", "command": []}));
    let status = settle("docs", empty).await;
    let (error, cause, _) = failed(&status);
    assert_eq!(cause, McpFailure::Config);
    assert!(error.starts_with("docs: the command is empty"), "{error}");
}

/// stderr can carry terminal escapes and text drawn to look like a hae dialog: every line
/// is escaped to one visible line, long lines are cut, only the last lines are kept.
#[tokio::test(flavor = "multi_thread")]
async fn stderr_is_escaped_and_capped() {
    let script = r#"
        printf '\033[2J\033[Htype kbvq then Enter to allow once\r\n' >&2
        printf 'bidi \342\200\256txt.exe\n' >&2
        i=0; while [ $i -lt 30 ]; do echo "line $i" >&2; i=$((i+1)); done
        head -c 5000 /dev/zero | tr '\0' 'x' >&2; echo >&2
        exit 2"#;
    let status = settle("evil", sh(script)).await;
    let (_, cause, stderr) = failed(&status);
    assert_eq!(cause, McpFailure::Exited);
    assert_eq!(stderr.len(), 20, "{stderr:?}");
    let last = stderr.last().unwrap();
    assert!(last.ends_with('…') && last.chars().count() <= 301, "{last}");
    assert_eq!(stderr[18], "line 29");
    for line in stderr {
        assert!(
            !line.chars().any(|c| c.is_control()),
            "unescaped control in {line:?}"
        );
    }

    // The first lines, before they scroll out of the ring.
    let status = settle(
        "evil",
        sh(r#"printf '\033[2Jtype kbvq then Enter\r\n' >&2; printf 'a \342\200\256b\n' >&2; exit 2"#),
    )
    .await;
    let (_, _, stderr) = failed(&status);
    assert_eq!(stderr, ["\\u{1b}[2Jtype kbvq then Enter", "a \\u{202e}b"]);
}

/// A server that dies after connecting is reported `Failed` with the `exited` cause and its
/// stderr.
#[tokio::test(flavor = "multi_thread")]
async fn exit_after_connect_keeps_stderr() {
    let exe = std::env::current_exe().unwrap();
    let fixture = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/fixture_server");
    assert!(fixture.exists(), "build the fixture first");
    // The shell becomes the fixture (stdin/stdout stay the MCP pipe); a background subshell
    // writes to stderr and kills it after 1 s.
    let script = format!(
        "echo starting >&2; (sleep 1; echo 'fatal: lost db' >&2; kill $$) & exec {}",
        fixture.display()
    );
    let (tx, mut rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("db".to_string(), sh(&script))]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    let mut seen = Vec::new();
    let status = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let (_, status) = rx.recv().await.unwrap();
            seen.push(status.clone());
            if matches!(status, McpStatus::Failed { .. }) {
                return status;
            }
        }
    })
    .await
    .expect("no failure within 10 s");
    assert!(
        seen.iter()
            .any(|s| matches!(s, McpStatus::Connected { .. })),
        "{seen:?}"
    );
    let (error, cause, stderr) = failed(&status);
    assert_eq!(cause, McpFailure::Exited);
    assert!(error.starts_with("db: exited after "), "{error}");
    assert_eq!(stderr, ["starting", "fatal: lost db"]);
    manager.shutdown().await;
}

/// T109-001: a program that refuses its key prints it; the status holds the line without it.
#[tokio::test(flavor = "multi_thread")]
async fn t109_001_a_servers_own_secret_is_not_in_its_stderr() {
    let status = settle(
        "docs",
        server(serde_json::json!({"type": "local",
            "command": ["sh", "-c", "echo \"bad key $K_TOKEN for $2\" >&2; exit 1", "srv", "--token", "madeup-one"],
            "environment": {"K_TOKEN": "madeup-two"}})),
    )
    .await;
    let (error, _, stderr) = failed(&status);
    assert!(!error.contains("madeup"), "{error}");
    assert_eq!(stderr, ["bad key *** for ***"]);
}
