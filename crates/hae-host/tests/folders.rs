//! SB6 (docs/design/SIDEBAR.md §6.2, R2, R3, R13 to R16): the folder chooser of a page in a browser.
//! The home is the temporary one of `scripts/test-home.sh`; each test has a folder of its own in it.
#![cfg(unix)]

mod common;

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use common::*;
use hae_config::projects;
use hae_core::Session;
use hae_host::folders::{self, Offer};
use hae_host::{Host, Slots, SlotsConfig, places};
use hae_protocol::Message;
use hae_protocol::wire::{FoldersListResult, FoldersWhy, PlacesListResult};
use serde_json::{Value, json};

struct Lobby {
    dir: tempfile::TempDir,
    slots: Slots,
    page: Client,
    /// What the terminal of `hae serve` was told.
    said: Arc<Mutex<Vec<String>>>,
}

fn load(dir: &Path, cwd: &Path) -> hae_config::LoadedConfig {
    hae_config::load(&hae_config::LoadOptions {
        cwd: cwd.to_owned(),
        global_dir: Some(dir.join("global")),
        ..Default::default()
    })
    .unwrap()
}

fn slots(dir: &Path, project: &Path, cwd: PathBuf) -> Slots {
    let host = Host::from_parts(
        load(dir, project),
        Scripted::new(Vec::new()),
        cwd,
        Vec::new(),
        dir.join("data"),
        Some(dir.join("state")),
    );
    Slots::new(Arc::new(host.unwrap()), SlotsConfig::default())
}

fn home() -> PathBuf {
    assert!(std::env::var_os("HAE_TEST_REAL_HOME").is_some());
    std::env::home_dir().unwrap().canonicalize().unwrap()
}

fn make(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    dir.to_owned()
}

