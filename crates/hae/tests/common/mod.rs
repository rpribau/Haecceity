//! Shared harness for the end-to-end tests: a scripted mock of the NVIDIA chat endpoint on a
//! raw 127.0.0.1 socket (so it can stall, cut or reset a stream) and a runner for the real
//! `hae` binary in an isolated HOME/XDG tempdir.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hae_protocol::{AgentEvent, TurnEnd};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

pub const BIN: &str = env!("CARGO_BIN_EXE_hae");

/// One scripted answer to `POST /chat/completions`.
#[derive(Clone)]
pub enum Reply {
    /// SSE `data:` payloads followed by `[DONE]`.
    Sse(Vec<String>),
    /// SSE payloads, then the connection closes cleanly without `[DONE]`.
    Cut(Vec<String>),
    /// Chunked SSE payloads, then the connection closes before the terminating chunk.
    Reset(Vec<String>),
    /// SSE payloads, then nothing more (the socket stays open).
    Stall(Vec<String>),
    /// A non-2xx answer with this body.
    Status(u16, String),
}

pub struct MockNvidia {
    pub addr: std::net::SocketAddr,
    replies: Arc<Mutex<VecDeque<Reply>>>,
    requests: Arc<Mutex<Vec<Value>>>,
    heads: Arc<Mutex<Vec<String>>>,
}

impl MockNvidia {
    pub async fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let heads = Arc::new(Mutex::new(Vec::new()));
        let (r, q, h) = (replies.clone(), requests.clone(), heads.clone());
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(serve(socket, r.clone(), q.clone(), h.clone()));
            }
        });
        Self {
            addr,
            replies,
            requests,
            heads,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// JSON bodies of every chat request received so far.
    pub fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }

    /// Lowercased request heads (request line and headers) of every request, in order.
    pub fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }

    pub fn push(&self, reply: Reply) {
        self.replies.lock().unwrap().push_back(reply);
    }
}

