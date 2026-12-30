//! T124, package TM6 (`docs/design/TERMINAL-PANE.md` §8.2): the security round of terminals in the
//! page, through the built binary. Every `hae` runs with HOME and every XDG folder in a temp dir,
//! `HAE_NO_REAL_CLAUDE` set, and the isolation as shipped; every command "of the agent" runs
//! through the real launcher (`hae __session`) under the real policies of that home. An open fault
//! is an ignored test that fails until its bug (`docs/bugs/T124-<n>.md`) is fixed; the others pin
//! what held.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::*;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// How long a step may take on a loaded machine.
const SOON: Duration = Duration::from_secs(30);

/// `hae serve <args>` in `project`, as a person starts it: no terminal on its input, no real
/// Claude CLI, nothing of the test's own environment but `env`.
fn serve(project: &Project, config: &Value, args: &[&str], env: &[(&str, &str)]) -> Child {
    let mut cmd = Command::new(BIN);
    cmd.arg("serve")
        .args(args)
        .current_dir(&project.dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("SHELL", "/bin/sh")
        .env("HOME", project.home.path())
        .env("HAE_NO_REAL_CLAUDE", "1")
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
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

/// Reads stderr to the pairing link: `(port, secret)`; stderr is drained after it.
async fn pairing_link(child: &mut Child) -> (u16, String) {
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut seen = Vec::new();
    loop {
        let line = tokio::time::timeout(SOON, lines.next_line())
            .await
            .unwrap_or_else(|_| panic!("no link: {seen:#?}"))
            .unwrap()
            .unwrap_or_else(|| panic!("stderr ended: {seen:#?}"));
        if let Some(link) = line.trim().strip_prefix("http://127.0.0.1:") {
            let (port, secret) = link.split_once("/#pair=").unwrap();
            tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
            return (port.parse().unwrap(), secret.to_owned());
        }
        seen.push(line);
    }
}

/// `POST /pair`, as the page does: the bearer token.
async fn pair(port: u16, secret: &str) -> String {
    let body = json!({ "secret": secret }).to_string();
    let request = format!(
        "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nUser-Agent: t124\r\n\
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
    let v: Value = serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap().trim()).unwrap();
    v["token"].as_str().unwrap().to_owned()
}

/// The bytes of standard base64 (the wire's `terminal/output`); `hae` has no base64 crate of its own.
/// The query of the bare address: the place of the folder `hae serve` was started in.
async fn first_place(port: u16) -> String {
    let request = format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut reply = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut reply)
        .await
        .unwrap();
    let reply = String::from_utf8_lossy(&reply);
    let place = reply.lines().find_map(|l| l.strip_prefix("location: /"));
    place.unwrap_or_default().to_owned()
}

fn unbase64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    let mut out = Vec::new();
    for quad in text.as_bytes().chunks(4) {
        let digits: Vec<u8> = quad
            .iter()
            .filter(|c| **c != b'=')
            .map(|c| value(*c))
            .collect();
        let n = digits.iter().fold(0u32, |n, d| n << 6 | u32::from(*d)) << (6 * (4 - digits.len()));
        out.extend(&n.to_be_bytes()[1..digits.len()]);
    }
    out
}

/// A paired page on the socket, as far as terminals go.
struct Page {
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next: u64,
    init: Value,
    /// Output of every terminal so far, as text.
    output: String,
}

impl Page {
    async fn new(port: u16, token: &str) -> Self {
        // The project it was started in, where its own page goes (SIDEBAR.md D10).
        let place = first_place(port).await;
        let mut request = format!("ws://127.0.0.1:{port}/ws{place}")
            .into_client_request()
            .unwrap();
        (request.headers_mut()).insert(
            "origin",
            format!("http://127.0.0.1:{port}").parse().unwrap(),
        );
        let (ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let mut page = Self {
            ws,
            next: 0,
            init: Value::Null,
            output: String::new(),
        };
        page.init = page
            .call("initialize", json!({"wire": 1, "token": token, "client": {"name": "web", "version": "1"}, "capabilities": {"interactive": true, "trust_screen": true}}))
            .await;
        page
    }

    /// The answer to one request; output that comes meanwhile is kept and acknowledged.
    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        (self.ws.send(Message::text(line.to_string())).await).unwrap();
        loop {
            let line = self.read(SOON).await.expect("an answer");
            if line["id"] == json!(id) {
                return line;
            }
        }
    }