fn lobby() -> Lobby {
    let none = hae_config::places::make_no_project(&hae_config::data_dir().unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let slots = slots(dir.path(), &none, home());
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = said.clone();
    (slots.host().settings()).set_terminal(Arc::new(move |line| sink.lock().unwrap().push(line)));
    let page = connect(&slots, browser());
    Lobby {
        dir,
        slots,
        page,
        said,
    }
}

impl Lobby {
    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn chat(&self, project: &Path) {
        let id = format!("c{}", project.display().to_string().len());
        let session = Session {
            id,
            project: Some(project.to_owned()),
            messages: vec![Message::user("hello")],
            ..Session::default()
        };
        self.slots.host().store().save(&session).unwrap();
    }

    /// The list, or why it was refused.
    async fn ask(&self, params: Value) -> Result<FoldersListResult, String> {
        (folders::list(&self.slots, &self.page.id, Offer::All, params).await)
            .map(|v| serde_json::from_value(v).unwrap())
            .map_err(|e| reason(&e.data))
    }

    async fn names(&self, path: &str) -> Vec<String> {
        let list = self.ask(json!({ "path": path })).await.unwrap();
        assert_eq!(list.why, None, "{path}");
        list.names.into_iter().map(|n| n.name).collect()
    }

    async fn open(&self, offer: Offer, path: &str) -> Result<String, String> {
        (folders::open(&self.slots, &self.page.id, offer, json!({ "path": path })).await)
            .map(|v| v["id"].as_str().unwrap().to_owned())
            .map_err(|e| reason(&e.data))
    }
}

fn reason(data: &Option<Value>) -> String {
    let data = data.as_ref().expect("a reason");
    data["reason"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn folders_list_answers_names_of_folders_only() {
    let l = lobby();
    let at = make(&home().join("names"));
    for dir in ["work/inside", "Archive", "beta", "photos\u{202e}gnp"] {
        make(&at.join(dir));
    }
    std::fs::write(at.join("letter.txt"), "a secret line").unwrap();
    symlink(at.join("letter.txt"), at.join("to-a-file")).unwrap();
    let id = projects::add(&l.state(), &at.join("beta"), false)
        .unwrap()
        .0
        .id;

    let raw = folders::list(&l.slots, &l.page.id, Offer::All, json!({"path": "~/names"}));
    let raw = raw.await.unwrap();
    // Every key there is: no file, size, date or count of what is in a folder.
    let row = |name: &str| json!({"name": name, "path": format!("~/names/{name}")});
    let mut beta = row("beta");
    beta["listed"] = json!(id);
    let want = json!({
        "machine": hae_config::places::machine(),
        "at": "~/names",
        "root": "~",
        "names": [row("Archive"), beta, row("photos\u{202e}gnp"), row("work")],
    });
    assert_eq!(raw, want);

    // Letters: every word, in any case, and é in either form.
    make(&at.join("Cafe\u{301} notes"));
    let found = |text: &'static str| l.ask(json!({"path": "~/names", "text": text}));
    let names =
        |r: FoldersListResult| -> Vec<String> { r.names.into_iter().map(|n| n.name).collect() };
    assert_eq!(names(found("NOTES caf\u{e9}").await.unwrap()).len(), 1);
    assert_eq!(names(found("arch").await.unwrap()), ["Archive"]);
    assert!(
        names(found("inside").await.unwrap()).is_empty(),
        "one level"
    );
    // The home is where it starts.
    let first = l.ask(Value::Null).await.unwrap();
    assert_eq!((first.at.as_str(), first.root.as_str()), ("~", "~"));
    assert!(first.names.iter().any(|n| n.path == "~/names"));
    // The machine: the home and its disks, never the real root.
    let top = l.ask(json!({"path": "/"})).await.unwrap();
    assert_eq!((top.at.as_str(), top.root.as_str()), ("/", "/"));
    assert_eq!(top.names[0].path, "~");
    for disk in &top.names[1..] {
        assert!(
            !["/etc", "/usr", "/"].contains(&disk.path.as_str()),
            "{disk:?}"
        );
    }
}

#[tokio::test]
async fn folders_list_never_names_a_key_a_hidden_or_a_protected_folder() {
    hae_core::install_door();
    let l = lobby();
    let home = home();
    for dir in [
        ".ssh/old",
        ".aws",
        ".notes/x",
        "Library/Keychains",
        "seen/.git",
        "seen/src",
    ] {
        make(&home.join(dir));
    }
    if cfg!(target_os = "macos") {
        let done = std::process::Command::new("/usr/bin/chflags")
            .arg("hidden")
            .arg(home.join("Library"))
            .status();
        assert!(done.unwrap().success());
    }
    let names = l.names("~").await;
    assert!(names.contains(&"seen".to_owned()), "{names:?}");
    assert!(names.iter().all(|n| !n.starts_with('.')), "{names:?}");
    if cfg!(target_os = "macos") {
        assert!(!names.contains(&"Library".to_owned()), "the hidden flag");
        assert_eq!(
            l.ask(json!({"path": "~/Library"})).await.unwrap_err(),
            "hidden"
        );
    }
    assert_eq!(l.names("~/seen").await, ["src"]);
    // Asked for by name: the same answer, there or not ([S120]).
    let outside = l.dir.path().canonicalize().unwrap();
    for (path, why) in [
        ("~/.ssh", "keys"),
        ("~/.ssh/old", "keys"),
        ("~/.ssh/not-made", "keys"),
        ("~/.aws/not-made", "keys"),
        ("~/.config/hae", "protected"),
        ("~/.local/share/hae/sessions", "protected"),
        ("~/.notes", "hidden"),
        ("~/.notes/x", "hidden"),
        ("~/.not-made", "hidden"),
        ("/etc", "outside"),
        ("/etc/not-made", "outside"),
        ("/usr/local", "outside"),
        (outside.to_str().unwrap(), "outside"),
        (home.parent().unwrap().to_str().unwrap(), "outside"),
        ("~/seen/..", "outside"),
        ("~/../../etc", "outside"),
        ("~root", "outside"),
        ("seen", "outside"),
        ("", "outside"),
    ] {
        assert_eq!(
            l.ask(json!({"path": path})).await.unwrap_err(),
            why,
            "{path:?}"
        );
    }
    for path in ["~/not-made", "~/seen/not-made"] {
        assert_eq!(
            l.ask(json!({"path": path})).await.unwrap().why,
            Some(FoldersWhy::Gone)
        );
    }
}

#[tokio::test]
async fn a_link_to_a_refused_place_is_not_listed() {
    let l = lobby();
    let home = home();
    let at = make(&home.join("links"));
    make(&home.join(".gnupg/private"));
    make(&home.join(".hid/plain"));
    make(&home.join("real/plain"));
    for (to, name) in [
        (home.join(".gnupg"), "a-keys"),
        (home.join(".gnupg/private"), "b-in-keys"),
        (home.join(".hid/plain"), "c-hidden"),
        (PathBuf::from("/etc"), "d-etc"),
        (PathBuf::from("/"), "e-root"),
        (home.join("nowhere"), "f-broken"),
        (home.join("real/plain"), "good"),
        (at.join("loop"), "loop"),
    ] {
        symlink(to, at.join(name)).unwrap();
    }
    assert_eq!(l.names("~/links").await, ["good"]);
    // Gone into, it is where it leads.
    let good = l.ask(json!({"path": "~/links/good"})).await.unwrap();
    assert_eq!(good.at, "~/real/plain");
    for (name, why) in [
        ("a-keys", "keys"),
        ("c-hidden", "hidden"),
        ("d-etc", "outside"),
    ] {
        let path = format!("~/links/{name}");
        assert_eq!(l.ask(json!({ "path": path })).await.unwrap_err(), why);
        assert_eq!(l.open(Offer::All, &path).await.unwrap_err(), why);
    }
}

#[tokio::test]
async fn a_folder_the_system_does_not_allow_says_so() {
    let l = lobby();
    let shut = make(&home().join("shut"));
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    let answer = l.ask(json!({"path": "~/shut"})).await.unwrap();
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
    // As root every folder opens.
    if !nix_is_root() {
        assert_eq!(answer.why, Some(FoldersWhy::Refused));
    }
    assert!(answer.names.is_empty());
}

fn nix_is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(home()).unwrap().uid() == 0
}

#[tokio::test]
async fn a_page_opens_only_a_folder_the_judge_and_the_chooser_take() {
    let l = lobby();
    let home = home();
    for dir in [
        "shop/web",
        "repo/.git",
        "repo/src",
        ".dot/inner",
        ".kube",
        "holds",
    ] {
        make(&home.join(dir));
    }
    for (path, why) in [
        ("~", "home"),
        ("/", "home"),
        (home.parent().unwrap().to_str().unwrap(), "home"),
        ("~/.kube", "keys"),
        ("~/.config", "keys"),
        ("~/.local/share/hae", "protected"),
        ("~/.dot/inner", "hidden"),
        ("~/.dot/not-made", "hidden"),
        ("/etc", "outside"),
        ("/etc/not-made", "outside"),
        ("~/shop/../.kube", "outside"),
        ("~/not-made", "gone"),
    ] {
        assert_eq!(l.open(Offer::All, path).await.unwrap_err(), why, "{path}");
    }
    assert!(projects::list(&l.state()).unwrap().is_empty());
    let id = l.open(Offer::All, "~/shop/web").await.unwrap();
    assert_eq!(
        l.open(Offer::All, "~/shop/web").await.unwrap(),
        id,
        "the one it has"
    );
    // The folder its engine takes for its project.
    let repo = l.open(Offer::All, "~/repo/src").await.unwrap();
    let list = projects::list(&l.state()).unwrap();
    assert_eq!((&list[0].id, &list[0].path), (&repo, &home.join("repo")));
    // For a chat that moves it stays off the list.
    let off = json!({"path": "~/holds", "off": true});
    (folders::open(&l.slots, &l.page.id, Offer::All, off).await).unwrap();
    let held = projects::list(&l.state()).unwrap();
    assert!(
        held.iter()
            .find(|p| p.path == home.join("holds"))
            .unwrap()
            .off
    );
    // A hidden folder that has chats is offered, so it opens; one inside it is not.
    let dot = home.join(".dot");
    l.chat(&dot);
    let offered: PlacesListResult =
        serde_json::from_value(places::list(&l.slots, &l.page.id, json!({})).await.unwrap())
            .unwrap();
    assert_eq!(offered.folders[0].path, "~/.dot");
    assert!(l.open(Offer::All, "~/.dot").await.is_ok());
    assert_eq!(
        l.open(Offer::All, "~/.dot/inner").await.unwrap_err(),
        "hidden"
    );
}

#[tokio::test]
async fn folders_browse_off_opens_only_folders_with_chats() {
    let l = lobby();
    let home = home();
    for dir in ["had/chats", "never/used"] {
        make(&home.join(dir));
    }
    l.chat(&home.join("had/chats"));
    let list = folders::list(&l.slots, &l.page.id, Offer::Known, json!({"path": "~/had"}));
    let list: FoldersListResult = serde_json::from_value(list.await.unwrap()).unwrap();
    assert_eq!((list.why, list.names.len()), (Some(FoldersWhy::Off), 0));
    // There or not: the same.
    for path in ["~/never/used", "~/never/made", "~/had", "/etc"] {
        assert_eq!(
            l.open(Offer::Known, path).await.unwrap_err(),
            "off",
            "{path}"
        );
    }
    assert!(l.open(Offer::Known, "~/had/chats").await.is_ok());
    assert_eq!(l.open(Offer::Off, "~/had/chats").await.unwrap_err(), "off");
    // Nor by saying that a gone project is there now.
    let gone = make(&l.dir.path().join("gone"));
    let id = projects::add(&l.state(), &gone, false).unwrap().0.id;
    std::fs::remove_dir(&gone).unwrap();
    let now = json!({"id": id, "path": "~/never/used"});
    let refused = folders::found(&l.slots, &l.page.id, Offer::Known, now).await;
    assert_eq!(reason(&refused.unwrap_err().data), "off");
}

#[tokio::test]
async fn a_folder_opened_from_the_page_is_said_in_the_terminal() {
    let l = lobby();
    make(&home().join("told\u{202e}\n/deep"));
    l.open(Offer::All, "~/told\u{202e}\n/deep").await.unwrap();
    l.open(Offer::All, "~/told\u{202e}\n/deep").await.unwrap();
    assert!(l.open(Offer::All, "~/not-there").await.is_err());
    let said = l.said.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "once, and no refusal: {said:?}");
    assert!(said[0].starts_with("opened ~/told"), "{said:?}");
    assert!(
        said[0].ends_with("/deep as a project, from the page"),
        "{said:?}"
    );
    assert!(!said[0].contains(['\n', '\u{202e}']), "{said:?}");
}

#[tokio::test]
async fn a_found_folder_is_said_and_takes_its_chats() {
    let l = lobby();
    let home = home();
    let lost = make(&home.join("almanac"));
    let id = projects::add(&l.state(), &lost, false).unwrap().0.id;
    l.chat(&lost);
    let found = |path: &'static str| {
        let params = json!({"id": id, "path": path});
        async {
            (folders::found(&l.slots, &l.page.id, Offer::All, params).await)
                .map_err(|e| reason(&e.data))
        }
    };
    make(&home.join("moved"));
    assert_eq!(found("~/moved").await.unwrap_err(), "listed", "it is there");
    std::fs::rename(&lost, home.join("moved/almanac")).unwrap();
    assert_eq!(found("~/.ssh").await.unwrap_err(), "keys");
    assert_eq!(found("~").await.unwrap_err(), "home");
    assert_eq!(found("~/moved/almanac").await.unwrap(), json!({}));
    let project = &projects::list(&l.state()).unwrap()[0];
    assert_eq!(project.path, home.join("moved/almanac"));
    assert!(project.was.is_empty(), "settled at once");
    let list = places::list(&l.slots, &l.page.id, json!({})).await.unwrap();
    assert_eq!(list["chats"][0]["place"], json!(id));
    assert_eq!(l.said.lock().unwrap().len(), 1);
    let bad = json!({"id": "~/moved", "path": "~/moved"});
    let bad = folders::found(&l.slots, &l.page.id, Offer::All, bad).await;
    assert_eq!(bad.unwrap_err().data.unwrap()["field"], "id");
}