async fn serve(
    mut socket: TcpStream,
    replies: Arc<Mutex<VecDeque<Reply>>>,
    requests: Arc<Mutex<Vec<Value>>>,
    heads: Arc<Mutex<Vec<String>>>,
) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        let Ok(n @ 1..) = socket.read(&mut chunk).await else {
            return;
        };
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_lowercase();
    heads.lock().unwrap().push(head.clone());
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + length {
        let Ok(n @ 1..) = socket.read(&mut chunk).await else {
            return;
        };
        buf.extend_from_slice(&chunk[..n]);
    }
    if head.starts_with("get /models") {
        let body = json!({"data": [{"id": "nvidia/nemotron-3-ultra-550b-a55b"}]}).to_string();
        let _ = socket
            .write_all(response(200, "application/json", &body).as_bytes())
            .await;
        return;
    }
    if !head.starts_with("post /chat/completions") {
        // Anything else (model discovery, PV2) is not part of the script.
        let _ = socket
            .write_all(response(404, "application/json", r#"{"message":"not found"}"#).as_bytes())
            .await;
        return;
    }
    let body: Value = serde_json::from_slice(&buf[head_end..]).unwrap_or(Value::Null);
    requests.lock().unwrap().push(body);
    let reply = replies
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or_else(|| Reply::Status(400, r#"{"message":"mock script exhausted"}"#.into()));
    let sse = |payloads: &[String]| -> String {
        payloads.iter().map(|p| format!("data: {p}\n\n")).collect()
    };
    let stream_head =
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    match reply {
        Reply::Status(status, body) => {
            let _ = socket
                .write_all(response(status, "application/json", &body).as_bytes())
                .await;
        }
        Reply::Sse(payloads) => {
            let text = format!("{stream_head}{}data: [DONE]\n\n", sse(&payloads));
            let _ = socket.write_all(text.as_bytes()).await;
        }
        Reply::Cut(payloads) => {
            let _ = socket
                .write_all(format!("{stream_head}{}", sse(&payloads)).as_bytes())
                .await;
        }
        Reply::Reset(payloads) => {
            let body = sse(&payloads);
            let text = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n",
                body.len()
            );
            let _ = socket.write_all(text.as_bytes()).await;
        }
        Reply::Stall(payloads) => {
            let _ = socket
                .write_all(format!("{stream_head}{}", sse(&payloads)).as_bytes())
                .await;
            tokio::time::sleep(Duration::from_secs(120)).await;
        }
    }
    let _ = socket.shutdown().await;
}

fn response(status: u16, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} Mock\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

// ---- SSE payload builders (shapes from nemotron.md §2/§3) ----

pub fn text(s: &str) -> String {
    json!({"choices":[{"index":0,"delta":{"content":s}}]}).to_string()
}

pub fn reasoning(s: &str) -> String {
    json!({"choices":[{"index":0,"delta":{"reasoning_content":s}}]}).to_string()
}

pub fn call(index: usize, id: &str, name: &str, args: &str) -> String {
    json!({"choices":[{"index":0,"delta":{"tool_calls":[
        {"index":index,"id":id,"type":"function","function":{"name":name,"arguments":args}}
    ]}}]})
    .to_string()
}

/// Only an `arguments` fragment for the call at `index`.
pub fn args(index: usize, fragment: &str) -> String {
    json!({"choices":[{"index":0,"delta":{"tool_calls":[
        {"index":index,"function":{"arguments":fragment}}
    ]}}]})
    .to_string()
}

pub fn finish(reason: &str) -> String {
    json!({"choices":[{"index":0,"delta":{},"finish_reason":reason}]}).to_string()
}

pub fn usage(prompt: u64, completion: u64) -> String {
    json!({"choices":[],"usage":{"prompt_tokens":prompt,"completion_tokens":completion,
        "total_tokens":prompt + completion}})
    .to_string()
}

/// A complete text answer.
pub fn answer(s: &str) -> Reply {
    Reply::Sse(vec![text(s), finish("stop")])
}

/// One response carrying these whole `(id, name, arguments)` tool calls.
pub fn calls(list: &[(&str, &str, Value)]) -> Reply {
    let mut payloads: Vec<String> = list
        .iter()
        .enumerate()
        .map(|(i, (id, name, a))| call(i, id, name, &a.to_string()))
        .collect();
    payloads.push(finish("tool_calls"));
    Reply::Sse(payloads)
}

// ---- the binary ----

/// Runs `hae` once per test binary. Cargo puts a new file at `target/debug/hae` on every
/// invocation, and macOS takes seconds to check it on its first launch; without this a pty test
/// types its keys before the TUI reads them (T79-001).
fn first_launch(home: &Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let out = output_of(
            Command::new(BIN)
                .arg("--version")
                .env_clear()
                .env("HOME", home),
        );
        assert!(out.is_ok_and(|o| o.status.success()), "hae --version");
    });
}

/// Runs one spawn at a time. macOS sets close-on-exec only after it made a pipe, so a spawn on
/// another thread hands its child the write end of this one's, and the pipe stays open as long as
/// that child lives: "the output stayed open 10s after hae ended" (T115-004).
pub fn spawned<T>(spawn: impl FnOnce() -> T) -> T {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    spawn()
}

/// `Command::output`, with the spawn through [`spawned`].
pub fn output_of(cmd: &mut std::process::Command) -> std::io::Result<std::process::Output> {
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    spawned(|| cmd.spawn())?.wait_with_output()
}

/// A tempdir HOME with a `project/` working directory (canonical path, so macOS `/var` →
/// `/private/var` links do not make project files look external).
pub struct Project {
    pub home: TempDir,
    pub dir: PathBuf,
}

/// Start `hae` once before any test clock runs. cargo writes a new `target/debug/hae` on each run
/// and macOS holds the first start of a new executable (9 s measured, then 0.01 s): T80-003.
pub fn warm_binary() {
    static WARM: std::sync::Once = std::sync::Once::new();
    WARM.call_once(|| {
        let home = TempDir::new().unwrap();
        let mut cmd = std::process::Command::new(BIN);
        cmd.arg("--version")
            .env_clear()
            .env("HOME", home.path())
            .stdout(std::process::Stdio::null());
        let status = spawned(|| cmd.spawn()).and_then(|mut c| c.wait()).unwrap();
        assert!(status.success(), "hae --version: {status}");
    });
}