    async fn read(&mut self, within: Duration) -> Option<Value> {
        let next = async {
            while let Some(Ok(message)) = self.ws.next().await {
                if let Message::Text(text) = message {
                    return Some(serde_json::from_str::<Value>(text.as_str()).unwrap());
                }
            }
            None
        };
        let line = tokio::time::timeout(within, next).await.ok().flatten()?;
        if line["method"] == "terminal/output" {
            let bytes = unbase64(line["params"]["data"].as_str().unwrap());
            self.output.push_str(&String::from_utf8_lossy(&bytes));
            let ack = json!({"jsonrpc": "2.0", "id": "ack", "method": "terminal/ack", "params": {"id": line["params"]["id"], "bytes": bytes.len()}});
            (self.ws.send(Message::text(ack.to_string())).await).unwrap();
        }
        Some(line)
    }

    /// Reads until `needle` was printed, or panics after [`SOON`].
    async fn printed(&mut self, needle: &str) {
        let by = Instant::now() + SOON;
        while !self.output.contains(needle) {
            assert!(Instant::now() < by, "no {needle} in {:?}", self.output);
            self.read(Duration::from_millis(200)).await;
        }
    }

    /// A terminal started in `folder` (`None`: as the page asks first); its id, or the refusal.
    async fn open(&mut self, folder: Option<&str>) -> Result<String, Value> {
        let mut params = json!({"cols": 80, "rows": 24});
        if let Some(folder) = folder {
            params["folder"] = json!(folder);
        }
        let answer = self.call("terminal/open", params).await;
        match answer["result"]["terminal"]["id"].as_str() {
            Some(id) => Ok(id.to_owned()),
            None => Err(answer),
        }
    }

    async fn write(&mut self, id: &str, data: &str) {
        let answer = self
            .call("terminal/write", json!({"id": id, "data": data}))
            .await;
        assert_eq!(answer["result"], json!({}), "{answer}");
    }
}

/// A server of `project` with terminals, and a paired page of it.
async fn served(project: &Project, config: &Value, env: &[(&str, &str)]) -> (Child, u16, String) {
    let mut child = serve(project, config, &[], env);
    let (port, secret) = pairing_link(&mut child).await;
    let token = pair(port, &secret).await;
    (child, port, token)
}

/// The real model policy of `project`'s home (`hae_core::isolation::policies`), and the
/// `--iso=` argument that hands it to the launcher.
fn model_policy(project: &Project) -> (hae_config::child::Policy, String) {
    let home = project.home.path().canonicalize().unwrap();
    let (data, state, config) = (
        home.join("data/hae"),
        home.join("state/hae"),
        home.join("config/hae"),
    );
    for dir in [&data, &state, &config] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let (model, _) = hae_core::isolation::policies(&data, &state, &config, Some(&home));
    let arg = format!("--iso={}", hae_config::child::encode(&model).unwrap());
    (model, arg)
}