/// R3: the folder's own hook waits in Review, as after `cd` and `hae`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_opened_from_the_page_still_waits_for_trust() {
    let l = lobby();
    let folder = make(&home().join("brought"));
    let hook = r#"{"hooks": {"fmt": {"event": "post_tool", "command": "true"}}}"#;
    std::fs::write(folder.join("hae.jsonc"), hook).unwrap();
    l.open(Offer::All, "~/brought").await.unwrap();
    let engine = slots(l.dir.path(), &folder, folder.clone());
    let page = connect(&engine, browser());
    let (opened, _rx) = open(&engine, &page, new_session()).await;
    let mut waiting = Vec::new();
    for _ in 0..500 {
        waiting = (engine.trust_list(&page.id, &opened.slot).unwrap().items)
            .into_iter()
            .map(|i| (i.item.id, i.status))
            .collect();
        if !waiting.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        waiting,
        [("fmt".to_owned(), hae_protocol::TrustStatus::Pending)]
    );
    engine.shutdown().await;
}

static LOG: LazyLock<Arc<Mutex<Vec<u8>>>> = LazyLock::new(Arc::default);

#[derive(Clone)]
struct Log;

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        LOG.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// R14: no log at its most verbose, and no file of Haecceity's, holds a name the chooser gave.
#[tokio::test]
async fn nothing_of_folders_list_is_logged() {
    let log = tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::TRACE)
        .with_writer(|| Log)
        .finish();
    tracing::subscriber::set_global_default(log).unwrap();
    tracing::info!("the log is read");
    let l = lobby();
    make(&home().join("quay/lantern-street"));
    assert_eq!(l.names("~/quay").await, ["lantern-street"]);
    let text = json!({"path": "~/quay", "text": "lantern"});
    assert_eq!(l.ask(text).await.unwrap().names.len(), 1);
    let _ = l.ask(json!({"path": "~/.ssh/lantern-street"})).await;
    let log = String::from_utf8_lossy(&LOG.lock().unwrap()).into_owned();
    assert!(log.contains("the log is read"));
    assert!(!log.contains("lantern"), "{log}");
    let mut left = vec![l.dir.path().to_owned(), hae_config::data_dir().unwrap()];
    let mut files = 0;
    while let Some(at) = left.pop() {
        if at.is_dir() {
            left.extend(std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()));
        } else {
            files += 1;
            let bytes = std::fs::read(&at).unwrap();
            assert!(
                !String::from_utf8_lossy(&bytes).contains("lantern"),
                "{at:?}"
            );
        }
    }
    assert!(files > 0, "the list of projects at least");
}
