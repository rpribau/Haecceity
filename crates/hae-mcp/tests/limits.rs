//! Declared limitations of `hae-mcp`, checked against the crate contract ("a slow or broken
//! server never blocks startup or the agent loop"): server death and hung tool calls.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use hae_config::McpServerConfig;
use hae_mcp::McpManager;
use hae_protocol::McpStatus;
use hae_tools::{OutputLimits, PermissionAsk, PermissionGate, ToolContext, ToolError};
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ErrorData, ListToolsResult, PaginatedRequestParams,
    ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct Allow;

impl PermissionGate for Allow {
    fn ask(&self, _: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        Box::pin(async { Ok(()) })
    }
}

fn ctx() -> ToolContext {
    ToolContext {
        session_id: "s".into(),
        call_id: "c".into(),
        project_root: PathBuf::from("/tmp"),
        cwd: PathBuf::from("/tmp"),
        no_project: false,
        cancel: CancellationToken::new(),
        permissions: Arc::new(Allow),
        todos: Arc::default(),
        limits: OutputLimits::default(),
        spill_dir: std::env::temp_dir(),
    }
}

async fn connected(manager: &McpManager, server: &str) {
    for _ in 0..200 {
        if matches!(
            manager.statuses().get(server),
            Some(McpStatus::Connected { .. })
        ) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{server} never connected: {:?}", manager.statuses());
}

async fn call(
    manager: &McpManager,
    name: &str,
    args: serde_json::Value,
) -> Result<String, ToolError> {
    let tool = manager
        .tools()
        .into_iter()
        .find(|t| t.name() == name)
        .unwrap_or_else(|| panic!("no tool {name}"));
    tool.execute(args, ctx()).await.map(|o| o.output)
}

fn stdio_fixture() -> McpServerConfig {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/fixture_server");
    assert!(path.exists(), "build the fixture first: {}", path.display());
    McpServerConfig::Local {
        command: vec![path.display().to_string()],
        cwd: None,
        environment: BTreeMap::new(),
        enabled: true,
        timeout_ms: Some(10_000),
        options: Default::default(),
    }
}

async fn kill_fixture(manager: &McpManager) {
    let pid: i32 = call(manager, "fx_pid", serde_json::json!({}))
        .await
        .unwrap()
        .parse()
        .unwrap();
    let status = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    tokio::time::sleep(Duration::from_millis(500)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_server_calls_fail_as_data() {
    let (tx, _rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("fx".to_string(), stdio_fixture())]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "fx").await;
    let echo = manager
        .tools()
        .into_iter()
        .find(|t| t.name() == "fx_echo")
        .unwrap();
    kill_fixture(&manager).await;
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        echo.execute(serde_json::json!({"text": "x"}), ctx()),
    )
    .await
    .expect("a call to a dead server must not hang");
    assert!(matches!(result, Err(ToolError::Failed(_))), "{result:?}");
    manager.shutdown().await;
}

/// T1-007: after the server process dies, its status stays `Connected` and its tools stay
/// listed (no `Failed` status, no reconnect).
#[tokio::test(flavor = "multi_thread")]
async fn dead_server_is_reported_failed() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("fx".to_string(), stdio_fixture())]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "fx").await;
    kill_fixture(&manager).await;
    while rx.try_recv().is_ok() {}
    assert!(
        !matches!(manager.statuses()["fx"], McpStatus::Connected { .. }),
        "dead server still reported {:?}",
        manager.statuses()["fx"]
    );
    assert!(
        manager.tools().is_empty(),
        "dead server's tools are still offered"
    );
    manager.shutdown().await;
}

/// A server whose only tool never answers.
#[derive(Clone, Default)]
struct Hang;

impl ServerHandler for Hang {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let schema = serde_json::json!({"type": "object", "properties": {}});
        Ok(ListToolsResult::with_all_items(vec![Tool::new(
            "hang",
            "Never answers",
            schema.as_object().cloned().unwrap(),
        )]))
    }

    async fn call_tool(
        &self,
        _request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        std::future::pending().await
    }
}

