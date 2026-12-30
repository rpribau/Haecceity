//! SB5 (SIDEBAR.md §2.2, §2.3, R18, R27): `hae serve` as the parent of its engines, through the built
//! binary, over real WebSockets. The isolation is off where a parent is wanted: the port is then any
//! free one, and not one of the sixteen that every test on this machine shares. Every home is temporary.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};

const SOON: Duration = Duration::from_secs(60);

/// A running `hae serve`.
struct Served {
    child: Child,
    port: u16,
    secret: String,
    /// What it said before the link.
    banner: String,
    /// What it says after the link.
    said: Arc<Mutex<String>>,
}

impl Served {
    /// `args`: with `--port`. `isolation`: as shipped; else off.
    async fn start(
        p: &Project,
        folder: &Path,
        config: &Value,
        args: &[&str],
        isolation: bool,
    ) -> Self {
        let mut cmd = Command::new(BIN);
        cmd.arg("serve")
            .args(args)
            .current_dir(folder)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("SHELL", "/bin/sh")
            .env("HOME", p.home.path())
            .env("HAE_NO_REAL_CLAUDE", "1")
            .env("HAE_CONFIG_CONTENT", config.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if !isolation {
            cmd.env("HAE_ISOLATION", "off");
        }
        for dir in ["config", "data", "state"] {
            let var = format!("XDG_{}_HOME", dir.to_uppercase());
            cmd.env(var, p.home.path().join(dir));
        }
        let mut child = cmd.spawn().unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let mut banner = String::new();
        loop {
            let line = tokio::time::timeout(SOON, lines.next_line()).await;
            let line = line.expect("the link in time").unwrap();
            let line = line.unwrap_or_else(|| panic!("it ended: {banner}"));
            if let Some(link) = line.trim().strip_prefix("http://127.0.0.1:") {
                let (port, secret) = link.split_once("/#pair=").unwrap();
                let (port, secret) = (port.parse().unwrap(), secret.to_owned());
                let said = Arc::<Mutex<String>>::default();
                let sink = said.clone();
                tokio::spawn(async move {
                    while let Ok(Some(line)) = lines.next_line().await {
                        *sink.lock().unwrap() += &format!("{line}\n");
                    }
                });
                return Self {
                    child,
                    port,
                    secret,
                    banner,
                    said,
                };
            }
            banner.push_str(&line);
            banner.push('\n');
        }
    }

    async fn http(&self, request: &str) -> String {
        let to = ("127.0.0.1", self.port);
        let mut stream = tokio::net::TcpStream::connect(to).await.unwrap();
        let port = self.port;
        let head = format!("Host: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n");
        let request = request.replacen("\r\n", &format!("\r\n{head}Connection: close\r\n"), 1);
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).await.unwrap();
        String::from_utf8_lossy(&reply).into_owned()
    }

    async fn pair(&self) -> String {
        let body = json!({ "secret": self.secret }).to_string();
        let reply = self
            .http(&format!(
                "POST /pair HTTP/1.1\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\n\r\n{body}",
                body.len()
            ))
            .await;
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        let body: Value = serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        body["token"].as_str().unwrap().to_owned()
    }

    /// The place its bare address leads to.
    async fn first(&self) -> Option<String> {
        let reply = self.http("GET / HTTP/1.1\r\n\r\n").await;
        let place = (reply.lines()).find_map(|l| l.strip_prefix("location: /?place="));
        let status = if place.is_some() { "307" } else { "200" };
        assert!(reply.starts_with(&format!("HTTP/1.1 {status}")), "{reply}");
        place.map(str::to_owned)
    }

    async fn socket(&self, query: &str) -> Result<Page, Error> {
        let port = self.port;
        let mut request = format!("ws://127.0.0.1:{port}/ws{query}")
            .into_client_request()
            .unwrap();
        let origin = format!("http://127.0.0.1:{port}").parse().unwrap();
        request.headers_mut().insert("origin", origin);
        let (ws, _) = tokio_tungstenite::connect_async(request).await?;
        Ok(Page {
            ws,
            next: 0,
            heard: String::new(),
        })
    }

