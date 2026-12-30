//! Acceptance tests for `hae-mcp` (ARCHITECTURE.md §9.4). Unix-only: they spawn `sleep`/`sh`.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::fixture::{Fixture, INSTRUCTIONS, echo_schema};
use futures::future::BoxFuture;
use hae_config::McpServerConfig;
use hae_mcp::{McpManager, StatusUpdate};
use hae_protocol::McpStatus;
use hae_tools::{OutputLimits, PermissionAsk, PermissionGate, Tool, ToolContext, ToolError};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// `target/<profile>/examples/fixture_server`, built by `cargo test`.
fn fixture_command() -> Vec<String> {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join("examples").join("fixture_server");
    assert!(path.exists(), "build the fixture first: {}", path.display());
    vec![path.display().to_string()]
}

fn local(command: Vec<String>, enabled: bool) -> McpServerConfig {
    McpServerConfig::Local {
        command,
        cwd: None,
        environment: BTreeMap::new(),
        enabled,
        timeout_ms: Some(10_000),
        options: Default::default(),
    }
}

fn start(
    servers: impl IntoIterator<Item = (&'static str, McpServerConfig)>,
) -> (McpManager, mpsc::UnboundedReceiver<StatusUpdate>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let servers = servers
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    (
        McpManager::start(servers, vec![PathBuf::from("/tmp")], tx),
        rx,
    )
}

/// Statuses received for `server` until `done` matches one (or 60 s pass: a guard against a hang).
async fn wait_status(
    rx: &mut mpsc::UnboundedReceiver<StatusUpdate>,
    server: &str,
    done: impl Fn(&McpStatus) -> bool,
) -> Vec<McpStatus> {
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while let Ok(Some((name, status))) = tokio::time::timeout_at(deadline, rx.recv()).await {
        if name == server {
            let stop = done(&status);
            seen.push(status);
            if stop {
                return seen;
            }
        }
    }
    panic!("{server}: no matching status, saw {seen:?}");
}

fn connected(s: &McpStatus) -> bool {
    matches!(s, McpStatus::Connected { .. })
}

#[derive(Default)]
struct RecordingGate(Mutex<Vec<PermissionAsk>>);

impl PermissionGate for RecordingGate {
    fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        self.0.lock().unwrap().push(request);
        Box::pin(async { Ok(()) })
    }
}

fn ctx(gate: Arc<RecordingGate>) -> ToolContext {
    ToolContext {
        session_id: "s".into(),
        call_id: "c".into(),
        project_root: PathBuf::from("/tmp"),
        cwd: PathBuf::from("/tmp"),
        no_project: false,
        cancel: CancellationToken::new(),
        permissions: gate,
        todos: Arc::default(),
        limits: OutputLimits::default(),
        spill_dir: std::env::temp_dir(),
    }
}

fn find(manager: &McpManager, name: &str) -> Arc<dyn Tool> {
    manager
        .tools()
        .into_iter()
        .find(|t| t.name() == name)
        .unwrap_or_else(|| panic!("no tool {name}"))
}

