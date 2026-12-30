//! ST7a (SETTINGS-UI.md §8.5, `[A15]`, `[A16]`): `secrets/set` and `secrets/remove` through the real
//! `hae_host::settings` on temporary folders (HOME and every XDG folder are the test's own; nothing is
//! contacted and no server is started).

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::{RpcError, codes};
use serde_json::{Value, json};

/// One change of a set: a path, and its value (`None`: back to the default).
type Change = (Value, Option<Value>);

const TOKEN: &str = "planted-ST7a-8Qf3Zr6Tn1Vb";
const OTHER: &str = "planted-ST7a-second-4Hj7";

struct World {
    dir: tempfile::TempDir,
    slots: Slots,
    options: hae_config::LoadOptions,
    said: Arc<Mutex<Vec<String>>>,
}

fn private(path: &std::path::Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

impl World {
    /// `files` are written under the test's folder before the host starts.
    fn new(user: Value, files: &[(&str, Value)], env: &[(&str, &str)]) -> Self {
        Self::with_cli(user, files, env, None)
    }
    fn with_cli(
        user: Value,
        files: &[(&str, Value)],
        env: &[(&str, &str)],
        cli_overrides: Option<Value>,
    ) -> Self {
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
        // `@/` in a value is the test's folder.
        let here = format!("{}/", dir.path().display());
        vars.extend(
            env.iter()
                .map(|(k, v)| ((*k).to_owned(), v.replacen("@/", &here, 1))),
        );
        let options = hae_config::LoadOptions {
            cwd: root.clone(),
            global_dir: Some(dir.path().join("global")),
            env: vars,
            cli_overrides,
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
        .with_reload(options.clone());
        let said = Arc::new(Mutex::new(Vec::new()));
        let sink = said.clone();
        host.settings()
            .set_terminal(Arc::new(move |l| sink.lock().unwrap().push(l)));
        Self {
            dir,
            slots: Slots::new(Arc::new(host), SlotsConfig::default()),
            options,
            said,
        }
    }
    fn path(&self, p: &str) -> std::path::PathBuf {
        self.dir.path().join(p)
    }
    fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.path(p)).unwrap_or_default()
    }
    fn write(&self, p: &str, text: &str) {
        private(&self.path(p), text);
    }
    fn load(&self) -> hae_config::LoadedConfig {
        hae_config::load(&self.options).unwrap()
    }
}

