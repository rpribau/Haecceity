//! ST6d (SETTINGS-UI.md §9.6 with `[A5]`, `[A11]`): "Add your own Gitea" through the host's
//! settings verbs, the certificate copy of `hae_config::forge_ca`, and the audit's finding 11
//! checked on every path this package adds. HOME and every XDG folder are the test's own; the
//! only server reached is the fake Gitea of `hae-fixture-forge` on 127.0.0.1.

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use hae_fixture_forge::FakeForge;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::{RpcError, codes};
use serde_json::{Value, json};

struct World {
    dir: tempfile::TempDir,
    slots: Slots,
    options: hae_config::LoadOptions,
}

impl World {
    fn global(&self) -> PathBuf {
        self.dir.path().join("global")
    }

    fn user(&self) -> Value {
        let text = std::fs::read_to_string(self.global().join("hae.jsonc")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("state/settings-log.jsonl"))
            .unwrap_or_default()
    }

    fn copies(&self) -> usize {
        std::fs::read_dir(self.global().join("forge-ca")).map_or(0, Iterator::count)
    }

    /// A stored sign-in for `host`, as `hae forge login` leaves it.
    fn sign_in(&self, host: &str) {
        let auth = self.dir.path().join("data/forge-auth").join(host);
        std::fs::create_dir_all(&auth).unwrap();
        std::fs::write(auth.join("me.json"), "{}").unwrap();
    }
}

fn world(user: Value, project: Option<Value>) -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("global")).unwrap();
    let mut user = user;
    user["learn"] = json!({"ledger": false});
    std::fs::write(
        dir.path().join("global/hae.jsonc"),
        serde_json::to_string_pretty(&user).unwrap(),
    )
    .unwrap();
    if let Some(project) = project {
        std::fs::write(root.join("hae.jsonc"), project.to_string()).unwrap();
    }
    let p = |d: &str| dir.path().join(d).display().to_string();
    let vars = BTreeMap::from([
        ("HOME".to_owned(), p("home")),
        ("XDG_DATA_HOME".to_owned(), p("data")),
        ("XDG_STATE_HOME".to_owned(), p("state")),
        ("XDG_CONFIG_HOME".to_owned(), p("config")),
        ("XDG_CACHE_HOME".to_owned(), p("cache")),
    ]);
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
    World {
        dir,
        slots: Slots::new(std::sync::Arc::new(host), SlotsConfig::default()),
        options,
    }
}

fn reason(e: &RpcError) -> String {
    assert_eq!(e.code, codes::SETTINGS_REFUSED, "{e:?}");
    e.data.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// `get`, then a set of `changes`, each with the `h` served (`absent` for a new entry).
async fn set(
    w: &World,
    conn: &str,
    changes: &[(&[&str], Option<Value>)],
) -> Result<Value, RpcError> {
    let got = hae_host::settings::get(&w.slots, conn, json!({}))
        .await
        .unwrap();
    let changes: Vec<Value> = changes
        .iter()
        .map(|(path, value)| {
            let h = (got["rows"].as_array().unwrap().iter())
                .find(|r| r["path"] == json!(path))
                .map_or(json!("absent"), |r| r["h"].clone());
            let mut c = json!({"path": path, "h": h});
            if let Some(v) = value {
                c["value"] = v.clone();
            }
            c
        })
        .collect();
    hae_host::settings::set(&w.slots, conn, json!({ "changes": changes })).await
}

async fn confirm(w: &World, conn: &str, c: &Value) -> Result<Value, RpcError> {
    tokio::time::sleep(Duration::from_millis(320)).await;
    hae_host::settings::confirm(
        &w.slots,
        conn,
        json!({"id": c["confirm"]["id"], "hash": c["confirm"]["hash"]}),
    )
    .await
}

fn root_pem() -> String {
    std::fs::read_to_string(FakeForge::root_pem_path()).unwrap()
}

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

/// The page's three steps (its address, its network, its certificate) as one change set.
fn three_steps<'a>(host: &'a str, pem: &str) -> Vec<(Vec<&'a str>, Option<Value>)> {
    vec![
        (vec!["forge", host, "kind"], Some(json!("gitea"))),
        (vec!["forge", host, "allow_private"], Some(json!(true))),
        (vec!["forge", host, "ca_file"], Some(json!(pem))),
    ]
}