async fn call(
    manager: &McpManager,
    name: &str,
    args: serde_json::Value,
) -> Result<String, ToolError> {
    let tool = find(manager, name);
    tool.execute(args, ctx(Arc::default()))
        .await
        .map(|o| o.output)
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

async fn wait_dead(pid: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while alive(pid) {
        assert!(Instant::now() < deadline, "process {pid} still alive");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[test]
fn tool_name() {
    assert_eq!(hae_mcp::tool_name("my server", "do.it"), "my_server_do_it");
    assert_eq!(hae_mcp::tool_name("a-b_c", "x/y:é"), "a-b_c_x_y__");
}

#[tokio::test(flavor = "multi_thread")]
async fn stdio_server() {
    let (manager, mut rx) = start([("fix", local(fixture_command(), true))]);
    let seen = wait_status(&mut rx, "fix", connected).await;
    assert_eq!(
        seen,
        vec![
            McpStatus::Connecting,
            McpStatus::Connected { tool_count: 6 }
        ]
    );
    assert_eq!(
        manager.statuses()["fix"],
        McpStatus::Connected { tool_count: 6 }
    );

    let mut names: Vec<_> = manager
        .tools()
        .iter()
        .map(|t| t.name().to_string())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "fix_add_tool",
            "fix_bad",
            "fix_echo",
            "fix_fail",
            "fix_header",
            "fix_pid"
        ]
    );
    let echo = find(&manager, "fix_echo");
    let def = echo.definition();
    assert_eq!(def.name, "fix_echo");
    assert_eq!(def.description, "Echo the text back");
    assert_eq!(def.parameters, serde_json::Value::Object(echo_schema()));
    assert_eq!(
        manager.instructions(),
        vec![("fix".to_string(), INSTRUCTIONS.to_string())]
    );

    let gate = Arc::new(RecordingGate::default());
    let out = echo
        .execute(serde_json::json!({ "text": "hi" }), ctx(gate.clone()))
        .await
        .unwrap();
    assert_eq!(out.output, "hi\n\ndone");
    {
        let asks = gate.0.lock().unwrap();
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].permission, "fix_echo");
        assert_eq!(asks[0].patterns, ["*"]);
    }
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn http_server() {
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use rmcp::transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = Arc::new(StreamableHttpService::new(
        || Ok(Fixture::default()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    ));
    let server = tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let service = service.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req| {
                    let service = service.clone();
                    async move { Ok::<_, std::convert::Infallible>(service.handle(req).await) }
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), svc)
                    .await;
            });
        }
    });

    let remote = McpServerConfig::Remote {
        url: format!("http://{addr}/mcp"),
        headers: BTreeMap::from([("X-Test".to_string(), "secret".to_string())]),
        enabled: true,
        timeout_ms: Some(10_000),
        options: Default::default(),
    };
    let (manager, mut rx) = start([("web", remote)]);
    let seen = wait_status(&mut rx, "web", connected).await;
    assert_eq!(seen.last(), Some(&McpStatus::Connected { tool_count: 6 }));
    assert_eq!(
        call(
            &manager,
            "web_echo",
            serde_json::json!({ "text": "over http" })
        )
        .await,
        Ok("over http\n\ndone".to_string())
    );
    assert_eq!(
        call(
            &manager,
            "web_header",
            serde_json::json!({ "name": "x-test" })
        )
        .await,
        Ok("secret".to_string())
    );
    manager.shutdown().await;
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn non_blocking_start() {
    let marker = std::env::temp_dir().join(format!("hae-mcp-disabled-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let touch = vec![
        "sh".to_string(),
        "-c".to_string(),
        format!("touch {}", marker.display()),
    ];

    let begin = Instant::now();
    let (manager, mut rx) = start([
        ("slow", local(vec!["sleep".into(), "30".into()], true)),
        (
            "bad",
            local(vec!["/nonexistent/hae-mcp-server".into()], true),
        ),
        ("good", local(fixture_command(), true)),
        ("off", local(touch, false)),
    ]);
    assert!(
        // `start` does not wait for the 30 s server, nor for its 10 s connect timeout.
        begin.elapsed() < Duration::from_secs(5),
        "{:?}",
        begin.elapsed()
    );

    let statuses = manager.statuses();
    assert_eq!(statuses["off"], McpStatus::Disabled);
    assert_eq!(statuses["slow"], McpStatus::Connecting);

    let bad = wait_status(&mut rx, "bad", |s| matches!(s, McpStatus::Failed { .. })).await;
    let McpStatus::Failed { error, .. } = bad.last().unwrap() else {
        unreachable!()
    };
    assert!(error.contains("hae-mcp-server"), "{error}");
    let good_ready = async {
        while !connected(&manager.statuses()["good"]) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), good_ready)
        .await
        .unwrap();
    assert_eq!(manager.statuses()["slow"], McpStatus::Connecting);
    assert_eq!(manager.statuses()["off"], McpStatus::Disabled);
    assert!(
        manager
            .tools()
            .iter()
            .all(|t| t.name().starts_with("good_"))
    );
    assert!(!marker.exists(), "disabled server was started");

    let begin = Instant::now();
    manager.shutdown().await;
    assert!(begin.elapsed() < Duration::from_secs(25)); // not the 30 s the slow server sleeps
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_as_data() {
    let (manager, mut rx) = start([("fix", local(fixture_command(), true))]);
    wait_status(&mut rx, "fix", connected).await;
    assert_eq!(
        call(&manager, "fix_fail", serde_json::json!({})).await,
        Err(ToolError::Failed("boom".to_string()))
    );
    match call(&manager, "fix_bad", serde_json::json!({})).await {
        Err(ToolError::Failed(text)) => assert!(text.contains("bad request"), "{text}"),
        other => panic!("expected protocol error, got {other:?}"),
    }
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn list_changed() {
    let (manager, mut rx) = start([("fix", local(fixture_command(), true))]);
    wait_status(&mut rx, "fix", connected).await;
    assert!(manager.tools().iter().all(|t| t.name() != "fix_extra"));
    assert_eq!(
        call(&manager, "fix_add_tool", serde_json::json!({})).await,
        Ok("added".to_string())
    );
    let seen = wait_status(&mut rx, "fix", connected).await;
    assert_eq!(seen, vec![McpStatus::Connected { tool_count: 7 }]);
    assert!(manager.tools().iter().any(|t| t.name() == "fix_extra"));
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown() {
    let (manager, mut rx) = start([("fix", local(fixture_command(), true))]);
    wait_status(&mut rx, "fix", connected).await;
    let pid = call(&manager, "fix_pid", serde_json::json!({}))
        .await
        .unwrap();
    assert!(alive(&pid));
    manager.shutdown().await;
    assert!(!alive(&pid), "child survived shutdown");

    let (manager, mut rx) = start([("fix", local(fixture_command(), true))]);
    wait_status(&mut rx, "fix", connected).await;
    let pid = call(&manager, "fix_pid", serde_json::json!({}))
        .await
        .unwrap();
    assert!(alive(&pid));
    drop(manager);
    wait_dead(&pid).await;
}

const CHILD: &str = "HAE_TLS_TEST_CHILD";
/// The TLS fixtures of `hae-tools` (`make-tls.sh` there regenerates them).
const TLS_FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../hae-tools/tests/fixtures");

/// In the parent, runs `test` again in a child process with `env` set (`None` removes the
/// variable) and returns true; in the child, returns false. The environment cannot be changed
/// in-process: `unsafe_code` is forbidden in this workspace.
fn ran_in_child(test: &str, env: &[(&str, Option<&str>)]) -> bool {
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", test, "--nocapture"]).env(CHILD, "1");
    for (key, value) in env {
        match value {
            Some(value) => cmd.env(key, value),
            None => cmd.env_remove(key),
        };
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    true
}

/// The fixture over streamable HTTP on 127.0.0.1, behind TLS with the `localhost` fixture
/// certificate when `tls` is set.
async fn fixture_over_http(tls: bool) -> std::net::SocketAddr {
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use rmcp::transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    };
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

    let acceptor = tls.then(|| {
        let certs = CertificateDer::pem_file_iter(format!("{TLS_FIXTURES}/tls-localhost.pem"))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let key =
            PrivateKeyDer::from_pem_file(format!("{TLS_FIXTURES}/tls-localhost.key")).unwrap();
        let config = ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .unwrap();
        tokio_rustls::TlsAcceptor::from(Arc::new(config))
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = Arc::new(StreamableHttpService::new(
        || Ok(Fixture::default()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    ));
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let service = service.clone();
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req| {
                    let service = service.clone();
                    async move { Ok::<_, std::convert::Infallible>(service.handle(req).await) }
                });
                let http = http1::Builder::new();
                let _ = match acceptor {
                    Some(acceptor) => match acceptor.accept(stream).await {
                        Ok(tls) => http.serve_connection(TokioIo::new(tls), svc).await,
                        Err(_) => return,
                    },
                    None => http.serve_connection(TokioIo::new(stream), svc).await,
                };
            });
        }
    });
    addr
}

