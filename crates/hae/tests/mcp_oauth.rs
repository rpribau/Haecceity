//! MC6 end to end with the real binary: `hae mcp login` against a mock authorization
//! server, the browser replaced by a scripted HTTP client (`$BROWSER` = a script running `curl
//! -L`, which follows the authorization redirect to the loopback listener); then `get --probe`
//! connects with the token, `logout` deletes it and the server needs sign-in again. The token
//! never appears in any output.
#![cfg(unix)]

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const TOKEN: &str = "AT-e2e-0123456789";

/// The authorization redirect: back to the loopback listener with a code, the state and `iss`.
struct Authorize(String);

impl Respond for Authorize {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let q: std::collections::BTreeMap<String, String> =
            request.url.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge_method"], "S256");
        // Joining an absolute URL parses it (wiremock's own `Url` type).
        let mut to = request.url.join(&q["redirect_uri"]).unwrap();
        to.query_pairs_mut()
            .append_pair("code", "code-1")
            .append_pair("state", &q["state"])
            .append_pair("iss", &self.0);
        ResponseTemplate::new(302).insert_header("Location", to.as_str())
    }
}

/// A minimal MCP server over streamable HTTP that wants the bearer token.
struct Mcp {
    prm: String,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Respond for Mcp {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let auth = request
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        self.seen.lock().unwrap().push(auth.clone());
        if auth != format!("Bearer {TOKEN}") {
            return ResponseTemplate::new(401).insert_header(
                "WWW-Authenticate",
                format!("Bearer resource_metadata=\"{}\"", self.prm).as_str(),
            );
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
            _ => json!({}),
        };
        ResponseTemplate::new(200)
            .insert_header("Content-Type", "application/json")
            .set_body_json(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn login_probe_logout_round_trip() {
    let authz = MockServer::start().await;
    let issuer = authz.uri();
    let server = MockServer::start().await;
    let mcp_url = format!("{}/mcp", server.uri());
    let seen = Arc::new(Mutex::new(Vec::new()));
    Mock::given(path("/mcp"))
        .respond_with(Mcp {
            prm: format!("{issuer}/prm"),
            seen: seen.clone(),
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/prm"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"resource": mcp_url, "authorization_servers": [issuer]})),
        )
        .mount(&authz)
        .await;
    Mock::given(method("GET"))
        .and(path("/.well-known/oauth-authorization-server"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"),
            "registration_endpoint": format!("{issuer}/register"),
            "code_challenge_methods_supported": ["S256"],
            "authorization_response_iss_parameter_supported": true,
        })))
        .mount(&authz)
        .await;
    Mock::given(method("POST"))
        .and(path("/register"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"client_id": "dyn-e2e"})))
        .expect(1)
        .mount(&authz)
        .await;
    Mock::given(method("GET"))
        .and(path("/authorize"))
        .respond_with(Authorize(issuer.clone()))
        .mount(&authz)
        .await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": TOKEN, "token_type": "Bearer", "expires_in": 3600,
            "refresh_token": "RT-e2e",
        })))
        .expect(1)
        .mount(&authz)
        .await;

    let p = Project::new();
    let browser = p.write(
        "browser.sh",
        "#!/bin/sh\nexec curl -sfL \"$1\" -o /dev/null\n",
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let config = json!({"mcp": {"docs": {"type": "remote", "url": mcp_url}}});
    let env = [("BROWSER", browser.to_str().unwrap())];
    let mut outputs = Vec::new();

    let run = hae_env(&p, &config, &["mcp", "get", "docs", "--probe"], &env).await;
    assert!(
        run.stdout.contains("needs sign-in") && run.stdout.contains("hae mcp login docs"),
        "{run:?}"
    );
    outputs.push(format!("{run:?}"));

    let run = hae_env(&p, &config, &["mcp", "login", "docs"], &env).await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stderr.contains(&format!("{issuer}/authorize?")),
        "{run:?}"
    );
    assert!(run.stdout.starts_with("signed in to docs"), "{run:?}");
    outputs.push(format!("{run:?}"));
    let store = p.home.path().join("data/hae/mcp-auth");
    let files: Vec<_> = std::fs::read_dir(&store)
        .unwrap()
        .flatten()
        .flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten())
        .map(|f| f.path())
        .collect();
    assert_eq!(files.len(), 1);
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&files[0]).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let run = hae_env(&p, &config, &["mcp", "get", "docs", "--probe"], &env).await;
    assert!(run.stdout.contains("probe: connected, 1 tools"), "{run:?}");
    outputs.push(format!("{run:?}"));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|h| h == &format!("Bearer {TOKEN}"))
    );

    // MC5 + MC6: the same URL in the project's `.mcp.json` (a foreign project layer). Pending,
    // nothing reaches it; approved by your own rule, it still never gets your sign-in.
    p.write(
        ".mcp.json",
        json!({"mcpServers": {"proj": {"type": "http", "url": mcp_url}}}).to_string(),
    );
    let llm = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    seen.lock().unwrap().clear();
    let run = hae_env(&p, &common::config(&llm, json!({})), &["run", "hi"], &env).await;
    assert!(run.stderr.contains("[trust] pending mcp proj"), "{run:?}");
    outputs.push(format!("{run:?}"));
    assert!(
        seen.lock().unwrap().is_empty(),
        "a pending project server was contacted"
    );
    let approved = common::config(&llm, json!({"permission": {"mcp_project_server": "allow"}}));
    let run = hae_env(&p, &approved, &["run", "hi"], &env).await;
    outputs.push(format!("{run:?}"));
    let after = seen.lock().unwrap().clone();
    assert!(
        !after.is_empty(),
        "the approved project server was never contacted: {run:?}"
    );
    assert!(
        after.iter().all(|h| h.is_empty()),
        "your token reached a project server: {after:?}"
    );
    let run = hae_env(
        &p,
        &common::config(&llm, json!({})),
        &["mcp", "login", "proj"],
        &env,
    )
    .await;
    assert!(
        !run.success && run.stderr.contains("defined by a project config"),
        "{run:?}"
    );
    std::fs::remove_file(p.path(".mcp.json")).unwrap();

    let run = hae_env(&p, &config, &["mcp", "logout", "docs"], &env).await;
    assert!(run.success && run.stdout.contains("signed out"), "{run:?}");
    outputs.push(format!("{run:?}"));
    let run = hae_env(&p, &config, &["mcp", "get", "docs", "--probe"], &env).await;
    assert!(run.stdout.contains("needs sign-in"), "{run:?}");
    outputs.push(format!("{run:?}"));

    // A project server is never signed in to from the CLI.
    let run = hae_env(&p, &config, &["mcp", "logout", "nope"], &env).await;
    assert!(!run.success, "{run:?}");

    for output in outputs {
        assert!(
            !output.contains(TOKEN) && !output.contains("RT-e2e"),
            "{output}"
        );
    }
}