fn refs<'a>(v: &'a [(Vec<&'a str>, Option<Value>)]) -> Vec<(&'a [&'a str], Option<Value>)> {
    v.iter().map(|(p, x)| (p.as_slice(), x.clone())).collect()
}

#[tokio::test]
async fn allow_private_and_ca_file_are_confirmed_and_weakening_and_the_fake_gitea_is_reached() {
    let forge = FakeForge::start_tls().await;
    let host = forge.url().trim_start_matches("https://").to_owned();
    let w = world(json!({}), None);
    let c = connect(&w.slots, browser());
    let steps = three_steps(&host, &root_pem());
    let asked = set(&w, &c.id, &refs(&steps)).await.unwrap();
    let view = &asked["confirm"];
    assert_eq!(view["weakening"], true, "{asked}");
    assert_eq!(view["title"], format!("Add your own Gitea at {host}?"));
    let lines = view["lines"].as_array().unwrap();
    let fp = lines
        .iter()
        .find(|l| l["label"] == "The certificate's fingerprint (SHA-256)")
        .expect("the fingerprint is in the view");
    assert_eq!(fp["mono"], true);
    assert_eq!(fp["after"].as_str().unwrap().split(':').count(), 32, "{fp}");
    assert!(
        lines.iter().any(|l| l["after"] == "1 certificate"),
        "{lines:?}"
    );
    assert!(
        (view["means"].as_array().unwrap().iter())
            .any(|m| m.as_str().unwrap().contains("administrator")),
        "{view}"
    );
    // Nothing is written before the confirm; the copy may exist, the key does not name it.
    assert!(w.user().get("forge").is_none(), "{}", w.user());
    let saved = confirm(&w, &c.id, &asked).await.unwrap();
    assert!(saved["saved"].is_object(), "{saved}");

    // the_copy_is_private_and_the_key_points_at_it
    let entry = &w.user()["forge"][&host];
    assert_eq!(
        (entry["kind"].clone(), entry["allow_private"].clone()),
        (json!("gitea"), json!(true))
    );
    let copy = PathBuf::from(entry["ca_file"].as_str().unwrap());
    assert_eq!(copy.parent().unwrap(), w.global().join("forge-ca"));
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), root_pem());
    assert_eq!(mode(&copy), 0o600);
    assert_eq!(mode(&w.global().join("forge-ca")), 0o700);
    // The log names the copy, never the certificate's text.
    let log = w.log();
    assert!(log.contains("forge-ca"), "{log}");
    assert!(!log.contains("BEGIN CERTIFICATE"), "{log}");

    // The fake Gitea is reached through the rule the next chat loads, on its own certificate.
    let loaded = hae_config::load(&w.options).unwrap();
    let config = loaded.config.forge.get(&host).expect("the entry loads");
    let rule = hae_forge::host::rule(&host, Some(config)).unwrap();
    assert!(rule.policy.lan);
    let url = url::Url::parse(&format!("https://{host}/api/v1/version")).unwrap();
    let client = hae_forge::host::client(&url, &rule).await.unwrap();
    let got = client.get(url).send().await.unwrap();
    assert_eq!(got.status().as_u16(), 200);

    // Removing the certificate and the network tighten: direct.
    let off = set(
        &w,
        &c.id,
        &[
            (&["forge", &host, "allow_private"], Some(json!(false))),
            (&["forge", &host, "ca_file"], None),
        ],
    )
    .await
    .unwrap();
    assert!(off["saved"].is_object(), "{off}");
    // Its undo puts the copy back, and asks first (it loosens).
    let entry = off["saved"]["entry"].as_u64().unwrap();
    let back = hae_host::settings::undo(&w.slots, &c.id, json!({ "entry": entry }))
        .await
        .unwrap();
    assert!(back["confirm"].is_object(), "{back}");
}

#[tokio::test]
async fn a_file_that_is_not_a_certificate_is_refused() {
    let w = world(json!({}), None);
    let c = connect(&w.slots, browser());
    let keyed = format!(
        "{}-----BEGIN PRIVATE KEY-----\nMIIB\n-----END PRIVATE KEY-----\n",
        root_pem()
    );
    for bad in [
        keyed.as_str(),
        "-----BEGIN CERTIFICATE-----\nnope\n-----END CERTIFICATE-----",
    ] {
        let e = set(
            &w,
            &c.id,
            &[(&["forge", "git.home.lan", "ca_file"], Some(json!(bad)))],
        )
        .await
        .unwrap_err();
        assert_eq!(reason(&e), "bad_value", "{e:?}");
        assert!(!e.message.contains("PRIVATE"), "{}", e.message);
    }
    // A path the page did not choose here: a file of the system, a planted file, another
    // host's copy.
    let planted = w.dir.path().join("planted.pem");
    std::fs::write(&planted, root_pem()).unwrap();
    let (other, _) =
        hae_config::forge_ca::store(&w.global(), "other.lan", root_pem().as_bytes()).unwrap();
    for path in [
        "/etc/ssl/cert.pem",
        planted.to_str().unwrap(),
        other.to_str().unwrap(),
    ] {
        let e = set(
            &w,
            &c.id,
            &[(&["forge", "git.home.lan", "ca_file"], Some(json!(path)))],
        )
        .await
        .unwrap_err();
        assert_eq!(reason(&e), "bad_value", "{path}");
    }
    assert_eq!(w.copies(), 1, "no copy for a refused file");
    assert!(w.user().get("forge").is_none());
}