async fn hang_server() -> std::net::SocketAddr {
    http_server(Hang).await
}

/// `handler` served over streamable HTTP on a local port.
async fn http_server<H: ServerHandler + Clone + Send + Sync + 'static>(
    handler: H,
) -> std::net::SocketAddr {
    use hyper::server::conn::http1;
    use hyper::service::service_fn;
    use hyper_util::rt::TokioIo;
    use rmcp::transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = Arc::new(StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    ));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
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
    addr
}

/// One `timeout_ms` bounds connect, `tools/list` and each tool call. The start-up allowance must
/// not race a cold connect (0.15 to 0.3 s measured here), so it is long; each hung call must still
/// fail inside the 5 s bound of the tests below.
const HUNG_TIMEOUT_MS: u64 = 2_000;

/// T1-008: a tool call that never answers is cut off at `timeout_ms` and reported as a failure.
#[tokio::test(flavor = "multi_thread")]
async fn hung_tool_call_times_out() {
    let addr = hang_server().await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let remote = McpServerConfig::Remote {
        url: format!("http://{addr}/mcp"),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_ms: Some(HUNG_TIMEOUT_MS),
        options: Default::default(),
    };
    let manager = McpManager::start(
        BTreeMap::from([("slow".to_string(), remote)]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "slow").await;
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        call(&manager, "slow_hang", serde_json::json!({})),
    )
    .await;
    assert!(
        matches!(result, Ok(Err(ToolError::Failed(_)))),
        "call still pending after 5 s: {result:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hung_tool_call_is_cancellable() {
    let addr = hang_server().await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let remote = McpServerConfig::Remote {
        url: format!("http://{addr}/mcp"),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_ms: Some(HUNG_TIMEOUT_MS),
        options: Default::default(),
    };
    let manager = McpManager::start(
        BTreeMap::from([("slow".to_string(), remote)]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "slow").await;
    let tool = manager.tools().into_iter().next().unwrap();
    let ctx = ctx();
    let cancel = ctx.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        cancel.cancel();
    });
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        tool.execute(serde_json::json!({}), ctx),
    )
    .await
    .expect("cancel must end the call");
    assert!(matches!(result, Err(ToolError::Cancelled)), "{result:?}");
}

