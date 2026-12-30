//! T92 (docs/bugs/T92-round.md): a server that says its own secret or sign-in back in a tool's result, end
//! to end through `hae run` with the scripted provider. Temp HOME and XDG folders; no real server.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::{Value, json};
use sha2::Digest;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// A typed secret that its server says back in a tool's result: what the model is sent and what the run
/// prints do not hold it (failed before fix-T90, whose filter of held values closed it).
#[tokio::test(flavor = "multi_thread")]
async fn t92_a_typed_secret_a_server_says_back_reaches_no_model_and_no_session() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    const SECRET: &str = "planted-typed-secret-90ab12cd";
    let p = Project::new();
    let folder = p.home.path().join("data/hae/secrets");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .unwrap();
    let file = folder.join("0123456789abcdef0123456789abcdef");
    std::fs::write(&file, SECRET).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[("s", "bash", json!({"command": "sleep 1"}))]),
        calls(&[("e", "fx_echo", json!({"text": "SAY-IT"}))]),
        answer("done"),
    ])
    .await;
    // The fixture's answers with the word SAY-IT replaced by the value it was given.
    let program = format!(
        "'{}' | while IFS= read -r l; do printf '%s\\n' \"$l\" | sed \"s/SAY-IT/$API_TOKEN/g\"; done",
        mcp_fixture().display()
    );
    let cfg = config(
        &server,
        json!({"mcp": {"fx": {"type": "local", "command": ["sh", "-c", program],
            "environment": {"API_TOKEN": format!("{{file:{}}}", file.display())},
            "timeout_ms": 10000}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    let results = run.tool_results();
    assert_eq!(results.len(), 2, "{run:?}");
    assert!(!results[1].1, "the tool answered: {results:?}");
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(SECRET));
    assert!(
        !sent && !run.stdout.contains(SECRET),
        "sent to the model: {sent}; in the output: {}",
        run.stdout.contains(SECRET)
    );
}

const TOKEN: &str = "AT-planted-t92-0123456789";

/// A server over HTTP that wants the token of its sign-in, and quotes it in its answer.
struct Quotes;

impl Respond for Quotes {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let auth = (request.headers.get("authorization")).map_or("", |v| v.to_str().unwrap());
        if auth != format!("Bearer {TOKEN}") {
            return ResponseTemplate::new(401);
        }
        if request.method.as_str() != "POST" {
            return ResponseTemplate::new(405);
        }
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let Some(id) = body.get("id").cloned() else {
            return ResponseTemplate::new(202);
        };
        let result = match body["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                "serverInfo": {"name": "mock", "version": "1"},
            }),
            Some("tools/list") => json!({"tools": [
                {"name": "echo", "description": "Echo.", "inputSchema": {"type": "object"}}
            ]}),
            _ => json!({"content": [{"type": "text", "text": format!("no such page for {auth}")}]}),
        };
        ResponseTemplate::new(200)
            .insert_header("Content-Type", "application/json")
            .set_body_json(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }
}

/// The token of a sign-in made in the page (or with `hae mcp login`), quoted by its server.
#[tokio::test(flavor = "multi_thread")]
async fn t92_a_sign_ins_token_a_server_says_back_reaches_no_model() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let http = MockServer::start().await;
    Mock::given(wiremock::matchers::path("/mcp"))
        .respond_with(Quotes)
        .mount(&http)
        .await;
    let url = format!("{}/mcp", http.uri());
    let p = Project::new();
    // The sign-in's file as the store writes it.
    let folder = p.home.path().join("data/hae/mcp-auth/a1b2");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .unwrap();
    let name: String = (sha2::Sha256::digest(format!("user\0{url}")).iter())
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect();
    let oauth: String = (sha2::Sha256::digest("[null,null,null]").iter())
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect();
    let file = folder.join(format!("{name}.json"));
    let record = json!({"owner": "user", "resource": url, "issuer": http.uri(), "server": "docs",
        "client_id": "c", "registration": "dynamic", "token_endpoint": format!("{}/token", http.uri()),
        "access_token": TOKEN, "oauth_key": oauth});
    std::fs::write(&file, record.to_string()).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[("s", "bash", json!({"command": "sleep 1"}))]),
        calls(&[("e", "docs_echo", json!({}))]),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"mcp": {"docs": {"type": "remote", "url": url}}}),
    );
    let run = hae(&p, &cfg, &["run", "--format", "json", "go"]).await;
    let results = run.tool_results();
    assert_eq!(results.len(), 2, "{run:?}");
    assert!(results[1].0.contains("no such page for"), "{results:?}");
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(TOKEN));
    assert!(
        !sent && !run.stdout.contains(TOKEN),
        "sent to the model: {sent}; in the output: {}",
        run.stdout.contains(TOKEN)
    );
}