/// The audit's finding 11: a host Haecceity holds a sign-in for, or a GitHub host, keeps its
/// kind, its network and its certificate, on every path ST6d adds: a chosen certificate, a
/// copy's path, an undo, and every spelling of the host (T69-001).
#[tokio::test]
async fn a_forge_with_a_sign_in_or_of_github_keeps_its_certificate_on_every_path_st6d_adds() {
    let w = world(
        json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": true}}}),
        None,
    );
    let c = connect(&w.slots, browser());
    // A certificate added while not signed in, then removed (direct), so an undo would put it back.
    let asked = set(
        &w,
        &c.id,
        &[(
            &["forge", "git.home.lan", "ca_file"],
            Some(json!(root_pem())),
        )],
    )
    .await
    .unwrap();
    confirm(&w, &c.id, &asked).await.unwrap();
    let removed = set(&w, &c.id, &[(&["forge", "git.home.lan", "ca_file"], None)])
        .await
        .unwrap();
    let entry = removed["saved"]["entry"].as_u64().unwrap();
    let copy = std::fs::read_dir(w.global().join("forge-ca"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    w.sign_in("git.home.lan");
    let copies = w.copies();
    for (path, value) in [
        (vec!["forge", "git.home.lan", "ca_file"], json!(root_pem())),
        (
            vec!["forge", "git.home.lan", "ca_file"],
            json!(copy.display().to_string()),
        ),
        (vec!["forge", "git.home.lan", "kind"], json!("gitlab")),
        // Spellings of the same host.
        (vec!["forge", "GIT.home.lan", "ca_file"], json!(root_pem())),
        (vec!["forge", "git.home.lan.", "ca_file"], json!(root_pem())),
        (
            vec!["forge", "git.home.lan:3000", "ca_file"],
            json!(root_pem()),
        ),
        (
            vec!["forge", "git.home.lan:3000", "allow_private"],
            json!(true),
        ),
        // GitHub, under any spelling, and a host of kind GitHub.
        (vec!["forge", "github.com", "ca_file"], json!(root_pem())),
        (vec!["forge", "GitHub.com.", "ca_file"], json!(root_pem())),
        (
            vec!["forge", "github.com:443", "ca_file"],
            json!(root_pem()),
        ),
        (
            vec!["forge", "github.com:443", "allow_private"],
            json!(true),
        ),
    ] {
        let e = set(&w, &c.id, &[(path.as_slice(), Some(value))])
            .await
            .unwrap_err();
        // A host in another case is also not a host name here at all (T68-003).
        let got = reason(&e);
        let upper = path[1].bytes().any(|b| b.is_ascii_uppercase());
        assert!(
            got == "never" || (upper && got == "bad_value"),
            "{path:?}: {e:?}"
        );
    }
    let e = set(
        &w,
        &c.id,
        &[(
            &["forge", "ghe.corp"],
            Some(json!({"kind": "github", "ca_file": copy.display().to_string()})),
        )],
    )
    .await
    .unwrap_err();
    assert!(
        matches!(reason(&e).as_str(), "never" | "bad_value"),
        "{e:?}"
    );
    assert_eq!(
        w.copies(),
        copies,
        "no copy is made for a host that keeps its certificate"
    );
    // The undo that would put the certificate back is refused too.
    let e = hae_host::settings::undo(&w.slots, &c.id, json!({ "entry": entry }))
        .await
        .unwrap_err();
    assert_eq!(reason(&e), "never", "{e:?}");
    // Tightening stays open while signed in.
    let off = set(
        &w,
        &c.id,
        &[(
            &["forge", "git.home.lan", "allow_private"],
            Some(json!(false)),
        )],
    )
    .await
    .unwrap();
    assert!(off["saved"].is_object(), "{off}");
    assert!(w.user()["forge"]["git.home.lan"].get("ca_file").is_none());
}

/// `hae-forge`'s host tests pass untouched; here, the loader still drops the three from a
/// project, whatever the page did in the person's file.
#[tokio::test]
async fn a_project_layer_still_cannot_set_them() {
    let pem = hae_config::forge_ca::store(
        &tempfile::tempdir().unwrap().keep(),
        "git.home.lan",
        root_pem().as_bytes(),
    )
    .unwrap()
    .0;
    let w = world(
        json!({}),
        Some(
            json!({"forge": {"git.home.lan": {"kind": "gitea", "allow_private": true, "ca_file": pem}}}),
        ),
    );
    let loaded = hae_config::load(&w.options).unwrap();
    let entry = loaded.config.forge.get("git.home.lan");
    assert!(
        entry.is_none_or(|e| !e.allow_private && e.ca_file.is_none() && e.kind.is_none()),
        "{entry:?}"
    );
    std::fs::remove_dir_all(pem.parent().unwrap().parent().unwrap()).unwrap();
}