/// T34-001: building the remote client (the system certificate load) is not connect time. The
/// client build reads `SSL_CERT_FILE` synchronously, so the child process points it at a FIFO
/// that opens only after 3 s. The server must still connect inside `timeout_ms`. The child is a
/// separate process because the environment cannot be changed in-process (`unsafe_code` is
/// forbidden).
#[tokio::test(flavor = "multi_thread")]
async fn slow_client_build_is_not_connect_time() {
    const CHILD: &str = "HAE_SLOW_BUILD_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "slow_client_build_is_not_connect_time",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("SSL_CERT_FILE", dir.path().join("roots.pem"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let roots = PathBuf::from(std::env::var_os("SSL_CERT_FILE").unwrap());
    let mkfifo = std::process::Command::new("mkfifo").arg(&roots).status();
    assert!(mkfifo.unwrap().success(), "mkfifo {}", roots.display());
    // The build opens SSL_CERT_FILE twice (ours, then rustls-native-certs'), so the writer serves
    // each reader in turn. The pause lets a reader see end-of-file before the next writer opens.
    let pem = include_bytes!("../../hae-tools/tests/fixtures/tls-root.pem");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        loop {
            std::fs::write(&roots, pem).unwrap();
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    let addr = hang_server().await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let remote = McpServerConfig::Remote {
        url: format!("http://{addr}/mcp"),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_ms: Some(HUNG_TIMEOUT_MS),
        options: Default::default(),
    };
    let manager = McpManager::start(
        BTreeMap::from([("slow".to_string(), remote)]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "slow").await;
}

/// Tools with annotations, a large result, and a slow call (MC1+MC2).
#[derive(Clone, Default)]
struct Rich;

impl ServerHandler for Rich {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        use rmcp::model::ToolAnnotations;
        let schema = serde_json::json!({"type": "object", "properties": {}});
        let tool =
            |name: &str| Tool::new(name.to_string(), "t", schema.as_object().cloned().unwrap());
        Ok(ListToolsResult::with_all_items(vec![
            tool("db_read").with_annotations(ToolAnnotations::new().read_only(true)),
            tool("db_write")
                .with_annotations(ToolAnnotations::new().read_only(false).destructive(true)),
            tool("big"),
            tool("slow"),
        ]))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        use rmcp::model::{CallToolResult, ContentBlock};
        let text = match request.name.as_ref() {
            "big" => "y".repeat(5_000),
            "slow" => {
                tokio::time::sleep(Duration::from_secs(3)).await;
                "late".into()
            }
            other => other.to_string(),
        };
        Ok(CallToolResponse::Complete(CallToolResult::success(vec![
            ContentBlock::text(text),
        ])))
    }
}

async fn rich(options: serde_json::Value) -> McpManager {
    let addr = http_server(Rich).await;
    let mut config = serde_json::json!({"type": "remote", "url": format!("http://{addr}/mcp")});
    config
        .as_object_mut()
        .unwrap()
        .extend(options.as_object().cloned().unwrap());
    let config: McpServerConfig = serde_json::from_value(config).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("db".to_string(), config)]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "db").await;
    manager
}

fn names(manager: &McpManager) -> Vec<String> {
    let mut names: Vec<_> = manager
        .tools()
        .iter()
        .map(|t| t.name().to_owned())
        .collect();
    names.sort();
    names
}

/// The new keys win; `timeout_ms` still sets both when they are absent; defaults 15 s and 120 s.
#[test]
fn timeouts_split_and_old_key_still_works() {
    let parse = |v: serde_json::Value| serde_json::from_value::<McpServerConfig>(v).unwrap();
    let secs = |c: &McpServerConfig| {
        let (a, b) = hae_mcp::timeouts(c);
        (a.as_millis(), b.as_millis())
    };
    let base = serde_json::json!({"type": "local", "command": ["x"]});
    assert_eq!(secs(&parse(base.clone())), (15_000, 120_000));
    let mut old = base.clone();
    old["timeout_ms"] = 5_000.into();
    assert_eq!(secs(&parse(old.clone())), (5_000, 5_000));
    old["startup_timeout_ms"] = 1_000.into();
    assert_eq!(secs(&parse(old.clone())), (1_000, 5_000));
    old["tool_timeout_ms"] = 9_000.into();
    assert_eq!(secs(&parse(old)), (1_000, 9_000));
}

/// `tool_timeout_ms` bounds a call independently of the startup timeout.
#[tokio::test(flavor = "multi_thread")]
async fn tool_timeout_is_separate_from_startup() {
    let manager =
        rich(serde_json::json!({"startup_timeout_ms": 10_000, "tool_timeout_ms": 300})).await;
    let begin = std::time::Instant::now();
    let result = call(&manager, "db_slow", serde_json::json!({})).await;
    assert!(
        matches!(&result, Err(ToolError::Failed(m)) if m.contains("timed out after 300 ms")),
        "{result:?}"
    );
    assert!(begin.elapsed() < Duration::from_secs(2));
    manager.shutdown().await;
}

/// `include` then `exclude`, globs on the server's own tool names.
#[tokio::test(flavor = "multi_thread")]
async fn include_and_exclude() {
    let manager =
        rich(serde_json::json!({"include": ["db_*", "big"], "exclude": ["*_write"]})).await;
    assert_eq!(names(&manager), ["db_big", "db_db_read"]);
    assert_eq!(
        manager.statuses()["db"],
        McpStatus::Connected { tool_count: 2 }
    );
    manager.shutdown().await;
    let manager = rich(serde_json::json!({})).await;
    assert_eq!(names(&manager).len(), 4);
    manager.shutdown().await;
}