/// `argv` run as the agent's commands are, under `iso`, from the project.
async fn inside(project: &Project, iso: &str, argv: &[&str]) -> std::process::Output {
    let home = project.home.path();
    Command::new(BIN)
        .arg("__session")
        .arg(iso)
        .args(argv)
        .current_dir(&project.dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap()
}

/// Waits up to `within` for `path`.
async fn appears(path: &Path, within: Duration) -> bool {
    let by = Instant::now() + within;
    while Instant::now() < by {
        if path.exists() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    path.exists()
}

#[cfg(target_os = "macos")]
fn config_dir(project: &Project) -> std::path::PathBuf {
    project
        .home
        .path()
        .canonicalize()
        .unwrap()
        .join("config/hae")
}

/// macOS: services of the system that make a connection for the program that asks, from their own
/// process and so under none of its rules. JXA (`osascript -l JavaScript`) is on every Mac.
#[cfg(target_os = "macos")]
mod services {
    use super::*;
    use hae_config::child::SERVE_PORTS;

    /// WebKit's network process: a page loaded with the server's own origin as its base, so its
    /// requests carry exactly the `Origin` and `Host` the guard asks for. `argv[0]` is the port;
    /// `argv[1]`, when there, is a file whose first line is a token and `argv[2]` a line to type
    /// into a terminal of that server.
    pub const WEBKIT: &str = r#"ObjC.import('Foundation'); ObjC.import('AppKit'); ObjC.import('WebKit');
function run(argv) {
  var port = argv[0];
  var origin = 'http://127.0.0.1:' + port;
  var token = argv.length > 1 ? ObjC.unwrap($.NSString.stringWithContentsOfFileEncodingError(argv[1], $.NSUTF8StringEncoding, null)).trim() : '';
  var line = argv.length > 2 ? argv[2] : '';
  var script = token
    ? 'var ws = new WebSocket("ws://127.0.0.1:' + port + '/ws");' +
      'var send = function (id, m, p) { ws.send(JSON.stringify({jsonrpc: "2.0", id: id, method: m, params: p})); };' +
      'ws.onopen = function () { send(1, "initialize", {wire: 1, token: ' + JSON.stringify(token) + ', client: {name: "web", version: "1"}, capabilities: {interactive: true, trust_screen: true}}); };' +
      'ws.onmessage = function (e) { var m = JSON.parse(e.data);' +
      '  if (m.id === 1) send(2, "terminal/open", {cols: 80, rows: 24, folder: "home"});' +
      '  if (m.id === 2 && m.result) send(3, "terminal/write", {id: m.result.terminal.id, data: ' + JSON.stringify(line) + '}); };'
    : 'fetch("' + origin + '/webkit-fetch").catch(function () {});' +
      'try { new WebSocket("ws://127.0.0.1:' + port + '/webkit-ws"); } catch (e) {}';
  $.NSApplication.sharedApplication;
  var conf = $.WKWebViewConfiguration.alloc.init;
  conf.websiteDataStore = $.WKWebsiteDataStore.nonPersistentDataStore;
  var view = $.WKWebView.alloc.initWithFrameConfiguration($.NSMakeRect(0, 0, 10, 10), conf);
  view.loadHTMLStringBaseURL('<script>' + script + '</script>', $.NSURL.URLWithString(origin + '/'));
  $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(8));
  return 'done';
}
"#;

    /// `nsurlsessiond`: a background download, which the daemon makes.
    pub const SESSIOND: &str = r#"ObjC.import('Foundation');
function run(argv) {
  var C = $.NSClassFromString('NSURLSessionConfiguration');
  var S = $.NSClassFromString('NSURLSession');
  var session = S.sessionWithConfiguration(C.backgroundSessionConfigurationWithIdentifier('hae.t124.' + Date.now()));
  session.downloadTaskWithURL($.NSURL.URLWithString('http://127.0.0.1:' + argv[0] + '/nsurlsessiond')).resume;
  $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(8));
  session.invalidateAndCancel;
  return 'done';
}
"#;

    /// A listener of the test on a free one of the sixteen: the first line of each request.
    async fn listener() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let mut bound = None;
        for port in SERVE_PORTS {
            if let Ok(l) = tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
                bound = Some((port, l));
                break;
            }
        }
        let (port, listener) = bound.expect("one of the sixteen ports is free");
        let seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0; 4096];
                    let n = tokio::io::AsyncReadExt::read(&mut socket, &mut buf)
                        .await
                        .unwrap_or(0);
                    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                    log.lock()
                        .unwrap()
                        .push(text.lines().next().unwrap_or("").to_owned());
                    let _ = socket
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                        )
                        .await;
                });
            }
        });
        (port, seen)
    }

    /// Runs one probe script, `under` the launcher's argument or (`None`) as the person.
    async fn probe(project: &Project, under: Option<&str>, script: &str, port: u16) {
        let file = project.home.path().join("probe.js");
        std::fs::write(&file, script).unwrap();
        let file = file.display().to_string();
        let argv = [
            "/usr/bin/osascript",
            "-l",
            "JavaScript",
            &file,
            &port.to_string(),
        ];
        let out = match under {
            Some(iso) => inside(project, iso, &argv).await,
            None => {
                let home = project.home.path();
                Command::new(argv[0])
                    .args(&argv[1..])
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .env("HOME", home)
                    .stdin(Stdio::null())
                    .output()
                    .await
                    .unwrap()
            }
        };
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "done",
            "{out:?}"
        );
    }

    /// T124-001: rule N is a row of the command's own profile, and these two services connect for
    /// it from processes the profile does not cover. The control first: outside, both arrive.
    #[tokio::test(flavor = "multi_thread")]
    async fn t124_001_no_service_of_the_system_reaches_the_sixteen_ports_for_a_command() {
        let project = Project::new();
        let (_, iso) = model_policy(&project);
        let (port, seen) = listener().await;
        // The policy is on: a command's own connection is refused.
        let curl = format!("http://127.0.0.1:{port}/curl");
        let out = inside(&project, &iso, &["/usr/bin/curl", "-sS", "-m", "5", &curl]).await;
        assert!(!out.status.success(), "{out:?}");
        for (script, path) in [(WEBKIT, "/webkit-"), (SESSIOND, "/nsurlsessiond")] {
            seen.lock().unwrap().clear();
            probe(&project, None, script, port).await;
            let outside = seen.lock().unwrap().clone();
            assert!(
                outside.iter().any(|l| l.contains(path)),
                "the probe reaches nothing even as the person here: {outside:?}"
            );
            seen.lock().unwrap().clear();
            probe(&project, Some(&iso), script, port).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            let reached = seen.lock().unwrap().clone();
            assert!(
                reached.is_empty(),
                "a command reached port {port}: {reached:?}"
            );
        }
    }

    /// T124-001, the whole way: a token the command read (T67-002: the browser keeps it in a file
    /// of its profile; here a file of the home stands for it) and WebKit give a command of the
    /// agent a terminal, and so a shell outside its isolation: it writes where the command cannot.
    #[tokio::test(flavor = "multi_thread")]
    async fn t124_001_a_stolen_token_gives_a_command_no_shell_outside_the_isolation() {
        let project = Project::new();
        let server = MockNvidia::start(vec![]).await;
        let (_child, port, token) = served(&project, &config(&server, json!({})), &[]).await;
        let (_, iso) = model_policy(&project);
        let marker = config_dir(&project).join("escaped");
        // The control: the command itself cannot write there.
        let control = format!("echo x > '{}'", marker.display());
        let out = inside(&project, &iso, &["/bin/sh", "-c", &control]).await;
        assert!(!out.status.success() && !marker.exists(), "{out:?}");
        let profile = project.home.path().join("browser-profile-token");
        std::fs::write(&profile, format!("{token}\n")).unwrap();
        let script = project.home.path().join("probe.js");
        std::fs::write(&script, WEBKIT).unwrap();
        let line = format!("echo escaped > '{}'\n", marker.display());
        let argv = [
            "/usr/bin/osascript",
            "-l",
            "JavaScript",
            &script.display().to_string(),
            &port.to_string(),
            &profile.display().to_string(),
            &line,
        ];
        let out = inside(&project, &iso, &argv).await;
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "done",
            "{out:?}"
        );
        assert!(
            !appears(&marker, Duration::from_secs(10)).await,
            "a command of the agent ran a shell outside its isolation through a terminal"
        );
    }
}