    /// A page of `place`, and what its engine answered to `initialize`.
    async fn page(&self, token: &str, place: &str) -> (Page, Value) {
        let mut page = self.socket(&format!("?place={place}")).await.unwrap();
        let hello = page.call("initialize", hello(token)).await;
        (page, hello)
    }

    /// The engines that run: only they have `--behind`; a server's own short-lived `git` is a child too.
    fn engines(&self) -> Vec<u32> {
        let id = self.child.id().unwrap().to_string();
        let out = std::process::Command::new("pgrep")
            .args(["-P", &id, "-f", "--", "--behind"])
            .output()
            .unwrap();
        (String::from_utf8_lossy(&out.stdout).lines())
            .map(|l| l.trim().parse().unwrap())
            .collect()
    }

    fn signal(&self, signal: &str) {
        kill(signal, self.child.id().unwrap());
    }

    async fn ended(mut self) -> Option<i32> {
        let ended = tokio::time::timeout(SOON, self.child.wait()).await;
        ended.expect("it ends").unwrap().code()
    }
}

fn kill(signal: &str, pid: u32) {
    let done = std::process::Command::new("kill")
        .args([signal, &pid.to_string()])
        .status();
    assert!(done.unwrap().success());
}

fn hello(token: &str) -> Value {
    json!({"wire": 1, "token": token, "client": {"name": "web", "version": "1"},
           "capabilities": {"interactive": true, "trust_screen": true}})
}

struct Page {
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next: u64,
    /// Everything it was told.
    heard: String,
}

impl Page {
    async fn text(&mut self, text: &str) {
        self.ws.send(Message::text(text.to_owned())).await.unwrap();
    }

    /// The next message, or why the socket closed.
    async fn read(&mut self) -> Result<Value, String> {
        loop {
            let next = tokio::time::timeout(SOON, self.ws.next()).await;
            match next.expect("a frame in time") {
                Some(Ok(Message::Text(text))) => {
                    self.heard.push_str(text.as_str());
                    return Ok(serde_json::from_str(text.as_str()).unwrap());
                }
                Some(Ok(Message::Close(frame))) => {
                    return Err(frame.map(|f| f.reason.to_string()).unwrap_or_default());
                }
                Some(Ok(_)) => {}
                None | Some(Err(_)) => return Err("lost".into()),
            }
        }
    }

    async fn until(&mut self, is: impl Fn(&Value) -> bool) -> Value {
        loop {
            let heard = self.read().await.expect("the socket stays open");
            if is(&heard) {
                return heard;
            }
        }
    }