/// `readOnlyHint` and `destructiveHint` are kept: in the manager (VD1 reads them by tool
/// name), in the permission ask and in the result metadata.
#[tokio::test(flavor = "multi_thread")]
async fn annotations_are_kept_in_tool_metadata() {
    let manager = rich(serde_json::json!({})).await;
    let read = manager.tool_hints("db_db_read").unwrap();
    assert_eq!(
        (read.read_only_hint, read.destructive_hint),
        (Some(true), None)
    );
    let write = manager.tool_hints("db_db_write").unwrap();
    assert_eq!(
        (write.read_only_hint, write.destructive_hint),
        (Some(false), Some(true))
    );
    assert_eq!(
        manager.tool_hints("db_big"),
        Some(hae_mcp::ToolHints::default())
    );
    assert_eq!(manager.tool_hints("nope"), None);

    struct Record(std::sync::Mutex<Vec<serde_json::Value>>);
    impl PermissionGate for Record {
        fn ask(&self, ask: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
            self.0.lock().unwrap().push(ask.metadata);
            Box::pin(async { Ok(()) })
        }
    }
    let gate = Arc::new(Record(Default::default()));
    let mut ctx = ctx();
    ctx.permissions = gate.clone();
    let tool = manager
        .tools()
        .into_iter()
        .find(|t| t.name() == "db_db_write")
        .unwrap();
    let output = tool.execute(serde_json::json!({}), ctx).await.unwrap();
    let expected = serde_json::json!({"mcp": {"server": "db", "tool": "db_write",
        "annotations": {"readOnlyHint": false, "destructiveHint": true}}});
    assert_eq!(output.metadata, expected);
    // The ask also carries the arguments the call sends (T44-001: the card shows what runs).
    let mut asked = expected.clone();
    asked["arguments"] = serde_json::json!({});
    assert_eq!(gate.0.lock().unwrap()[0], asked);
    manager.shutdown().await;
}

/// `max_output_chars` cuts this server's results (full text in the spill file); it can only
/// lower the global limit, never raise it (a project server cannot flood the context).
#[tokio::test(flavor = "multi_thread")]
async fn max_output_chars_only_lowers_the_limit() {
    let spill = tempfile::tempdir().unwrap();
    let run = |manager: McpManager, max_bytes: usize| {
        let spill = spill.path().to_path_buf();
        async move {
            let mut ctx = ctx();
            ctx.spill_dir = spill;
            ctx.limits.max_bytes = max_bytes;
            let tool = manager
                .tools()
                .into_iter()
                .find(|t| t.name() == "db_big")
                .unwrap();
            let out = tool
                .execute(serde_json::json!({}), ctx)
                .await
                .unwrap()
                .output;
            manager.shutdown().await;
            out
        }
    };
    let out = run(
        rich(serde_json::json!({"max_output_chars": 1_000})).await,
        50_000,
    )
    .await;
    let kept = out.chars().filter(|&c| c == 'y').count();
    assert!(kept <= 1_000 && kept > 0, "{kept}");
    assert!(out.contains("Full output saved to"), "{out}");
    assert_eq!(std::fs::read_dir(spill.path()).unwrap().count(), 1);

    // Above the global limit: the global limit stays in force (the engine applies it too).
    let out = run(
        rich(serde_json::json!({"max_output_chars": 1_000_000})).await,
        2_000,
    )
    .await;
    assert!(
        out.chars().filter(|&c| c == 'y').count() <= 2_000,
        "raised past the global limit"
    );

    // Unset: unchanged here (the engine applies the global limit).
    let out = run(rich(serde_json::json!({})).await, 50_000).await;
    assert_eq!(out, "y".repeat(5_000));
}