impl Project {
    pub fn new() -> Self {
        warm_binary();
        let home = TempDir::new().unwrap();
        let dir = home.path().canonicalize().unwrap().join("project");
        std::fs::create_dir_all(&dir).unwrap();
        // This person has seen the web engine's first-use notice (WE9, §1.5); `web_notice.rs`
        // tests the notice itself.
        let web = home.path().join("data/hae/web");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("notice-shown"), "").unwrap();
        first_launch(home.path());
        Self { home, dir }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    pub fn write(&self, rel: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    /// An executable program at `rel`, written and started the T139-001 way (`hae_testkit`).
    pub fn program(&self, rel: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        hae_testkit::write_program(&path, content).unwrap();
        path
    }

    pub fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.path(rel)).unwrap()
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.home.path().join("data/hae/sessions")
    }

    /// Every saved session file as JSON.
    pub fn sessions(&self) -> Vec<Value> {
        let Ok(dir) = std::fs::read_dir(self.sessions_dir()) else {
            return Vec::new();
        };
        dir.flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap())
            .collect()
    }
}

/// Whether this machine offers the isolation; `false` skips the test with its reason. With
/// `HAE_TEST_EXPECT_ISOLATION=full` (CI) a missing mechanism is a failure, never a skip.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn mechanism() -> bool {
    use hae_config::child::{Mode, Policy, WATCHED, encode};
    let nothing_closed = encode(&Policy::default()).unwrap();
    let out = output_of(
        Command::new(BIN)
            .args(["__session", &format!("--iso={nothing_closed}")])
            .args(["/bin/sh", "-c", ":"]),
    )
    .unwrap();
    let mut why = String::from_utf8_lossy(&out.stderr).into_owned();
    if let Mode::Off(reason) = hae_core::isolation::decide(&Default::default(), None) {
        why = reason.sentence();
    } else if out.status.success() {
        return true;
    } else {
        // Any other words are a fault of the launcher, not a system without the mechanism.
        let absent = ["sandbox_apply", WATCHED, "seccomp user notification"];
        assert!(absent.iter().any(|a| why.contains(a)), "{out:?}");
    }
    assert_ne!(
        std::env::var("HAE_TEST_EXPECT_ISOLATION").as_deref(),
        Ok("full"),
        "HAE_TEST_EXPECT_ISOLATION=full but there is no isolation here: {why}"
    );
    eprintln!("skipped: {why}");
    false
}

/// Whether `hae run --format json` starts with the isolation notice on this system: the
/// isolation is on on macOS (SB1) and Linux (T104). Where it is off every front end says
/// `isolation: off: <reason>` first: `HAE_ISOLATION=off` in the test process is a way to check that
/// shape, and to run the suite on a Linux that cannot hold it (root, a kernel before 5.14).
pub fn isolation_notice_expected() -> bool {
    !isolation_on_here()
}

/// Whether the engine here isolates its children: macOS and (T104) Linux, and not with
/// `HAE_ISOLATION=off`.
pub fn isolation_on_here() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux"))
        && !std::env::var("HAE_ISOLATION").is_ok_and(|v| v == "off")
}

/// `events` without the isolation notice: where the notice is expected it must be exactly one,
/// the first event (an `error` starting `config: isolation: off: `); where it is not, none may
/// be there. Every other event is kept as it came.
pub fn without_isolation_notice(mut events: Vec<AgentEvent>) -> Vec<AgentEvent> {
    let is_notice = |e: &AgentEvent| matches!(e, AgentEvent::Error { message } if message.starts_with("config: isolation: "));
    let notices = events.iter().filter(|e| is_notice(e)).count();
    if isolation_notice_expected() {
        assert!(
            notices == 1 && events.first().is_some_and(is_notice),
            "expected exactly one isolation notice, first: {events:?}"
        );
        events.remove(0);
    } else {
        assert_eq!(notices, 0, "unexpected isolation notice: {events:?}");
    }
    events
}