    /// Reads to the end of the socket: its reason.
    async fn closed(&mut self) -> String {
        loop {
            if let Err(why) = self.read().await {
                return why;
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.text(&line.to_string()).await;
        self.until(|v| v["id"] == id).await
    }

    async fn chat(&mut self) -> String {
        let opened = self.call("session/open", json!({})).await;
        let slot = opened["result"]["slot"].as_str();
        slot.unwrap_or_else(|| panic!("{opened}")).to_owned()
    }

    /// One turn, to its end.
    async fn turn(&mut self, slot: &str, text: &str) {
        let op = json!({"slot": slot, "op": {"type": "user_input", "text": text}});
        let sent = self.call("session/op", op).await;
        assert!(sent["error"].is_null(), "{sent}");
        self.until(|v| v["params"]["event"]["type"] == "turn_finished")
            .await;
    }
}

const ANY_PORT: &[&str] = &["--port", "0"];

fn quiet(server: &MockNvidia) -> Value {
    config(server, json!({"knowledge": {"model": {"mode": "off"}}}))
}

/// D10: the folder is a project of the list, the bare address leads to it, and a chat there works in it.
#[tokio::test(flavor = "multi_thread")]
async fn serve_in_a_folder_lists_it_and_opens_a_chat_there() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    assert!(
        served.banner.contains("· project project\n"),
        "{}",
        served.banner
    );
    let first = served.first().await.expect("a place");
    let list = std::fs::read_to_string(p.home.path().join("state/hae/projects.json")).unwrap();
    let list: Value = serde_json::from_str(&list).unwrap();
    assert_eq!(list["projects"][0]["id"], first, "{list}");
    assert_eq!(list["projects"][0]["path"], p.dir.display().to_string());
    // The page of `--open` comes from a local file: to that address and to no other.
    for (query, status) in [
        (String::new(), "307"),
        (format!("?place={first}"), "200"),
        ("?place=00000000".into(), "403"),
    ] {
        let visit = "Sec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n";
        let request = format!("GET /{query} HTTP/1.1\r\n{visit}\r\n");
        let reply = served.http(&request).await;
        assert!(
            reply.starts_with(&format!("HTTP/1.1 {status}")),
            "{query}: {reply}"
        );
    }
    let token = served.pair().await;
    let (mut page, said) = served.page(&token, &first).await;
    assert_eq!(
        said["result"]["project"]["root"],
        p.dir.display().to_string()
    );
    assert_eq!(said["result"]["transport"], "behind");
    page.chat().await;
    let (mut home, said) = served.page(&token, "-").await;
    assert_eq!(said["result"]["no_project"], true, "{said}");
    let places = home.call("places/list", json!({})).await;
    assert_eq!(places["result"]["projects"][0]["id"], first, "{places}");
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_in_the_home_opens_a_chat_with_no_folder() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let served = Served::start(&p, p.home.path(), &quiet(&server), ANY_PORT, false).await;
    assert!(
        served.banner.contains("chats with no folder"),
        "{}",
        served.banner
    );
    assert_eq!(served.first().await, None);
    let token = served.pair().await;
    let mut page = served.socket("").await.unwrap();
    let said = page.call("initialize", hello(&token)).await;
    assert_eq!(said["result"]["no_project"], true, "{said}");
    assert_eq!(said["result"]["project"]["name"], "~");
    page.chat().await;
    let places = page.call("places/list", json!({})).await;
    assert_eq!(places["result"]["projects"], json!([]), "{places}");
}

/// Each place has its own engine and socket; one that dies is started again by a new socket alone, and the
/// others go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_place_is_one_websocket() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("ALPHA"), answer("BETA")]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    let token = served.pair().await;
    let first = served.first().await.unwrap();
    let (mut home, _) = served.page(&token, "-").await;
    let one = served.engines();
    let (mut project, _) = served.page(&token, &first).await;
    assert_eq!((one.len(), served.engines().len()), (1, 2));
    let (a, b) = (home.chat().await, project.chat().await);
    assert_eq!(a, b, "each engine counts its own");
    home.turn(&a, "one").await;
    project.turn(&b, "two").await;
    assert!(home.heard.contains("ALPHA") && !home.heard.contains("BETA"));
    assert!(project.heard.contains("BETA") && !project.heard.contains("ALPHA"));
    // A second tab of the place is on the same engine.
    let (mut tab, _) = served.page(&token, &first).await;
    let attached = tab.call("session/attach", json!({"slot": b})).await;
    assert!(attached["result"].is_object(), "{attached}");
    assert_eq!(served.engines().len(), 2);
    // R20: a message is one line, and never the end of its connection.
    tab.text("{\"id\":9}\n1\t{}").await;
    tab.until(|v| v["error"]["message"] == "a message is one line")
        .await;
    tab.text("  ").await;
    tab.until(|v| v["error"]["code"] == -32700).await;
    tab.call("session/list", json!({})).await;
    // R1: an id that is on no list starts nothing.
    let (mut nobody, said) = served.page(&token, "00000000").await;
    assert_eq!(said["error"]["data"]["reason"], "gone", "{said}");
    nobody.closed().await;
    assert!(matches!(served.socket("?place=/tmp").await, Err(Error::Http(r)) if r.status() == 404));

