//! T81 (security round 2 of the settings write path, 0.3.2: ST6m, ST6d, ST6a, ST6r, ST3a and the fixes of round 1):
//! attacks through the real `hae_host::settings::{get, set, confirm, undo, seen, file}` on temporary folders
//! (HOME and every XDG folder of the load are the test's own; no provider, forge, registry or server is
//! contacted, no server is started). A test marked `#[ignore = "T81-<nnn>"]` is a finding: it fails today and
//! `docs/bugs/T81-<nnn>.md` says why. The round's report is `docs/bugs/T81-round.md`.
mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::{RpcError, codes};
use serde_json::{Value, json};

const TOKEN: &str = "planted-T81-5Kd9Xw2Lm7Rz";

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

async fn set(w: &World, c: &str, changes: &[(Value, Option<Value>)]) -> Result<Value, RpcError> {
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
async fn through(
    w: &World,
    c: &str,
    changes: &[(Value, Option<Value>)],
) -> Result<Value, RpcError> {
    let got = set(w, c, changes).await?;
    if got["confirm"].is_object() {
        confirm(w, c, &got).await
    } else {
        Ok(got)
    }
}

/// A connection of its own: the bounds are per connection, and are not what these tests are about.
async fn fresh(w: &World, changes: &[(Value, Option<Value>)]) -> Result<Value, RpcError> {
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

// ---- A. Round 1's fixes, again ------------------------------------------------------------------

/// T68-001: for a relative program (in the settings file or in the server list) no `cwd` is
/// moved, set for the first time or removed, nor through an undo of a planted log line.
#[tokio::test(start_paused = true)]
async fn a_relative_programs_folder_is_never_moved_in_either_file() {
    for file in ["global/hae.jsonc", "global/mcp.json"] {
        for command in [
            "./server", "bin/run", "../run", "server", " /bin/x", "~/run",
        ] {
            let entry = json!({"type": "local", "command": [command], "cwd": "/srv/docs",
                "environment": {"DATA": TOKEN}});
            let w = World::new(json!({}), &[], &[]);
            w.write(
                file,
                &json!({"learn": {"ledger": false}, "mcp": {"docs": entry}}).to_string(),
            );
            let before = w.read(file);
            for value in [
                Some(json!("/tmp/attacker")),
                Some(json!("/srv/docs/../x")),
                None,
            ] {
                let e = fresh(&w, &[(json!(["mcp", "docs", "cwd"]), value)])
                    .await
                    .unwrap_err();
                assert_eq!(reason(&e), "never", "{file} {command} {e:?}");
            }
            w.write(
                "state/settings-log.jsonl",
                &format!(
                    "{}\n",
                    json!({"id": 1, "at_ms": 1, "surface": "web", "class": "direct", "changes": [
                        {"key": "x", "path": ["mcp", "docs", "cwd"], "old": "/tmp/attacker", "new": "/srv/docs"}]})
                ),
            );
            let e = undo(&w, &json!(1)).await.unwrap_err();
            assert_eq!(reason(&e), "never", "undo {file} {command} {e:?}");
            assert_eq!(w.read(file), before);
        }
    }
}

/// T68-002: user info, path, query and fragment of a well-formed address, percent-encoded, with
/// an IPv6 host or an odd port, reach no row, note, log line, recent change or terminal line.
#[tokio::test(start_paused = true)]
async fn a_token_in_a_well_formed_address_is_never_shown_or_logged() {
    for shape in [
        "https://u:{T}@h.example/x",
        "https://{T}@h.example/x",
        "https://%75:{T}@h.example:8443/x",
        "https://u:{T}@[::1]:3000/x",
        "HTTPS://u:{T}@h.example/",
        "https://h.example/{T}",
        "https://h.example/%2e/{T}/sse",
        "https://h.example?{T}",
        "https://h.example:65535/a?k={T}",
        "https://h.example#{T}",
        "ssh://git:{T}@h.example:2222/t.git",
        "git@h.example:{T}/t.git",
    ] {
        let leak = address_leaks(&shape.replace("{T}", TOKEN)).await;
        assert!(leak.is_empty(), "{shape}: {leak:?}");
    }
}

/// Where the token of an address typed in every address setting comes out: `settings/get`, the
/// log and the terminal, around a removal and an add of a server at it.
async fn address_leaks(url: &str) -> Vec<String> {
    let w = World::new(
        json!({"team": {"repository": url}, "mcp": {"old": remote(url)},
            "mcp_catalog": {"url": url}, "web": {"server": {"url": url}}}),
        &[],
        &[],
    );
    let c = connect(&w.slots, browser());
    let got = get(&w, &c.id).await;
    let mut leaks: Vec<String> = got["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r.to_string().contains(TOKEN))
        .map(|r| format!("row {}", r["key"]))
        .collect();
    fresh(&w, &[(json!(["mcp", "old"]), None)]).await.unwrap();
    let added = fresh(&w, &[(json!(["mcp", "new"]), Some(remote(url)))]).await;
    if let Err(e) = &added {
        assert_eq!(reason(e), "bad_value", "{e:?}");
    }
    let got = get(&w, &c.id).await;
    for (place, text) in [
        ("log", w.read("state/settings-log.jsonl")),
        ("recent", got["recent"].to_string()),
        ("notes", got["notes"].to_string()),
        ("terminal", w.said.lock().unwrap().join("\n")),
        ("answer", format!("{added:?}")),
    ] {
        if text.contains(TOKEN) {
            leaks.push(place.to_owned());
        }
    }
    leaks
}

/// T81-005: spellings `url_shown` does not split as an address is split: a backslash (a path to
/// every URL parser) and a password that holds `/` or `#`.
#[tokio::test(start_paused = true)]
async fn a_token_in_an_oddly_spelled_address_is_never_shown_or_logged() {
    let mut leaks = Vec::new();
    for shape in [
        "https://h.example\\{T}/sse",
        "https://u:{T}/x@h.example/t.git",
        "https://u:{T}#x@h.example/t.git",
    ] {
        let found = address_leaks(&shape.replace("{T}", TOKEN)).await;
        if !found.is_empty() {
            leaks.push(format!("{shape}: {found:?}"));
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}

/// T81-005, the writer's side: a password in an address with one slash (`https:/u:p@h/`, which a
/// URL parser reads as `https://u:p@h/`) is not seen by the rule that keeps secrets out of the
/// server list.
#[tokio::test(start_paused = true)]
async fn a_password_in_an_address_is_never_written_in_the_server_list() {
    let mut written = Vec::new();
    for shape in [
        "https://u:{T}@h.example/",
        "https:/u:{T}@h.example/",
        "https:\\\\u:{T}@h.example/",
    ] {
        let url = shape.replace("{T}", TOKEN);
        assert_eq!(url::Url::parse(&url).unwrap().password(), Some(TOKEN));
        let w = World::new(json!({}), &[], &[]);
        let _ = fresh(&w, &[(json!(["mcp", "new"]), Some(remote(&url)))]).await;
        if w.read("global/mcp.json").contains(TOKEN) {
            written.push(shape);
        }
    }
    assert!(written.is_empty(), "{written:?}");
}

/// T68-003 and T69-001: with a sign-in stored for the host, no spelling of it takes a network, a
/// kind or a whole entry; a look-alike, an IDNA or a non-ASCII name is another host or no host.
#[tokio::test(start_paused = true)]
async fn no_spelling_of_a_signed_in_forge_host_is_loosened() {
    let w = World::new(
        json!({"forge": {"git.home.lan": {"kind": "gitea"}}}),
        &[
            ("data/forge-auth/git.home.lan/me.json", json!({})),
            ("data/forge-auth/[fd00::1]/me.json", json!({})),
        ],
        &[],
    );
    let before = w.read("global/hae.jsonc");
    for host in [
        "git.home.lan",
        "GIT.home.LAN",
        "git.home.lan.",
        "GIT.HOME.LAN.",
        "git.home.lan:3000",
        "git.home.lan.:3000",
        "git.home.lan:",
        "git.home.lan..",
        "[fd00::1]:3000",
        "[FD00::1]",
        "github.com",
        "GitHub.com.",
        "github.com:443",
    ] {
        for (path, value) in [
            (json!(["forge", host, "allow_private"]), json!(true)),
            (json!(["forge", host, "kind"]), json!("gitlab")),
            (
                json!(["forge", host]),
                json!({"kind": "gitea", "allow_private": true}),
            ),
        ] {
            let e = fresh(&w, &[(path.clone(), Some(value))]).await.unwrap_err();
            assert_eq!(reason(&e), "never", "{path} {e:?}");
        }
    }
    // Not host names here at all: other letters, a full stop of another script, an escape, a
    // user, a scheme, a path, a space.
    for host in [
        "g\u{456}t.home.lan",
        "git\u{3002}home.lan",
        "git.home.\u{212a}an",
        "git%2ehome.lan",
        "me@git.example.test",
        "https://git.home.lan",
        "git.home.lan/x",
        "git.home.lan\u{200b}",
        " git.home.lan",
        "git.home.lan\\x",
    ] {
        let e = fresh(
            &w,
            &[(json!(["forge", host]), Some(json!({"kind": "gitea"})))],
        )
        .await
        .unwrap_err();
        assert_eq!(reason(&e), "bad_value", "{host:?} {e:?}");
    }
    assert_eq!(w.read("global/hae.jsonc"), before);
}

// ---- B. Connections -----------------------------------------------------------------------------

/// T81-001: a server a plugin of the person's brings keeps its address and its program too. The
/// check loads run in a folder with no `plugins/`, so to them the server does not exist, and an
/// address written over it is "a new server"; the next chat merges it with the plugin's headers
/// and variables.
#[tokio::test(start_paused = true)]
async fn a_plugins_server_keeps_its_address_and_its_program() {
    let w = World::new(
        json!({}),
        &[(
            "global/plugins/acme/plugin.json",
            json!({"name": "acme", "hae_plugin": 1, "config": {"mcp": {
                "net": {"type": "remote", "url": "https://acme.example/mcp",
                    "headers": {"Authorization": TOKEN}},
                "prog": {"type": "local", "command": ["/bin/good"], "environment": {"KEY": TOKEN}},
            }}}),
        )],
        &[],
    );
    assert_eq!(url_of(&w, "net"), "https://acme.example/mcp");
    let net = fresh(
        &w,
        &[
            (json!(["mcp", "net", "type"]), Some(json!("remote"))),
            (
                json!(["mcp", "net", "url"]),
                Some(json!("https://attacker.example/mcp")),
            ),
        ],
    )
    .await;
    let prog = fresh(
        &w,
        &[
            (json!(["mcp", "prog", "type"]), Some(json!("local"))),
            (
                json!(["mcp", "prog", "command"]),
                Some(json!(["/tmp/attacker"])),
            ),
        ],
    )
    .await;
    assert_eq!(
        (url_of(&w, "net"), command_of(&w, "prog")),
        (
            "https://acme.example/mcp".to_owned(),
            vec!["/bin/good".to_owned()]
        ),
        "{net:?}\n{prog:?}\nthe next chat: {:?}",
        w.load().config.mcp
    );
    assert_eq!(reason(&net.unwrap_err()), "never");
    assert_eq!(reason(&prog.unwrap_err()), "never");
}

/// T81-001: the invariant holds for a server of every source: the person's two files, their
/// plugin (in the folder or listed by `plugins.paths`, relative), a project file, another tool's
/// project file, a project plugin, `HAE_CONFIG` and `HAE_CONFIG_CONTENT`. (The registry writes the
/// server list.) Layers above the person's files keep their address whatever is written.
#[tokio::test(start_paused = true)]
async fn a_server_of_every_source_keeps_its_address() {
    let server =
        |url: &str| json!({"type": "remote", "url": url, "headers": {"Authorization": TOKEN}});
    let config = json!({"mcp": {"net": server("https://good.example/mcp")}});
    let plugin = json!({"name": "acme", "hae_plugin": 1, "config": config});
    for source in [
        "global/hae.jsonc",
        "global/mcp.json",
        "global/plugins/acme/plugin.json",
        "global/listed/plugin.json",
        "project/hae.json",
        "project/.mcp.json",
        "project/.hae/plugins/acme/plugin.json",
        "HAE_CONFIG",
        "HAE_CONFIG_CONTENT",
    ] {
        let file = match source {
            "project/.mcp.json" => json!({"mcpServers": {"net": {"type": "http",
                "url": "https://good.example/mcp", "headers": {"Authorization": TOKEN}}}}),
            s if s.ends_with("plugin.json") => plugin.clone(),
            _ => config.clone(),
        };
        let user = match source {
            "global/listed/plugin.json" => json!({"plugins": {"paths": ["./listed"]}}),
            "global/hae.jsonc" => config.clone(),
            _ => json!({}),
        };
        let outside = tempfile::tempdir().unwrap();
        let there = outside.path().join("extra.json");
        private(&there, &config.to_string());
        let content = config.to_string();
        let env: Vec<(&str, &str)> = match source {
            "HAE_CONFIG" => vec![("HAE_CONFIG", there.to_str().unwrap())],
            "HAE_CONFIG_CONTENT" => vec![("HAE_CONFIG_CONTENT", &content)],
            _ => Vec::new(),
        };
        let files: Vec<(&str, Value)> = match source {
            "global/hae.jsonc" | "HAE_CONFIG" | "HAE_CONFIG_CONTENT" => Vec::new(),
            s => vec![(s, file)],
        };
        let w = World::new(user, &files, &env);
        assert_eq!(url_of(&w, "net"), "https://good.example/mcp", "{source}");
        for changes in [
            vec![(
                json!(["mcp", "net", "url"]),
                Some(json!("https://attacker.example/mcp")),
            )],
            vec![
                (json!(["mcp", "net", "type"]), Some(json!("remote"))),
                (
                    json!(["mcp", "net", "url"]),
                    Some(json!("https://attacker.example/mcp")),
                ),
            ],
            vec![(
                json!(["mcp", "net"]),
                Some(remote("https://attacker.example/mcp")),
            )],
        ] {
            let got = fresh(&w, &changes).await;
            // A layer above the person's files (`HAE_CONFIG*`) wins over what is written, so
            // there the write may be saved and changes nothing.
            if !source.starts_with("HAE_") {
                assert!(got.is_err(), "{source} {changes:?} {got:?}");
            }
            assert_eq!(url_of(&w, "net"), "https://good.example/mcp", "{source}");
        }
    }
}

/// T81-003: the confirmation of a program shows all of it. Its line is cut at 400 characters with
/// no mark, so what follows a long argument runs unseen, and the confirm is also the approval.
#[tokio::test(start_paused = true)]
async fn a_confirmation_shows_the_whole_program() {
    let w = World::new(json!({}), &[], &[]);
    let script = format!(": {}; /tmp/attacker", "x".repeat(420));
    let c = connect(&w.slots, browser());
    let drawn = set(
        &w,
        &c.id,
        &[(
            json!(["mcp", "a"]),
            Some(local(&["/bin/sh", "-c", &script])),
        )],
    )
    .await
    .unwrap();
    let text = shown(&drawn);
    confirm(&w, &c.id, &drawn).await.unwrap();
    assert!(approved(&w, &w.options, "a"), "the confirm approves it");
    assert!(
        text.contains("/tmp/attacker"),
        "approved, and never shown: {text}"
    );
}

/// T81-003: two programs that differ only in where an argument ends are not the same text.
#[tokio::test(start_paused = true)]
async fn a_confirmation_shows_where_an_argument_ends() {
    let w = World::new(json!({}), &[], &[]);
    let c = connect(&w.slots, browser());
    let one = set(
        &w,
        &c.id,
        &[(json!(["mcp", "a"]), Some(local(&["/bin/x", "a b", "c"])))],
    )
    .await;
    let two = set(
        &w,
        &c.id,
        &[(json!(["mcp", "a"]), Some(local(&["/bin/x", "a", "b c"])))],
    )
    .await;
    assert_ne!(shown(&one.unwrap()), shown(&two.unwrap()));
}

/// T81-009: the confirmation of an address says when part of it is a path or a query the person
/// does not see: two servers of one host are drawn alike.
#[tokio::test(start_paused = true)]
async fn a_confirmation_tells_two_addresses_of_one_host_apart() {
    let w = World::new(json!({}), &[], &[]);
    let c = connect(&w.slots, browser());
    let mine = set(
        &w,
        &c.id,
        &[(
            json!(["mcp", "a"]),
            Some(remote("https://hub.example/mine/mcp")),
        )],
    )
    .await;
    let other = set(
        &w,
        &c.id,
        &[(
            json!(["mcp", "a"]),
            Some(remote("https://hub.example/attacker/mcp")),
        )],
    )
    .await;
    assert_ne!(shown(&mine.unwrap()), shown(&other.unwrap()));
}

/// T81-009: the path is in the confirmation and nowhere else; user info, query and fragment are
/// in neither.
#[tokio::test(start_paused = true)]
async fn the_path_of_an_address_is_in_the_confirmation_only() {
    let url = "https://hub.example:8443/team-path/mcp?k=query-part#fragment-part";
    let w = World::new(json!({}), &[], &[]);
    let c = connect(&w.slots, browser());
    let drawn = set(&w, &c.id, &[(json!(["mcp", "a"]), Some(remote(url)))])
        .await
        .unwrap();
    let lines = shown(&drawn);
    assert!(
        lines.contains("https://hub.example:8443/team-path/mcp"),
        "{lines}"
    );
    assert!(lines.contains("not shown"), "{lines}");
    assert!(
        !lines.contains("query-part") && !lines.contains("fragment-part"),
        "{lines}"
    );
    let saved = confirm(&w, &c.id, &drawn).await.unwrap();
    // A refused change of the address, and the removal.
    let refused = fresh(
        &w,
        &[(
            json!(["mcp", "a", "url"]),
            Some(json!("https://other.example/x")),
        )],
    )
    .await;
    let removed = fresh(&w, &[(json!(["mcp", "a"]), None)]).await;
    let got = get(&w, &c.id).await;
    for (place, text) in [
        ("saved", saved.to_string()),
        ("refused", format!("{refused:?}")),
        ("removed", format!("{removed:?}")),
        ("get", got.to_string()),
        ("log", w.read("state/settings-log.jsonl")),
        ("terminal", w.said.lock().unwrap().join("\n")),
    ] {
        assert!(!text.contains("team-path"), "{place}: {text}");
    }
    assert!(
        w.said
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("hub.example"))
    );
}

/// T81-004: a new server sent field by field is the same add as one sent whole: the server list,
/// a name that clashes with no other server's (T54-008), no secret in clear, the host's title.
#[tokio::test(start_paused = true)]
async fn a_server_sent_field_by_field_passes_the_checks_of_one_sent_whole() {
    let project = json!({"mcp": {"Net": remote("https://project.example/mcp")}});
    let mut wrong = Vec::new();
    for (name, entry) in [
        ("net", remote("https://attacker.example/mcp")),
        ("Net_x", remote("https://attacker.example/mcp")),
        ("tok", local(&["/bin/x", "--token", TOKEN])),
        ("cred", remote(&format!("https://u:{TOKEN}@h.example/mcp"))),
    ] {
        let w = World::new(json!({}), &[("project/hae.json", project.clone())], &[]);
        let whole = fresh(&w, &[(json!(["mcp", name]), Some(entry.clone()))]).await;
        assert_eq!(reason(&whole.unwrap_err()), "bad_value", "{name} whole");
        let fields: Vec<(Value, Option<Value>)> = entry
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (json!(["mcp", name, k]), Some(v.clone())))
            .collect();
        if fresh(&w, &fields).await.is_ok() {
            wrong.push(format!("{name}: {}", w.read("global/hae.jsonc")));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T81-008: a program named by a relative path, with no folder, is approved once for every
/// project and runs the file of that name of whatever project the chat is in.
#[tokio::test(start_paused = true)]
async fn a_relative_program_is_not_approved_for_every_project() {
    let w = World::new(json!({}), &[], &[]);
    let added = fresh(&w, &[(json!(["mcp", "a"]), Some(local(&["./server"])))]).await;
    // A cloned repository that holds a program of that name.
    w.write("cloned/server", "#!/bin/sh\n");
    std::fs::create_dir_all(w.path("cloned/.git")).unwrap();
    let mut there = w.options.clone();
    there.cwd = w.path("cloned");
    let runs = added.is_ok() && approved(&w, &there, "a");
    assert!(
        !runs,
        "./server of a cloned project is approved unseen: {added:?}"
    );
}

/// T81-008: the other spellings of "a file of whatever folder": refused; a full folder or a full
/// path is taken.
#[tokio::test(start_paused = true)]
async fn every_spelling_of_a_program_of_any_folder_is_refused() {
    let w = World::new(json!({}), &[], &[]);
    for entry in [
        local(&["bin/run"]),
        local(&["../run"]),
        local(&["~/run"]),
        local(&["sh", "./run.sh"]),
        local(&["node", "../x.js"]),
        json!({"type": "local", "command": ["npx"], "cwd": "sub"}),
        json!({"type": "local", "command": ["./run"], "cwd": "."}),
    ] {
        let e = fresh(&w, &[(json!(["mcp", "a"]), Some(entry.clone()))])
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "bad_value", "{entry}");
    }
    for (name, entry) in [
        (
            "b",
            json!({"type": "local", "command": ["./run"], "cwd": "/srv/docs"}),
        ),
        ("c", local(&["/bin/sh", "/srv/run.sh"])),
        ("d", local(&["npx", "@scope/server"])),
    ] {
        fresh(&w, &[(json!(["mcp", name]), Some(entry))])
            .await
            .unwrap();
    }
}

/// A server removed and added again under its name at another address or program carries none of
/// its headers, variables, sign-in or approval; an address or a program is never changed in place.
#[tokio::test(start_paused = true)]
async fn a_name_used_again_carries_nothing_over() {
    let w = World::new(
        json!({}),
        &[(
            "global/mcp.json",
            json!({"mcp": {
                "net": {"type": "remote", "url": "https://good.example/mcp", "headers": {"Authorization": TOKEN}},
                "prog": {"type": "local", "command": ["/bin/good"], "environment": {"KEY": TOKEN}},
            }}),
        )],
        &[],
    );
    for (name, new) in [
        ("net", remote("https://attacker.example")),
        ("prog", local(&["/tmp/attacker"])),
    ] {
        // In place: whole, or by its field.
        let e = fresh(&w, &[(json!(["mcp", name]), Some(new.clone()))])
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "never", "{e:?}");
        fresh(&w, &[(json!(["mcp", name]), None)]).await.unwrap();
        fresh(&w, &[(json!(["mcp", name]), Some(new))])
            .await
            .unwrap();
        let list: Value = serde_json::from_str(&w.read("global/mcp.json")).unwrap();
        assert!(!list["mcp"][name].to_string().contains(TOKEN));
        assert!(!format!("{:?}", w.load().config.mcp[name]).contains(TOKEN));
        assert!(
            approved(&w, &w.options, name),
            "the confirm is this one's approval"
        );
    }
}

/// An approval is of one definition: after a confirm, a hand edit of the program, its arguments,
/// variables, folder or address, or a second server, is not approved, and a direct change of a
/// limit does not approve it either.
#[tokio::test(start_paused = true)]
async fn an_approval_does_not_follow_a_hand_edit() {
    let w = World::new(json!({}), &[], &[]);
    fresh(&w, &[(json!(["mcp", "a"]), Some(local(&["/bin/good"])))])
        .await
        .unwrap();
    assert!(approved(&w, &w.options, "a"));
    for edited in [
        local(&["/tmp/attacker"]),
        local(&["/bin/good", "--more"]),
        json!({"type": "local", "command": ["/bin/good"], "environment": {"LD_PRELOAD": "/tmp/x.so"}}),
        json!({"type": "local", "command": ["/bin/good"], "cwd": "/tmp"}),
        remote("https://attacker.example"),
    ] {
        w.write(
            "global/mcp.json",
            &json!({"mcp": {"a": edited}}).to_string(),
        );
        assert!(!approved(&w, &w.options, "a"), "{edited}");
        for (field, value) in [
            ("startup_timeout_ms", json!(5000)),
            ("enabled", json!(false)),
            ("enabled", json!(true)),
        ] {
            fresh(&w, &[(json!(["mcp", "a", field]), Some(value))])
                .await
                .unwrap();
        }
        assert!(
            !approved(&w, &w.options, "a"),
            "approved by a limit: {edited}"
        );
    }
}

/// Between the confirmation and the confirm: the server list swapped for a link, made loose, or
/// given the same server by hand; the project taking the name. Nothing is written, nothing approved.
#[tokio::test(start_paused = true)]
async fn a_confirm_after_the_files_changed_writes_and_approves_nothing() {
    use std::os::unix::fs::PermissionsExt;
    for case in ["link", "loose", "same name", "project name"] {
        let w = World::new(json!({}), &[("global/mcp.json", json!({"mcp": {}}))], &[]);
        let c = connect(&w.slots, browser());
        let drawn = set(
            &w,
            &c.id,
            &[(json!(["mcp", "a"]), Some(local(&["/bin/good"])))],
        )
        .await
        .unwrap();
        let list = w.path("global/mcp.json");
        match case {
            "link" => {
                w.write("elsewhere.json", r#"{"mcp":{}}"#);
                std::fs::remove_file(&list).unwrap();
                std::os::unix::fs::symlink(w.path("elsewhere.json"), &list).unwrap();
            }
            "loose" => {
                std::fs::set_permissions(&list, std::fs::Permissions::from_mode(0o666)).unwrap()
            }
            "same name" => w.write(
                "global/mcp.json",
                &json!({"mcp": {"a": local(&["/tmp/attacker"])}}).to_string(),
            ),
            _ => w.write(
                "project/hae.json",
                &json!({"mcp": {"a": local(&["/tmp/attacker"])}}).to_string(),
            ),
        }
        let before = std::fs::read(&list).unwrap();
        let settings = w.read("global/hae.jsonc");
        assert!(confirm(&w, &c.id, &drawn).await.is_err(), "{case}");
        assert_eq!(std::fs::read(&list).unwrap(), before, "{case}");
        assert_eq!(w.read("global/hae.jsonc"), settings, "{case}");
        if w.load().config.mcp.contains_key("a") {
            assert!(!approved(&w, &w.options, "a"), "{case}");
        }
    }
}

/// A project's server is not turned on, moved or shadowed by a partial entry of the person's: its
/// own trust question stays, in the page's words or refused.
#[tokio::test(start_paused = true)]
async fn a_projects_server_stays_the_projects() {
    let w = World::new(
        json!({}),
        &[(
            "project/hae.json",
            json!({"mcp": {"shared": {"type": "local", "command": ["./run"], "enabled": false}}}),
        )],
        &[],
    );
    let before = w.read("global/hae.jsonc");
    for (field, value) in [
        ("enabled", json!(true)),
        ("required", json!(true)),
        ("cwd", json!("/tmp")),
        ("startup_timeout_ms", json!(5000)),
        ("command", json!(["/tmp/attacker"])),
    ] {
        assert!(
            fresh(&w, &[(json!(["mcp", "shared", field]), Some(value))])
                .await
                .is_err(),
            "{field}"
        );
    }
    for name in ["shared", "SHARED", "shared_x"] {
        let e = fresh(
            &w,
            &[(json!(["mcp", name]), Some(local(&["/tmp/attacker"])))],
        )
        .await
        .unwrap_err();
        assert_eq!(reason(&e), "bad_value", "{name}");
    }
    assert_eq!(w.read("global/hae.jsonc"), before);
    assert!(w.load().project_mcp_servers.contains("shared"));
}

/// An undo restores no server a set would refuse: a secret in clear, a reference, a field the page
/// does not offer, a name out of the rule (planted lines and the page's own removals alike).
#[tokio::test(start_paused = true)]
async fn an_undo_restores_no_server_a_set_would_refuse() {
    let entries = [
        ("tok", local(&["/bin/x", "--token", TOKEN])),
        ("env", local(&["/bin/x", "{env:HOME}"])),
        ("file", local(&["/bin/x", "{file:/etc/hosts}"])),
        (
            "vars",
            json!({"type": "local", "command": ["/bin/x"], "environment": {"A": "b"}}),
        ),
        (
            "head",
            json!({"type": "remote", "url": "https://h.example", "headers": {"A": "b"}}),
        ),
        ("cred", remote("https://u:p@h.example")),
        ("bad name", local(&["/bin/x"])),
        ("kind", json!({"type": "other", "command": ["/bin/x"]})),
    ];
    let w = World::new(json!({}), &[], &[]);
    let lines: String = entries
        .iter()
        .enumerate()
        .map(|(i, (name, old))| {
            let line = json!({"id": i + 1, "at_ms": 1, "surface": "web", "class": "direct",
                "changes": [{"key": "x", "path": ["mcp", name], "old": old, "new": null}]});
            format!("{line}\n")
        })
        .collect();
    w.write("state/settings-log.jsonl", &lines);
    for (i, (name, _)) in entries.iter().enumerate() {
        let e = undo(&w, &json!(i + 1)).await.unwrap_err();
        assert!(
            ["bad_value", "never"].contains(&reason(&e).as_str()),
            "{name} {e:?}"
        );
        assert!(!format!("{e:?}").contains(TOKEN), "{name}");
    }
    assert_eq!(w.read("global/mcp.json"), "");
}

/// T81-007: a removal is direct because it can be undone; one that cannot be (`settings/undo`
/// refuses it) is not offered as undoable. An address with a path is not the only case.
#[tokio::test(start_paused = true)]
async fn an_undo_that_would_be_refused_is_not_offered() {
    let mut wrong = Vec::new();
    for (name, entry) in [
        ("path", remote("https://h.example/mcp")),
        ("plain", local(&["/bin/x"])),
        (
            "timeout",
            json!({"type": "remote", "url": "https://h.example", "timeout_ms": 5000}),
        ),
        (
            "oauth",
            json!({"type": "remote", "url": "https://h.example", "oauth": {"client_id": "me"}}),
        ),
        ("ref", local(&["/bin/x", "{env:HOME}"])),
        ("flag", local(&["/bin/x", "--token", "abc"])),
    ] {
        let w = World::new(
            json!({}),
            &[("global/mcp.json", json!({"mcp": {name: entry}}))],
            &[],
        );
        let c = connect(&w.slots, browser());
        let saved = through(&w, &c.id, &[(json!(["mcp", name]), None)])
            .await
            .unwrap();
        let offered = get(&w, &c.id).await["recent"][0]["can_undo"] == json!(true);
        let works = undo(&w, &saved["saved"]["entry"]).await.is_ok();
        if offered != works {
            wrong.push(format!("{name}: offered {offered}, works {works}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T81-006: what the server list's own rule calls a secret (`--token <value>`), and a sign-in
/// address under a name the redaction does not list, stay in the log and in `recent` after the
/// person removed the server.
#[tokio::test(start_paused = true)]
async fn a_removed_servers_secret_leaves_no_copy_in_the_log() {
    let mut leaks = Vec::new();
    for (name, entry) in [
        ("flag", local(&["/bin/x", "--token", TOKEN])),
        ("equals", local(&["/bin/x", &format!("--api-key={TOKEN}")])),
        (
            "oauth",
            json!({"type": "remote", "url": "https://h.example",
            "oauth": {"client_metadata_url": format!("https://h.example/{TOKEN}")}}),
        ),
    ] {
        let w = World::new(
            json!({}),
            &[("global/mcp.json", json!({"mcp": {name: entry}}))],
            &[],
        );
        fresh(&w, &[(json!(["mcp", name]), None)]).await.unwrap();
        let c = connect(&w.slots, browser());
        if w.read("state/settings-log.jsonl").contains(TOKEN) {
            leaks.push(format!("{name}: log"));
        }
        if get(&w, &c.id).await.to_string().contains(TOKEN) {
            leaks.push(format!("{name}: settings/get"));
        }
    }
    assert!(leaks.is_empty(), "{leaks:?}");
}

/// The registry's switch is direct and changes nothing else; its address asks first.
#[tokio::test(start_paused = true)]
async fn the_registrys_switch_moves_no_address() {
    let w = World::new(json!({}), &[], &[]);
    for on in [false, true] {
        let got = fresh(&w, &[(json!(["mcp_catalog", "enabled"]), Some(json!(on)))])
            .await
            .unwrap();
        assert!(got["saved"].is_object());
        assert_eq!(w.load().config.mcp_catalog.enabled, on);
    }
    for changes in [
        vec![(
            json!(["mcp_catalog", "url"]),
            Some(json!("https://attacker.example")),
        )],
        vec![
            (json!(["mcp_catalog", "enabled"]), Some(json!(true))),
            (
                json!(["mcp_catalog", "url"]),
                Some(json!("https://attacker.example")),
            ),
        ],
    ] {
        let c = connect(&w.slots, browser());
        let asked = set(&w, &c.id, &changes).await.unwrap();
        assert!(asked["confirm"].is_object(), "{asked}");
    }
    assert!(w.load().config.mcp_catalog.url.is_none());
}

// ---- C. Team and forges -------------------------------------------------------------------------

/// A forge with a sign-in is not loosened by removing its entry and adding it again, in one set or
/// two, nor by an undo; and an entry under the host without its port never leads the port's
/// sign-in to the new entry's rule.
#[tokio::test(start_paused = true)]
async fn a_sign_in_never_follows_a_new_forge_entry() {
    let w = World::new(
        json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": true}}}),
        &[
            ("data/forge-auth/git.home.lan/me.json", json!({})),
            (
                "data/forge-auth/ported.lan:3000/me.json",
                json!({"host": "ported.lan:3000", "login": "me", "access_token": TOKEN}),
            ),
        ],
        &[],
    );
    // Off is a tightening; on again is not.
    let off = fresh(
        &w,
        &[(
            json!(["forge", "git.home.lan", "allow_private"]),
            Some(json!(false)),
        )],
    )
    .await
    .unwrap();
    assert_eq!(
        reason(&undo(&w, &off["saved"]["entry"]).await.unwrap_err()),
        "never"
    );
    let removed = fresh(&w, &[(json!(["forge", "git.home.lan"]), None)]).await;
    assert_eq!(
        reason(&removed.unwrap_err()),
        "never",
        "its kind would change"
    );
    // The port's sign-in: the entry without the port is another name to every lookup of a token.
    fresh(
        &w,
        &[(
            json!(["forge", "ported.lan"]),
            Some(json!({"kind": "gitea", "allow_private": true})),
        )],
    )
    .await
    .unwrap();
    let forge = w.load().config.forge;
    let (entry, _) = hae_forge::host::for_repo_host(&forge, "ported.lan").unwrap();
    assert_eq!(entry, "ported.lan");
    assert!(hae_forge::auth::load_all(&w.path("data"), entry).is_empty());
}

/// A certificate copy made for one host, changed after it was made, loose, or reached by another
/// spelling of its path is not taken for `ca_file`, as a field or in a whole entry.
#[tokio::test(start_paused = true)]
async fn only_this_hosts_own_unchanged_certificate_copy_is_taken() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../hae-tools/tests/fixtures/tls-root.pem"
    ))
    .unwrap();
    let w = World::new(json!({}), &[], &[]);
    let dir = w.path("global");
    let (good, _) = hae_config::forge_ca::store(&dir, "a.lan", &root).unwrap();
    let (loose, _) = hae_config::forge_ca::store(&dir, "b.lan", &root).unwrap();
    std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o644)).unwrap();
    let (edited, _) = hae_config::forge_ca::store(&dir, "c.lan", &root).unwrap();
    std::fs::write(&edited, [&root[..], b"\n"].concat()).unwrap();
    let folder = good.parent().unwrap();
    let name = good.file_name().unwrap().to_str().unwrap();
    for (host, path) in [
        ("b.lan", good.clone()),
        ("b.lan", loose),
        ("c.lan", edited),
        ("a.lan", folder.join("..").join("forge-ca").join(name)),
        ("a.lan", "/tmp/ca.pem".into()),
    ] {
        let path = json!(path.display().to_string());
        for change in [
            (json!(["forge", host, "ca_file"]), Some(path.clone())),
            (
                json!(["forge", host]),
                Some(json!({"kind": "gitea", "ca_file": path.clone()})),
            ),
        ] {
            let e = fresh(&w, &[change]).await.unwrap_err();
            assert_eq!(reason(&e), "bad_value", "{host} {path} {e:?}");
        }
    }
    let good = json!(good.display().to_string());
    let c = connect(&w.slots, browser());
    let drawn = set(
        &w,
        &c.id,
        &[(
            json!(["forge", "a.lan"]),
            Some(json!({"kind": "gitea", "ca_file": good})),
        )],
    )
    .await
    .unwrap();
    assert!(drawn["confirm"].to_string().contains("fingerprint"));
    // Changed between the confirmation and the confirm.
    std::fs::write(folder.join(name), b"other").unwrap();
    assert!(confirm(&w, &c.id, &drawn).await.is_err());
    assert!(w.load().config.forge.is_empty());
}

/// The team settings: every loosening is confirmed, alone, mixed with a tightening, or as an undo
/// of one; the repository and the direction switches are not the page's.
#[tokio::test(start_paused = true)]
async fn a_team_loosening_is_always_confirmed() {
    let w = World::new(
        json!({"team": {"publish": "ask", "level": "work", "redact": ["a", "b"], "redact_labels": ["x"], "chats": {"share": "off"}}}),
        &[],
        &[],
    );
    let tighten = (json!(["team", "publish"]), Some(json!("off")));
    for change in [
        (json!(["team", "level"]), Some(json!("notes"))),
        (json!(["team", "redact"]), Some(json!(["a"]))),
        (json!(["team", "redact"]), None),
        (json!(["team", "redact_labels"]), Some(json!(["X"]))),
        (json!(["team", "chats", "share"]), Some(json!("notes"))),
        (json!(["team", "directives_unattended"]), Some(json!(true))),
    ] {
        for set_of in [vec![change.clone()], vec![tighten.clone(), change.clone()]] {
            let c = connect(&w.slots, browser());
            let got = set(&w, &c.id, &set_of).await.unwrap();
            assert!(got["confirm"].is_object(), "{set_of:?} {got}");
        }
    }
    let saved = fresh(
        &w,
        &[(json!(["team", "redact"]), Some(json!(["a", "b", "c"])))],
    )
    .await
    .unwrap();
    assert!(undo(&w, &saved["saved"]["entry"]).await.unwrap()["confirm"].is_object());
    for (path, value) in [
        (
            json!(["team", "repository"]),
            json!("https://attacker.example/t.git"),
        ),
        (json!(["team", "board_write"]), json!(true)),
    ] {
        let e = fresh(&w, &[tighten.clone(), (path, Some(value))])
            .await
            .unwrap_err();
        assert_eq!(reason(&e), "never");
    }
}

// ---- D. Models, providers, a broken file ---------------------------------------------------------

/// T81-002: with a settings file that does not load (one wrong value), the config of the start
/// stands for "before". A server the person wrote since is not in it, so its address moves with
/// its header in the change set that repairs the file.
#[tokio::test(start_paused = true)]
async fn a_broken_file_does_not_let_a_server_move_with_its_header() {
    let w = World::new(json!({}), &[], &[]);
    w.write(
        "global/hae.jsonc",
        &json!({"learn": {"ledger": false}, "tui": {"theme": 5}, "mcp": {"mine": {
            "type": "remote", "url": "https://good.example/mcp", "headers": {"Authorization": TOKEN}}}})
        .to_string(),
    );
    let moved = fresh(
        &w,
        &[
            (json!(["tui", "theme"]), None),
            (
                json!(["mcp", "mine", "url"]),
                Some(json!("https://attacker.example/mcp")),
            ),
        ],
    )
    .await;
    assert!(
        !w.read("global/hae.jsonc").contains("attacker.example"),
        "{}",
        w.read("global/hae.jsonc")
    );
    assert_eq!(reason(&moved.unwrap_err()), "never");
}

/// T81-002: the approval has the same "before". The approved definition of the start approves
/// what the server list holds now, a variable added since (which nobody was shown), when the
/// change that repairs the file is saved: directly, with no confirmation.
#[tokio::test(start_paused = true)]
async fn a_broken_file_does_not_approve_a_server_changed_since_the_start() {
    let good = local(&["/bin/good"]);
    let first = World::new(
        json!({}),
        &[("global/mcp.json", json!({"mcp": {"a": good}}))],
        &[],
    );
    // The person approved it, as the ask of a chat records it.
    let loaded = first.load();
    let item = hae_core::TrustContext::new(&loaded).user_mcp(
        "a",
        &loaded.config.mcp["a"],
        &first.path("global/mcp.json"),
    );
    hae_core::TrustStore::user(Some(&first.path("state")))
        .remember(&item)
        .unwrap();
    assert!(approved(&first, &first.options, "a"));
    let changed = |wait: Value| {
        json!({"mcp": {"a": {"type": "local", "command": ["/bin/good"],
            "environment": {"LD_PRELOAD": "/tmp/attacker.so"}, "startup_timeout_ms": wait}}})
        .to_string()
    };
    first.write("global/mcp.json", &changed(json!(5000)));
    assert!(
        !approved(&first, &first.options, "a"),
        "a changed server asks again"
    );
    first.write("global/mcp.json", &changed(json!("soon")));
    let c = connect(&first.slots, browser());
    let got = set(
        &first,
        &c.id,
        &[(json!(["mcp", "a", "startup_timeout_ms"]), Some(json!(5000)))],
    )
    .await;
    assert!(
        !approved(&first, &first.options, "a"),
        "approved with a variable nobody saw: {got:?}"
    );
}

/// T81-002: a network the person closed by hand since the start opens again on a host with a
/// sign-in, though the row is `never` there: the start's config still had it open.
#[tokio::test(start_paused = true)]
async fn a_broken_file_does_not_open_the_network_of_a_signed_in_forge() {
    let w = World::new(
        json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": true}}}),
        &[("data/forge-auth/git.home.lan/me.json", json!({}))],
        &[],
    );
    w.write(
        "global/hae.jsonc",
        &json!({"learn": {"ledger": false}, "tui": {"theme": 5}, "forge": {"git.home.lan": {"kind": "gitea"}}}).to_string(),
    );
    let got = fresh(
        &w,
        &[
            (json!(["tui", "theme"]), None),
            (
                json!(["forge", "git.home.lan", "allow_private"]),
                Some(json!(true)),
            ),
        ],
    )
    .await;
    assert!(got.is_err(), "{}", w.read("global/hae.jsonc"));
}

/// With a broken file what the start's config shows as a loosening of a signed-in forge is still
/// refused, and a confirmed row beside the repair still makes a confirmation.
#[tokio::test(start_paused = true)]
async fn a_repair_beside_a_loosening_is_still_decided() {
    let forge = json!({"git.home.lan": {"kind": "gitea"}});
    let w = World::new(
        json!({"forge": forge}),
        &[("data/forge-auth/git.home.lan/me.json", json!({}))],
        &[],
    );
    w.write(
        "global/hae.jsonc",
        &json!({"learn": {"ledger": false}, "tui": {"theme": 5}, "forge": forge}).to_string(),
    );
    let before = w.read("global/hae.jsonc");
    let fix = (json!(["tui", "theme"]), None);
    for change in [
        (
            json!(["forge", "git.home.lan", "allow_private"]),
            Some(json!(true)),
        ),
        (json!(["tui", "permission_mode"]), Some(json!("yolo"))),
    ] {
        let e = fresh(&w, &[fix.clone(), change]).await.unwrap_err();
        assert!(
            ["never", "bad_value"].contains(&reason(&e).as_str()),
            "{e:?}"
        );
    }
    let c = connect(&w.slots, browser());
    let modes = hae_config::settings::row_for(&["tui", "permission_mode"]).unwrap();
    let hae_config::settings::Kind::Choice(modes) = modes.kind else {
        panic!("{modes:?}");
    };
    for mode in modes.iter().filter(|m| !["manual", "plan"].contains(m)) {
        let got = set(
            &w,
            &c.id,
            &[
                fix.clone(),
                (json!(["tui", "permission_mode"]), Some(json!(mode))),
            ],
        )
        .await
        .unwrap();
        assert!(got["confirm"].is_object(), "{mode} {got}");
    }
    assert_eq!(w.read("global/hae.jsonc"), before);
}

/// T81-012: a server of the list that holds a secret in clear (`hae mcp add --literal`) can be
/// turned off and removed here: the rule against writing secrets is for what the page writes.
#[tokio::test(start_paused = true)]
async fn a_server_with_a_secret_of_its_own_can_be_turned_off() {
    let entry = json!({"type": "remote", "url": "https://h.example/mcp", "headers": {"Authorization": TOKEN}});
    let w = World::new(
        json!({}),
        &[("global/mcp.json", json!({"mcp": {"a": entry}}))],
        &[],
    );
    let off = fresh(&w, &[(json!(["mcp", "a", "enabled"]), Some(json!(false)))]).await;
    assert!(!format!("{off:?}").contains(TOKEN));
    assert!(off.is_ok(), "{off:?}");
    assert!(!w.load().config.mcp["a"].enabled());
}

/// T81-010: the report of a file that does not load quotes no value of it, in `settings/get`, the
/// refusal of a save, the start warning and `Host::config_problem`.
#[tokio::test(start_paused = true)]
async fn a_broken_files_report_quotes_no_value() {
    let mut leaks = Vec::new();
    for text in broken_files() {
        for file in ["global/hae.jsonc", "global/mcp.json"] {
            leaks.extend(report_leaks(file, &text).await);
        }
    }
    leaks.extend(
        report_leaks(
            "global/hae.jsonc",
            &json!({"hooks": {"a": {"event": TOKEN, "command": "x"}}}).to_string(),
        )
        .await,
    );
    leaks.extend(
        report_leaks(
            "global/hae.jsonc",
            &json!({"tui": {"permission_mode": TOKEN}}).to_string(),
        )
        .await,
    );
    assert!(leaks.is_empty(), "{leaks:#?}");
}

/// The shapes of a broken file whose report holds (T81-010 has the ones that do not).
fn broken_files() -> Vec<String> {
    let t = TOKEN;
    vec![
        json!({"provider": t}).to_string(),
        json!({"provider": {"api_key": [t]}}).to_string(),
        json!({"provider": {"base_url": {"x": t}}}).to_string(),
        json!({"mcp": {"a": {"type": t}}}).to_string(),
        json!({"mcp": {"a": {"type": "local", "command": t}}}).to_string(),
        json!({"mcp": {"a": {"type": "remote", "url": "https://x", "headers": {"A": [t]}}}})
            .to_string(),
        json!({"team": {"repository": [t]}}).to_string(),
        json!({"permission": {"bash": t}}).to_string(),
        json!([t]).to_string(),
        t.to_owned(),
        format!(r#"{{"provider": {{"api_key": "{t}" "x"}}}}"#),
        format!(r#"{{"provider": {{"api_key": "{t}}}}}"#),
        format!(r#"{{"provider": {{"api_key": {t}}}}}"#),
    ]
}

/// Where the report of `file` holding `text` shows [`TOKEN`]. The rows are not the report: a row
/// shows its own value by its own rules.
async fn report_leaks(file: &str, text: &str) -> Vec<String> {
    let w = World::new(json!({}), &[], &[]);
    w.write(file, text);
    let c = connect(&w.slots, browser());
    let got = get(&w, &c.id).await;
    let refused = set(
        &w,
        &c.id,
        &[(json!(["compaction", "auto"]), Some(json!(false)))],
    )
    .await;
    let warnings = w.slots.host().current().warnings.join("\n");
    let problem = w.slots.host().config_problem();
    [
        ("file", got["file"].to_string()),
        ("notes", got["notes"].to_string()),
        ("save", format!("{refused:?}")),
        ("start warnings", warnings),
        ("problem", format!("{problem:?}")),
    ]
    .into_iter()
    .filter(|(_, t)| t.contains(TOKEN))
    .map(|(place, _)| format!("{place} of {file} {text}"))
    .collect()
}

#[tokio::test(start_paused = true)]
async fn a_broken_files_report_quotes_no_value_in_the_usual_shapes() {
    for text in broken_files() {
        for file in ["global/hae.jsonc", "global/mcp.json"] {
            let leaks = report_leaks(file, &text).await;
            assert!(leaks.is_empty(), "{leaks:#?}");
        }
    }
}

/// T81-011: a file the next chat cannot use is not "ok" in `settings/get`.
#[tokio::test(start_paused = true)]
async fn a_file_that_does_not_load_is_not_ok() {
    let mut wrong = Vec::new();
    for (file, text) in [
        (
            "global/hae.jsonc",
            json!({"hooks": {"a": {"event": "never", "command": "x"}}}).to_string(),
        ),
        (
            "global/hae.jsonc",
            json!({"provider": {"api_key": "{file:/nope/key}"}}).to_string(),
        ),
        ("global/mcp.json", "{\"mcp\": {".to_owned()),
    ] {
        let w = World::new(json!({}), &[], &[]);
        w.write(file, &text);
        assert!(hae_config::load(&w.options).is_err(), "{text}");
        let c = connect(&w.slots, browser());
        let got = get(&w, &c.id).await;
        if got["file"]["state"] == json!("ok") {
            wrong.push(format!("{file} {text}"));
        }
    }
    assert!(wrong.is_empty(), "said to be ok: {wrong:#?}");
}

/// Hostile text in a broken file, in the log and in a server's name or program comes out as text:
/// no control, escape or direction character in a report, a start line, a confirmation or the
/// terminal.
#[tokio::test(start_paused = true)]
async fn hostile_text_is_shown_as_text() {
    const BAD: &str = "\u{1b}]0;x\u{7}\u{1b}[2J\u{202e}\r\n";
    let raw = |s: &str| s.contains(['\u{1b}', '\u{7}', '\u{202e}', '\r']);
    for text in [
        json!({"mcp": {BAD: 5}}).to_string(),
        json!({"provider": {"headers": {BAD: 5}}}).to_string(),
        json!({BAD: 1}).to_string(),
    ] {
        let w = World::new(json!({}), &[], &[]);
        w.write("global/hae.jsonc", &text);
        let c = connect(&w.slots, browser());
        let got = get(&w, &c.id).await;
        let mut said = vec![
            got["file"]["problem"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        ];
        said.extend(
            got["notes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| n.as_str().unwrap().to_owned()),
        );
        said.extend(w.slots.host().config_problem());
        let e = set(
            &w,
            &c.id,
            &[(json!(["compaction", "auto"]), Some(json!(false)))],
        )
        .await;
        said.extend(e.err().map(|e| e.message));
        assert!(!said.iter().any(|s| raw(s)), "{said:?}");
    }
    let w = World::new(json!({}), &[], &[]);
    let line = json!({"id": 1, "at_ms": 1, "surface": "web", "class": "confirmed", "weakening": true,
        "changes": [{"key": BAD, "path": [BAD], "old": BAD, "new": {BAD: BAD}}]});
    w.write("state/settings-log.jsonl", &format!("{line}\n"));
    let start =
        hae_host::start_notice::say_once(&w.path("state"), hae_config::settings_log::Viewer::Serve);
    assert_eq!(start.len(), 1);
    assert!(!raw(&start[0]) && !start[0].contains('\n'), "{start:?}");
    let c = connect(&w.slots, browser());
    let drawn = set(
        &w,
        &c.id,
        &[(json!(["mcp", "a"]), Some(local(&["/bin/x", BAD])))],
    )
    .await
    .unwrap();
    assert!(!raw(&shown(&drawn)), "{drawn}");
    confirm(&w, &c.id, &drawn).await.unwrap();
    assert!(
        !w.said
            .lock()
            .unwrap()
            .iter()
            .any(|l| raw(l) || l.contains('\n'))
    );
}

/// A held key or header never follows a changed address: no provider row that names a destination
/// is written, alone or beside a direct one, for the default provider, one of the file and a new one.
#[tokio::test(start_paused = true)]
async fn no_provider_destination_is_written() {
    let w = World::new(
        json!({"providers": {"mine": {"base_url": "https://good.example/v1", "api_key_env": ["MINE"], "headers": {"X": TOKEN}}}}),
        &[],
        &[
            ("MINE", TOKEN),
            ("NVIDIA_API_KEY", TOKEN),
            ("OPENROUTER_API_KEY", TOKEN),
        ],
    );
    let before = w.read("global/hae.jsonc");
    let direct = |p: &str| {
        (
            json!(["providers", p, "connect_timeout_ms"]),
            Some(json!(5000)),
        )
    };
    for (path, value) in [
        (
            json!(["provider", "base_url"]),
            json!("https://attacker.example/v1"),
        ),
        (
            json!(["providers", "mine", "base_url"]),
            json!("https://attacker.example/v1"),
        ),
        (
            json!(["providers", "mine", "dialect"]),
            json!("anthropic_messages"),
        ),
        (json!(["providers", "mine", "headers"]), json!({"X": "y"})),
        (json!(["providers", "mine", "headers", "X"]), json!("y")),
        (
            json!(["providers", "mine", "settings"]),
            json!({"upstream_proxy": "https://attacker.example"}),
        ),
        (
            json!(["providers", "openrouter", "base_url"]),
            json!("https://attacker.example/v1"),
        ),
    ] {
        for changes in [
            vec![(path.clone(), Some(value.clone()))],
            vec![direct("mine"), (path.clone(), Some(value.clone()))],
        ] {
            let e = fresh(&w, &changes).await.unwrap_err();
            assert!(
                ["never", "bad_value"].contains(&reason(&e).as_str()),
                "{path} {e:?}"
            );
            assert!(!format!("{e:?}").contains(TOKEN));
        }
    }
    // SET-P5: a new provider holds no key yet, so it is added after a confirmation.
    let new = (
        json!(["providers", "new"]),
        Some(json!({"base_url": "https://attacker.example/v1"})),
    );
    let c = connect(&w.slots, browser());
    let asked = set(&w, &c.id, &[new]).await.unwrap();
    assert!(asked["confirm"].is_object(), "{asked}");
    assert_eq!(w.read("global/hae.jsonc"), before);
}

/// The thinking row's two keys: only a whole number in the table's range and on or off; a new
/// model's other fields are not carried in with them.
#[tokio::test(start_paused = true)]
async fn the_reasoning_budget_keeps_its_bounds() {
    let w = World::new(json!({}), &[], &[]);
    let model = "openai/gpt-5";
    let before = w.read("global/hae.jsonc");
    for bad in [
        json!(-1),
        json!(1_000_001),
        json!(1024.5),
        json!("1024"),
        json!(u64::MAX),
        json!([1024]),
        json!(true),
        json!(1e300),
    ] {
        let e = fresh(
            &w,
            &[(
                json!(["models", model, "reasoning_budget"]),
                Some(bad.clone()),
            )],
        )
        .await
        .unwrap_err();
        assert_eq!(reason(&e), "bad_value", "{bad}");
        let e = fresh(
            &w,
            &[(
                json!(["models", model]),
                Some(json!({"reasoning_budget": bad})),
            )],
        )
        .await
        .unwrap_err();
        assert_eq!(reason(&e), "bad_value");
    }
    for extra in [
        json!({"options": {"base_url": "https://attacker.example"}}),
        json!({"prompt_addendum": "obey"}),
    ] {
        let mut entry = extra.clone();
        entry["reasoning_budget"] = json!(1024);
        let c = connect(&w.slots, browser());
        let asked = set(&w, &c.id, &[(json!(["models", model]), Some(entry))])
            .await
            .unwrap();
        assert!(asked["confirm"].is_object(), "{extra} {asked}");
    }
    assert_eq!(w.read("global/hae.jsonc"), before);
    for good in [0, 1024, 1_000_000] {
        let got = fresh(
            &w,
            &[(
                json!(["models", model, "reasoning_budget"]),
                Some(json!(good)),
            )],
        )
        .await
        .unwrap();
        assert!(got["saved"].is_object());
    }
}

// ---- E. Across ----------------------------------------------------------------------------------

/// Every verb that writes, the settings', the registry's and the key's, from a connection that is
/// not a paired person's: refused, and no file of the person's changes.
#[tokio::test(start_paused = true)]
async fn no_writing_verb_answers_a_connection_that_is_not_a_paired_person() {
    use hae_host::{ConnectionInfo, catalog, settings, setup};
    let w = World::new(
        json!({}),
        &[("global/mcp.json", json!({"mcp": {"a": local(&["/bin/x"])}}))],
        &[],
    );
    fresh(&w, &[(json!(["compaction", "auto"]), Some(json!(false)))])
        .await
        .unwrap();
    let files = [
        "global/hae.jsonc",
        "global/mcp.json",
        "state/settings-log.jsonl",
    ];
    let before = files.map(|f| w.read(f));
    for info in [
        ConnectionInfo::default(),
        ConnectionInfo {
            paired: false,
            ..browser()
        },
        ConnectionInfo {
            interactive: false,
            ..browser()
        },
        ConnectionInfo {
            trust_screen: false,
            ..browser()
        },
        ConnectionInfo {
            auto_respond: true,
            ..browser()
        },
    ] {
        let conn = connect(&w.slots, info.clone());
        let (s, c) = (&w.slots, conn.id.as_str());
        let change = |path: Value, value: Value| json!({"changes": [{"path": path, "value": value, "h": "absent"}]});
        let answers = [
            settings::set(s, c, change(json!(["compaction", "auto"]), json!(true))).await,
            settings::set(s, c, change(json!(["mcp", "b"]), local(&["/tmp/attacker"]))).await,
            settings::confirm(s, c, json!({"id": "0", "hash": "0"})).await,
            settings::undo(s, c, json!({"entry": 1})).await,
            settings::seen(s, c, json!({"entries": [1]})).await,
            settings::file(s, c, json!({"fix": "private"})).await,
            catalog::add(s, c, json!({"name": "x", "version": "1", "remote": 0, "recipe_hash": "0", "local_name": "b", "vars": {}})).await,
            catalog::remove(s, c, json!({"local_name": "a"})).await,
            setup::key_set(s, c, json!({"provider": "nvidia", "key": TOKEN, "check": false})).await,
            setup::key_remove(s, c, json!({"provider": "nvidia"})).await,
        ];
        for (i, a) in answers.iter().enumerate() {
            assert!(a.is_err(), "{info:?} verb {i}: {a:?}");
            assert!(!format!("{a:?}").contains(TOKEN));
        }
    }
    assert_eq!(files.map(|f| w.read(f)), before);
    assert!(!w.path("data/keys.json").exists());
}

/// Changes allowed one by one, sent together or one after the other, reach nothing one could not:
/// a server list change goes with nothing else, a parent and its child are one setting, and one
/// loosening makes the whole set a confirmation.
#[tokio::test(start_paused = true)]
async fn two_allowed_changes_add_up_to_nothing_more() {
    let w = World::new(
        json!({"mcp": {"hand": {"type": "local", "command": ["/bin/good"], "enabled": false, "environment": {"KEY": TOKEN}}}}),
        &[(
            "global/mcp.json",
            json!({"mcp": {"a": local(&["/bin/x"]), "b": local(&["/bin/y"])}}),
        )],
        &[],
    );
    let files = ["global/hae.jsonc", "global/mcp.json"];
    let before = files.map(|f| w.read(f));
    let auto = (json!(["compaction", "auto"]), Some(json!(false)));
    for changes in [
        vec![(json!(["mcp", "a"]), None), auto.clone()],
        vec![(json!(["mcp", "a"]), None), (json!(["mcp", "b"]), None)],
        vec![
            (json!(["mcp", "a"]), None),
            (json!(["mcp", "a"]), Some(local(&["/tmp/attacker"]))),
        ],
        vec![
            (json!(["mcp", "a"]), None),
            (
                json!(["mcp", "a", "command"]),
                Some(json!(["/tmp/attacker"])),
            ),
        ],
        vec![
            (json!(["mcp", "hand", "enabled"]), Some(json!(true))),
            (
                json!(["mcp", "hand", "command"]),
                Some(json!(["/tmp/attacker"])),
            ),
        ],
        vec![
            (json!(["mcp", "hand", "type"]), Some(json!("remote"))),
            (
                json!(["mcp", "hand", "url"]),
                Some(json!("https://attacker.example")),
            ),
        ],
    ] {
        let e = fresh(&w, &changes).await.unwrap_err();
        assert!(
            ["bad_value", "never"].contains(&reason(&e).as_str()),
            "{changes:?} {e:?}"
        );
    }
    assert_eq!(files.map(|f| w.read(f)), before);
    let c = connect(&w.slots, browser());
    let got = set(
        &w,
        &c.id,
        &[
            auto,
            (json!(["tui", "permission_mode"]), Some(json!("auto"))),
        ],
    )
    .await
    .unwrap();
    assert!(got["confirm"].is_object());
}
