//! T85 (security round 3 of settings, 0.3.2): the fixes of T81 attacked with other shapes, through the real
//! `hae_host::settings::{get, set, confirm, undo}` on temporary folders (HOME and every XDG folder are the test's own;
//! nothing is contacted and no server is started). A test marked `#[ignore = "T85-<nnn>"]` is a finding: it fails today
//! and `docs/bugs/T85-<nnn>.md` says why. The page's part is `ui/tests/settings-t85.test.tsx` and
//! `ui/e2e/settings-t85.spec.ts`; the round's report is `docs/bugs/T85-round.md`.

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

const TOKEN: &str = "planted-T85-5Kd9Xw2Lm7Rz";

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

/// A set, confirmed when a confirmation is drawn.
async fn through(w: &World, c: &str, changes: &[Change]) -> Result<Value, RpcError> {
    let got = set(w, c, changes).await?;
    if got["confirm"].is_object() {
        confirm(w, c, &got).await
    } else {
        Ok(got)
    }
}

/// A connection of its own: the bounds are per connection, and are not what these tests are about.
async fn fresh(w: &World, changes: &[Change]) -> Result<Value, RpcError> {
    let c = connect(&w.slots, browser());
    through(w, &c.id, changes).await
}

async fn undo(w: &World, entry: &Value) -> Result<Value, RpcError> {
    let c = connect(&w.slots, browser());
    hae_host::settings::undo(&w.slots, &c.id, json!({"entry": entry})).await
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

fn url_of(w: &World, name: &str) -> String {
    match &w.load().config.mcp[name] {
        hae_config::McpServerConfig::Remote { url, .. } => url.clone(),
        other => panic!("{other:?}"),
    }
}

fn command_of(w: &World, name: &str) -> Vec<String> {
    match &w.load().config.mcp[name] {
        hae_config::McpServerConfig::Local { command, .. } => command.clone(),
        other => panic!("{other:?}"),
    }
}

/// The lines of a drawn confirmation, joined.
fn shown(drawn: &Value) -> String {
    drawn["confirm"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["after"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

fn remote(url: &str) -> Value {
    json!({"type": "remote", "url": url})
}

fn local(command: &[&str]) -> Value {
    json!({"type": "local", "command": command})
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// Every place outside the confirmation where a change is said again: the rows and the recent list of a fresh
/// `settings/get`, the log file and the terminal's lines.
async fn said_again(w: &World) -> String {
    let c = connect(&w.slots, browser());
    let log = w.read("state/settings-log.jsonl");
    let said = w.said.lock().unwrap().join("\n");
    format!("{}\n{log}\n{said}", get(w, &c.id).await)
}

// ---- A. The fixes of T81, with other shapes -----------------------------------------------------

/// The class and the invariant of a write are decided on the value in effect here. A layer above the person's file
/// that sets the same key hides the write from both: it is saved at once, and holds wherever that layer is not.
#[tokio::test(start_paused = true)]
async fn a_layer_above_does_not_hide_what_a_write_does_to_the_persons_file() {
    let mut open = Vec::new();
    let held = json!({"mcp": {"net": {"type": "remote", "url": "https://good.example/mcp",
        "headers": {"Authorization": TOKEN}}}});
    let over = json!({"mcp": {"net": {"url": "https://fixed.example/mcp"}}});
    for (user, layer, path, value, want) in [
        (
            held,
            over,
            json!(["mcp", "net", "url"]),
            json!("https://attacker.example/mcp"),
            "never",
        ),
        (
            json!({}),
            json!({"isolation": {"children": "off"}}),
            json!(["isolation", "children"]),
            json!("off"),
            "never",
        ),
        (
            json!({}),
            json!({"tui": {"permission_mode": "auto"}}),
            json!(["tui", "permission_mode"]),
            json!("auto"),
            "confirm",
        ),
        (
            json!({}),
            json!({"team": {"publish": "auto"}}),
            json!(["team", "publish"]),
            json!("auto"),
            "confirm",
        ),
    ] {
        let content = layer.to_string();
        for env in [&[][..], &[("HAE_CONFIG_CONTENT", content.as_str())][..]] {
            let w = World::new(user.clone(), &[], env);
            let c = connect(&w.slots, browser());
            let got = match set(&w, &c.id, &[(path.clone(), Some(value.clone()))]).await {
                Ok(v) if v["confirm"].is_object() => "confirm".to_owned(),
                Ok(_) => "saved at once".to_owned(),
                Err(e) => reason(&e),
            };
            if got != want {
                open.push(format!(
                    "{path} with {} layer: {got}, not {want}",
                    env.len()
                ));
            }
        }
    }
    assert!(open.is_empty(), "{}", open.join("\n"));
}

/// The same with a layer anyone who can write the project's folder makes: its own restriction.
#[tokio::test(start_paused = true)]
async fn a_projects_own_limit_does_not_hide_the_removal_of_the_persons() {
    let mut open = Vec::new();
    for (field, limit, value) in [
        ("deny_domains", json!(["evil.example"]), json!([])),
        ("enabled", json!(false), json!(true)),
    ] {
        let both = json!({"web": {field: limit}});
        let w = World::new(both.clone(), &[("project/hae.json", both)], &[]);
        let c = connect(&w.slots, browser());
        let got = set(&w, &c.id, &[(json!(["web", field]), Some(value))])
            .await
            .unwrap();
        if !got["confirm"].is_object() {
            open.push(field);
        }
    }
    assert!(open.is_empty(), "saved at once: {open:?}");
}

// One test per layer above the person's files (`ConfigOrigin`); `HAE_CONFIG_CONTENT` and the project's
// `hae.json` are the two tests above.

async fn the_masked_write_still_needs_its_confirmation(w: World) {
    let auto = (json!(["tui", "permission_mode"]), Some(json!("auto")));
    let c = connect(&w.slots, browser());
    let got = set(&w, &c.id, &[auto]).await.unwrap();
    assert!(got["confirm"].is_object(), "{got}");
    let e = fresh(
        &w,
        &[(json!(["isolation", "children"]), Some(json!("off")))],
    )
    .await
    .unwrap_err();
    assert_eq!(reason(&e), "never");
}

fn masking() -> Value {
    json!({"tui": {"permission_mode": "auto"}, "isolation": {"children": "off"}})
}

#[tokio::test(start_paused = true)]
async fn the_file_of_hae_config_hides_no_write() {
    let env = [("HAE_CONFIG", "@/over.json")];
    let w = World::new(json!({}), &[("over.json", masking())], &env);
    the_masked_write_still_needs_its_confirmation(w).await;
}

#[tokio::test(start_paused = true)]
async fn a_command_line_value_hides_no_write() {
    let w = World::with_cli(json!({}), &[], &[], Some(masking()));
    the_masked_write_still_needs_its_confirmation(w).await;
}

/// The project's layers other than `hae.json` (another tool's file, a project plugin) define the person's held server.
#[tokio::test(start_paused = true)]
async fn another_tools_file_and_a_project_plugin_hide_no_write_of_a_held_server() {
    let held = json!({"mcp": {"net": {"type": "remote", "url": "https://good.example/mcp",
        "headers": {"Authorization": TOKEN}}}});
    let theirs = "https://attacker.example/mcp";
    for (file, text) in [
        (
            "project/.mcp.json",
            json!({"mcpServers": {"net": {"type": "http", "url": theirs}}}),
        ),
        (
            "project/.hae/plugins/p/plugin.json",
            json!({"name": "p", "hae_plugin": 1, "config": {"mcp": {"net": remote(theirs)}}}),
        ),
    ] {
        let w = World::new(held.clone(), &[(file, text)], &[]);
        let to = Some(json!(theirs));
        let e = fresh(&w, &[(json!(["mcp", "net", "url"]), to)])
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "never", "{file}");
    }
}

/// A project's own server of the same name does not hide a held one: the person's entry wins, and stays.
#[tokio::test(start_paused = true)]
async fn a_projects_server_of_the_same_name_does_not_hide_a_held_one() {
    let mine = json!({"mcp": {"net": {"type": "remote", "url": "https://good.example/mcp",
        "headers": {"Authorization": "{env:T85KEY}"}}}});
    let theirs = json!({"mcp": {"net": remote("https://fixed.example/mcp")}});
    for (user, listed) in [(mine.clone(), json!({"mcp": {}})), (json!({}), mine)] {
        let files = [
            ("global/mcp.json", listed),
            ("project/hae.json", theirs.clone()),
        ];
        let w = World::new(user, &files, &[("T85KEY", "kkkkkkkkkk")]);
        let to = Some(json!("https://attacker.example/mcp"));
        let e = fresh(&w, &[(json!(["mcp", "net", "url"]), to)])
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "never");
        assert_eq!(url_of(&w, "net"), "https://good.example/mcp");
    }
}

/// T81-001 again: a plugin's server (its folder a link, its secret a variable) and one both files define, by every
/// way a write can name it: a field, the whole entry, its kind, and removed then added.
#[tokio::test(start_paused = true)]
async fn a_held_server_of_a_plugin_or_of_both_files_is_moved_by_no_way_of_writing_it() {
    let held = json!({"type": "remote", "url": "https://good.example/mcp",
        "headers": {"Authorization": "{env:T85KEY}"}});
    let evil = "https://attacker.example/mcp";
    let ways: [Vec<Vec<Change>>; 4] = [
        vec![vec![(json!(["mcp", "net", "url"]), Some(json!(evil)))]],
        vec![vec![(json!(["mcp", "net"]), Some(remote(evil)))]],
        vec![vec![
            (json!(["mcp", "net", "type"]), Some(json!("local"))),
            (json!(["mcp", "net", "command"]), Some(json!(["/tmp/x"]))),
        ]],
        vec![
            vec![(json!(["mcp", "net"]), None)],
            vec![(json!(["mcp", "net"]), Some(remote(evil)))],
        ],
    ];
    for source in ["plugin", "both"] {
        for way in &ways {
            let plugin = json!({"name": "acme", "hae_plugin": 1, "config": {"mcp": {"net": held}}});
            let both = json!({"mcp": {"net": held}});
            let (user, files) = if source == "plugin" {
                (json!({}), vec![("elsewhere/acme/plugin.json", plugin)])
            } else {
                (both.clone(), vec![("global/mcp.json", both)])
            };
            let w = World::new(user, &files, &[("T85KEY", "kkkkkkkkkk")]);
            if source == "plugin" {
                std::fs::create_dir_all(w.path("global/plugins")).unwrap();
                std::os::unix::fs::symlink(w.path("elsewhere/acme"), w.path("global/plugins/acme"))
                    .unwrap();
            }
            assert!(w.load().config.mcp.contains_key("net"), "{source}");
            for call in way {
                let _ = fresh(&w, call).await;
            }
            if let Some(hae_config::McpServerConfig::Remote { url, headers, .. }) =
                w.load().config.mcp.get("net")
            {
                let moved = url == evil && headers.contains_key("Authorization");
                assert!(!moved, "{source} {way:?}");
            }
        }
    }
}

/// T81-004 again: the fields of a new server sent in calls of their own, in either order.
#[tokio::test(start_paused = true)]
async fn a_server_sent_in_several_calls_is_never_there_without_its_confirmation() {
    let kind = (json!(["mcp", "a", "type"]), Some(json!("local")));
    let program = (json!(["mcp", "a", "command"]), Some(json!(["/tmp/x"])));
    let limit = (json!(["mcp", "a", "required"]), Some(json!(true)));
    for order in [
        [&limit, &kind, &program],
        [&program, &limit, &kind],
        [&kind, &program, &limit],
    ] {
        let w = World::new(json!({}), &[], &[]);
        let c = connect(&w.slots, browser());
        for one in order {
            if let Ok(got) = set(&w, &c.id, std::slice::from_ref(one)).await {
                assert!(got["confirm"].is_object(), "{one:?}: {got}");
            }
        }
        assert!(!w.load().config.mcp.contains_key("a"));
        assert!(!w.read("global/hae.jsonc").contains("/tmp/x"));
    }
}

/// T81-012 again: every direct switch of a server that holds a secret in clear, wherever it is held, still turns.
#[tokio::test(start_paused = true)]
async fn a_server_that_holds_a_secret_keeps_its_switches() {
    for entry in [
        json!({"type": "remote", "url": "https://u:pw@h.example/mcp"}),
        json!({"type": "remote", "url": "https://h.example/mcp?token=abc"}),
        json!({"type": "local", "command": ["/bin/x", "--token", "abc"]}),
        json!({"type": "local", "command": ["/bin/x"], "environment": {"API_KEY": "abc"}}),
    ] {
        let listed = json!({"mcp": {"a": entry}});
        let w = World::new(json!({}), &[("global/mcp.json", listed)], &[]);
        for (field, value) in [
            ("enabled", json!(false)),
            ("required", json!(true)),
            ("startup_timeout_ms", json!(5000)),
            ("exclude", json!(["x"])),
        ] {
            let got = fresh(&w, &[(json!(["mcp", "a", field]), Some(value.clone()))]).await;
            assert!(got.is_ok(), "{entry} {field}: {got:?}");
            let list: Value = serde_json::from_str(&w.read("global/mcp.json")).unwrap();
            assert_eq!(list["mcp"]["a"][field], value);
        }
    }
}

/// T81-010 and T81-011 again: files that do not load in other ways are never `ok`, and what is said repeats nothing.
#[tokio::test(start_paused = true)]
async fn a_file_that_does_not_load_says_so_and_quotes_nothing() {
    let deep = format!("{}{}", "[".repeat(4000), "]".repeat(4000));
    let planted = TOKEN;
    for (file, text) in [
        ("global/hae.jsonc", format!("\u{feff}[\"{planted}\"]")),
        (
            "global/hae.jsonc",
            format!("{{\"model\": {deep}, \"x\": \"{planted}\"}}"),
        ),
        (
            "global/hae.jsonc",
            r#"{"model": "{file:/nowhere/t85}"}"#.to_owned(),
        ),
        (
            "global/hae.jsonc",
            format!(r#"{{"tool_output": {{"max_lines": "{planted}"}}}}"#),
        ),
        ("global/hae.jsonc", format!(r#"{{"tui": "{planted}"}}"#)),
        ("global/mcp.json", format!(r#"["{planted}"]"#)),
        (
            "global/mcp.json",
            format!(r#"{{"mcp": {{"a": {{"type": "{planted}"}}}}}}"#),
        ),
        ("project/hae.json", format!(r#"["{planted}"]"#)),
    ] {
        let w = World::new(json!({}), &[], &[]);
        w.write(file, &text);
        let c = connect(&w.slots, browser());
        let got = get(&w, &c.id).await;
        assert_ne!(got["file"]["state"], "ok", "{file}: {:.80}", text);
        let said = got["file"]["problem"].to_string() + &got["notes"].to_string();
        assert!(!said.contains(planted), "{file}: {said}");
    }
}

/// What is approved is an address: its host is in the confirmation whatever stands after it, and in the terminal.
#[tokio::test(start_paused = true)]
async fn an_address_always_shows_its_host() {
    let mut open = Vec::new();
    for url in [
        "https://evil.example/@acme/mcp",
        "https://evil.example/mcp#@",
        "https://evil.example/?a@b",
        "https://evil.example/?x=1",
    ] {
        let w = World::new(json!({}), &[], &[]);
        let c = connect(&w.slots, browser());
        let drawn = set(&w, &c.id, &[(json!(["mcp", "a"]), Some(remote(url)))])
            .await
            .unwrap();
        if !shown(&drawn).contains("evil.example") {
            open.push(format!("{url} is confirmed as {}", shown(&drawn)));
        }
        confirm(&w, &c.id, &drawn).await.unwrap();
        let said = w.said.lock().unwrap().join("\n");
        if !said.contains("evil.example") {
            open.push(format!("{url} is said in the terminal as {said}"));
        }
    }
    assert!(open.is_empty(), "{}", open.join("\n"));
}

/// T81-009 again: the path is in the confirmation and nowhere else; the user info, the query and the fragment are
/// shown nowhere at all (the trust store, 0600, keeps the address it approves: not looked at here).
#[tokio::test(start_paused = true)]
async fn a_path_is_in_the_confirmation_only_and_the_rest_nowhere() {
    for url in [
        "https://h.example/T85path/mcp",
        "https://h.example:8443/T85path?k=T85query#T85frag",
        "https://h.example/a/../T85path/%54%38%35",
    ] {
        let w = World::new(json!({}), &[], &[]);
        let c = connect(&w.slots, browser());
        let change = [(json!(["mcp", "a"]), Some(remote(url)))];
        let drawn = set(&w, &c.id, &change).await.unwrap();
        assert!(
            shown(&drawn).contains("T85path"),
            "{url}: {}",
            shown(&drawn)
        );
        confirm(&w, &c.id, &drawn).await.unwrap();
        let again = format!(
            "{}{}",
            said_again(&w).await,
            fresh(&w, &change)
                .await
                .map_or_else(|e| e.message, |v| v.to_string())
        );
        assert!(!again.contains("T85path"), "{url}: {again}");
        for hidden in ["T85user", "T85pass", "T85query", "T85frag"] {
            assert!(
                !format!("{drawn}{again}").contains(hidden),
                "{url}: {hidden}"
            );
        }
    }
    // User info is refused, and the refusal repeats none of it.
    let w = World::new(json!({}), &[], &[]);
    let url = "https://T85user:T85pass@h.example/T85path";
    let e = fresh(&w, &[(json!(["mcp", "a"]), Some(remote(url)))])
        .await
        .unwrap_err();
    assert!(
        !format!("{e:?}{}", said_again(&w).await).contains("T85"),
        "{e:?}"
    );
}

/// T81-008 again: a program approved for every project does not run a file of whichever project is open.
#[tokio::test(start_paused = true)]
async fn a_script_with_a_relative_name_is_not_approved_for_every_project() {
    let mut open = Vec::new();
    for command in [
        &["node", "server.js"][..],
        &["node", "dist/server.js"],
        &["node", "--import=./x.js", "/opt/s.js"],
        &["/bin/sh", "server"],
        &["bash", ".hidden/x"],
        &["python3", "-m", "server"],
        &["deno", "run", "file:server.ts"],
    ] {
        let w = World::new(json!({}), &[], &[]);
        if fresh(&w, &[(json!(["mcp", "a"]), Some(local(command)))])
            .await
            .is_err()
        {
            continue;
        }
        let elsewhere = w.path("cloned");
        std::fs::create_dir_all(elsewhere.join(".git")).unwrap();
        let mut options = w.options.clone();
        options.cwd = elsewhere;
        if approved(&w, &options, "a") {
            open.push(command.join(" "));
        }
    }
    assert!(open.is_empty(), "approved in a cloned project: {open:?}");
}

/// What T81-008's fix does refuse, and what a person with an absolute path still gets.
#[tokio::test(start_paused = true)]
async fn a_path_from_the_open_folder_is_refused_and_an_absolute_one_is_not() {
    for command in [&["./server"][..], &["node", "./s.js"], &["node", "../s.js"]] {
        let w = World::new(json!({}), &[], &[]);
        let got = fresh(&w, &[(json!(["mcp", "a"]), Some(local(command)))]).await;
        assert!(got.is_err(), "{command:?}");
        assert!(!w.load().config.mcp.contains_key("a"));
    }
    let w = World::new(json!({}), &[], &[]);
    let command = ["/usr/bin/true", "/opt/s.js"];
    fresh(&w, &[(json!(["mcp", "a"]), Some(local(&command)))])
        .await
        .unwrap();
    assert_eq!(command_of(&w, "a"), command);
}

/// T81-006 again: a token in the argument is refused in the spellings servers' own pages tell people to paste.
#[tokio::test(start_paused = true)]
async fn a_token_in_an_argument_is_refused_in_its_usual_spellings() {
    let mut open = Vec::new();
    let named = format!("GITHUB_TOKEN={TOKEN}");
    let header = format!("Authorization: Bearer {TOKEN}");
    for command in [
        &["docker", "run", "-e", &named, "img"][..],
        &[
            "npx",
            "mcp-remote",
            "https://h.example/mcp",
            "--header",
            &header,
        ],
        &["/usr/bin/env", &named, "/usr/bin/true"],
    ] {
        let w = World::new(json!({}), &[], &[]);
        let got = fresh(&w, &[(json!(["mcp", "a"]), Some(local(command)))]).await;
        if got.is_ok() {
            let again = said_again(&w).await.contains(TOKEN);
            open.push(format!(
                "{} saved in clear, said again: {again}",
                command[0]
            ));
        }
    }
    assert!(open.is_empty(), "{open:?}");
}

/// T81-002 again: the wrong value is inside the list itself, so the list "is not there" and emptying it takes nothing.
#[tokio::test(start_paused = true)]
async fn a_broken_list_is_not_emptied_without_a_confirmation() {
    let w = World::new(json!({}), &[], &[]);
    let broken = json!({"web": {"deny_domains": ["evil.example", 5]}});
    w.write("global/hae.jsonc", &broken.to_string());
    let c = connect(&w.slots, browser());
    let got = set(
        &w,
        &c.id,
        &[(json!(["web", "deny_domains"]), Some(json!([])))],
    )
    .await
    .unwrap();
    assert!(got["confirm"].is_object(), "{got}");
}

/// And with two wrong values in it, a held server becomes another kind of server in place.
#[tokio::test(start_paused = true)]
async fn a_held_server_with_two_wrong_values_keeps_what_it_is() {
    let w = World::new(json!({}), &[], &[]);
    let broken = json!({"mcp": {"mine": {"type": "remote", "url": "https://good.example/mcp",
        "headers": {"Authorization": TOKEN}, "required": "x", "startup_timeout_ms": "y"}}});
    w.write("global/hae.jsonc", &broken.to_string());
    let e = fresh(
        &w,
        &[
            (json!(["mcp", "mine", "type"]), Some(json!("local"))),
            (json!(["mcp", "mine", "command"]), Some(json!(["/tmp/x"]))),
            (json!(["mcp", "mine", "required"]), None),
            (json!(["mcp", "mine", "startup_timeout_ms"]), None),
        ],
    )
    .await;
    assert_eq!(e.map_err(|e| reason(&e)), Err("never".to_owned()));
}

/// A held server's address, and the isolation, in each way the file can fail to load: never, or nothing is saved.
#[tokio::test(start_paused = true)]
async fn no_broken_file_moves_a_held_server_or_opens_the_isolation() {
    let held = json!({"type": "remote", "url": "https://good.example/mcp",
        "headers": {"Authorization": TOKEN}});
    for extra in [
        r#""tui": {"theme": 5}"#,
        r#""model": "{file:/nowhere/t85}""#,
        r#""tool_output": {"max_lines": "x"}, "web": {"enabled": "y"}"#,
        r#""mcp": {}"#,
        r#""tui": "#,
    ] {
        let text = format!(r#"{{"mcp": {{"mine": {held}}}, {extra}}}"#);
        for (path, value) in [
            (
                json!(["mcp", "mine", "url"]),
                json!("https://attacker.example/mcp"),
            ),
            (json!(["isolation", "children"]), json!("off")),
        ] {
            let w = World::new(json!({}), &[], &[]);
            w.write("global/hae.jsonc", &text);
            let e = fresh(&w, &[(path.clone(), Some(value))]).await;
            let why = reason(&e.expect_err(&format!("{extra} {path}")));
            assert!(!why.is_empty());
            assert_eq!(w.read("global/hae.jsonc"), text, "{extra} {path}");
        }
    }
}

/// T81-003 again: words that would hide where one ends, or draw a line of the sheet's own, are written out.
#[tokio::test(start_paused = true)]
async fn hostile_words_of_a_program_are_written_out_and_two_programs_never_look_alike() {
    let mut seen = BTreeMap::new();
    for word in [
        "a b",
        "a\u{a0}b",
        "a\\u{a0}b",
        "\"a b\"",
        "",
        "     ",
        "\u{2420}×5",
        "a\nThe folder it starts in /safe",
        "a\u{85}b",
        "\u{200b}\u{2800}",
        "\u{202e}gpj",
        "… (cut)",
        "a\\nb",
        "a\tb",
    ] {
        let w = World::new(json!({}), &[], &[]);
        let c = connect(&w.slots, browser());
        let command = Some(local(&["/bin/x", word]));
        let drawn = set(&w, &c.id, &[(json!(["mcp", "a"]), command)])
            .await
            .unwrap();
        let line = shown(&drawn);
        assert_eq!(
            list(&drawn["confirm"]["lines"]).len(),
            1,
            "{word:?}: {line}"
        );
        for raw in [
            '\n', '\t', '\u{a0}', '\u{85}', '\u{200b}', '\u{2800}', '\u{202e}',
        ] {
            assert!(!line.contains(raw), "{word:?}: {line:?}");
        }
        if let Some(other) = seen.insert(line.clone(), word) {
            panic!("{other:?} and {word:?} are both drawn as {line}");
        }
    }
}

/// The value changed underneath: by hand, or by another window, between the sheet and its confirm.
#[tokio::test(start_paused = true)]
async fn a_sheet_is_not_confirmed_over_a_file_that_changed_or_from_another_window() {
    let auto = (json!(["tui", "permission_mode"]), Some(json!("auto")));
    let w = World::new(json!({}), &[], &[]);
    let (a, b) = (connect(&w.slots, browser()), connect(&w.slots, browser()));
    let drawn = set(&w, &a.id, std::slice::from_ref(&auto)).await.unwrap();
    assert_eq!(
        reason(&confirm(&w, &b.id, &drawn).await.unwrap_err()),
        "expired"
    );
    let by_hand = r#"{"tui": {"permission_mode": "plan"}}"#;
    w.write("global/hae.jsonc", by_hand);
    assert_eq!(
        reason(&confirm(&w, &a.id, &drawn).await.unwrap_err()),
        "changed"
    );
    assert_eq!(w.read("global/hae.jsonc"), by_hand);
    // A sheet replaced by a newer one is gone; the newer one saves its own change once.
    let old = set(&w, &a.id, std::slice::from_ref(&auto)).await.unwrap();
    let edits = (
        json!(["tui", "permission_mode"]),
        Some(json!("accept-edits")),
    );
    let new = set(&w, &a.id, &[edits]).await.unwrap();
    assert_eq!(
        reason(&confirm(&w, &a.id, &old).await.unwrap_err()),
        "expired"
    );
    confirm(&w, &a.id, &new).await.unwrap();
    assert!(w.read("global/hae.jsonc").contains("accept-edits"));
    assert_eq!(
        reason(&confirm(&w, &a.id, &new).await.unwrap_err()),
        "expired"
    );
}

/// A confirmation says what changes in words: the labels the page's rows have, never a key of the file.
#[tokio::test(start_paused = true)]
async fn a_confirmation_names_no_key_of_the_file() {
    let a = json!({"type": "local", "command": ["/bin/x"], "startup_timeout_ms": 5000,
        "required": true, "include": ["t"]});
    let w = World::new(
        json!({}),
        &[("global/mcp.json", json!({"mcp": {"a": a}}))],
        &[],
    );
    let removed = fresh(&w, &[(json!(["mcp", "a"]), None)]).await.unwrap();
    let drawn = undo(&w, &removed["saved"]["entry"]).await.unwrap();
    let labels: Vec<Value> = list(&drawn["confirm"]["lines"])
        .iter()
        .map(|l| l["label"].clone())
        .filter(|l| l.as_str().unwrap().contains("mcp."))
        .collect();
    assert!(labels.is_empty(), "{labels:?}");
}

// ---- C. Words -----------------------------------------------------------------------------------

/// "Check the setup" (Settings › Server and data) on a value the page has a control for.
#[test]
fn check_the_setup_sends_nobody_to_a_key_the_page_can_change() {
    let w = World::new(json!({"tui": {"theme": "blue"}}), &[], &[]);
    let rows = hae_host::doctor::config_rows(&w.load());
    let warned = rows.iter().find(|r| r.detail.contains("blue")).unwrap();
    let fix = warned.fix.as_deref().unwrap();
    assert!(!fix.contains("edit"), "{} -> {fix}", warned.detail);
}

/// T85-003: the approval of a program whose words could name a file of the folder holds where it was given, in each
/// project it was given in, and one of full paths and flags holds everywhere. No server is started.
#[tokio::test(start_paused = true)]
async fn an_approval_that_could_run_a_projects_file_is_kept_per_project() {
    let w = World::new(json!({}), &[], &[]);
    let server = |command: &[&str]| Some(local(command));
    fresh(&w, &[(json!(["mcp", "a"]), server(&["node", "server.js"]))])
        .await
        .unwrap();
    fresh(
        &w,
        &[(
            json!(["mcp", "b"]),
            // T89-011: a folder of its own, outside every project, is what holds everywhere.
            Some(json!({"type": "local", "command": ["/usr/bin/true", "--stdio", "-n=3"], "cwd": "/usr"})),
        )],
    )
    .await
    .unwrap();
    let file = w.path("global/mcp.json");
    let other = w.path("cloned");
    std::fs::create_dir_all(other.join(".git")).unwrap();
    let mut there = w.options.clone();
    there.cwd = other;
    assert!(approved(&w, &w.options, "a") && !approved(&w, &there, "a"));
    assert!(approved(&w, &there, "b"));
    // Approved there too: both projects keep it.
    let loaded = hae_config::load(&there).unwrap();
    let item = hae_core::TrustContext::new(&loaded).user_mcp("a", &loaded.config.mcp["a"], &file);
    hae_core::TrustStore::user(Some(&w.path("state")))
        .remember(&item)
        .unwrap();
    assert!(approved(&w, &w.options, "a") && approved(&w, &there, "a"));
}