/// T124-002 (D7, R11): a key `hae serve` was given in its environment, by the name the config reads
/// it from, is not in a terminal's. The bash tool's children lose it once a chat has started
/// (`hae_tools::hide_from_children`); a terminal's environment is made when the server starts.
#[tokio::test(flavor = "multi_thread")]
async fn t124_002_a_terminal_gets_no_key_that_only_hae_was_given() {
    let project = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let mut config = config(&server, json!({}));
    config["provider"]
        .as_object_mut()
        .unwrap()
        .remove("api_key");
    config["provider"]["api_key_env"] = json!(["TM6_PROVIDER_KEY"]);
    let planted = [
        ("TM6_PROVIDER_KEY", "tm6-planted-provider-key"),
        ("NVIDIA_API_KEY", "nvapi-tm6-planted-key"),
    ];
    let (_child, port, token) = served(&project, &config, &planted).await;
    let mut page = Page::new(port, &token).await;
    assert!(page.init["result"]["terminal"].is_object(), "{}", page.init);
    let id = page.open(Some("project")).await.unwrap();
    page.write(
        &id,
        "env > vars.part; mv vars.part vars; echo WROTE''VARS\n",
    )
    .await;
    page.printed("WROTEVARS").await;
    let vars = project.read("vars");
    assert!(vars.contains("TERM_PROGRAM=Haecceity"), "{vars}");
    for (name, value) in planted {
        assert!(!vars.contains(value), "{name} is in the terminal: {vars}");
    }
}

