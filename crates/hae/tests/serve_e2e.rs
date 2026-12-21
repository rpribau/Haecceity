//! UI4b end to end through the real binary against the scripted mock NVIDIA server:
//! `hae serve --stdio` answers WIRE §11.1 line for line (ids, paths, timings and usage
//! normalised); `hae serve` prints a pairing link, pairs over HTTP, and a paired WebSocket
//! opens a session, sends a prompt, answers the permission ask and reads the turn to its end;
//! planted secrets never reach a client.
#![cfg(unix)]

mod common;

use std::process::Stdio;
use std::time::Duration;

use common::*;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// `hae serve <args>` in `project` with `config`, a `cargo` stub first on `PATH`.
fn serve(project: &Project, config: &Value, args: &[&str], env: &[(&str, &str)]) -> Child {
    let bin = project.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(
        &cargo,
        "#!/bin/sh\nprintf 'test result: ok. 12 passed; 0 failed'\n",
    )
    .unwrap();
    let mut perms = std::fs::metadata(&cargo).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
    std::fs::set_permissions(&cargo, perms).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new(BIN);
    cmd.arg("serve")
        .args(args)
        .current_dir(&project.dir)
        .env_clear()
        .env("PATH", path)
        .env("SHELL", "/bin/sh")
        .env("HOME", project.home.path())
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, project.home.path().join(dir));
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.spawn().unwrap()
}

/// A stdio client of a spawned server.
struct Stdio2 {
    child: Child,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    /// Every line the server sent, in order.
    received: Vec<Value>,
}

impl Stdio2 {
    fn new(mut child: Child) -> Self {
        let out = child.stdout.take().unwrap();
        Self {
            child,
            lines: BufReader::new(out).lines(),
            received: Vec::new(),
        }
    }

    async fn send(&mut self, line: &Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
    }

    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(30), self.lines.next_line())
            .await
            .expect("a line within 30 s")
            .unwrap()
            .expect("the server ended");
        let v: Value = serde_json::from_str(&line).unwrap();
        self.received.push(v.clone());
        v
    }

    /// Reads until `pred` holds for a line.
    async fn until(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        loop {
            let v = self.read().await;
            if pred(&v) {
                return v;
            }
        }
    }
}

fn event_type(v: &Value) -> &str {
    v["params"]["event"]["type"].as_str().unwrap_or("")
}

