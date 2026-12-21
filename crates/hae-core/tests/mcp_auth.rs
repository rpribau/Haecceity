//! MC6 in the engine: a remote server that answers 401 is `NeedsAuth` and `/mcp` offers the
//! Authenticate action (`/mcp login <server>`); the sign-in folder is out of reach of the
//! model's tools (`read` denied, a `bash` command naming it refused in every mode).
#![cfg(unix)]

mod common;

use common::*;
use hae_protocol::{AgentEvent, McpStatus, Op, PermissionMode};
use hae_tools::ToolRegistry;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// An HTTP server that answers every request 401 with a bearer challenge.
async fn unauthorized() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .await;
            });
        }
    });
    format!("http://{addr}/mcp")
}

async fn reply(h: &mut Harness, args: &str) -> (String, bool) {
    h.send(Op::Command {
        name: "mcp".into(),
        args: args.into(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
            return (text, is_error);
        }
    }
}

#[tokio::test]
async fn a_server_that_needs_sign_in_offers_authenticate() {
    let url = unauthorized().await;
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        fake_tools(),
        json!({"mcp": {"docs": {"type": "remote", "url": url}}}),
    );
    deps.start_mcp = true;
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let error = loop {
        if let AgentEvent::McpStatusChanged {
            status: McpStatus::NeedsAuth { error },
            ..
        } = recv(&mut h.handle).await
        {
            break error;
        }
    };
    assert!(error.contains("hae mcp login docs"), "{error}");
    let (text, is_error) = reply(&mut h, "").await;
    assert!(!is_error);
    assert!(text.contains("docs (remote): needs sign-in"), "{text}");
    assert!(text.contains("Authenticate: /mcp login docs"), "{text}");
    let (text, is_error) = reply(&mut h, "login nope").await;
    assert!(is_error && text.contains("no MCP server nope"), "{text}");
}

#[tokio::test]
async fn the_sign_in_folder_is_out_of_reach_of_the_tools() {
    let auth = hae_config::data_dir()
        .unwrap()
        .join("mcp-auth/abc/def.json");
    let read = json!({"filePath": auth.display().to_string()}).to_string();
    let bash = json!({"command": "cat ~/.local/share/hae/mcp-auth/*/*.json", "description": "x"})
        .to_string();
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![
        calls(&[("r1", "read", &read), ("b1", "bash", &bash)]),
        text("done"),
    ]);
    let deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    let mut handle = hae_core::spawn_with_mode(deps, PermissionMode::Yolo, true);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    let mut h = Harness {
        handle,
        provider,
        dir,
        session_id,
    };
    let events = h.turn("go").await;
    let output = |id: &str| {
        events
            .iter()
            .find_map(|e| match e {
                AgentEvent::ToolCallFinished {
                    call_id,
                    output,
                    is_error,
                    ..
                } if call_id == id => Some((output.clone(), *is_error)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no result for {id}: {events:?}"))
    };
    let (out, is_error) = output("r1");
    assert!(is_error && out.to_lowercase().contains("denied"), "{out}");
    let (out, is_error) = output("b1");
    assert!(is_error && out.contains("MCP sign-in folder"), "{out}");
}