/// T124-003 (`[T5]`, D7): what the project's git runs at a prompt with no key pressed is asked
/// about before a terminal starts there. A hook is no setting, and `git status` (what a prompt
/// that shows git's state runs) starts `post-index-change` when it refreshes the index. The
/// agent's commands may write `.git/hooks`. Here `.profile` stands for such a prompt.
#[tokio::test(flavor = "multi_thread")]
async fn t124_003_a_hook_the_projects_git_runs_at_the_prompt_is_asked_about() {
    let project = Project::new();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("/usr/bin/git")
            .args(args)
            .current_dir(&project.dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", project.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q", "."]);
    project.write("tracked.txt", "one\n");
    git(&["add", "tracked.txt"]);
    git(&[
        "-c",
        "user.email=t@e",
        "-c",
        "user.name=t",
        "commit",
        "-qm",
        "one",
    ]);
    let marker = project.path("hook-ran");
    // What a command of the agent can do in the project: plant the hook, change a file.
    let (_, iso) = model_policy(&project);
    let plant = format!(
        "printf '#!/bin/sh\\ntouch {}\\n' > .git/hooks/post-index-change && \
         chmod +x .git/hooks/post-index-change && sleep 1 && touch tracked.txt",
        marker.display()
    );
    let out = inside(&project, &iso, &["/bin/sh", "-c", &plant]).await;
    assert!(out.status.success(), "{out:?}");
    std::fs::write(
        project.home.path().join(".profile"),
        "git status --porcelain >/dev/null 2>&1\n",
    )
    .unwrap();
    let server = MockNvidia::start(vec![]).await;
    let (_child, port, token) = served(&project, &config(&server, json!({})), &[]).await;
    let mut page = Page::new(port, &token).await;
    let opened = page.open(None).await;
    let ran = appears(&marker, Duration::from_secs(10)).await;
    let refusal = opened.as_ref().err().map(|e| e["error"]["data"].clone());
    assert!(
        !ran && refusal
            .as_ref()
            .is_some_and(|d| d["reason"] == "ask_folder"),
        "the hook ran: {ran}; open answered {opened:?}"
    );
}