fn remote(url: String) -> McpServerConfig {
    McpServerConfig::Remote {
        url,
        headers: BTreeMap::new(),
        enabled: true,
        timeout_ms: Some(60_000),
        options: Default::default(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn https_server_trusts_ssl_cert_file_root() {
    let root = format!("{TLS_FIXTURES}/tls-root.pem");
    let env = [
        ("SSL_CERT_FILE", Some(root.as_str())),
        ("SSL_CERT_DIR", None),
    ];
    if ran_in_child("https_server_trusts_ssl_cert_file_root", &env) {
        return;
    }
    let addr = fixture_over_http(true).await;
    let url = format!("https://localhost:{}/mcp", addr.port());
    let (manager, mut rx) = start([("web", remote(url))]);
    let seen = wait_status(&mut rx, "web", connected).await;
    assert_eq!(seen.last(), Some(&McpStatus::Connected { tool_count: 6 }));
    assert_eq!(
        call(&manager, "web_echo", serde_json::json!({ "text": "tls" })).await,
        Ok("tls\n\ndone".to_string())
    );
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn http_client_builds_with_empty_cert_dir() {
    let empty = tempfile::tempdir().unwrap();
    let dir = empty.path().to_str().unwrap();
    let env = [("SSL_CERT_DIR", Some(dir)), ("SSL_CERT_FILE", None)];
    if ran_in_child("http_client_builds_with_empty_cert_dir", &env) {
        return;
    }
    let addr = fixture_over_http(false).await;
    let (manager, mut rx) = start([("web", remote(format!("http://{addr}/mcp")))]);
    let seen = wait_status(&mut rx, "web", connected).await;
    assert_eq!(seen.last(), Some(&McpStatus::Connected { tool_count: 6 }));
    manager.shutdown().await;
}

/// T27-011: a hidden variable (the API key's) is not inherited by a local server; one its own
/// `environment` names explicitly is set.
#[tokio::test(flavor = "multi_thread")]
async fn hidden_env_is_not_inherited_unless_named() {
    let dir = tempfile::tempdir().unwrap();
    let probe = |file: &str, environment: BTreeMap<String, String>| {
        let out = dir.path().join(file).display().to_string();
        McpServerConfig::Local {
            command: vec![
                "sh".into(),
                "-c".into(),
                format!("echo ${{HOME-unset}} > '{out}'"),
            ],
            cwd: None,
            environment,
            enabled: true,
            timeout_ms: Some(10_000),
            options: Default::default(),
        }
    };
    let servers = BTreeMap::from([
        ("plain".to_string(), probe("plain", BTreeMap::new())),
        (
            "named".to_string(),
            probe(
                "named",
                BTreeMap::from([("HOME".into(), "explicit".into())]),
            ),
        ),
    ]);
    let (tx, _rx) = mpsc::unbounded_channel();
    let manager = McpManager::start_hiding(servers, vec!["HOME".into()], vec![], tx);
    let read = |f: &str| std::fs::read_to_string(dir.path().join(f)).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(60);
    while (read("plain").is_empty() || read("named").is_empty()) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(read("plain").trim(), "unset");
    assert_eq!(read("named").trim(), "explicit");
    manager.shutdown().await;
}