/// `base` deep-merged with `extra` (objects merge, everything else replaces).
pub fn merge(base: &mut Value, extra: &Value) {
    match (base, extra) {
        (Value::Object(b), Value::Object(e)) => {
            for (k, v) in e {
                merge(b.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (b, e) => *b = e.clone(),
    }
}

/// Inline config: the mock as provider, no rate limiter, no retries unless `extra` says so.
pub fn config(server: &MockNvidia, extra: Value) -> Value {
    let mut config = json!({
        "provider": {
            "base_url": server.url(),
            "api_key": "test-key",
            "requests_per_minute": 0,
            "max_retries": 0,
            "stream_idle_timeout_ms": 5000,
        }
    });
    merge(&mut config, &extra);
    config
}

pub struct Run {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub elapsed: Duration,
}

impl Run {
    /// stdout parsed as JSON-lines events (`--format json`).
    pub fn events(&self) -> Vec<AgentEvent> {
        self.stdout
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("bad event {l}: {e}")))
            .collect()
    }

    /// [`Run::events`] without the isolation notice ([`without_isolation_notice`]).
    pub fn events_sans_notice(&self) -> Vec<AgentEvent> {
        without_isolation_notice(self.events())
    }

    pub fn turn_end(&self) -> Option<TurnEnd> {
        self.events().into_iter().rev().find_map(|e| match e {
            AgentEvent::TurnFinished { reason } => Some(reason),
            _ => None,
        })
    }

    /// `(output, is_error)` of every finished tool call, in event order.
    pub fn tool_results(&self) -> Vec<(String, bool)> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                AgentEvent::ToolCallFinished {
                    output, is_error, ..
                } => Some((output, is_error)),
                _ => None,
            })
            .collect()
    }

    pub fn permission_asks(&self) -> Vec<(String, Vec<String>)> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                AgentEvent::PermissionRequested { request } => {
                    Some((request.permission, request.patterns))
                }
                _ => None,
            })
            .collect()
    }

    /// TR2: the trust items the run announced pending, as `(permission, patterns)` of their
    /// dialog. Nothing asks for them any more: `permission_asks` must not list them.
    pub fn trust_pending(&self) -> Vec<(String, Vec<String>)> {
        let asks = self.permission_asks();
        assert!(
            !asks
                .iter()
                .any(|(p, _)| p == "project_code" || p == "mcp_project_server"),
            "a trust ask opened as a dialog: {asks:?}"
        );
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                AgentEvent::TrustPending { request, .. } => {
                    Some((request.permission, request.patterns))
                }
                _ => None,
            })
            .collect()
    }

    pub fn text(&self) -> String {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text),
                _ => None,
            })
            .collect()
    }
}

impl std::fmt::Debug for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "exit {:?} after {:?}\n--- stdout\n{}\n--- stderr\n{}",
            self.code, self.elapsed, self.stdout, self.stderr
        )
    }
}

/// A guard against a hang only: a busy host makes a run slow, which is not a failure.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(300);

/// Run `hae <args>` in `project.dir` with `config` as `HAE_CONFIG_CONTENT`; killed after
/// [`RUN_TIMEOUT`].
pub async fn hae(project: &Project, config: &Value, args: &[&str]) -> Run {
    hae_env(project, config, args, &[]).await
}

/// T56-001: a stored key goes only to an address your own config file gave, never to one that
/// `HAE_CONFIG_CONTENT` carries. A test that stores a key for a mock writes the mock's address
/// here (the global layer) instead of passing it in the environment.
pub fn user_config(project: &Project, config: &Value) {
    let dir = project.home.path().join("config/hae");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hae.jsonc"), config.to_string()).unwrap();
}

pub async fn hae_env(
    project: &Project,
    config: &Value,
    args: &[&str],
    env: &[(&str, &str)],
) -> Run {
    hae_within(RUN_TIMEOUT, project, config, args, env).await
}