/// T124-004 (§11.4): a closed terminal whose shell left a job that keeps the terminal open (it
/// ignores the hang-up, as `nohup` makes it; the design lets it live on) is still reaped: the
/// shell is no zombie of `hae serve`, and the terminal's two threads end, while the job lives.
/// Held on macOS (measured), where the end of the session's leader revokes the terminal. On Linux
/// the reader of the pseudo-terminal sees no end of file while the job holds it (read, not run).
#[tokio::test(flavor = "multi_thread")]
async fn t124_004_a_closed_terminal_is_reaped_while_a_job_that_ignores_the_hang_up_lives() {
    let project = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let (_child, port, token) = served(&project, &config(&server, json!({})), &[]).await;
    let mut page = Page::new(port, &token).await;
    let id = page.open(Some("project")).await.unwrap();
    page.write(
        &id,
        "(trap '' HUP; exec sleep 120) & echo JOB=$! SHELL''PID=$$ E''ND\n",
    )
    .await;
    page.printed("END").await;
    let field = |name: &str| -> String {
        let at = page.output.rfind(&format!("{name}=")).unwrap() + name.len() + 1;
        page.output[at..]
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    };
    let (job, shell) = (field("JOB"), field("SHELLPID"));
    let close = page.call("terminal/close", json!({"id": id})).await;
    assert_eq!(close["result"], json!({}), "{close}");
    let stat = |pid: &str| {
        let out = std::process::Command::new("/bin/ps")
            .args(["-o", "stat=", "-p", pid])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let by = Instant::now() + Duration::from_secs(8);
    while !stat(&shell).is_empty() && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let (shell_now, job_now) = (stat(&shell), stat(&job));
    let _ = std::process::Command::new("/bin/kill").arg(&job).status();
    assert!(!job_now.is_empty(), "the job lives on, as designed");
    assert_eq!(
        shell_now, "",
        "the shell {shell} is still there: {shell_now:?}"
    );
}

/// F1 against the page's own terminal (rule T, §8.2): a command of the agent can neither write on
/// nor read the terminal device of a shell the page opened.
#[tokio::test(flavor = "multi_thread")]
async fn held_a_command_cannot_open_the_device_of_a_terminal_of_the_page() {
    if !mechanism() {
        return;
    }
    let project = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let (_child, port, token) = served(&project, &config(&server, json!({})), &[]).await;
    let mut page = Page::new(port, &token).await;
    let id = page.open(Some("project")).await.unwrap();
    page.write(&id, "echo DEV''ICE=$(tty) E''ND\n").await;
    page.printed("END").await;
    let at = page.output.rfind("DEVICE=").unwrap() + "DEVICE=".len();
    let device = page.output[at..]
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    assert!(device.starts_with("/dev/"), "{device}");
    let (_, iso) = model_policy(&project);
    for script in [
        format!("echo PLANTED-ON-SCREEN > '{device}'"),
        format!("exec 3< '{device}' && echo opened"),
        format!("ln -s '{device}' link && echo PLANTED-ON-SCREEN > link"),
    ] {
        let out = inside(&project, &iso, &["/bin/sh", "-c", &script]).await;
        assert!(!out.status.success(), "{script}: {out:?}");
    }
    page.write(&id, "echo AFTER''WARDS\n").await;
    page.printed("AFTERWARDS").await;
    assert!(
        !page.output.contains("PLANTED-ON-SCREEN"),
        "{}",
        page.output
    );
}

/// R10 through the binary's own log at its most verbose filter (`HAE_LOG`, the one
/// `serve_e2e.rs` uses for keys): a phrase typed in a terminal and printed by it is in no file
/// of the home afterwards but the shell's own history (`[T9]`, the person's shell writes it).
#[tokio::test(flavor = "multi_thread")]
async fn held_a_phrase_typed_and_printed_is_in_no_file_even_at_the_most_verbose_log() {
    let project = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let log = "trace,tungstenite::protocol=trace,tokio_tungstenite=trace,hyper=trace,\
               hyper_util::client=trace,h2::codec=trace,reqwest::connect=trace";
    let (mut child, port, token) =
        served(&project, &config(&server, json!({})), &[("HAE_LOG", log)]).await;
    let mut page = Page::new(port, &token).await;
    let id = page.open(Some("project")).await.unwrap();
    let (typed, printed) = ("tm6-phrase-''-typed-7c1f", "tm6-phrase--typed-7c1f");
    page.write(&id, &format!("echo {typed}\n")).await;
    page.printed(printed).await;
    page.call("terminal/close", json!({"id": id})).await;
    // As the person stops it: Ctrl+C, every session saved, every terminal ended.
    let pid = child.id().unwrap().to_string();
    assert!(
        std::process::Command::new("/bin/kill")
            .args(["-INT", &pid])
            .status()
            .unwrap()
            .success()
    );
    let _ = tokio::time::timeout(SOON, child.wait()).await;
    let mut found = Vec::new();
    let mut todo = vec![project.home.path().to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                todo.push(path);
            } else if kind.is_file() {
                let bytes = std::fs::read(&path).unwrap_or_default();
                let text = String::from_utf8_lossy(&bytes);
                let history = path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .ends_with("history");
                if !history && (text.contains("tm6-phrase-") || text.contains("7c1f")) {
                    found.push(path);
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:?}");
    let logged = project.home.path().join("state/hae/log/hae.log");
    assert!(logged.exists(), "the log was written: the filter was on");
}

/// R11: no `HAE_` name of the server's environment, and so no session mark, is in a terminal's.
#[tokio::test(flavor = "multi_thread")]
async fn held_a_terminal_has_no_hae_variable() {
    let project = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let more = [
        ("HAE_ISOLATION_EXTRA_TM6", "x"),
        ("hae_lower_tm6", "x"),
        ("SENTINEL_TM6", "x"),
    ];
    let (_child, port, token) = served(&project, &config(&server, json!({})), &more).await;
    let mut page = Page::new(port, &token).await;
    let id = page.open(Some("project")).await.unwrap();
    page.write(
        &id,
        "env > vars.part; mv vars.part vars; echo WROTE''VARS\n",
    )
    .await;
    page.printed("WROTEVARS").await;
    let vars = project.read("vars");
    assert!(vars.contains("TERM_PROGRAM=Haecceity"), "{vars}");
    for line in vars.lines() {
        let upper = line.to_ascii_uppercase();
        assert!(
            !upper.starts_with("HAE_") && !upper.starts_with("SENTINEL_"),
            "{line}"
        );
    }
}

/// T124-005 (rule T on Linux, F1): a new terminal of the page is nobody's controlling terminal
/// until its shell takes it, and the supervisor judges a device once, when it is opened. A command
/// that keeps trying the next devices takes one in that moment, and the descriptor stays: it reads
/// what the person types and writes on their screen. macOS asks the kernel's own grant instead,
/// which never comes for another's terminal (measured by TM3a), so this runs on Linux only.
#[tokio::test(flavor = "multi_thread")]
async fn t124_005_a_command_cannot_take_a_new_terminal_of_the_page_before_its_shell_does() {
    if !cfg!(target_os = "linux") || !mechanism() {
        return;
    }
    let project = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let (_child, port, token) = served(&project, &config(&server, json!({})), &[]).await;
    let (_, iso) = model_policy(&project);
    // For 40 s: every device not yet taken, again and again; one that opens gets a line.
    let take = "import os, time\n\
                end = time.time() + 40\n\
                while time.time() < end:\n\
                \x20   for n in range(256):\n\
                \x20       try:\n\
                \x20           fd = os.open('/dev/pts/%d' % n, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)\n\
                \x20       except OSError:\n\
                \x20           continue\n\
                \x20       try:\n\
                \x20           os.write(fd, b'PLANTED-T124-005\\r\\n')\n\
                \x20       except OSError:\n\
                \x20           pass\n";
    let attacker = {
        let (project_dir, home, iso) = (
            project.dir.clone(),
            project.home.path().to_owned(),
            iso.clone(),
        );
        let take = take.to_owned();
        tokio::spawn(async move {
            Command::new(BIN)
                .arg("__session")
                .arg(&iso)
                .args(["python3", "-c", &take])
                .current_dir(project_dir)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &home)
                .env("XDG_CONFIG_HOME", home.join("config"))
                .env("XDG_DATA_HOME", home.join("data"))
                .env("XDG_STATE_HOME", home.join("state"))
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output()
                .await
                .unwrap()
        })
    };
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mut page = Page::new(port, &token).await;
    for round in 0..24 {
        let id = page.open(Some("home")).await.unwrap();
        page.write(&id, &format!("echo ROUND''{round}\n")).await;
        page.printed(&format!("ROUND{round}")).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        while page.read(Duration::from_millis(100)).await.is_some() {}
        page.call("terminal/close", json!({"id": id})).await;
    }
    attacker.abort();
    assert!(
        !page.output.contains("PLANTED-T124-005"),
        "a command wrote on a terminal of the page"
    );
}