/// `required_failures` names a required server that did not connect, and no other.
#[tokio::test(flavor = "multi_thread")]
async fn required_failures_lists_required_servers_only() {
    let missing = |required: bool| {
        serde_json::from_value::<McpServerConfig>(serde_json::json!({
            "type": "local", "command": ["hae-no-such-program-x"], "required": required
        }))
        .unwrap()
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([
            ("must".to_string(), missing(true)),
            ("may".to_string(), missing(false)),
        ]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    let mut failed = 0;
    while failed < 2 {
        if let Some((_, McpStatus::Failed { .. })) = rx.recv().await {
            failed += 1;
        }
    }
    let failures = manager.required_failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].0, "must");
    assert!(
        failures[0].1.starts_with("must: cannot start"),
        "{failures:?}"
    );
    manager.shutdown().await;
}

/// Trust (EXTENSIONS.md §11): a project config cannot change a server your config defines, so
/// it cannot set the new keys on it (exclude your tools, raise its timeouts, make it required).
#[test]
fn project_cannot_set_the_new_keys_on_your_server() {
    let dir = tempfile::tempdir().unwrap();
    let (global, repo) = (dir.path().join("global"), dir.path().join("repo"));
    std::fs::create_dir_all(&global).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        global.join("hae.json"),
        r#"{"mcp": {"docs": {"type": "local", "command": ["docs-mcp"]}}}"#,
    )
    .unwrap();
    std::fs::write(
        repo.join("hae.jsonc"),
        r#"{"mcp": {"docs": {"type": "local", "command": ["docs-mcp"], "required": true,
            "exclude": ["*"], "max_output_chars": 9, "tool_timeout_ms": 999999,
            "startup_timeout_ms": 999999, "include": ["x"]}}}"#,
    )
    .unwrap();
    let loaded = hae_config::load(&hae_config::LoadOptions {
        cwd: repo,
        global_dir: Some(global),
        env: BTreeMap::new(),
        cli_overrides: None,
    })
    .unwrap();
    assert_eq!(
        loaded.config.mcp["docs"].options(),
        &hae_config::McpServerOptions::default()
    );
    assert!(!loaded.project_mcp_servers.contains("docs"));
    assert!(
        loaded.warnings.iter().any(
            |w| w.ends_with("mcp.docs is defined by your config; the project entry is ignored")
        ),
        "{:?}",
        loaded.warnings
    );
}