/// [`hae_env`] with its own hang guard.
pub async fn hae_within(
    limit: Duration,
    project: &Project,
    config: &Value,
    args: &[&str],
    env: &[(&str, &str)],
) -> Run {
    let mut cmd = Command::new(BIN);
    cmd.args(args)
        .current_dir(&project.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", project.home.path())
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, project.home.path().join(dir));
    }
    // Only to check the Linux shape on a Mac (`HAE_ISOLATION=off cargo test`); no test sets it.
    if let Ok(v) = std::env::var("HAE_ISOLATION") {
        cmd.env("HAE_ISOLATION", v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    tokio::task::spawn_blocking(move || run_with_timeout(cmd, limit))
        .await
        .unwrap()
        .unwrap_or_else(|why| panic!("{why}"))
}

/// How long the pipes may stay open after `hae` has exited or been killed (T88-001): a child it
/// started that kept them (a grandchild git did not reap) must not hold the test for ever.
const PIPE_WAIT: Duration = Duration::from_secs(10);

fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Result<Run, String> {
    let start = Instant::now();
    let what = format!(
        "{:?} {:?}",
        cmd.get_program(),
        cmd.get_args().collect::<Vec<_>>()
    );
    let mut child = spawned(|| cmd.spawn()).unwrap();
    let pipe = |mut r: Box<dyn Read + Send>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut s = Vec::new();
            let _ = r.read_to_end(&mut s);
            let _ = tx.send(String::from_utf8_lossy(&s).into_owned());
        });
        rx
    };
    let out = pipe(Box::new(child.stdout.take().unwrap()));
    let err = pipe(Box::new(child.stderr.take().unwrap()));
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let elapsed = start.elapsed();
    let drained = |rx: std::sync::mpsc::Receiver<String>| {
        rx.recv_timeout(PIPE_WAIT).map_err(|_| {
            format!("{what}: the output stayed open {PIPE_WAIT:?} after hae ended (a child still holds it)")
        })
    };
    Ok(Run {
        success: status.is_some_and(|s| s.success()),
        code: status.and_then(|s| s.code()),
        stdout: drained(out)?,
        stderr: drained(err)?,
        elapsed,
    })
}

/// `target/<profile>/examples/fixture_server` from `hae-mcp` (built by `cargo test --workspace`).
pub fn mcp_fixture() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join("fixture_server");
    assert!(
        path.exists(),
        "build the MCP fixture first (cargo test --workspace builds it): {}",
        path.display()
    );
    path
}