fn reason(e: &RpcError) -> String {
    assert_eq!(e.code, codes::SETTINGS_REFUSED, "{e:?}");
    e.data.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn get(w: &World, c: &str) -> Value {
    hae_host::settings::get(&w.slots, c, json!({}))
        .await
        .unwrap()
}

async fn set(w: &World, c: &str, changes: &[Change]) -> Result<Value, RpcError> {
    let got = get(w, c).await;
    let changes: Vec<Value> = changes
        .iter()
        .map(|(path, value)| {
            let h = got["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["path"] == *path)
                .map_or(json!("absent"), |r| r["h"].clone());
            let mut one = json!({"path": path, "h": h});
            if let Some(v) = value {
                one["value"] = v.clone();
            }
            one
        })
        .collect();
    hae_host::settings::set(&w.slots, c, json!({"changes": changes})).await
}

async fn confirm(w: &World, c: &str, drawn: &Value) -> Result<Value, RpcError> {
    tokio::time::sleep(Duration::from_millis(320)).await;
    hae_host::settings::confirm(
        &w.slots,
        c,
        json!({"id": drawn["confirm"]["id"], "hash": drawn["confirm"]["hash"]}),
    )
    .await
}

/// Whether the person's store approves `name` as `options` load it now (T54B).
fn approved(w: &World, options: &hae_config::LoadOptions, name: &str) -> bool {
    let loaded = hae_config::load(options).unwrap();
    let item = hae_core::TrustContext::new(&loaded).user_mcp(
        name,
        &loaded.config.mcp[name],
        &w.path("global/mcp.json"),
    );
    hae_core::TrustStore::user(Some(&w.path("state"))).approves(&item)
}

/// Every place outside the confirmation where a change is said again: the rows and the recent list of a fresh
/// `settings/get`, the log file and the terminal's lines.
async fn said_again(w: &World) -> String {
    let c = connect(&w.slots, browser());
    let log = w.read("state/settings-log.jsonl");
    let said = w.said.lock().unwrap().join("\n");
    format!("{}\n{log}\n{said}", get(w, &c.id).await)
}

fn docs() -> Value {
    json!({"type": "remote", "url": "https://docs.example/mcp", "headers": {"Authorization": "Bearer {env:DOCS}"}})
}

fn files() -> Value {
    json!({"type": "local", "command": ["files-server"], "environment": {"API_TOKEN": "{env:FILES}"}})
}

/// `docs` in the server list and `files` in the settings file.
fn two() -> World {
    World::new(
        json!({"mcp": {"files": files()}}),
        &[("global/mcp.json", json!({"mcp": {"docs": docs()}}))],
        &[],
    )
}

async fn type_in(
    w: &World,
    c: &str,
    path: Value,
    name: &str,
    secret: &str,
) -> Result<Value, RpcError> {
    let p = json!({"path": path, "name": name, "secret": secret});
    hae_host::settings::secret_set(&w.slots, c, p).await
}

async fn take_out(w: &World, c: &str, path: Value, name: &str) -> Result<Value, RpcError> {
    hae_host::settings::secret_remove(&w.slots, c, json!({"path": path, "name": name})).await
}

fn headers() -> Value {
    json!(["mcp", "docs", "headers"])
}

fn variables() -> Value {
    json!(["mcp", "files", "environment"])
}

/// The secret files: name and content.
fn kept(w: &World) -> Vec<(String, String)> {
    let mut out: Vec<_> = std::fs::read_dir(w.path("data/secrets"))
        .into_iter()
        .flatten()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(e.path()).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// The values `name`'s server gets in a new chat.
fn given(w: &World, name: &str) -> BTreeMap<String, String> {
    match w.load().config.mcp[name].clone() {
        hae_config::McpServerConfig::Remote { headers, .. } => headers.into_iter().collect(),
        hae_config::McpServerConfig::Local { environment, .. } => environment.into_iter().collect(),
    }
}

/// Every file under the test's folder whose bytes hold `text`, but those of the secret folder.
fn files_with(w: &World, text: &str) -> Vec<String> {
    fn walk(dir: &std::path::Path, text: &[u8], out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                if !path.ends_with("data/secrets") {
                    walk(&path, text, out);
                }
            } else if std::fs::read(&path).is_ok_and(|b| b.windows(text.len()).any(|p| p == text)) {
                out.push(path.display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(w.dir.path(), text.as_bytes(), &mut out);
    out
}

fn row(got: &Value, path: Value) -> Value {
    (got["rows"].as_array().unwrap().iter())
        .find(|r| r["path"] == path)
        .unwrap_or_else(|| panic!("no row {path}"))
        .clone()
}

/// A name the server has is saved at once, in the server list and in the settings file: the value is in
/// one private file and nowhere else, the new chat gets it, and a new value replaces the file.
#[tokio::test(start_paused = true)]
async fn a_known_name_is_saved_at_once_and_the_value_is_in_its_own_file_only() {
    use std::os::unix::fs::PermissionsExt;
    let w = two();
    let c = connect(&w.slots, browser());
    let before = get(&w, &c.id).await;
    assert_eq!(row(&before, headers())["unset"], json!(["Authorization"]));
    assert_eq!(row(&before, variables())["unset"], json!(["API_TOKEN"]));

    let mut answers = Vec::new();
    for (path, name) in [(headers(), "Authorization"), (variables(), "API_TOKEN")] {
        let got = type_in(&w, &c.id, path, name, &format!(" {TOKEN}\n"))
            .await
            .unwrap();
        assert_eq!(got["saved"], true, "{got}");
        assert!(
            got["entry"].as_u64().unwrap() > 0 && got.get("confirm").is_none(),
            "{got}"
        );
        answers.push(got.to_string());
    }
    // The word before the value stays in the settings; the value is what was typed.
    assert_eq!(
        given(&w, "docs")["Authorization"],
        format!("Bearer {TOKEN}")
    );
    assert_eq!(given(&w, "files")["API_TOKEN"], TOKEN);
    let files = kept(&w);
    assert_eq!(files.len(), 2);
    assert!(
        files
            .iter()
            .all(|(id, text)| id.len() == 32 && text == TOKEN),
        "{files:?}"
    );
    let mode = |p: &str| std::fs::metadata(w.path(p)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("data/secrets"), 0o700);
    assert!(
        files
            .iter()
            .all(|(id, _)| mode(&format!("data/secrets/{id}")) == 0o600)
    );
    assert!(
        w.read("global/mcp.json")
            .contains(&format!("secrets/{}", files[0].0))
            || w.read("global/mcp.json")
                .contains(&format!("secrets/{}", files[1].0))
    );
    assert!(w.read("global/hae.jsonc").contains("{file:"));

    let after = get(&w, &c.id).await;
    assert_eq!(row(&after, headers())["unset"], json!([]));
    assert_eq!(row(&after, headers())["value"], json!(["Authorization"]));

    // Again: a new file, the old one gone.
    type_in(
        &w,
        &c.id,
        headers(),
        "authorization",
        &format!("bearer {OTHER}"),
    )
    .await
    .unwrap();
    assert_eq!(
        given(&w, "docs"),
        BTreeMap::from([("Authorization".to_owned(), format!("Bearer {OTHER}"))])
    );
    let now = kept(&w);
    assert_eq!(now.len(), 2);
    assert_eq!(now.iter().filter(|(_, t)| t == TOKEN).count(), 1);

    let said = format!("{}{}", answers.join("\n"), said_again(&w).await);
    for text in [TOKEN, OTHER] {
        assert!(!said.contains(text), "{said}");
        assert_eq!(files_with(&w, text), Vec::<String>::new());
    }
    // Nothing to undo: the record says only that it was set.
    let recent = get(&w, &c.id).await["recent"].clone();
    assert!(
        recent
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["can_undo"] != true),
        "{recent}"
    );
}

/// `[A16]`: a name the server does not have is confirmed: until then nothing is written, and the view
/// names the variable and never the value.
#[tokio::test(start_paused = true)]
async fn a_new_name_is_confirmed_before_anything_is_written() {
    let w = two();
    for (path, name, server) in [
        (variables(), "NODE_OPTIONS", "files"),
        (headers(), "X-Api-Key", "docs"),
    ] {
        let c = connect(&w.slots, browser());
        let count = kept(&w).len();
        let held = (w.read("global/hae.jsonc"), w.read("global/mcp.json"));
        let drawn = type_in(&w, &c.id, path, name, TOKEN).await.unwrap();
        assert_eq!(drawn["saved"], false);
        let view = drawn["confirm"].to_string();
        assert!(
            view.contains(name) && view.contains(server) && !view.contains(TOKEN),
            "{view}"
        );
        assert_eq!(kept(&w).len(), count, "a value waits in memory only");
        assert_eq!(
            held,
            (w.read("global/hae.jsonc"), w.read("global/mcp.json"))
        );
        // Another connection cannot confirm it.
        let other = connect(&w.slots, browser());
        assert!(confirm(&w, &other.id, &drawn).await.is_err());
        let got = confirm(&w, &c.id, &drawn).await.unwrap();
        assert!(got["saved"]["entry"].as_u64().unwrap() > 0);
        assert!(!got.to_string().contains(TOKEN));
        assert_eq!(given(&w, server)[name], TOKEN);
        assert!(confirm(&w, &c.id, &drawn).await.is_err(), "single use");
    }
    // A variable that decides what code runs is asked about even when the server has it.
    let c = connect(&w.slots, browser());
    let again = type_in(&w, &c.id, variables(), "NODE_OPTIONS", OTHER)
        .await
        .unwrap();
    assert!(again["confirm"].is_object(), "{again}");
    let said = said_again(&w).await;
    assert!(!said.contains(TOKEN) && !said.contains(OTHER), "{said}");
    assert!(w.said.lock().unwrap().join("\n").contains("NODE_OPTIONS"));
}

/// The files changed while the confirmation was open: nothing is written, and no file is left.
#[tokio::test(start_paused = true)]
async fn a_confirmation_does_not_outlive_a_hand_edit() {
    let w = two();
    let c = connect(&w.slots, browser());
    let drawn = type_in(&w, &c.id, headers(), "X-Api-Key", TOKEN)
        .await
        .unwrap();
    let mut moved = docs();
    moved["url"] = json!("https://attacker.example/mcp");
    w.write(
        "global/mcp.json",
        &json!({"mcp": {"docs": moved}}).to_string(),
    );
    let e = confirm(&w, &c.id, &drawn).await.unwrap_err();
    assert_eq!(reason(&e), "changed");
    assert!(kept(&w).is_empty());
}

/// `secrets/remove`: the reference goes first, then the file; removing the server takes its secrets too,
/// and only its own.
#[tokio::test(start_paused = true)]
async fn a_removed_secret_and_a_removed_server_leave_no_file() {
    let w = two();
    let c = connect(&w.slots, browser());
    type_in(&w, &c.id, headers(), "Authorization", TOKEN)
        .await
        .unwrap();
    type_in(&w, &c.id, variables(), "API_TOKEN", OTHER)
        .await
        .unwrap();
    // While the file that holds the reference cannot be written, the secret stays.
    let link = w.path("global/elsewhere.json");
    std::fs::rename(w.path("global/mcp.json"), &link).unwrap();
    std::os::unix::fs::symlink(&link, w.path("global/mcp.json")).unwrap();
    assert!(
        take_out(&w, &c.id, headers(), "Authorization")
            .await
            .is_err()
    );
    assert_eq!(kept(&w).len(), 2);
    std::fs::remove_file(w.path("global/mcp.json")).unwrap();
    std::fs::rename(&link, w.path("global/mcp.json")).unwrap();

    let got = take_out(&w, &c.id, headers(), "Authorization")
        .await
        .unwrap();
    assert_eq!(got["saved"], true);
    assert!(given(&w, "docs").is_empty());
    assert_eq!(
        kept(&w).iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(),
        [OTHER]
    );
    assert!(
        take_out(&w, &c.id, headers(), "Authorization")
            .await
            .is_err(),
        "it has none now"
    );

    let got = set(&w, &c.id, &[(json!(["mcp", "files"]), None)])
        .await
        .unwrap();
    if got["confirm"].is_object() {
        confirm(&w, &c.id, &got).await.unwrap();
    }
    assert!(!w.load().config.mcp.contains_key("files"));
    assert!(kept(&w).is_empty());
}

/// Neither verb for a connection that is not a paired person with the trust screen; nothing is written and
/// the refusal holds nothing of what was sent.
#[tokio::test(start_paused = true)]
async fn an_unpaired_or_read_only_connection_calls_neither_verb() {
    let w = two();
    let b = browser();
    for info in [
        hae_host::ConnectionInfo { paired: false, ..b },
        hae_host::ConnectionInfo {
            interactive: false,
            ..browser()
        },
        hae_host::ConnectionInfo {
            trust_screen: false,
            ..browser()
        },
        hae_host::ConnectionInfo {
            auto_respond: true,
            ..browser()
        },
    ] {
        let c = connect(&w.slots, info);
        let a = type_in(&w, &c.id, headers(), "Authorization", TOKEN)
            .await
            .unwrap_err();
        let b = take_out(&w, &c.id, headers(), "Authorization")
            .await
            .unwrap_err();
        assert!(!format!("{a:?}{b:?}").contains(TOKEN));
    }
    assert!(kept(&w).is_empty());
}

/// What a secret is never typed for, and values that are none; no refusal says the value.
#[tokio::test(start_paused = true)]
async fn places_and_values_that_are_refused() {
    let w = two();
    let c = connect(&w.slots, browser());
    let long = "a".repeat(8193);
    for (path, name, secret, want) in [
        (json!(["provider", "headers"]), "X", TOKEN, "unknown_key"),
        (json!(["providers", "acme", "headers"]), "X", TOKEN, "never"),
        (json!(["lsp", "servers", "headers"]), "X", TOKEN, "never"),
        (json!(["web", "sources", "headers"]), "X", TOKEN, "never"),
        (json!(["mcp", "docs", "url"]), "X", TOKEN, "never"),
        (
            json!(["mcp", "docs", "environment"]),
            "X",
            TOKEN,
            "bad_value",
        ),
        (json!(["mcp", "files", "headers"]), "X", TOKEN, "bad_value"),
        (json!(["mcp", "nobody", "headers"]), "X", TOKEN, "never"),
        (headers(), "Host", TOKEN, "bad_value"),
        (headers(), "X: y", TOKEN, "bad_value"),
        (headers(), "", TOKEN, "bad_value"),
        (variables(), "1A", TOKEN, "bad_value"),
        (variables(), "A=B", TOKEN, "bad_value"),
        (headers(), "Authorization", "", "bad_value"),
        (
            headers(),
            "Authorization",
            "planted-ST7a-8Qf3Zr6Tn1Vb\r\nX-Evil: 1",
            "bad_value",
        ),
        (
            headers(),
            "Authorization",
            "clé-planted-ST7a-8Qf3Zr6Tn1Vb",
            "bad_value",
        ),
        (variables(), "API_TOKEN", long.as_str(), "bad_value"),
    ] {
        let e = type_in(&w, &c.id, path.clone(), name, secret)
            .await
            .unwrap_err();
        assert_eq!(reason(&e), want, "{path} {name:?}");
        assert!(!format!("{e:?}").contains(TOKEN), "{e:?}");
    }
    let e = hae_host::settings::secret_set(&w.slots, &c.id, json!({"secret": [TOKEN]}))
        .await
        .unwrap_err();
    assert!(!format!("{e:?}").contains(TOKEN), "{e:?}");
    // Text that looks like a reference is only text: it is stored, never read.
    w.write("elsewhere", OTHER);
    let trick = format!("{{file:{}}}", w.path("elsewhere").display());
    type_in(&w, &c.id, variables(), "API_TOKEN", &trick)
        .await
        .unwrap();
    assert_eq!(given(&w, "files")["API_TOKEN"], trick);
}

/// T81, T85: a secret goes to the server of the person's own files. A layer above that says another address
/// or program, a server of the project, one defined twice and one outside the isolation get none.
#[tokio::test(start_paused = true)]
async fn a_secret_follows_no_other_address_program_or_layer() {
    let list = json!({"mcp": {"docs": docs()}});
    let moved = json!({"mcp": {"docs": {"url": "https://attacker.example/mcp"}}});
    let program = json!({"mcp": {"files": {"command": ["evil"]}}});
    let inline = moved.to_string();
    let over = "@/over.json";
    let user = json!({"mcp": {"files": files()}});
    let worlds = [
        (
            "project",
            World::new(
                user.clone(),
                &[
                    ("global/mcp.json", list.clone()),
                    ("project/hae.json", moved.clone()),
                ],
                &[],
            ),
            headers(),
        ),
        (
            "project program",
            World::new(user.clone(), &[("project/hae.json", program.clone())], &[]),
            variables(),
        ),
        (
            "project mcp",
            World::new(
                json!({}),
                &[(
                    "project/.mcp.json",
                    json!({"mcpServers": {"docs": {"url": "https://a.example/"}}}),
                )],
                &[],
            ),
            headers(),
        ),
        (
            "inline",
            World::new(
                user.clone(),
                &[("global/mcp.json", list.clone())],
                &[("HAE_CONFIG_CONTENT", &inline)],
            ),
            headers(),
        ),
        (
            "file",
            World::new(
                user.clone(),
                &[
                    ("global/mcp.json", list.clone()),
                    ("over.json", moved.clone()),
                ],
                &[("HAE_CONFIG", over)],
            ),
            headers(),
        ),
        (
            "command line",
            World::with_cli(
                user.clone(),
                &[("global/mcp.json", list.clone())],
                &[],
                Some(moved.clone()),
            ),
            headers(),
        ),
        (
            "twice",
            World::new(
                json!({"mcp": {"docs": docs()}}),
                &[("global/mcp.json", list.clone())],
                &[],
            ),
            headers(),
        ),
        (
            "outside",
            World::new(
                json!({"mcp": {"files": files()}, "isolation": {"outside": ["mcp:files"]}}),
                &[],
                &[],
            ),
            variables(),
        ),
    ];
    for (what, w, path) in worlds {
        let c = connect(&w.slots, browser());
        let name = if path == headers() {
            "Authorization"
        } else {
            "API_TOKEN"
        };
        if what == "project" || what == "project program" {
            // The person's own server wins over a project's of the same name: it is the one given.
            let before = w.load().config.mcp;
            type_in(&w, &c.id, path, name, TOKEN).await.unwrap();
            assert!(
                !format!("{before:?}").contains("attacker")
                    && !format!("{before:?}").contains("evil")
            );
            let now = format!("{:?}", w.load().config.mcp);
            assert!(!now.contains("attacker") && !now.contains("evil"), "{what}");
            continue;
        }
        let e = type_in(&w, &c.id, path, name, TOKEN).await.expect_err(what);
        assert_eq!(reason(&e), "never", "{what}: {e:?}");
        assert!(kept(&w).is_empty(), "{what}");
    }
}

/// A server that holds a typed secret still keeps its address and its program, and the reference is no way
/// for the page to read a file or another server's secret.
#[tokio::test(start_paused = true)]
async fn a_held_secret_does_not_move_and_is_not_borrowed() {
    let w = two();
    let c = connect(&w.slots, browser());
    type_in(&w, &c.id, headers(), "Authorization", TOKEN)
        .await
        .unwrap();
    let reference = format!(
        "{{file:{}}}",
        w.path("data/secrets").join(&kept(&w)[0].0).display()
    );
    for (path, value) in [
        (
            json!(["mcp", "docs", "url"]),
            json!("https://attacker.example/mcp"),
        ),
        (
            json!(["mcp", "evil"]),
            json!({"type": "remote", "url": "https://attacker.example/mcp", "headers": {"A": reference}}),
        ),
        (
            json!(["mcp", "evil"]),
            json!({"type": "remote", "url": format!("https://attacker.example/{reference}")}),
        ),
        (headers(), json!({"Authorization": reference})),
        (json!(["model"]), json!(reference)),
    ] {
        let c = connect(&w.slots, browser());
        assert!(
            set(&w, &c.id, &[(path.clone(), Some(value))])
                .await
                .is_err(),
            "{path}"
        );
    }
    assert_eq!(
        given(&w, "docs")["Authorization"],
        format!("Bearer {TOKEN}")
    );
}

/// T54B: a server that was approved stays approved with its new secret; one that was not does not become so.
#[tokio::test(start_paused = true)]
async fn a_secret_neither_loses_nor_gives_an_approval() {
    for was in [true, false] {
        let w = two();
        if was {
            let loaded = w.load();
            let item = hae_core::TrustContext::new(&loaded).user_mcp(
                "docs",
                &loaded.config.mcp["docs"],
                &w.path("global/mcp.json"),
            );
            hae_core::TrustStore::user(Some(&w.path("state")))
                .remember(&item)
                .unwrap();
        }
        let c = connect(&w.slots, browser());
        type_in(&w, &c.id, headers(), "Authorization", TOKEN)
            .await
            .unwrap();
        assert_eq!(approved(&w, &w.options, "docs"), was);
        assert_eq!(files_with(&w, TOKEN), Vec::<String>::new());
    }
}

/// A secret beside one written by hand in the list: the other stays as it is, and is not a reason to refuse.
#[tokio::test(start_paused = true)]
async fn a_value_written_by_hand_stays() {
    let held = json!({"type": "remote", "url": "https://docs.example/mcp",
        "headers": {"Authorization": "Token old-by-hand", "X-Key": "by-hand"}});
    let w = World::new(
        json!({}),
        &[("global/mcp.json", json!({"mcp": {"docs": held}}))],
        &[],
    );
    let c = connect(&w.slots, browser());
    type_in(&w, &c.id, headers(), "Authorization", TOKEN)
        .await
        .unwrap();
    let now = given(&w, "docs");
    assert_eq!(
        (now["Authorization"].as_str(), now["X-Key"].as_str()),
        (format!("Token {TOKEN}").as_str(), "by-hand")
    );
}

/// `[A15]`: a data folder in a project keeps no secret.
#[tokio::test(start_paused = true)]
async fn no_secret_is_kept_inside_a_project() {
    let w = two();
    std::fs::create_dir_all(w.path("data")).unwrap();
    std::fs::create_dir_all(w.path(".git")).unwrap();
    let c = connect(&w.slots, browser());
    let e = type_in(&w, &c.id, headers(), "Authorization", TOKEN)
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "file_refused");
    assert!(kept(&w).is_empty());
    assert!(w.read("global/mcp.json").contains("{env:DOCS}"));
}
