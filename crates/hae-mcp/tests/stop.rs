//! T115-002: when `shutdown` returns, a local server and what it started are gone.

#![cfg(unix)]

use std::collections::BTreeMap;

use hae_config::McpServerConfig;
use hae_mcp::McpManager;
use hae_protocol::McpStatus;

/// An idle server exits on stdin close by itself, so the transport signals nothing: its
/// background child is stopped by the manager.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_stops_an_idle_servers_child() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let script = format!(
        r#"sleep 300 >/dev/null 2>&1 & echo $! > '{}'
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      pv=$(printf '%s\n' "$line" | sed -n 's/.*"protocolVersion":"\([^"]*\)".*/\1/p')
      printf '%s\n' "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"protocolVersion\":\"$pv\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"s\",\"version\":\"1\"}}}}}}" ;;
    *'"method":"tools/list"'*) printf '%s\n' "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"tools\":[]}}}}" ;;
  esac
done
"#,
        pid_file.display()
    );
    let server: McpServerConfig = serde_json::from_value(
        serde_json::json!({"type": "local", "command": ["sh", "-c", script]}),
    )
    .unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("s".to_owned(), server)]),
        vec![dir.path().to_path_buf()],
        tx,
    );
    while let Some((_, status)) = rx.recv().await {
        match status {
            McpStatus::Connecting => {}
            McpStatus::Connected { .. } => break,
            other => panic!("{other:?}"),
        }
    }
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(alive(), "the server's child never ran");
    manager.shutdown().await;
    assert!(!alive(), "the server's child {pid} still runs");
}