/// The messages of the request at `i`, by role, as `(role, content-or-tool-call-id)`.
pub fn roles(request: &Value) -> Vec<String> {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Tool names offered in a request.
pub fn tool_names(request: &Value) -> Vec<String> {
    request["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .map(|t| {
                    t["function"]["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The `role: tool` messages of a request as `(tool_call_id, content)`.
pub fn tool_messages(request: &Value) -> Vec<(String, String)> {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| {
            (
                m["tool_call_id"].as_str().unwrap_or_default().to_owned(),
                m["content"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

pub fn exists(path: &Path) -> bool {
    path.exists()
}

/// In a pty test's key list: approve the first pending trust item on the trust screen for this
/// session (or approve and remember it) the way a person does (TR3): wait for the notice, type
/// `/trust`, Enter, Enter on the selected (first pending) item, scroll to its end, `→` (twice to
/// remember), a pause, Enter, Esc. No code is read or typed anywhere.
pub const TRUST_SESSION: &str = "\u{0}trust-session";
pub const TRUST_REMEMBER: &str = "\u{0}trust-remember";
/// The first half of the two above: open the first pending item's detail and leave it open.
pub const TRUST_OPEN: &str = "\u{0}trust-open";

/// Write one entry of a pty test's key list; [`TRUST_SESSION`] and [`TRUST_REMEMBER`] drive the
/// trust screen, reading what hae has drawn so far into `raw` (`rows`×`cols`).
pub fn send_keys(
    writer: &mut impl std::io::Write,
    raw: &Mutex<Vec<u8>>,
    size: (u16, u16),
    keys: &str,
) {
    let arrows = match keys {
        TRUST_OPEN => 0,
        TRUST_SESSION => 1,
        TRUST_REMEMBER => 2,
        _ => {
            writer.write_all(keys.as_bytes()).unwrap();
            writer.flush().unwrap();
            return;
        }
    };
    let mut send = |text: &str, pause: u64| {
        writer.write_all(text.as_bytes()).unwrap();
        writer.flush().unwrap();
        std::thread::sleep(Duration::from_millis(pause));
    };
    let wait_for = |what: &str| {
        // a hang guard: a busy host draws late
        let deadline = Instant::now() + Duration::from_secs(60);
        while !screen_text(&raw.lock().unwrap(), size).contains(what) {
            assert!(Instant::now() < deadline, "{what:?} never on screen");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait_for("/trust");
    for c in "/trust".chars() {
        send(&c.to_string(), 60);
    }
    send("\r", 0);
    // TD4: the trust place's key rows
    wait_for("enter reads it");
    std::thread::sleep(Duration::from_millis(450));
    send("\r", 0);
    wait_for("enter decides");
    if arrows == 0 {
        return;
    }
    std::thread::sleep(Duration::from_millis(400));
    for _ in 0..6 {
        send("\x1b[6~", 80);
    }
    for _ in 0..arrows {
        send("\x1b[C", 300);
    }
    std::thread::sleep(Duration::from_millis(150));
    send("\r", 400);
    send("\x1b", 300);
}

/// Call before the first key to a TUI in a pty. A key typed while the tty is still cooked is echoed
/// and its `\r` turns into a newline in the composer (T80-001), so: wait for the start-up query
/// (written only in raw mode), answer it, then wait for the first frame's composer.
pub fn tui_ready(writer: &mut impl std::io::Write, raw: &Mutex<Vec<u8>>, size: (u16, u16)) {
    let wait = |what: &str, seen: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !seen() {
            assert!(
                Instant::now() < deadline,
                "no {what}:\n{}",
                String::from_utf8_lossy(&raw.lock().unwrap())
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait("terminal query", &|| {
        raw.lock().unwrap().windows(3).any(|w| w == b"\x1b[c")
    });
    writer.write_all(b"\x1b[?0u\x1b[?62c").unwrap();
    writer.flush().unwrap();
    wait("composer", &|| {
        screen_text(&raw.lock().unwrap(), size).contains("/ commands")
    });
}

/// The text of the screen `raw` draws.
pub fn screen_text(raw: &[u8], (rows, cols): (u16, u16)) -> String {
    let size = |n: u16| std::num::NonZeroU16::new(n).unwrap();
    let mut parser = vt100::Parser::new(size(rows), size(cols), 0);
    parser.process(raw);
    parser.screen().contents()
}

/// GT4: a bare repository `<owner>/<name>.git` served by the fake Gitea's git routes
/// (`git http-backend` under `<root>`, force pushes refused as branch protection would).
pub fn gitea_repo(forge: &hae_fixture_forge::FakeForge, root: &Path, owner: &str, name: &str) {
    hae_fixture_forge::git_http_backend();
    let bare = root.join(owner).join(format!("{name}.git"));
    std::fs::create_dir_all(&bare).unwrap();
    for args in [
        &["init", "--bare", "-q", "-b", "main"][..],
        &["config", "receive.denyNonFastForwards", "true"][..],
    ] {
        let out = output_of(
            Command::new("git")
                .args(args)
                .current_dir(&bare)
                .env("GIT_CONFIG_NOSYSTEM", "1"),
        )
        .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let root = root.to_path_buf();
    forge.with(|s| s.gitea.git_root = Some(root));
}

/// GT4: a stored Gitea sign-in of `login` for `host` under `project`'s data directory, as
/// `hae forge login` writes it (0600); `expires_at` in Unix seconds.
pub fn gitea_sign_in(
    project: &Project,
    host: &str,
    login: &str,
    token: &str,
    refresh: Option<&str>,
    expires_at: Option<u64>,
) {
    hae_forge::auth::save(
        &project.home.path().join("data/hae"),
        &hae_forge::auth::StoredToken {
            host: host.to_owned(),
            login: login.to_owned(),
            access_token: token.to_owned(),
            refresh_token: refresh.map(str::to_owned),
            expires_at,
            refresh_expires_at: None,
            scope: None,
            refused: false,
        },
    )
    .unwrap();
}

// ---- T105-001: a Messages API that refuses what the real one refuses ----

/// Anthropic's 400 for `thinking.type.disabled` on a model that always thinks, word for word.
pub const ALWAYS_THINKS: &str = "\"thinking.type.disabled\" is not supported for this model. Use \"thinking.type.adaptive\" and to minimize thinking, set \"output_config.effort\" to \"low\".";

pub fn refusal(message: &str) -> ResponseTemplate {
    ResponseTemplate::new(400).set_body_json(
        json!({"type": "error", "error": {"type": "invalid_request_error", "message": message}}),
    )
}

/// A streamed Messages answer: `text`, or one call of `tool`, with `input` tokens of usage.
pub fn claude_answer(text: &str, tool: Option<(&str, Value)>, input: u64) -> ResponseTemplate {
    let (block, delta, stop) = match tool {
        Some((name, args)) => (
            json!({"type": "tool_use", "id": "toolu_1", "name": name, "input": {}}),
            json!({"type": "input_json_delta", "partial_json": args.to_string()}),
            "tool_use",
        ),
        None => (
            json!({"type": "text", "text": ""}),
            json!({"type": "text_delta", "text": text}),
            "end_turn",
        ),
    };
    let events = [
        json!({"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "model": "m", "content": [], "stop_reason": null, "usage": {"input_tokens": input, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": block}),
        json!({"type": "content_block_delta", "index": 0, "delta": delta}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta", "delta": {"stop_reason": stop}, "usage": {"output_tokens": 2}}),
        json!({"type": "message_stop"}),
    ];
    let body: String = events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect();
    ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
}

pub fn is_compaction(body: &Value) -> bool {
    body["tools"].as_array().is_none_or(Vec::is_empty)
}

/// Answers `reply(body)`, but refuses `disabled` on every model except Opus 5 and 4.8.
pub async fn claude_api(
    reply: impl Fn(&Value) -> ResponseTemplate + Send + Sync + 'static,
) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::method("POST"))
        .respond_with(move |r: &Request| {
            let body: Value = serde_json::from_slice(&r.body).unwrap();
            let takes_off =
                ["claude-opus-5", "claude-opus-4-8"].contains(&body["model"].as_str().unwrap());
            match body["thinking"]["type"] == "disabled" && !takes_off {
                true => refusal(ALWAYS_THINKS),
                false => reply(&body),
            }
        })
        .mount(&server)
        .await;
    server
}

/// The bodies `server` got, in order.
pub async fn bodies(server: &MockServer) -> Vec<Value> {
    (server.received_requests().await.unwrap().iter())
        .filter(|r| r.method.as_str() == "POST")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

/// `model` (a reference) at `server`, through the fake CLI or directly, in a 1000-token window.
pub fn claude_config(server: &MockServer, model: &str) -> Value {
    let id = model.split_once('/').unwrap().1;
    json!({
        "model": model,
        "providers": {
            "claude-subscription": {"settings": {"upstream_url": server.uri()}},
            "anthropic": {"base_url": format!("{}/v1", server.uri()), "api_key": "test-key"},
        },
        "models": {id: {"context_window": 1000, "max_output_tokens": 50}},
        "knowledge": {"model": {"mode": "off"}},
        "permission": {"bash": "allow"},
    })
}

/// The environment that pins the suite's fake `claude` (never a real one).
pub fn fake_claude(p: &Project) -> Vec<(&'static str, String)> {
    let claude = p.home.path().join("claude");
    let script = format!(
        "{}/../hae-provider/tests/fixtures/claude_code/fake_claude.py",
        env!("CARGO_MANIFEST_DIR")
    );
    hae_testkit::write_program(
        &claude,
        format!("#!/bin/sh\nexec python3 -I '{script}' \"$@\"\n"),
    )
    .unwrap();
    vec![
        (
            "CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND",
            claude.display().to_string(),
        ),
        ("CLAUDE_CODE_OAUTH_TOKEN", "sk-ant-oat01-fake".to_owned()),
        ("HAE_NO_REAL_CLAUDE", "1".to_owned()),
        ("USER", "tester".to_owned()),
    ]
}

pub fn as_str<'a>(env: &'a [(&'static str, String)]) -> Vec<(&'a str, &'a str)> {
    env.iter().map(|(k, v)| (*k, v.as_str())).collect()
}
