//! SB3 (docs/design/SIDEBAR.md §4, §5, R10, R11, R27): the list of projects and chats a page gets from
//! the home engine, its edits, and the move of a chat with no folder. The home is the temporary one of
//! `scripts/test-home.sh`.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use hae_config::projects;
use hae_core::{Session, SessionStore};
use hae_host::{Host, Slots, SlotsConfig, places};
use hae_protocol::wire::{PlacesListResult, SessionListParams, SessionOpenParams};
use hae_protocol::{AgentEvent, AttachKind, Attached, Message, Op, PermissionReply};
use serde_json::{Value, json};
use tokio::sync::mpsc::Receiver;

/// The home engine on folders of its own, and a page of a person.
struct Lobby {
    dir: tempfile::TempDir,
    slots: Slots,
    page: Client,
    /// `<data>/no-project`.
    none: PathBuf,
}

fn load(dir: &Path, cwd: &Path) -> hae_config::LoadedConfig {
    hae_config::load(&hae_config::LoadOptions {
        cwd: cwd.to_owned(),
        global_dir: Some(dir.join("global")),
        ..Default::default()
    })
    .unwrap()
}

fn slots(dir: &Path, project: &Path, cwd: PathBuf, replies: Vec<Reply>) -> Slots {
    let host = Host::from_parts(
        load(dir, project),
        Scripted::new(replies),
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

fn lobby(replies: Vec<Reply>) -> Lobby {
    let data = hae_config::data_dir().unwrap();
    let none = hae_config::places::make_no_project(&data).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let slots = slots(dir.path(), &none, home(), replies);
    let page = connect(&slots, browser());
    Lobby {
        dir,
        slots,
        page,
        none,
    }
}

impl Lobby {
    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn store(&self) -> &SessionStore {
        self.slots.host().store()
    }

    /// A folder outside the home, as the disk names it.
    fn folder(&self, name: &str) -> PathBuf {
        let dir = self.dir.path().canonicalize().unwrap().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn project(&self, name: &str) -> String {
        let folder = self.folder(name);
        projects::add(&self.state(), &folder, false).unwrap().0.id
    }

    fn chat(&self, id: &str, project: Option<&Path>, at: u64, typed: &str) {
        self.store()
            .save(&Session {
                id: id.into(),
                project: project.map(Path::to_owned),
                created_at: at,
                updated_at: at,
                messages: vec![Message::user(typed)],
                ..Session::default()
            })
            .unwrap();
    }

    async fn list(&self) -> PlacesListResult {
        let list = places::list(&self.slots, &self.page.id, json!({})).await;
        serde_json::from_value(list.unwrap()).unwrap()
    }

    /// Each chat with its place.
    async fn chats(&self) -> Vec<(String, Option<String>)> {
        (self.list().await.chats.into_iter())
            .map(|c| (c.id, c.place))
            .collect()
    }

    async fn edit(&self, id: &str, op: &str) -> Result<Value, Value> {
        let params = json!({"id": id, "op": op});
        (places::edit(&self.slots, &self.page.id, params).await).map_err(|e| e.data.unwrap())
    }

    /// The answer to a move, or why not.
    async fn go(&self, chat: &str, to: &str) -> Result<Value, Value> {
        let params = json!({"session": chat, "to": to});
        (places::move_chat(&self.slots, &self.page.id, params).await)
            .map_err(|e| e.data.map_or(Value::Null, |d| d["reason"].clone()))
    }
}

fn resume(id: &str) -> SessionOpenParams {
    SessionOpenParams {
        resume: Some(id.into()),
        ..new_session()
    }
}

async fn say(slots: &Slots, page: &Client, slot: &str) {
    let op = Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    };
    slots.op(&page.id, slot, op).await.unwrap();
}

/// The ask's permission; `None`: the turn ended without one.
async fn ask(rx: &mut Receiver<hae_host::Notice>) -> Option<(String, String)> {
    loop {
        match next(rx).await {
            hae_host::Notice::Event {
                event: AgentEvent::PermissionRequested { request },
                ..
            } => return Some((request.id, request.permission)),
            hae_host::Notice::Event {
                event: AgentEvent::TurnFinished { .. },
                ..
            } => return None,
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_chat_of_the_home_folder_stands_with_no_folder() {
    let l = lobby(Vec::new());
    let id = l.project("tamarind");
    let tamarind = l.folder("tamarind");
    l.chat("a", Some(&l.none), 1, "one");
    l.chat("b", Some(&home()), 2, "two");
    l.chat("c", Some(home().parent().unwrap()), 3, "three");
    l.chat("d", Some(&tamarind), 4, "four");
    // From before the key; and a folder that is not there any more.
    l.chat("e", None, 5, "five");
    l.chat("f", Some(&tamarind.join("deleted")), 6, "six");
    let place = |c: &str, p: Option<&String>| (c.to_owned(), p.cloned());
    let want = [
        place("d", Some(&id)),
        place("c", None),
        place("b", None),
        place("a", None),
    ];
    assert_eq!(l.chats().await, want, "newest first");
    assert!(l.list().await.folders.is_empty());
}

#[tokio::test]
async fn two_folders_of_one_name_say_where_they_stand() {
    let l = lobby(Vec::new());
    let (a, b) = (l.project("work/web"), l.project("garden-club/web"));
    std::fs::create_dir_all(home().join("code/here")).unwrap();
    projects::add(&l.state(), &home().join("code/here"), false).unwrap();
    let list = l.list().await;
    let shown = |n: usize| {
        let p = &list.projects[n];
        (p.id.clone(), p.name.clone(), p.path.clone())
    };
    let path = |name: &str| l.folder(name).display().to_string();
    assert_eq!(shown(1), (b, "web".into(), path("garden-club/web")));
    assert_eq!(shown(2), (a, "web".into(), path("work/web")));
    assert_eq!(list.projects[0].path, "~/code/here", "the home as shown");
    assert_eq!(list.home, "~");
    assert!(!list.machine.is_empty());
}

#[tokio::test]
async fn places_list_gives_nothing_of_a_chats_content() {
    let l = lobby(Vec::new());
    let mut chat = Session {
        id: "a".into(),
        project: Some(l.none.clone()),
        created_at: 1,
        updated_at: 2,
        messages: vec![
            Message::User {
                content: "EXPANDED template, <file>ATTACHED</file>".into(),
                attachments: vec![Attached {
                    kind: AttachKind::File,
                    name: "PASTED".into(),
                    path: None,
                    url: None,
                    bytes: 1,
                    picture: None,
                    refused: None,
                    note: None,
                }],
                steer: false,
                typed: Some(format!("/tidy \u{202e}now {}", "x".repeat(300))),
            },
            Message::Assistant {
                content: Some("ANSWER".into()),
                reasoning: Some("THOUGHT".into()),
                tool_calls: Vec::new(),
            },
            Message::user("SECOND"),
        ],
        ..Session::default()
    };
    l.store().save(&chat).unwrap();
    let list = places::list(&l.slots, &l.page.id, json!({})).await.unwrap();
    let row = &list["chats"][0];
    let keys: Vec<&String> = row.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 4, "{keys:?}");
    assert_eq!(
        (&row["updated_ms"], &row["created_ms"]),
        (&json!(2000), &json!(1000))
    );
    let title = row["title"].as_str().unwrap();
    assert!(title.starts_with("/tidy ") && title.chars().count() == 120);
    assert!(!title.contains('\u{202e}'), "{title}");
    let text = list.to_string();
    for word in [
        "EXPANDED", "ATTACHED", "PASTED", "ANSWER", "THOUGHT", "SECOND",
    ] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    chat.title = Some("Tidy".into());
    l.store().save(&chat).unwrap();
    assert_eq!(l.list().await.chats[0].title.as_deref(), Some("Tidy"));
}

#[tokio::test]
async fn a_project_taken_off_gives_no_chats() {
    let l = lobby(Vec::new());
    let id = l.project("harbour");
    l.chat("a", Some(&l.folder("harbour")), 1, "one");
    l.chat("b", Some(&l.folder("lighthouse")), 2, "two");
    assert_eq!(l.chats().await, [("a".into(), Some(id.clone()))]);
    l.edit(&id, "off").await.unwrap();
    let list = l.list().await;
    assert!(list.projects.is_empty() && list.chats.is_empty());
    // A folder with chats that nobody took off is offered.
    let offered: Vec<_> = (list.folders.iter()).map(|f| (&*f.name, f.chats)).collect();
    assert_eq!(offered, [("lighthouse", 1)]);
    l.edit(&id, "back").await.unwrap();
    assert_eq!(l.chats().await, [("a".into(), Some(id))]);
}

#[tokio::test]
async fn a_key_place_with_chats_is_not_named() {
    let l = lobby(Vec::new());
    let ssh = home().join(".ssh/work");
    std::fs::create_dir_all(&ssh).unwrap();
    for (n, folder) in [&ssh, &hae_config::config_dir().unwrap()]
        .into_iter()
        .enumerate()
    {
        l.chat(&format!("k{n}"), Some(folder), 1, "one");
    }
    // A link of an allowed name is not the folder it leads to.
    let link = l.folder("x").join("link");
    std::os::unix::fs::symlink(&ssh, &link).unwrap();
    l.chat("l", Some(&link), 1, "one");
    let list = l.list().await;
    assert!(list.chats.is_empty() && list.folders.is_empty(), "{list:?}");
}

#[tokio::test]
async fn places_edit_names_no_folder() {
    let l = lobby(Vec::new());
    let id = l.project("a");
    let before = projects::list(&l.state()).unwrap();
    for bad in ["/etc", "~", "../x", "", "3FA9C1D2", "3fa9c1d2/x"] {
        let e = l.edit(bad, "off").await.unwrap_err();
        assert_eq!(e["field"], "id", "{bad}");
    }
    let e = l.edit("00000000", "off").await.unwrap_err();
    assert_eq!(e["reason"], "gone");
    // A folder beside the op is nothing.
    let params = json!({"id": id, "op": "fold", "path": "/etc"});
    let done = places::edit(&l.slots, &l.page.id, params).await;
    assert!(done.is_ok());
    let after = projects::list(&l.state()).unwrap();
    assert!(after[0].folded);
    assert_eq!(
        (&after[0].path, after.len()),
        (&before[0].path, before.len())
    );
}

#[tokio::test]
async fn a_found_folder_takes_its_chats() {
    let l = lobby(Vec::new());
    let id = l.project("almanac");
    let (old, other) = (l.folder("almanac"), l.folder("other"));
    l.chat("a", Some(&old), 1, "one");
    l.chat("b", Some(&other), 2, "two");
    let new = old.with_file_name("almanac-2");
    std::fs::rename(&old, &new).unwrap();
    let list = l.list().await;
    assert!(list.projects[0].gone);
    assert_eq!(list.chats[0].place.as_ref(), Some(&id), "still to be read");
    projects::found(&l.state(), &id, &new).unwrap();
    let list = l.list().await;
    let shown = &list.projects[0];
    assert_eq!((&*shown.name, shown.gone), ("almanac-2", false));
    assert_eq!(list.chats.len(), 1);
    assert_eq!(list.chats[0].place, Some(id));
    let project = |id: &str| l.store().load(id).unwrap().project;
    assert_eq!((project("a"), project("b")), (Some(new), Some(other)));
}

#[tokio::test]
async fn settling_twice_changes_nothing() {
    let l = lobby(Vec::new());
    let id = l.project("almanac");
    let old = l.folder("almanac");
    l.chat("a", Some(&old), 1, "one");
    std::fs::rename(&old, old.with_file_name("found")).unwrap();
    projects::found(&l.state(), &id, &old.with_file_name("found")).unwrap();
    let files = || {
        let read = |p: PathBuf| std::fs::read(p).unwrap();
        (
            read(l.store().dir.join("a.json")),
            read(l.state().join(projects::FILE)),
        )
    };
    let first = l.list().await;
    let settled = files();
    assert_eq!((l.list().await, files()), (first, settled));
    // The old folder made again is another one, and takes nothing.
    std::fs::create_dir(&old).unwrap();
    projects::add(&l.state(), &old, false).unwrap();
    assert_eq!(l.chats().await, [("a".into(), Some(id))]);
}

#[tokio::test]
async fn a_running_chat_does_not_move() {
    let mut held = text(&["done"]);
    let gate = Arc::new(tokio::sync::Notify::new());
    held.gate = Some(gate.clone());
    let l = lobby(vec![held]);
    let to = l.project("notes");
    let (chat, mut rx) = open(&l.slots, &l.page, new_session()).await;
    say(&l.slots, &l.page, &chat.slot).await;
    until(&mut rx, |e| matches!(e, AgentEvent::TurnStarted)).await;
    let id = chat.snapshot.session_id;
    // Its file is there from the first message on.
    while l.store().load(&id).is_err() {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(l.go(&id, &to).await, Err("running".into()));
    assert_eq!(l.store().load(&id).unwrap().project, Some(l.none.clone()));
    gate.notify_one();
    until_finished(&mut rx).await;
    // At rest it is closed and goes.
    l.go(&id, &to).await.unwrap();
    assert!(l.slots.slot_ids(&l.page.id).is_empty());
    assert_eq!(l.chats().await, [(id, Some(to))]);
}

#[tokio::test]
async fn a_chat_of_a_project_does_not_move() {
    let l = lobby(Vec::new());
    let (a, b) = (l.project("a"), l.project("b"));
    l.chat("p", Some(&l.folder("a")), 1, "one");
    l.chat("q", None, 1, "one");
    l.chat("r", Some(&home()), 1, "one");
    for chat in ["p", "q"] {
        assert_eq!(l.go(chat, &b).await, Err("not_loose".into()), "{chat}");
    }
    assert_eq!(l.go("none", &b).await, Err(Value::Null));
    // To a folder that is there alone.
    std::fs::rename(l.folder("a"), l.folder("a").with_file_name("a2")).unwrap();
    for to in [&*a, "00000000"] {
        assert_eq!(l.go("r", to).await, Err("gone".into()), "{to}");
    }
    // One of the home goes too, to a project that is then on the list; and no second time, also when
    // a terminal took it back to the home.
    l.edit(&b, "off").await.unwrap();
    l.go("r", &b).await.unwrap();
    assert!(l.list().await.projects.iter().any(|p| p.id == b));
    assert_eq!(l.go("r", &b).await, Err("not_loose".into()));
    let mut back = l.store().load("r").unwrap();
    back.project = Some(home());
    l.store().save(&back).unwrap();
    assert_eq!(l.go("r", &b).await, Err("not_loose".into()));
}

#[tokio::test]
async fn a_moved_chat_asks_again() {
    let read = |file: &Path| {
        let args = json!({ "filePath": file }).to_string();
        calls(&[("r", "read", &args)])
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().canonicalize().unwrap().join("invoice.txt");
    std::fs::write(&file, "42").unwrap();
    let l = lobby(vec![read(&file), text(&["a"]), read(&file), text(&["b"])]);
    let to = l.project("notes");
    let (chat, mut rx) = open(&l.slots, &l.page, new_session()).await;
    let id = chat.snapshot.session_id.clone();
    assert!(chat.snapshot.moved.is_none());
    say(&l.slots, &l.page, &chat.slot).await;
    let (request_id, permission) = ask(&mut rx).await.expect("an ask");
    assert_eq!(permission, "external_directory");
    // A chat that waits does not move either.
    assert_eq!(l.go(&id, &to).await, Err("running".into()));
    let always = Op::PermissionReply {
        request_id,
        reply: PermissionReply::Always,
    };
    l.slots.op(&l.page.id, &chat.slot, always).await.unwrap();
    assert_eq!(ask(&mut rx).await, None);
    say(&l.slots, &l.page, &chat.slot).await;
    assert_eq!(ask(&mut rx).await, None, "allowed for this chat");
    l.go(&id, &to).await.unwrap();

    let notes = l.folder("notes");
    let replies = vec![read(&file), text(&["c"]), text(&["d"])];
    let project = slots(l.dir.path(), &notes, notes.clone(), replies);
    let page = connect(&project, browser());
    let (chat, mut rx) = open(&project, &page, resume(&id)).await;
    let moved = chat.snapshot.moved.clone().expect("where it came from");
    assert_eq!(moved.after as usize, chat.snapshot.history.len());
    assert_eq!(
        (&*moved.name, &*moved.path),
        ("notes", &*notes.display().to_string())
    );
    say(&project, &page, &chat.slot).await;
    let (request_id, permission) = ask(&mut rx).await.expect("asked again");
    assert_eq!(permission, "external_directory");
    let no = Op::PermissionReply {
        request_id,
        reply: PermissionReply::Once,
    };
    project.op(&page.id, &chat.slot, no).await.unwrap();
    assert_eq!(ask(&mut rx).await, None);
    // The line stays where it was while the chat goes on.
    let now = project.snapshot(&page.id, &chat.slot).unwrap();
    assert_eq!(now.moved, Some(moved.clone()));
    assert!(now.history.len() > moved.after as usize);
    project.shutdown().await;

    // The person went back to before the move: the line ends the chat, and the file keeps the place
    // while the turns can come back; the next message fixes it.
    let store = l.store();
    let mut back = store.load(&id).unwrap();
    assert_eq!(back.project, Some(notes.clone()));
    back.messages.truncate(2);
    back.went_back = 1;
    store.save(&back).unwrap();
    let project = slots(l.dir.path(), &notes, notes.clone(), vec![text(&["e"])]);
    let page = connect(&project, browser());
    let (chat, mut rx) = open(&project, &page, resume(&id)).await;
    assert_eq!(chat.snapshot.moved.map(|m| m.after), Some(2));
    assert_eq!(store.load(&id).unwrap().moved, Some(moved));
    say(&project, &page, &chat.slot).await;
    until_finished(&mut rx).await;
    assert_eq!(store.load(&id).unwrap().moved.map(|m| m.after), Some(2));
    project.shutdown().await;
}

/// R26 and D11: under a parent every chat of the list opens in the engine of its place, and in no other.
#[tokio::test]
async fn under_a_parent_a_chat_opens_where_the_list_shows_it() {
    let l = lobby(Vec::new());
    let id = l.project("harbour");
    let lost = l.folder("harbour");
    l.chat("a", Some(&l.none), 1, "one");
    l.chat("b", Some(&home()), 2, "two");
    l.chat("c", Some(home().parent().unwrap()), 3, "three");
    l.chat("d", Some(&lost), 4, "four");
    std::fs::rename(&lost, lost.with_file_name("away")).unwrap();
    let engine = |cwd: PathBuf, gone: Option<&PathBuf>| {
        let mut host = Host::from_parts(
            load(l.dir.path(), &l.none),
            Scripted::new(Vec::new()),
            cwd,
            Vec::new(),
            l.dir.path().join("data"),
            Some(l.state()),
        )
        .unwrap();
        if let Some(gone) = gone {
            host = host.with_gone(gone.clone());
        }
        let config = SlotsConfig {
            under_parent: true,
            ..SlotsConfig::default()
        };
        Slots::new(Arc::new(host), config)
    };
    let of_home = engine(home(), None);
    let of_lost = engine(l.none.clone(), Some(&lost));
    let shown = l.chats().await;
    for (slots, place) in [(&of_home, None), (&of_lost, Some(id))] {
        let page = connect(slots, browser());
        let rows = slots.list(&SessionListParams::default()).unwrap().sessions;
        let rows: Vec<String> = rows.into_iter().map(|r| r.id).collect();
        let here = shown.iter().filter(|(_, p)| *p == place);
        assert_eq!(rows, here.map(|(c, _)| c.clone()).collect::<Vec<_>>());
        for (chat, of) in &shown {
            let opened = slots.open(&page.id, resume(chat)).await;
            assert_eq!(opened.is_ok(), *of == place, "{chat} in {place:?}");
        }
        slots.shutdown().await;
    }
}
