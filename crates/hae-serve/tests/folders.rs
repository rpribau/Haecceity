//! SB6 (docs/design/SIDEBAR.md R13, §6.3): which connection of which server has the folder chooser. The
//! home is the temporary one of `scripts/test-home.sh`.
#![cfg(unix)]

mod common;

use std::ffi::OsString;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::Transport;
use hae_provider::{ChatRequest, EventStream, Provider, ProviderError};
use hae_serve::Server;
use hae_serve::rpc::{Connection, Outcome};
use hae_serve::term::{Settings, Terminals};
use serde_json::{Value, json};

struct NoModel;

impl Provider for NoModel {
    fn stream_chat(&self, _: ChatRequest) -> BoxFuture<'_, Result<EventStream, ProviderError>> {
        unreachable!("the chooser reaches no model")
    }

    fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// The home engine behind a port, with the person's own `config`; `terminals`: what `terminals_for` gives
/// where the agent's commands are kept from the port.
async fn home(config: &Value, terminals: bool) -> (tempfile::TempDir, common::Running) {
    let home = std::env::home_dir().unwrap();
    assert!(std::env::var_os("HAE_TEST_REAL_HOME").is_some());
    std::fs::create_dir_all(home.join("code/lighthouse")).unwrap();
    let none = hae_config::places::make_no_project(&hae_config::data_dir().unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("global");
    std::fs::create_dir_all(&global).unwrap();
    std::fs::write(global.join("hae.jsonc"), config.to_string()).unwrap();
    let load = hae_config::LoadOptions {
        cwd: none,
        global_dir: Some(global),
        ..Default::default()
    };
    let host = Host::from_parts(
        hae_config::load(&load).unwrap(),
        Arc::new(NoModel),
        home,
        Vec::new(),
        dir.path().join("data"),
        Some(dir.path().join("state")),
    )
    .unwrap()
    .with_reload(load);
    let vars = [("PATH", "/usr/bin:/bin"), ("SHELL", "/bin/sh")];
    let vars = vars.map(|(k, v)| (OsString::from(k), OsString::from(v)));
    let settings = Settings::new(&host, vars);
    let slots = Slots::new(Arc::new(host), SlotsConfig::default());
    let listener = hae_serve::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let notices: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = notices.clone();
    let server = Server::with_terminals(
        common::options(port),
        Arc::new(move |line| sink.lock().unwrap().push(line)),
        slots,
        terminals.then(|| Terminals::new(settings)),
    );
    tokio::spawn(hae_serve::serve(listener, server.clone()));
    let running = common::Running {
        server,
        port,
        notices,
    };
    (dir, running)
}

struct Page {
    connection: Connection,
    out: tokio::sync::mpsc::Receiver<String>,
    init: Value,
}

async fn page(running: &common::Running, transport: Transport) -> Page {
    let token = running.token().await;
    let (connection, out) = Connection::new(running.server.clone(), transport);
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "wire": 1, "token": token, "client": {"name": "t", "version": "1"},
        "capabilities": {"interactive": true, "trust_screen": true},
    }});
    let Some(Outcome::Reply(init)) = connection.handle(&init.to_string()) else {
        panic!("not answered inline")
    };
    let init: Value = serde_json::from_str(&init).unwrap();
    assert_eq!(init["result"]["no_project"], true, "{init}");
    Page {
        connection,
        out,
        init: init["result"].clone(),
    }
}

impl Page {
    async fn call(&mut self, method: &str, params: Value) -> Value {
        let line = json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params});
        assert!(self.connection.handle(&line.to_string()).is_none());
        loop {
            let line = tokio::time::timeout(Duration::from_secs(20), self.out.recv()).await;
            let line: Value = serde_json::from_str(&line.unwrap().unwrap()).unwrap();
            if line["id"] == 2 {
                return line;
            }
        }
    }

    async fn reason(&mut self, method: &str, params: Value) -> String {
        let answer = self.call(method, params).await;
        let reason = answer["error"]["data"]["reason"].as_str();
        reason.unwrap_or_else(|| panic!("{answer}")).to_owned()
    }

    /// Only the folders with chats: this one has none.
    async fn has_no_chooser(&mut self) {
        let list = self.call("folders/list", json!({})).await;
        assert_eq!(list["result"]["why"], "off", "{list}");
        assert_eq!(list["result"]["names"], json!([]));
        let open = json!({"path": "~/code/lighthouse"});
        assert_eq!(self.reason("places/open", open).await, "off");
    }

    async fn has_nothing(&mut self) {
        for (method, params) in [
            ("folders/list", json!({})),
            ("places/open", json!({"path": "~/code/lighthouse"})),
            ("places/found", json!({"id": "00000001", "path": "~/code"})),
        ] {
            assert_eq!(self.reason(method, params).await, "off", "{method}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_in_a_browser_walks_the_folders_and_opens_one() {
    let (_dir, running) = home(&json!({}), true).await;
    let mut page = page(&running, Transport::Websocket).await;
    let machine = hae_config::places::machine();
    assert_eq!(
        page.init["folders"],
        json!({"machine": machine, "browse": true})
    );
    let list = page.call("folders/list", json!({"path": "~/code"})).await;
    assert_eq!(
        list["result"]["names"][0]["path"], "~/code/lighthouse",
        "{list}"
    );
    let open = json!({"path": "~/code/lighthouse"});
    let id = page.call("places/open", open).await["result"]["id"].clone();
    let list = page.call("places/list", json!({})).await;
    assert_eq!(list["result"]["projects"][0]["id"], id, "{list}");
    let said = running.notices().join("\n");
    assert!(
        said.contains("opened ~/code/lighthouse as a project, from the page"),
        "{said}"
    );
    let long = json!({"text": "x".repeat(201)});
    let long = page.call("folders/list", long).await;
    assert_eq!(long["error"]["data"]["field"], "text", "{long}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_apps_engine_refuses_folders_list() {
    let (_dir, running) = home(&json!({}), true).await;
    let mut app = page(&running, Transport::App).await;
    assert!(app.init["terminal"].is_object(), "{}", app.init);
    assert!(app.init.get("folders").is_none(), "{}", app.init);
    app.has_nothing().await;
    let mut stdio = page(&running, Transport::Stdio).await;
    assert!(stdio.init.get("folders").is_none());
    assert_eq!(
        stdio.reason("folders/list", json!({})).await,
        "not_a_person"
    );
}

/// There `terminals_for` gives none (`hae_serve::term::kept_from_the_agent`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_chooser_is_off_where_the_port_is_not_kept_from_commands() {
    let (_dir, running) = home(&json!({}), false).await;
    let mut page = page(&running, Transport::Websocket).await;
    assert_eq!(page.init["folders"]["browse"], false);
    page.has_nothing().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_chooser_is_off_where_the_person_switched_terminals_off() {
    let (dir, running) = home(&json!({"terminal": {"enabled": false}}), true).await;
    let mut first = page(&running, Transport::Websocket).await;
    assert_eq!(first.init["folders"]["browse"], false);
    first.has_no_chooser().await;
    // Its own setting does the same, and both apply now, to a page that is open too.
    let config = dir.path().join("global/hae.jsonc");
    std::fs::write(&config, "{}").unwrap();
    let list = first.call("folders/list", json!({})).await;
    assert!(list["result"].get("why").is_none(), "{list}");
    std::fs::write(&config, r#"{"folders": {"browse": false}}"#).unwrap();
    first.has_no_chooser().await;
    let second = page(&running, Transport::Websocket).await;
    assert_eq!(second.init["folders"]["browse"], false);
    assert!(second.init["terminal"].is_object());
}
