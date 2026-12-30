//! ST7b and ST7c (SETTINGS-UI.md §8.5): `signin/*` through the real `hae_host::settings`, against
//! `hae-mcp`'s mock authorization server and the fake forges of `hae-fixture-forge`, all on
//! 127.0.0.1. HOME and every XDG folder are the test's own.

#[path = "../../hae-mcp/tests/common/authz.rs"]
mod authz;
mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use authz::{Authorize, Shared, Token, follow};
use common::*;
use hae_fixture_forge::{
    DEVICE_TOKEN, FakeForge, GITEA_ACCESS_TOKEN, GITEA_CLIENT_ID, GITEA_REFRESH_TOKEN,
    REFRESH_TOKEN,
};
use hae_host::settings;
use hae_host::{ConnectionInfo, Host, Slots, SlotsConfig};
use hae_protocol::wire::{RpcError, codes};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Words a server or a forge says: never on the page, in a log or in an error.
const HOSTILE: &str = "planted-words-of-the-server";

struct World {
    dir: tempfile::TempDir,
    slots: Slots,
    said: Arc<Mutex<Vec<String>>>,
    /// Every answer and error the page got.
    heard: Mutex<String>,
}

fn private(path: &std::path::Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

impl World {
    /// `files`: more files, written under the test's folder before the host starts.
    fn new(user: Value, files: &[(&str, Value)], env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let mut user = user;
        user["learn"] = json!({"ledger": false});
        private(&dir.path().join("global/hae.jsonc"), &user.to_string());
        for (name, v) in files {
            private(&dir.path().join(name), &v.to_string());
        }
        let mut vars: BTreeMap<String, String> = [
            ("HOME", "home"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
        ]
        .map(|(k, d)| (k.to_owned(), dir.path().join(d).display().to_string()))
        .into();
        vars.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        let options = hae_config::LoadOptions {
            cwd: root.clone(),
            global_dir: Some(dir.path().join("global")),
            env: vars,
            cli_overrides: None,
        };
        let host = Host::from_parts(
            hae_config::load(&options).unwrap(),
            Scripted::new(Vec::new()),
            root,
            Vec::new(),
            dir.path().join("data"),
            Some(dir.path().join("state")),
        )
        .unwrap()
        .with_reload(options);
        let said = Arc::new(Mutex::new(Vec::new()));
        let sink = said.clone();
        host.settings()
            .set_terminal(Arc::new(move |l| sink.lock().unwrap().push(l)));
        Self {
            dir,
            slots: Slots::new(Arc::new(host), SlotsConfig::default()),
            said,
            heard: Mutex::default(),
        }
    }

    fn hear(&self, r: Result<Value, RpcError>) -> Result<Value, RpcError> {
        self.heard.lock().unwrap().push_str(&format!("{r:?}\n"));
        r
    }

    async fn start(&self, c: &str, what: &str, id: &str) -> Result<Value, RpcError> {
        self.hear(settings::signin_start(&self.slots, c, json!({"what": what, "id": id})).await)
    }

    async fn status(&self, c: &str, flow: &Value) -> Result<Value, RpcError> {
        self.hear(settings::signin_status(&self.slots, c, json!({"flow": flow["flow"]})).await)
    }

    async fn cancel(&self, c: &str, flow: &Value) -> Result<Value, RpcError> {
        self.hear(settings::signin_cancel(&self.slots, c, json!({"flow": flow["flow"]})).await)
    }

    async fn out(&self, c: &str, what: &str, id: &str) -> Result<Value, RpcError> {
        self.hear(settings::signin_out(&self.slots, c, json!({"what": what, "id": id})).await)
    }

    /// The status once it is over.
    async fn over(&self, c: &str, flow: &Value) -> Value {
        for _ in 0..400 {
            let s = self.status(c, flow).await.unwrap();
            if s["state"] != "waiting" {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the sign-in did not end");
    }

    /// `settings/get`'s entry of one target.
    async fn held(&self, c: &str, what: &str, id: &str) -> Value {
        let got = self.hear(settings::get(&self.slots, c, json!({})).await);
        (got.unwrap()["sign_ins"].as_array().unwrap().iter())
            .find(|t| t["what"] == what && t["id"] == id)
            .cloned()
            .unwrap_or_default()
    }

    /// Every file under the test's folder but the two sign-in folders, and what the page and the
    /// terminal heard.
    fn everywhere(&self) -> String {
        fn walk(dir: &std::path::Path, out: &mut String) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.ends_with("mcp-auth") || p.ends_with("forge-auth") {
                    continue;
                }
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push_str(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = self.heard.lock().unwrap().clone();
        out.push_str(&self.said.lock().unwrap().join("\n"));
        walk(self.dir.path(), &mut out);
        out
    }

    /// The files kept in a sign-in folder.
    fn kept(&self, folder: &str) -> Vec<String> {
        let mut out = Vec::new();
        for d in std::fs::read_dir(self.dir.path().join("data").join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            for f in std::fs::read_dir(d.path()).unwrap().flatten() {
                if f.path().extension().is_some_and(|e| e == "json") {
                    out.push(std::fs::read_to_string(f.path()).unwrap());
                }
            }
        }
        out
    }
}

fn reason(e: &RpcError) -> String {
    assert_eq!(e.code, codes::SETTINGS_REFUSED, "{e:?}");
    (e.data.as_ref().unwrap()["reason"].as_str().unwrap()).to_owned()
}

/// A server and its authorization server on one mock.
struct Mcp {
    _mock: MockServer,
    state: Shared,
    url: String,
}

/// `edit` changes the authorization server's metadata.
async fn mcp(edit: impl FnOnce(&mut Value)) -> Mcp {
    let mock = MockServer::start().await;
    let at = mock.uri();
    let state: Shared = Arc::default();
    {
        let mut s = state.lock().unwrap();
        s.expires_in = 3600;
        s.iss = Some(at.clone());
    }
    let mut meta = json!({
        "issuer": at,
        "authorization_endpoint": format!("{at}/authorize"),
        "token_endpoint": format!("{at}/token"),
        "registration_endpoint": format!("{at}/register"),
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
        "service_documentation": HOSTILE,
    });
    edit(&mut meta);
    let challenge = format!("Bearer resource_metadata=\"{at}/prm\"");
    let url = format!("{at}/mcp");
    let prm = json!({"resource": url, "authorization_servers": [at], "scopes_supported": ["read"]});
    let json = |status: u16, v: Value| ResponseTemplate::new(status).set_body_json(v);
    let answers = [
        (
            "POST",
            "/mcp",
            ResponseTemplate::new(401).insert_header("www-authenticate", challenge.as_str()),
        ),
        ("GET", "/prm", json(200, prm)),
        (
            "GET",
            "/.well-known/oauth-authorization-server",
            json(200, meta),
        ),
        (
            "POST",
            "/register",
            json(201, json!({"client_id": "dyn-1"})),
        ),
    ];
    for (verb, at, answer) in answers {
        let mock_ = Mock::given(method(verb)).and(path(at)).respond_with(answer);
        mock_.mount(&mock).await;
    }
    Mock::given(method("GET"))
        .and(path("/authorize"))
        .respond_with(Authorize(state.clone(), at.clone()))
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(Token(state.clone()))
        .mount(&mock)
        .await;
    Mcp {
        _mock: mock,
        state,
        url,
    }
}

fn docs(url: &str) -> Value {
    json!({"mcp": {"docs": {"type": "remote", "url": url}}})
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}"))
}

fn query(url: &str, name: &str) -> String {
    let url = url::Url::parse(url).unwrap();
    let found = url.query_pairs().find(|(k, _)| k == name);
    found.unwrap().1.into_owned()
}

/// Answers the flow's listener as a hostile page or a refusing server would.
async fn answer(open: &str, more: &str) {
    let to = query(open, "redirect_uri");
    let _ = reqwest::get(format!("{to}?{more}")).await;
}

/// What the flow kept to itself for this address: whatever `authorize` handed out and the tokens.
fn secrets_of(state: &Shared) -> Vec<String> {
    let s = state.lock().unwrap();
    (s.tokens.keys().chain(&s.refresh).chain(s.codes.keys()))
        .cloned()
        .collect()
}

#[tokio::test]
async fn a_person_signs_in_to_a_server_and_out_of_it() {
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let c = connect(&w.slots, browser());
    assert_eq!(
        w.held(&c.id, "mcp", "docs").await,
        json!({"what": "mcp", "id": "docs", "held": "none"})
    );
    let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
    let open = text(&flow["open"]).to_owned();
    // What is shown is the address itself, up to its path, and the server's own host has no note.
    let origin = m.url.trim_end_matches("/mcp");
    assert_eq!(flow["address"], format!("{origin}/authorize"));
    assert!(open.starts_with(&format!("{origin}/authorize?")), "{open}");
    assert!(flow.get("elsewhere").is_none(), "{flow}");
    assert!(flow.get("code").is_none(), "{flow}");
    assert_eq!(
        w.status(&c.id, &flow).await.unwrap(),
        json!({"state": "waiting"})
    );

    let _ = reqwest::get(follow(&open).await).await;
    assert_eq!(w.over(&c.id, &flow).await, json!({"state": "done"}));
    assert_eq!(w.held(&c.id, "mcp", "docs").await["held"], "signed_in");
    let kept = w.kept("mcp-auth");
    assert_eq!(kept.len(), 1);
    assert!(kept[0].contains(&m.url), "bound to the server's address");
    let said = w.said.lock().unwrap().clone();
    assert!(
        said[0].starts_with("settings: signed in to docs on the web page"),
        "{said:?}"
    );

    let heard = w.everywhere();
    let secrets = secrets_of(&m.state);
    assert!(secrets.len() >= 2, "{secrets:?}");
    for secret in secrets {
        assert!(!heard.contains(&secret), "{secret} left the sign-in folder");
    }
    assert!(!heard.contains(HOSTILE));

    w.out(&c.id, "mcp", "docs").await.unwrap();
    assert_eq!(w.kept("mcp-auth").len(), 0);
    assert_eq!(w.held(&c.id, "mcp", "docs").await["held"], "none");
}

#[tokio::test]
async fn a_cancelled_sign_in_keeps_nothing_and_a_late_answer_finds_nobody() {
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let c = connect(&w.slots, browser());
    let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
    // Another flow's name cancels nothing.
    w.cancel(&c.id, &json!({"flow": "0000"})).await.unwrap();
    assert_eq!(w.status(&c.id, &flow).await.unwrap()["state"], "waiting");
    w.cancel(&c.id, &flow).await.unwrap();
    assert_eq!(
        w.status(&c.id, &flow).await.unwrap(),
        json!({"state": "cancelled"})
    );
    let to = follow(text(&flow["open"])).await;
    assert!(reqwest::get(to).await.is_err(), "the listener is closed");
    assert!(m.state.lock().unwrap().grants.is_empty());
    assert_eq!(w.kept("mcp-auth").len(), 0);
    // And another can start at once.
    let again = w.start(&c.id, "mcp", "docs").await.unwrap();
    assert!(again["open"].is_string());
}

#[tokio::test]
async fn an_expired_sign_in_says_so() {
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    w.slots
        .host()
        .settings()
        .set_signin_wait(Duration::from_millis(700));
    let c = connect(&w.slots, browser());
    let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
    assert!(flow["open"].is_string(), "{flow}");
    let end = w.over(&c.id, &flow).await;
    assert_eq!(end["state"], "failed");
    assert_eq!(
        end["message"],
        "Nobody finished signing in in time. Nothing was saved."
    );
    assert_eq!(w.kept("mcp-auth").len(), 0);
}

#[tokio::test]
async fn one_sign_in_runs_at_a_time_and_they_are_counted() {
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let (a, b) = (connect(&w.slots, browser()), connect(&w.slots, browser()));
    let flow = w.start(&a.id, "mcp", "docs").await.unwrap();
    for c in [&a, &b] {
        let e = w.start(&c.id, "mcp", "docs").await.unwrap_err();
        assert_eq!(reason(&e), "too_many");
        assert!(e.message.contains("another sign-in is running"), "{e:?}");
        let e = w.out(&c.id, "mcp", "docs").await.unwrap_err();
        assert_eq!(reason(&e), "too_many");
    }
    w.cancel(&a.id, &flow).await.unwrap();
    // Six in a minute, whichever window asks.
    for i in 0..5 {
        let c = if i % 2 == 0 { &a } else { &b };
        let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
        w.cancel(&c.id, &flow).await.unwrap();
    }
    let e = w.start(&b.id, "mcp", "docs").await.unwrap_err();
    assert_eq!(reason(&e), "too_many");
}

#[tokio::test]
async fn a_flow_is_its_connections_and_dies_with_it() {
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let (a, b) = (connect(&w.slots, browser()), connect(&w.slots, browser()));
    let flow = w.start(&a.id, "mcp", "docs").await.unwrap();
    // Another window learns nothing of it and does not stop it.
    let other = w.status(&b.id, &flow).await.unwrap();
    assert_eq!(other["state"], "failed");
    assert_eq!(
        other["message"],
        "This sign-in is no longer running. Start it again."
    );
    w.cancel(&b.id, &flow).await.unwrap();
    assert_eq!(w.status(&a.id, &flow).await.unwrap()["state"], "waiting");
    // What `hae serve` does when the window closes.
    let to = follow(text(&flow["open"])).await;
    w.slots.disconnect(&a.id);
    w.slots.host().settings().forget(&a.id);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(reqwest::get(to).await.is_err(), "the listener is closed");
    assert_eq!(w.kept("mcp-auth").len(), 0);
    assert!(w.start(&b.id, "mcp", "docs").await.unwrap()["open"].is_string());
}

#[tokio::test]
async fn only_a_persons_paired_window_uses_these_verbs() {
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let a = connect(&w.slots, browser());
    let flow = w.start(&a.id, "mcp", "docs").await.unwrap();
    let b = browser;
    for info in [
        ConnectionInfo {
            paired: false,
            ..b()
        },
        ConnectionInfo {
            interactive: false,
            ..b()
        },
        ConnectionInfo {
            trust_screen: false,
            ..b()
        },
        ConnectionInfo {
            auto_respond: true,
            ..b()
        },
    ] {
        let paired = info.paired;
        let c = connect(&w.slots, info);
        for e in [
            w.start(&c.id, "mcp", "docs").await.unwrap_err(),
            w.status(&c.id, &flow).await.unwrap_err(),
            w.cancel(&c.id, &flow).await.unwrap_err(),
            w.out(&c.id, "mcp", "docs").await.unwrap_err(),
        ] {
            if paired {
                assert_eq!(reason(&e), "not_paired");
            } else {
                assert_eq!(e.code, codes::OP_NOT_ALLOWED);
            }
        }
    }
    assert_eq!(w.status(&a.id, &flow).await.unwrap()["state"], "waiting");
}

#[tokio::test]
async fn a_forged_or_refusing_answer_ends_it_with_haecceitys_own_words() {
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let c = connect(&w.slots, browser());
    for more in [
        "code=stolen&state=forged".to_owned(),
        format!("error=access_denied&error_description={HOSTILE}"),
    ] {
        let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
        answer(text(&flow["open"]), &more).await;
        let end = w.over(&c.id, &flow).await;
        assert_eq!(end["state"], "failed");
        assert_eq!(
            end["message"],
            "The sign-in was refused, or the answer was not for this sign-in. Nothing was saved."
        );
    }
    assert!(!w.everywhere().contains(HOSTILE));
    assert!(m.state.lock().unwrap().grants.is_empty());
    assert_eq!(w.kept("mcp-auth").len(), 0);
}

#[tokio::test]
async fn a_hostile_server_opens_no_other_address_and_says_nothing() {
    // Each metadata is a server's try to have the page open something else, or say something.
    type Edit = Box<dyn FnOnce(&mut Value)>;
    let tries: Vec<Edit> = vec![
        Box::new(|m| m["authorization_endpoint"] = json!("javascript:alert(1)")),
        Box::new(|m| m["authorization_endpoint"] = json!("http://evil.example/authorize")),
        Box::new(|m| m["authorization_endpoint"] = json!("https://bank.example@evil.example/a")),
        Box::new(|m| {
            m["authorization_endpoint"] =
                json!(format!("https://evil.example/{}", "a".repeat(5000)))
        }),
        Box::new(|m| m["issuer"] = json!(format!("https://evil.example/{HOSTILE}"))),
    ];
    for edit in tries {
        let m = mcp(edit).await;
        let w = World::new(docs(&m.url), &[], &[]);
        let c = connect(&w.slots, browser());
        let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
        assert!(flow.get("open").is_none(), "{flow}");
        assert_eq!(
            w.over(&c.id, &flow).await,
            json!({"state": "failed", "message":
                "It did not say where to sign in, or its answer cannot be used. Nothing was saved."})
        );
        let heard = w.everywhere();
        assert!(
            !heard.contains("evil") && !heard.contains(HOSTILE),
            "{heard}"
        );
    }
    // Another host's page is allowed (many servers sign in elsewhere), and is named.
    let m =
        mcp(|m| m["authorization_endpoint"] = json!("https://login.example/o/authorize?x=1")).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let c = connect(&w.slots, browser());
    let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
    assert_eq!(flow["elsewhere"], "login.example");
    assert_eq!(flow["address"], "https://login.example/o/authorize?x=1");
    assert!(text(&flow["open"]).starts_with("https://login.example/o/authorize?x=1&"));
}

#[tokio::test]
async fn what_is_signed_in_to_is_the_persons_own_and_approved() {
    let m = mcp(|_| {}).await;
    let url = m.url.as_str();
    let server = json!({"type": "remote", "url": url});
    let refused = async |w: &World, what: &str, id: &str, says: &str| {
        let c = connect(&w.slots, browser());
        let e = w.start(&c.id, what, id).await.unwrap_err();
        assert_eq!(reason(&e), "never", "{e:?}");
        assert!(e.message.contains(says), "{e:?}");
        w.held(&c.id, what, id).await
    };
    // A project's server, and one of the server list, wait for their approval.
    let w = World::new(json!({}), &[("project/hae.json", docs(url))], &[]);
    let row = refused(&w, "mcp", "docs", "Approve it in Review first").await;
    assert_eq!(row["why"], "Approve it in Review first; then sign in.");
    let w = World::new(
        json!({}),
        &[("global/mcp.json", json!({"mcp": {"docs": server}}))],
        &[],
    );
    refused(&w, "mcp", "docs", "Approve it in Review first").await;
    // Another layer has another idea of the person's server.
    let other = docs("https://evil.example/mcp").to_string();
    let w = World::new(docs(url), &[], &[("HAE_CONFIG_CONTENT", &other)]);
    refused(&w, "mcp", "docs", "Another settings file changes this one").await;
    // Nothing to sign in to.
    let mut with_header = docs(url);
    with_header["mcp"]["docs"]["headers"] = json!({"authorization": "Bearer x"});
    refused(
        &World::new(with_header, &[], &[]),
        "mcp",
        "docs",
        "Authorization header",
    )
    .await;
    let w = World::new(
        json!({"mcp": {"here": {"type": "local", "command": ["true"]}}}),
        &[],
        &[],
    );
    refused(&w, "mcp", "here", "runs on this computer").await;
    refused(&w, "mcp", "gone", "no server with this name").await;
    refused(&w, "forge", "git.gone.lan", "no forge with this name").await;
    refused(&w, "forge", "../../etc", "no forge with this name").await;
    // Forges that cannot start from here.
    let w = World::new(
        json!({"forge": {
            "git.home.lan": {"kind": "gitea"},
            "ghe.example": {"kind": "github"},
            "lab.example": {"kind": "gitlab"},
            "ci.example": {"kind": "gitea", "client_id": "x", "token_env": "CI_TOKEN"},
        }}),
        &[],
        &[],
    );
    refused(&w, "forge", "git.home.lan", "needs its sign-in app").await;
    refused(&w, "forge", "ghe.example", "needs its sign-in app").await;
    refused(&w, "forge", "lab.example", "this kind of forge").await;
    refused(&w, "forge", "ci.example", "a token of this computer").await;
}

#[tokio::test]
async fn a_server_that_changed_meanwhile_gets_no_token() {
    let (m, n) = (mcp(|_| {}).await, mcp(|_| {}).await);
    let w = World::new(docs(&m.url), &[], &[]);
    let c = connect(&w.slots, browser());
    let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
    private(
        &w.dir.path().join("global/hae.jsonc"),
        &docs(&n.url).to_string(),
    );
    let _ = reqwest::get(follow(text(&flow["open"])).await).await;
    let end = w.over(&c.id, &flow).await;
    assert_eq!(
        end["message"],
        "Its settings changed while you were signing in. Nothing was saved."
    );
    assert_eq!(w.kept("mcp-auth").len(), 0);
}

// ---- Forges -----------------------------------------------------------------------------------

/// The scripted browser of the fake Gitea: accepts its test certificate.
async fn gitea_browser(open: &str) {
    let root = std::fs::read(FakeForge::root_pem_path()).unwrap();
    let client = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(&root).unwrap())
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let r = client.get(open).send().await.unwrap();
    let to = r.headers()["location"].to_str().unwrap().to_owned();
    let _ = reqwest::get(to).await;
}

fn gitea(host: &str, client_id: &str) -> Value {
    json!({"forge": {host: {
        "kind": "gitea", "allow_private": true, "client_id": client_id,
        "ca_file": FakeForge::root_pem_path(),
    }}})
}

async fn change(w: &World, c: &str, path: &[&str], value: Value) -> Result<Value, RpcError> {
    let got = settings::get(&w.slots, c, json!({})).await.unwrap();
    let row = got["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == json!(path));
    let h = row.map_or(json!("absent"), |r| r["h"].clone());
    let changes = json!({"changes": [{"path": path, "value": value, "h": h}]});
    settings::set(&w.slots, c, changes).await
}

#[tokio::test]
async fn a_person_signs_in_to_their_gitea_and_its_settings_hold_still_meanwhile() {
    let forge = FakeForge::start_tls().await;
    let base = forge.url();
    let host = base.trim_start_matches("https://").to_owned();
    let w = World::new(gitea(&host, GITEA_CLIENT_ID), &[], &[]);
    let c = connect(&w.slots, browser());
    // Its sign-in app can be changed from the page while nobody is signed in.
    let app = ["forge", host.as_str(), "client_id"];
    let asked = change(&w, &c.id, &app, json!("other-app")).await.unwrap();
    assert!(asked["confirm"].is_object(), "{asked}");

    let flow = w.start(&c.id, "forge", &host).await.unwrap();
    assert_eq!(flow["address"], format!("{base}/login/oauth/authorize"));
    assert!(flow.get("elsewhere").is_none(), "{flow}");
    for (key, value) in [
        ("client_id", json!("other-app")),
        ("kind", json!("github")),
        (
            "ca_file",
            json!(std::fs::read_to_string(FakeForge::root_pem_path()).unwrap()),
        ),
    ] {
        let e = change(&w, &c.id, &["forge", &host, key], value)
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "never", "{key}: {e:?}");
    }
    gitea_browser(text(&flow["open"])).await;
    assert_eq!(w.over(&c.id, &flow).await, json!({"state": "done"}));
    assert_eq!(w.held(&c.id, "forge", &host).await["held"], "signed_in");
    let kept = w.kept("forge-auth");
    assert!(kept.len() == 1 && kept[0].contains(GITEA_ACCESS_TOKEN));
    let e = change(&w, &c.id, &app, json!("other-app"))
        .await
        .unwrap_err();
    assert!(e.message.contains("Sign out of"), "{e:?}");

    let heard = w.everywhere();
    let codes: Vec<String> = forge.with(|s| s.gitea.codes.keys().cloned().collect());
    for secret in [GITEA_ACCESS_TOKEN, GITEA_REFRESH_TOKEN, "fake-gitea-code-"] {
        assert!(!heard.contains(secret), "{secret}");
    }
    assert!(codes.iter().all(|c| !heard.contains(c.as_str())));

    w.out(&c.id, "forge", &host).await.unwrap();
    assert_eq!(w.kept("forge-auth").len(), 0);
    assert_eq!(w.held(&c.id, "forge", &host).await["held"], "none");
    assert!(change(&w, &c.id, &app, json!("other-app")).await.is_ok());
}

#[tokio::test]
async fn a_gitea_that_refuses_or_changed_keeps_nothing() {
    let forge = FakeForge::start_tls().await;
    let host = forge.url().trim_start_matches("https://").to_owned();
    let w = World::new(gitea(&host, GITEA_CLIENT_ID), &[], &[]);
    let c = connect(&w.slots, browser());
    let flow = w.start(&c.id, "forge", &host).await.unwrap();
    answer(
        text(&flow["open"]),
        &format!("error=access_denied&error_description={HOSTILE}"),
    )
    .await;
    assert!(text(&w.over(&c.id, &flow).await["message"]).starts_with("The sign-in was refused"));
    // Its entry is edited by hand while the person signs in.
    let flow = w.start(&c.id, "forge", &host).await.unwrap();
    let edited = gitea(&host, "another-app").to_string();
    private(&w.dir.path().join("global/hae.jsonc"), &edited);
    gitea_browser(text(&flow["open"])).await;
    assert!(text(&w.over(&c.id, &flow).await["message"]).starts_with("Its settings changed"));
    assert_eq!(w.kept("forge-auth").len(), 0);
    assert!(!w.everywhere().contains(HOSTILE));
}

/// GitHub's device flow needs `HAE_FORGE_TEST_URL` before the process starts, so this test runs
/// `github_device_flow_child` in a process of its own.
#[test]
fn a_person_signs_in_to_github_with_a_code() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .unwrap()
        .port();
    let home = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "github_device_flow_child",
            "--ignored",
            "--nocapture",
        ])
        .env("HAE_FORGE_TEST_URL", format!("http://127.0.0.1:{port}"))
        .env("SIGNIN_TEST_PORT", port.to_string());
    for name in [
        "HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
    ] {
        child.env(name, home.path());
    }
    let out = child.output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
#[ignore = "started by a_person_signs_in_to_github_with_a_code"]
async fn github_device_flow_child() {
    let port = std::env::var("SIGNIN_TEST_PORT").unwrap().parse().unwrap();
    let forge = FakeForge::start_at(port).await;
    forge.with(|s| {
        s.client_id = hae_forge::github::GITHUB_COM_CLIENT_ID.to_owned();
        s.interval = 1;
        s.device_script.push_back("authorization_pending".into());
    });
    let w = World::new(json!({}), &[], &[]);
    let c = connect(&w.slots, browser());
    let flow = w.start(&c.id, "forge", "GitHub.com").await.unwrap();
    assert_eq!(flow["address"], "https://github.com/login/device");
    assert_eq!(flow["open"], "https://github.com/login/device");
    assert_eq!(flow["code"], "WDJB-MJHT");
    assert!(flow.get("elsewhere").is_none());
    assert_eq!(w.over(&c.id, &flow).await, json!({"state": "done"}));
    assert_eq!(
        w.held(&c.id, "forge", "github.com").await["held"],
        "signed_in"
    );
    w.out(&c.id, "forge", "github.com").await.unwrap();
    assert_eq!(w.kept("forge-auth").len(), 0);
    for (script, says) in [
        ("expired_token", "Nobody finished signing in in time"),
        ("access_denied", "The sign-in was refused"),
    ] {
        forge.with(|s| s.device_script.push_back(script.into()));
        let flow = w.start(&c.id, "forge", "github.com").await.unwrap();
        let end = w.over(&c.id, &flow).await;
        assert!(text(&end["message"]).starts_with(says), "{end}");
    }
    let heard = w.everywhere();
    for secret in [DEVICE_TOKEN, REFRESH_TOKEN, "dc-1"] {
        assert!(!heard.contains(secret), "{secret}");
    }
}

// ---- The log ----------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Everything Haecceity's own crates log at the most talkative level, through a sign-in that ends
/// well and one that is refused.
#[tokio::test]
async fn the_log_has_nothing_of_a_sign_in() {
    let sink = Sink::default();
    let to = sink.clone();
    let _log = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_env_filter("off,hae_host=trace,hae_core=trace,hae_mcp=trace,hae_forge=trace")
            .with_writer(move || to.clone())
            .finish(),
    );
    tracing::info!(target: "hae_host", "the log works");
    let m = mcp(|_| {}).await;
    let w = World::new(docs(&m.url), &[], &[]);
    let c = connect(&w.slots, browser());
    let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
    let open = text(&flow["open"]).to_owned();
    let _ = reqwest::get(follow(&open).await).await;
    assert_eq!(w.over(&c.id, &flow).await["state"], "done");
    let flow = w.start(&c.id, "mcp", "docs").await.unwrap();
    let refusal = format!("error=x&error_description={HOSTILE}");
    answer(text(&flow["open"]), &refusal).await;
    assert_eq!(w.over(&c.id, &flow).await["state"], "failed");
    let log = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("the log works"), "{log}");
    let mut hidden = secrets_of(&m.state);
    hidden.extend([
        query(&open, "state"),
        query(&open, "code_challenge"),
        HOSTILE.to_owned(),
    ]);
    for secret in hidden {
        assert!(!log.contains(&secret), "{log}");
    }
}