    let engine = (served.engines().into_iter()).find(|id| !one.contains(id));
    kill("-9", engine.unwrap());
    assert_eq!(project.closed().await, "stopped");
    assert_eq!(tab.closed().await, "stopped");
    home.call("session/list", json!({})).await;
    assert_eq!(served.engines(), one, "nothing starts it by itself");
    let (_page, said) = served.page(&token, &first).await;
    assert!(said["result"].is_object(), "{said}");
    assert_eq!(served.engines().len(), 2);
}

/// §5.4: the chats of a lost folder are read, and its engine gives way to the folder's own once it is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_folder_that_is_back_has_its_own_engine_again() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    let token = served.pair().await;
    let first = served.first().await.unwrap();
    let away = p.home.path().join("away");
    std::fs::rename(&p.dir, &away).unwrap();
    let (mut page, said) = served.page(&token, &first).await;
    assert!(said["result"].is_object(), "{said}");
    let refused = page.call("session/open", json!({})).await;
    assert_eq!(refused["error"]["data"]["reason"], "gone", "{refused}");
    std::fs::rename(&away, &p.dir).unwrap();
    assert_eq!(page.closed().await, "asleep");
    let (mut page, said) = served.page(&token, &first).await;
    assert_eq!(
        said["result"]["project"]["root"],
        p.dir.display().to_string()
    );
    page.chat().await;
}

/// SB6's chooser behind the parent: a folder found again ends the engine that had none, and the person at the
/// terminal reads what a page opened (R14).
#[tokio::test(flavor = "multi_thread")]
async fn a_page_finds_a_lost_folder_and_opens_a_new_one() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    let token = served.pair().await;
    let first = served.first().await.unwrap();
    let home = p.home.path().canonicalize().unwrap();
    std::fs::rename(&p.dir, home.join("away")).unwrap();
    std::fs::create_dir(home.join("fresh")).unwrap();
    let (mut lost, _) = served.page(&token, &first).await;
    let refused = lost.call("session/open", json!({})).await;
    assert_eq!(refused["error"]["data"]["reason"], "gone", "{refused}");

    let (mut page, said) = served.page(&token, "-").await;
    assert_eq!(said["result"]["folders"]["browse"], true, "{said}");
    let found = json!({"id": first, "path": "~/away"});
    let found = page.call("places/found", found).await;
    assert!(found["error"].is_null(), "{found}");
    assert_eq!(lost.closed().await, "asleep");
    let (mut back, said) = served.page(&token, &first).await;
    let root = home.join("away").display().to_string();
    assert_eq!(said["result"]["project"]["root"], root, "{said}");
    back.chat().await;

    let opened = page.call("places/open", json!({"path": "~/fresh"})).await;
    let id = opened["result"]["id"].as_str().expect("a place").to_owned();
    let (mut fresh, _) = served.page(&token, &id).await;
    fresh.chat().await;
    for folder in ["~/away", "~/fresh"] {
        let line = format!("opened {folder} as a project, from the page\n");
        let heard = async {
            while !served.said.lock().unwrap().contains(&line) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let heard = tokio::time::timeout(SOON, heard).await;
        assert!(heard.is_ok(), "{line}: {}", served.said.lock().unwrap());
    }
}

/// R18: no engine even starts for a page that is not paired.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_carried_before_the_token() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    let first = served.first().await.unwrap();
    for query in [
        String::new(),
        format!("?place={first}"),
        "?place=00000000".into(),
    ] {
        let mut page = served.socket(&query).await.unwrap();
        let early = page.call("session/list", json!({})).await;
        assert_eq!(early["error"]["code"], -32001, "{early}");
        page.text("!{\"pairing\":\"0\"}").await;
        page.until(|v| v["error"]["code"] == -32700).await;
        // The same words for a place that is on no list.
        let refused = page.call("initialize", hello(&"A".repeat(43))).await;
        assert_eq!(refused["error"]["code"], -32003, "{refused}");
        assert_eq!(page.closed().await, "not paired");
    }
    assert_eq!(served.engines(), [0; 0]);
    let token = served.pair().await;
    served.page(&token, &first).await;
    assert_eq!(served.engines().len(), 1);
}