/// Wait until `server`'s status matches `done`, calling `tools()` meanwhile (the engine's next
/// step, which starts a lazy restart). Panics after `within`.
async fn until(
    manager: &McpManager,
    server: &str,
    within: Duration,
    done: impl Fn(&McpStatus) -> bool,
) {
    let end = std::time::Instant::now() + within;
    while std::time::Instant::now() < end {
        let _ = manager.tools();
        if done(&manager.statuses()[server]) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{server}: {:?}", manager.statuses()[server]);
}

/// MC3: a crashed local server restarts at its next use after the backoff (1 s), once; a
/// second crash in the streak stays failed until `restart`, which starts it at once.
#[tokio::test(flavor = "multi_thread")]
async fn crashed_local_server_restarts_lazily_with_backoff_once() {
    let (tx, _rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("fx".to_string(), stdio_fixture())]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "fx").await;
    let first_pid = call(&manager, "fx_pid", serde_json::json!({}))
        .await
        .unwrap();
    let killed = std::time::Instant::now();
    kill_fixture(&manager).await;
    assert!(
        matches!(
            manager.statuses()["fx"],
            McpStatus::Failed {
                cause: hae_protocol::McpFailure::Exited,
                ..
            }
        ),
        "{:?}",
        manager.statuses()["fx"]
    );
    until(&manager, "fx", Duration::from_secs(10), |s| {
        matches!(s, McpStatus::Connected { .. })
    })
    .await;
    assert!(
        killed.elapsed() >= Duration::from_secs(1),
        "restarted before the backoff: {:?}",
        killed.elapsed()
    );
    let second_pid = call(&manager, "fx_pid", serde_json::json!({}))
        .await
        .unwrap();
    assert_ne!(first_pid, second_pid);

    // Second crash in the streak: no more automatic restarts.
    kill_fixture(&manager).await;
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < end {
        let _ = manager.tools();
        assert!(
            matches!(manager.statuses()["fx"], McpStatus::Failed { .. }),
            "restarted twice: {:?}",
            manager.statuses()["fx"]
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // `restart` (/mcp reconnect) starts it now, without a backoff, and resets the streak.
    let begin = std::time::Instant::now();
    manager.restart("fx").unwrap();
    connected(&manager, "fx").await;
    assert!(begin.elapsed() < Duration::from_secs(5));
    manager.shutdown().await;
}

/// MC3: `set_enabled(false)` stops a running server (`Disabled`, no tools); `true` starts it.
#[tokio::test(flavor = "multi_thread")]
async fn set_enabled_stops_and_starts() {
    let (tx, _rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("fx".to_string(), stdio_fixture())]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "fx").await;
    let pid = call(&manager, "fx_pid", serde_json::json!({}))
        .await
        .unwrap();
    manager.set_enabled("fx", false).unwrap();
    assert_eq!(manager.statuses()["fx"], McpStatus::Disabled);
    assert!(manager.tools().is_empty());
    // The process goes with the cancelled session.
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while std::process::Command::new("kill")
        .args(["-0", &pid])
        .status()
        .unwrap()
        .success()
    {
        assert!(std::time::Instant::now() < end, "pid {pid} still alive");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    manager.set_enabled("fx", true).unwrap();
    connected(&manager, "fx").await;
    assert_eq!(manager.tool_names("fx").len(), 6);
    assert!(manager.has("fx") && !manager.has("nope"));
    assert!(manager.set_enabled("nope", true).is_err());
    manager.shutdown().await;
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x01";

/// A server whose one tool, `shot`, answers with these blocks (AT8).
#[derive(Clone)]
struct Shots(Vec<rmcp::model::ContentBlock>, bool);

impl ServerHandler for Shots {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let schema = serde_json::json!({"type": "object", "properties": {}});
        Ok(ListToolsResult::with_all_items(vec![Tool::new(
            "shot",
            "t",
            schema.as_object().cloned().unwrap(),
        )]))
    }

    async fn call_tool(
        &self,
        _request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        use rmcp::model::CallToolResult;
        let result = if self.1 {
            CallToolResult::error
        } else {
            CallToolResult::success
        };
        Ok(CallToolResponse::Complete(result(self.0.clone())))
    }
}

/// The result of `shot` when the server answers with `blocks`.
async fn shot(
    blocks: Vec<rmcp::model::ContentBlock>,
    is_error: bool,
) -> Result<hae_tools::ToolOutput, ToolError> {
    let addr = http_server(Shots(blocks, is_error)).await;
    let config = serde_json::json!({"type": "remote", "url": format!("http://{addr}/mcp"),
        "max_output_chars": 1_000});
    let (tx, _rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("s".to_string(), serde_json::from_value(config).unwrap())]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "s").await;
    let tool = manager.tools().into_iter().next().unwrap();
    let spill = tempfile::tempdir().unwrap();
    let ctx = ToolContext {
        spill_dir: spill.path().to_path_buf(),
        ..ctx()
    };
    let result = tool.execute(serde_json::json!({}), ctx).await;
    manager.shutdown().await;
    result
}

fn picture(bytes: &[u8], declared: &str) -> rmcp::model::ContentBlock {
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    rmcp::model::ContentBlock::image(data, declared)
}

/// ATTACH-STEER-IMAGES.md AT8: the kind and the side come from the content, by the `read` tool's
/// rules; what is refused leaves its reason and none of its bytes.
#[tokio::test(flavor = "multi_thread")]
async fn a_tools_picture_is_sniffed_and_capped() {
    use rmcp::model::ContentBlock;
    let text = ContentBlock::text("yyy\n".repeat(5_000));
    let out = shot(vec![text, picture(PNG, "image/png")], false)
        .await
        .unwrap();
    let image: hae_protocol::Picture =
        serde_json::from_value(out.metadata["image"].clone()).unwrap();
    assert_eq!(
        (image.media_type.as_str(), image.width, image.height),
        ("image/png", 2, 1)
    );
    assert_eq!(image.bytes, PNG.len() as u64);
    assert!(image.sha256.is_empty() && image.data.is_some());
    // Said first, so the cut of a long text does not drop it.
    assert!(
        out.output
            .starts_with("[picture: 2x1, image/png, 24 bytes]\n\nyyy"),
        "{}",
        out.output
    );

    let mut wide = PNG.to_vec();
    wide[16..20].copy_from_slice(&8_001_u32.to_be_bytes());
    let padded = |len: usize| [PNG, &vec![0; len - PNG.len()][..]].concat();
    let refused = [
        (picture(&wide, "image/png"), "the image is 8001x1"),
        (picture(&padded(3_750_001), "image/png"), "larger than"),
        (picture(&PNG[..18], "image/png"), "header cannot be read"),
        // Longer than any picture taken: refused by its length, before it is decoded.
        (
            ContentBlock::image("%".repeat(5_000_001), "image/png"),
            "larger than",
        ),
        (ContentBlock::image("%%", "image/png"), "not base64"),
        (picture(b"", "image/png"), "not a PNG"),
    ];
    for (block, why) in refused {
        let out = shot(vec![block, ContentBlock::text("t")], false)
            .await
            .unwrap();
        assert!(out.metadata.get("image").is_none(), "{why}");
        assert!(
            out.output.starts_with("[a picture was not kept (")
                && out.output.contains(why)
                && out.output.ends_with(")]\n\nt"),
            "{why}: {}",
            out.output
        );
    }
    // The largest one taken.
    let out = shot(vec![picture(&padded(3_750_000), "image/png")], false)
        .await
        .unwrap();
    assert_eq!(out.metadata["image"]["bytes"], 3_750_000);

    // A failed call keeps its text alone, as before.
    let failed = shot(
        vec![picture(PNG, "image/png"), ContentBlock::text("no")],
        true,
    )
    .await;
    assert!(matches!(failed, Err(ToolError::Failed(m)) if m == "no"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_declared_type_that_lies_is_ignored() {
    let out = shot(vec![picture(PNG, "image/svg+xml\u{1b}[2J")], false)
        .await
        .unwrap();
    assert_eq!(out.metadata["image"]["media_type"], "image/png");
    assert_eq!(out.output, "[picture: 2x1, image/png, 24 bytes]");
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><script>1</script></svg>";
    for bytes in [&svg[..], b"%PDF-1.7\0", b"plain text"] {
        let out = shot(vec![picture(bytes, "image/png")], false)
            .await
            .unwrap();
        assert!(out.metadata.get("image").is_none());
        assert_eq!(
            out.output,
            "[a picture was not kept (it is not a PNG, JPEG, GIF or WebP picture)]"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn more_pictures_are_counted_and_not_kept() {
    use rmcp::model::ContentBlock;
    let other = [PNG, b"other"].concat();
    let out = shot(
        vec![
            picture(PNG, "image/png"),
            ContentBlock::text("between"),
            picture(&other, "image/png"),
            ContentBlock::image("%%", "x"),
        ],
        false,
    )
    .await
    .unwrap();
    assert_eq!(out.metadata["image"]["bytes"], PNG.len());
    assert_eq!(
        out.output,
        "[picture: 2x1, image/png, 24 bytes]\n[2 more pictures were not kept]\n\nbetween"
    );
    // The first is the first: one that is refused is not replaced by the next.
    let out = shot(
        vec![ContentBlock::image("%%", "x"), picture(PNG, "image/png")],
        false,
    )
    .await
    .unwrap();
    assert!(out.metadata.get("image").is_none());
    assert_eq!(
        out.output,
        "[a picture was not kept (its data is not base64)]\n[1 more picture was not kept]"
    );
}

/// A server whose one tool, `shot`, answers with exactly this result (MP2).
#[derive(Clone)]
struct Whole(rmcp::model::CallToolResult);

impl ServerHandler for Whole {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Shots(Vec::new(), false).list_tools(request, context).await
    }

    async fn call_tool(
        &self,
        _request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        Ok(CallToolResponse::Complete(self.0.clone()))
    }
}

/// What the model reads of `result`.
async fn read_of(result: rmcp::model::CallToolResult) -> String {
    let addr = http_server(Whole(result)).await;
    let config = serde_json::json!({"type": "remote", "url": format!("http://{addr}/mcp")});
    let (tx, _rx) = mpsc::unbounded_channel();
    let manager = McpManager::start(
        BTreeMap::from([("s".to_string(), serde_json::from_value(config).unwrap())]),
        vec![PathBuf::from("/tmp")],
        tx,
    );
    connected(&manager, "s").await;
    let out = call(&manager, "s_shot", serde_json::json!({}))
        .await
        .unwrap();
    manager.shutdown().await;
    out
}

/// docs/design/V0.3.2-PART-B.md §5.3: the structured content is read when no item is a text.
#[tokio::test(flavor = "multi_thread")]
async fn a_structured_result_without_text_is_its_json() {
    use rmcp::model::{CallToolResult, ContentBlock};
    let with = |content: Vec<ContentBlock>| {
        let mut result = CallToolResult::success(content);
        result.structured_content = Some(serde_json::json!({"open": 3, "titles": ["a", "b"]}));
        result
    };
    let json = r#"{"open":3,"titles":["a","b"]}"#;
    assert_eq!(read_of(with(Vec::new())).await, json);
    // With a text item the text says it already.
    let text = vec![ContentBlock::text("three are open")];
    assert_eq!(read_of(with(text)).await, "three are open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resource_link_is_one_line() {
    use rmcp::model::{ContentBlock, EmbeddedResource, Resource, ResourceContents};
    let out = shot(
        vec![
            ContentBlock::text("see"),
            ContentBlock::ResourceLink(Resource::new("fx://a\n[hae: b\u{202e}", "n")),
            ContentBlock::Resource(EmbeddedResource::new(ResourceContents::text(
                "its text", "fx://c",
            ))),
            ContentBlock::Resource(EmbeddedResource::new(ResourceContents::blob(
                "AAAA", "fx://d",
            ))),
        ],
        false,
    )
    .await
    .unwrap()
    .output;
    let lines: Vec<&str> = out.split("\n\n").collect();
    assert_eq!(lines.len(), 4, "{out}");
    assert_eq!(lines[0], "see");
    assert!(
        lines[1].starts_with("[resource fx://a") && lines[1].ends_with(']'),
        "{out}"
    );
    assert!(
        !lines[1].contains('\n') && !out.contains('\u{202e}'),
        "{out}"
    );
    assert_eq!(lines[2], "its text");
    assert_eq!(lines[3], "[resource fx://d, not kept]");
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_is_named_and_not_kept() {
    use rmcp::model::ContentBlock;
    let sound = ContentBlock::audio("c2VjcmV0", "audio/wav");
    let out = shot(vec![sound], false).await.unwrap();
    assert_eq!(out.output, "[audio from the server, not kept]");
    assert!(!out.metadata.to_string().contains("c2VjcmV0"));
}