/// The values that differ between runs and transports, made equal.
fn normalize(v: &mut Value, project: &str) {
    match v {
        Value::Object(map) => {
            // WIRE §11 shortens `metadata`: compared without it.
            map.remove("metadata");
            for (key, value) in map.iter_mut() {
                match key.as_str() {
                    // Per run: ids and timings; per machine: the project; per transport: stdio
                    // here, a paired WebSocket in the transcript; the verdict and usage numbers
                    // are the mock's, not the transcript's.
                    "session_id" | "request_id" | "connection_id" | "wall_ms" | "verdict"
                    | "usage" | "context_window" | "project" | "server" | "transport"
                    | "paired" | "token" | "model" => *value = Value::Null,
                    "id" if value.as_str().is_some_and(|s| s.starts_with("perm")) => {
                        *value = Value::Null
                    }
                    _ => normalize(value, project),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|i| normalize(i, project)),
        Value::String(s) => *s = s.replace(project, "[project]"),
        _ => {}
    }
}

/// The server's lines of WIRE §11.1 (`tests/wire/turn_with_permission_ask.jsonl`).
fn golden() -> (Vec<Value>, Vec<Value>) {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../hae-protocol/tests/wire/turn_with_permission_ask.jsonl"),
    )
    .unwrap();
    let lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let (requests, answers): (Vec<Value>, Vec<Value>) = lines
        .into_iter()
        .partition(|v| v.get("method").is_some() && v.get("id").is_some());
    (requests, answers)
}

fn wire_11_1_script() -> Vec<Reply> {
    vec![
        Reply::Sse(vec![
            text("I'll run them."),
            call(
                0,
                "call-1",
                "bash",
                &json!({"command": "cargo test -p parser"}).to_string(),
            ),
            usage(5210, 61),
            finish("tool_calls"),
        ]),
        Reply::Sse(vec![
            text("All 12 parser tests pass."),
            usage(5320, 9),
            finish("stop"),
        ]),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_stdio_answers_wire_11_1() {
    let p = Project::new();
    let server = MockNvidia::start(wire_11_1_script()).await;
    let cfg = config(
        &server,
        json!({ "model": "nvidia/nemotron-3-ultra", "knowledge": {"model": {"mode": "off"}} }),
    );
    let mut c = Stdio2::new(serve(&p, &cfg, &["--stdio"], &[]));
    let (requests, answers) = golden();
    // The client's lines of §11.1, as written there (the permission reply waits for its ask).
    for request in &requests {
        let mut request = request.clone();
        if request["params"]["op"]["type"] == "permission_reply" {
            let asked = c.until(|v| event_type(v) == "permission_requested").await;
            request["params"]["op"]["request_id"] =
                asked["params"]["event"]["request"]["id"].clone();
        }
        let id = request["id"].clone();
        c.send(&request).await;
        if request["params"]["op"]["type"] == "user_input" {
            continue;
        }
        if request["method"] == "session/op" {
            c.until(|v| event_type(v) == "turn_finished").await;
        } else {
            c.until(|v| v["id"] == id).await;
        }
    }
    let project = p.dir.display().to_string();
    let mut got: Vec<Value> = c
        .received
        .iter()
        // `host/sessions_changed` (refetch the list) comes from another task than the answers,
        // so its place is not fixed: left out on both sides.
        .filter(|v| v["method"] != "host/sessions_changed")
        .cloned()
        .collect();
    let mut want: Vec<Value> = answers
        .into_iter()
        .filter(|v| v["method"] != "host/sessions_changed")
        .collect();
    for v in got.iter_mut().chain(want.iter_mut()) {
        normalize(v, &project);
    }
    // Responses and the notices they cause may come in either order (WIRE §2): compare the
    // answers by id and the notices in seq order.
    let split = |lines: &[Value]| -> (Vec<Value>, Vec<Value>) {
        let (mut answers, notices): (Vec<Value>, Vec<Value>) =
            lines.iter().cloned().partition(|v| v.get("id").is_some());
        answers.sort_by_key(|v| v["id"].as_u64());
        (answers, notices)
    };
    let (got_answers, got_notices) = split(&got);
    let (want_answers, want_notices) = split(&want);
    assert_eq!(got_answers.len(), want_answers.len(), "{got_answers:#?}");
    for (got, want) in got_answers.iter().zip(&want_answers) {
        assert_eq!(got, want, "\ngot  {got}\nwant {want}");
    }
    assert_eq!(
        got_notices.len(),
        want_notices.len(),
        "got {got_notices:#?}"
    );
    for (got, want) in got_notices.iter().zip(&want_notices) {
        assert_eq!(got, want, "\ngot  {got}\nwant {want}");
    }
}

/// Reads stderr until the pairing link and returns `(port, secret)`.
async fn pairing_link(child: &mut Child) -> (u16, String, Vec<String>) {
    let err = child.stderr.take().unwrap();
    let mut lines = BufReader::new(err).lines();
    let mut seen = Vec::new();
    loop {
        let line = tokio::time::timeout(Duration::from_secs(30), lines.next_line())
            .await
            .expect("the link within 30 s")
            .unwrap()
            .expect("stderr ended");
        seen.push(line.clone());
        if let Some(link) = line.trim().strip_prefix("http://127.0.0.1:") {
            let (port, secret) = link.split_once("/#pair=").unwrap();
            // Keep reading stderr so the server never blocks on it.
            tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
            return (port.parse().unwrap(), secret.to_owned(), seen);
        }
    }
}

async fn pair(port: u16, secret: &str) -> String {
    let body = json!({ "secret": secret }).to_string();
    let request = format!(
        "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nUser-Agent: e2e\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut reply)
        .await
        .unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    let body = reply.split("\r\n\r\n").nth(1).unwrap();
    let v: Value = serde_json::from_str(body.trim()).unwrap();
    v["token"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_pairs_a_browser_that_chats_and_answers_an_ask() {
    let p = Project::new();
    let server = MockNvidia::start(wire_11_1_script()).await;
    let cfg = config(&server, json!({}));
    let mut child = serve(&p, &cfg, &["--port", "0"], &[]);
    let (port, secret, banner) = pairing_link(&mut child).await;
    assert!(banner[0].starts_with("Haecceity "), "{banner:?}");
    assert!(banner[0].contains("web UI (alpha)"), "{banner:?}");
    assert_eq!(
        banner[1],
        format!("Serving on http://127.0.0.1:{port} (this machine only)")
    );
    let token = pair(port, &secret).await;
    let mut request = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "origin",
        format!("http://127.0.0.1:{port}").parse().unwrap(),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let mut received = Vec::new();
    let send = |id: u64, method: &str, params: Value| {
        Message::text(
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        )
    };
    let next = async |ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >| loop {
        let m = tokio::time::timeout(Duration::from_secs(30), ws.next())
            .await
            .expect("a frame within 30 s")
            .unwrap()
            .unwrap();
        if let Message::Text(t) = m {
            return serde_json::from_str::<Value>(t.as_str()).unwrap();
        }
    };
    ws.send(send(
        1,
        "initialize",
        json!({"wire": 1, "token": token, "client": {"name": "e2e", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}),
    ))
    .await
    .unwrap();
    let init = next(&mut ws).await;
    assert_eq!(init["result"]["paired"], true, "{init}");
    ws.send(send(2, "session/open", json!({}))).await.unwrap();
    let opened = loop {
        let v = next(&mut ws).await;
        if v["id"] == 2 {
            break v;
        }
    };
    let slot = opened["result"]["slot"].as_str().unwrap().to_owned();
    ws.send(send(
        3,
        "session/op",
        json!({"slot": slot, "op": {"type": "user_input", "text": "run the parser tests"}}),
    ))
    .await
    .unwrap();
    let mut answered = false;
    loop {
        let v = next(&mut ws).await;
        received.push(v.clone());
        if event_type(&v) == "permission_requested" && !answered {
            answered = true;
            let id = v["params"]["event"]["request"]["id"].clone();
            ws.send(send(
                4,
                "session/op",
                json!({"slot": slot, "op": {"type": "permission_reply", "request_id": id, "reply": {"type": "once"}}}),
            ))
            .await
            .unwrap();
        }
        if event_type(&v) == "turn_finished" {
            break;
        }
    }
    assert!(answered);
    let text: String = received
        .iter()
        .filter(|v| event_type(v) == "text_delta")
        .filter_map(|v| v["params"]["event"]["text"].as_str())
        .collect();
    assert_eq!(text, "I'll run them.All 12 parser tests pass.");
    assert!(received.iter().any(|v| {
        event_type(v) == "tool_call_finished"
            && v["params"]["event"]["output"]
                .as_str()
                .unwrap_or("")
                .contains("12 passed")
    }));
    assert!(received.iter().any(|v| v["method"] == "session/prompt"));
    // The secret was single use: a second pairing with it is refused.
    let body = json!({ "secret": secret }).to_string();
    let again = format!(
        "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream.write_all(again.as_bytes()).await.unwrap();
    let mut reply = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut reply)
        .await
        .unwrap();
    assert!(!reply.starts_with("HTTP/1.1 200"), "{reply}");
    child.kill().await.unwrap();
}

/// Keys, header values and environment values the config names never reach a client: not in
/// `/config`, `/doctor`, the catalogs, the trust list, nor any event.
#[tokio::test(flavor = "multi_thread")]
async fn planted_secrets_never_reach_the_wire() {
    const KEY: &str = "nvapi-PLANTED-KEY-0123456789";
    const HEADER: &str = "hdr-PLANTED-VALUE-0123456789";
    const ENV: &str = "env-PLANTED-VALUE-0123456789";
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    p.write(
        "hae.jsonc",
        r#"{"mcp": {"fx": {"type": "local", "command": ["fixture-server"], "environment": {"TOKEN": "{env:PLANTED_ENV}"}}}}"#,
    );
    let server = MockNvidia::start(vec![answer("ok")]).await;
    let cfg = config(
        &server,
        json!({"provider": {"api_key": KEY, "headers": {"X-Planted": HEADER}}}),
    );
    let mut c = Stdio2::new(serve(&p, &cfg, &["--stdio"], &[("PLANTED_ENV", ENV)]));
    c.send(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": {"interactive": true}}})).await;
    c.until(|v| v["id"] == 1).await;
    c.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "session/open", "params": {}}))
        .await;
    let opened = c.until(|v| v["id"] == 2).await;
    let slot = opened["result"]["slot"].clone();
    let mut id = 10;
    for (method, params) in [
        ("commands/list", json!({})),
        ("models/list", json!({})),
        ("agents/list", json!({})),
        ("trust/list", json!({"slot": slot})),
        ("session/list", json!({})),
    ] {
        id += 1;
        c.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        c.until(|v| v["id"] == id).await;
    }
    // S1: the Settings place's commands and their new data.
    let mut data = std::collections::BTreeMap::new();
    for (command, args) in [
        ("config", ""),
        ("doctor", ""),
        ("memory", ""),
        ("mcp", ""),
        ("status", ""),
        ("permissions", ""),
        ("skills", ""),
        ("knowledge", "status"),
    ] {
        id += 1;
        c.send(&json!({"jsonrpc": "2.0", "id": id, "method": "session/op", "params": {"slot": slot, "op": {"type": "command", "name": command, "args": args}}}))
            .await;
        let reply = c
            .until(|v| event_type(v) == "command_reply" && v["params"]["event"]["name"] == command)
            .await;
        data.insert(command, reply["params"]["event"]["data"].clone());
    }
    let settings = data["config"]["settings"]
        .as_array()
        .expect("/config settings");
    let row = |key: &str| settings.iter().find(|r| r["key"] == key).cloned();
    let fx = row("mcp.fx").expect("a row for the project's server");
    assert_eq!(
        (&fx["origin"], &fx["path"]),
        (&json!("project"), &json!("hae.jsonc"))
    );
    assert_eq!(fx["value"]["environment"], json!(["TOKEN"]));
    let key = row("provider.api_key").unwrap();
    assert_eq!(
        key["value"],
        json!({"set": true, "variable": "provider.api_key"})
    );
    assert_eq!(key["origin"], "hae_config_content");
    assert_eq!(
        row("provider.headers").unwrap()["value"],
        json!(["X-Planted"])
    );
    assert_eq!(data["permissions"]["start_mode"], "manual");
    let server = &data["mcp"][0];
    assert_eq!(
        (&server["origin"], &server["auth"]),
        (&json!("project"), &json!("none"))
    );
    let tier = &data["knowledge"]["tier"];
    assert_eq!(
        (&tier["provider"], &tier["state"]),
        (&json!("nvidia"), &json!("on")),
        "{tier}"
    );
    id += 1;
    c.send(&json!({"jsonrpc": "2.0", "id": id, "method": "session/op", "params": {"slot": slot, "op": {"type": "user_input", "text": "hello"}}}))
        .await;
    c.until(|v| event_type(v) == "turn_finished").await;
    let all = c
        .received
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    // The project server's env is shown by name only.
    assert!(
        all.contains("{env:PLANTED_ENV}"),
        "the trust list shows the item"
    );
    for secret in [KEY, HEADER, ENV] {
        assert!(!all.contains(secret), "{secret} reached the wire");
    }
}

/// Every file under `dir` with its bytes (missing dir: none).
fn tree(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// S2 on the real wire: `/config set` from a stdio client (an editor's adapter, a script) is
/// refused by the host; from a paired browser it edits your config file only (comments kept),
/// the reply says so, and a new chat starts with it. The project file, the trust store and
/// the memory folder are never touched.
#[tokio::test(flavor = "multi_thread")]
async fn config_set_from_a_paired_browser_only() {
    const KEY: &str = "nvapi-PLANTED-S2-KEY-0123456789";
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let user = p.home.path().join("config/hae/hae.jsonc");
    std::fs::create_dir_all(user.parent().unwrap()).unwrap();
    let original = "{\n  // my own settings\n  \"compaction\": {\"auto\": true},\n}\n";
    std::fs::write(&user, original).unwrap();
    p.write("hae.jsonc", r#"{"tool_output": {"max_lines": 100}}"#);
    let project_before = std::fs::read(p.path("hae.jsonc")).unwrap();
    // The trust store and the memory folder, with a planted entry each.
    let trust = p.home.path().join("state/hae/trust");
    let memory = p.home.path().join("data/hae/memory");
    for (dir, file) in [(&trust, "approvals.json"), (&memory, "MEMORY.md")] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(file), "planted\n").unwrap();
    }
    let kept_before = (tree(&trust), tree(&memory));
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(&server, json!({"provider": {"api_key": KEY}}));
    let set_plan =
        json!({"type": "command", "name": "config", "args": "set tui.permission_mode \"plan\""});

    // stdio: refused before the engine, the file as it was.
    let mut c = Stdio2::new(serve(&p, &cfg, &["--stdio"], &[]));
    c.send(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"wire": 1, "client": {"name": "t", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}})).await;
    c.until(|v| v["id"] == 1).await;
    c.send(&json!({"jsonrpc": "2.0", "id": 2, "method": "session/open", "params": {}}))
        .await;
    let slot = c.until(|v| v["id"] == 2).await["result"]["slot"].clone();
    c.send(&json!({"jsonrpc": "2.0", "id": 3, "method": "session/op", "params": {"slot": slot, "op": set_plan}}))
        .await;
    let refused = c.until(|v| v["id"] == 3).await;
    assert_eq!(refused["error"]["code"], -32009, "{refused}");
    assert_eq!(std::fs::read_to_string(&user).unwrap(), original);
    c.child.kill().await.unwrap();

    // A paired browser.
    let mut child = serve(&p, &cfg, &["--port", "0"], &[]);
    let (port, secret, _) = pairing_link(&mut child).await;
    let token = pair(port, &secret).await;
    let mut request = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "origin",
        format!("http://127.0.0.1:{port}").parse().unwrap(),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let mut id = 0;
    let mut call = async |ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
                          method: &str,
                          params: Value,
                          until: &dyn Fn(&Value) -> bool| {
        id += 1;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        ws.send(Message::text(line.to_string())).await.unwrap();
        loop {
            let m = tokio::time::timeout(Duration::from_secs(30), ws.next())
                .await
                .expect("a frame within 30 s")
                .unwrap()
                .unwrap();
            if let Message::Text(t) = m {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                if until(&v) {
                    return v;
                }
            }
        }
    };
    let init = call(
        &mut ws,
        "initialize",
        json!({"wire": 1, "token": token, "client": {"name": "e2e", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}),
        &|v| v["result"]["paired"] == true,
    )
    .await;
    assert_eq!(init["result"]["paired"], true);
    let opened = call(&mut ws, "session/open", json!({}), &|v| {
        v["result"]["slot"].is_string()
    })
    .await;
    let slot = opened["result"]["slot"].clone();
    let reply = |name: &'static str| {
        move |v: &Value| event_type(v) == "command_reply" && v["params"]["event"]["name"] == name
    };
    let saved = call(
        &mut ws,
        "session/op",
        json!({"slot": slot, "op": set_plan}),
        &reply("config"),
    )
    .await;
    let event = &saved["params"]["event"];
    assert_eq!(event["is_error"], false, "{event}");
    let text = event["text"].as_str().unwrap();
    assert!(
        text.starts_with("tui.permission_mode: null → \"plan\"\nsaved to "),
        "{text}"
    );
    assert!(text.contains("New chats use it"), "{text}");
    assert!(!saved.to_string().contains(KEY));
    assert_eq!(event["data"]["new"], "plan");
    assert!(
        event["data"]["path"]
            .as_str()
            .unwrap()
            .ends_with("hae/hae.jsonc")
    );
    let written = std::fs::read_to_string(&user).unwrap();
    assert!(
        written.starts_with("{\n  // my own settings\n"),
        "{written}"
    );
    assert!(
        written.contains("\"permission_mode\": \"plan\""),
        "{written}"
    );
    // A key outside the allowlist and yolo: refused, the file as it was.
    for args in [
        "set permission \"allow\"",
        "set tui.permission_mode \"yolo\"",
        "set provider.base_url \"https://evil.example.com\"",
    ] {
        let v = call(
            &mut ws,
            "session/op",
            json!({"slot": slot, "op": {"type": "command", "name": "config", "args": args}}),
            &reply("config"),
        )
        .await;
        assert_eq!(v["params"]["event"]["is_error"], true, "{args}: {v}");
        assert_eq!(std::fs::read_to_string(&user).unwrap(), written);
    }
    // This chat keeps its mode; a new chat starts in the saved one.
    let mode = |v: &Value| v["params"]["event"]["data"]["mode"].clone();
    let here = call(
        &mut ws,
        "session/op",
        json!({"slot": slot, "op": {"type": "command", "name": "permissions", "args": ""}}),
        &reply("permissions"),
    )
    .await;
    assert_eq!(mode(&here), "manual");
    let opened = call(&mut ws, "session/open", json!({}), &|v| {
        v["result"]["slot"].is_string()
    })
    .await;
    let fresh = opened["result"]["slot"].clone();
    let there = call(
        &mut ws,
        "session/op",
        json!({"slot": fresh, "op": {"type": "command", "name": "permissions", "args": ""}}),
        &reply("permissions"),
    )
    .await;
    assert_eq!(mode(&there), "plan", "{there}");
    assert_eq!(std::fs::read(p.path("hae.jsonc")).unwrap(), project_before);
    assert_eq!((tree(&trust), tree(&memory)), kept_before);
    assert!(
        tree(&p.home.path().join("config"))
            .iter()
            .all(|(path, _)| path == &user),
        "only your config file is in the config folder"
    );
    child.kill().await.unwrap();
}