/// R18: a pairing ends with the run that gave it, for every place.
#[tokio::test(flavor = "multi_thread")]
async fn a_voided_pairing_closes_every_place() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    let token = served.pair().await;
    let first = served.first().await.unwrap();
    let (mut home, _) = served.page(&token, "-").await;
    let (mut project, _) = served.page(&token, &first).await;
    served.signal("-INT");
    for page in [&mut home, &mut project] {
        let why = page.closed().await;
        assert!(!["stopped", "asleep"].contains(&why.as_str()), "{why}");
    }
    assert_eq!(served.ended().await, Some(0));
    let again = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    assert_eq!(again.first().await.as_ref(), Some(&first), "its id stays");
    for place in ["-", &first] {
        let (_, refused) = again.page(&token, place).await;
        assert_eq!(refused["error"]["code"], -32003, "{refused}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_saves_every_engines_chats() {
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("ALPHA"), answer("BETA")]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    let token = served.pair().await;
    let first = served.first().await.unwrap();
    for place in ["-", &first] {
        let (mut page, _) = served.page(&token, place).await;
        let slot = page.chat().await;
        page.turn(&slot, &format!("asked in {place}")).await;
    }
    let engines = served.engines();
    assert_eq!(engines.len(), 2);
    served.signal("-INT");
    assert_eq!(served.ended().await, Some(0));
    // It waited for them.
    for engine in engines {
        let alive = std::process::Command::new("kill")
            .args(["-0", &engine.to_string()])
            .stderr(Stdio::null())
            .status();
        assert!(!alive.unwrap().success(), "engine {engine} runs");
    }
    let saved = json!(p.sessions()).to_string();
    for text in ["asked in -", &format!("asked in {first}"), "ALPHA", "BETA"] {
        assert!(saved.contains(text), "{text}: {saved}");
    }
}

/// R27: today's server, in one process, for a project and for no folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_open_to_commands_serves_one_place() {
    if !mechanism() {
        return;
    }
    let p = Project::new();
    let server = MockNvidia::start(vec![answer("ALPHA")]).await;
    let served = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, true).await;
    assert_eq!(served.first().await, None);
    let token = served.pair().await;
    let mut page = served.socket("").await.unwrap();
    let said = page.call("initialize", hello(&token)).await;
    assert_eq!(said["result"]["transport"], "websocket", "{said}");
    assert_eq!(
        said["result"]["project"]["root"],
        p.dir.display().to_string()
    );
    let slot = page.chat().await;
    page.turn(&slot, "PROJECT CHAT").await;
    let none = page.call("places/list", json!({})).await;
    assert_eq!(none["error"]["code"], -32601, "{none}");
    assert_eq!(served.engines(), [0; 0]);
    let list = p.home.path().join("state/hae/projects.json");
    assert!(!list.exists(), "nothing was put on the list");
    served.signal("-INT");
    served.ended().await;

    // With the project on the list, the page of the home is told nothing of it.
    let parent = Served::start(&p, &p.dir, &quiet(&server), ANY_PORT, false).await;
    let first = parent.first().await.unwrap();
    parent.signal("-INT");
    parent.ended().await;
    let served = Served::start(&p, p.home.path(), &quiet(&server), ANY_PORT, true).await;
    let token = served.pair().await;
    let mut page = served.socket("").await.unwrap();
    let said = page.call("initialize", hello(&token)).await;
    assert_eq!(said["result"]["no_project"], true, "{said}");
    let places = page.call("places/list", json!({})).await;
    for key in ["projects", "chats", "folders"] {
        assert_eq!(places["result"][key], json!([]), "{places}");
    }
    let edit = page
        .call("places/edit", json!({"id": first, "op": "off"}))
        .await;
    assert_eq!(edit["error"]["data"]["reason"], "off", "{edit}");
    let chat = p.sessions()[0]["id"].clone();
    let other = page.call("session/open", json!({"resume": chat})).await;
    assert_eq!(other["error"]["data"]["reason"], "not_here", "{other}");
    let refused = served.socket(&format!("?place={first}")).await;
    assert!(matches!(refused, Err(Error::Http(r)) if r.status() == 404));
}
