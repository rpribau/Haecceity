//! SIDEBAR.md R26 and §7.1: an engine under a parent opens only the chats of its own place, and every
//! list hears once that a chat's state changed.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use hae_host::{Control, Host, Slots, SlotsConfig};
use hae_protocol::catalog::ChatState;
use hae_protocol::wire::{SessionListParams, SessionOpenParams, SessionRenameParams, codes};
use hae_protocol::{AgentEvent, Op, PermissionReply};
use serde_json::json;

fn under_parent() -> SlotsConfig {
    SlotsConfig {
        under_parent: true,
        ..SlotsConfig::default()
    }
}

/// An engine on `project`, working in `cwd`, over the chats and settings of `dir`.
fn engine(dir: &Path, project: &Path, cwd: &Path, config: SlotsConfig) -> Slots {
    std::fs::create_dir_all(project.join(".git")).unwrap();
    let loaded = hae_config::load(&hae_config::LoadOptions {
        cwd: project.to_path_buf(),
        global_dir: Some(dir.join("global")),
        ..Default::default()
    })
    .unwrap();
    let replies = (0..4).map(|_| text(&["done"])).collect();
    let host = Host::from_parts(
        loaded,
        Scripted::new(replies),
        cwd.to_path_buf(),
        Vec::new(),
        dir.join("data"),
        Some(dir.join("state")),
    )
    .unwrap();
    Slots::new(Arc::new(host), config)
}

/// The engine of the chats with no folder, in the temporary home of `scripts/test-home.sh`.
fn home_engine(dir: &Path, config: SlotsConfig) -> Slots {
    assert!(std::env::var_os("HAE_TEST_REAL_HOME").is_some());
    let data = hae_config::data_dir().unwrap();
    let folder = hae_config::places::make_no_project(&data).unwrap();
    engine(dir, &folder, &std::env::home_dir().unwrap(), config)
}

fn resume(id: &str) -> SessionOpenParams {
    SessionOpenParams {
        resume: Some(id.into()),
        ..new_session()
    }
}

fn save(slots: &Slots, id: &str, project: Option<&Path>) {
    let chat = hae_core::Session {
        id: id.into(),
        project: project.map(Path::to_path_buf),
        messages: vec![hae_protocol::Message::user("hi")],
        ..Default::default()
    };
    slots.host().store().save(&chat).unwrap();
}

fn project_of(slots: &Slots, id: &str) -> std::path::PathBuf {
    slots.host().store().load(id).unwrap().project.unwrap()
}

/// `Op::UserInput`, and the turn to its end.
async fn turn(slots: &Slots, page: &Client, chat: &str) {
    let (opened, mut rx) = open(slots, page, resume(chat)).await;
    let go = Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    };
    slots.op(&page.id, &opened.slot, go).await.unwrap();
    until_finished(&mut rx).await;
}

#[tokio::test]
async fn an_engine_opens_only_its_own_chats() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().canonicalize().unwrap();
    let (a, b) = (dir.join("a"), dir.join("b"));
    let own = engine(&dir, &a, &a, under_parent());
    let home = home_engine(&dir, under_parent());
    save(&own, "ses_a", Some(&a));
    save(&own, "ses_b", Some(&b));
    save(&own, "ses_inside", Some(&a.join("inside")));
    save(&own, "ses_none", None);
    let page = connect(&own, browser());
    let lobby = connect(&home, browser());
    let (chat, _rx) = open(&own, &page, resume("ses_a")).await;
    let refused = |e: hae_protocol::wire::RpcError| {
        assert_eq!(e.code, codes::OP_NOT_ALLOWED, "{e:?}");
        assert_eq!(e.data, Some(json!({"reason": "not_here"})), "{e:?}");
    };
    for id in ["ses_b", "ses_inside", "ses_none"] {
        refused(own.open(&page.id, resume(id)).await.unwrap_err());
        // Nor into a chat that is open.
        let load = Op::LoadSession { id: id.into() };
        refused(own.op(&page.id, &chat.slot, load).await.unwrap_err());
    }
    for id in ["ses_a", "ses_b", "ses_none"] {
        refused(home.open(&lobby.id, resume(id)).await.unwrap_err());
    }
    // One that is not there is no other place's.
    let e = own.open(&page.id, resume("ses_x")).await.unwrap_err();
    assert_eq!(e.code, codes::UNKNOWN_SLOT_OR_SESSION);
    let listed = own.list(&SessionListParams::default()).unwrap().sessions;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(project_of(&own, "ses_b"), b, "nothing was rewritten");
    own.shutdown().await;
    home.shutdown().await;

    // With no parent there is one engine, and `--session` opens any chat, as before (D12).
    let alone = engine(&dir, &a, &a, SlotsConfig::default());
    let page = connect(&alone, browser());
    open(&alone, &page, resume("ses_b")).await;
    alone.shutdown().await;
}

#[tokio::test]
async fn a_chat_is_never_live_in_two_engines() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().canonicalize().unwrap();
    let engines = [
        engine(&dir, &dir.join("a"), &dir.join("a"), under_parent()),
        engine(&dir, &dir.join("b"), &dir.join("b"), under_parent()),
        home_engine(&dir, under_parent()),
    ];
    let places = [
        dir.join("a"),
        dir.join("b"),
        engines[2].host().project_root().to_path_buf(),
        std::env::home_dir().unwrap(),
    ];
    for (n, place) in places.iter().enumerate() {
        let id = format!("ses_{n}");
        save(&engines[0], &id, Some(place));
        let mut live = 0;
        for slots in &engines {
            let page = connect(slots, browser());
            live += usize::from(slots.open(&page.id, resume(&id)).await.is_ok());
            // And again from another page of the same engine: the same slot.
            let other = connect(slots, browser());
            if let Ok((again, _)) = slots.open(&other.id, resume(&id)).await {
                assert!(again.attached);
            }
        }
        assert_eq!(live, 1, "{}", place.display());
    }
    for slots in engines {
        slots.shutdown().await;
    }
}

/// D11: a chat `hae` made in the home folder.
#[tokio::test]
async fn a_home_chat_opened_in_the_page_becomes_the_home_engines() {
    let dir = tempfile::tempdir().unwrap();
    let home = std::env::home_dir().unwrap();
    let slots = home_engine(dir.path(), under_parent());
    save(&slots, "ses_home", Some(&home));
    let page = connect(&slots, browser());
    let listed = slots.list(&SessionListParams::default()).unwrap().sessions;
    assert_eq!(listed.len(), 1, "{listed:?}");
    // Named from the list before it is opened.
    let name = SessionRenameParams {
        id: "ses_home".into(),
        title: "from the terminal".into(),
    };
    slots.rename(&page.id, name).await.unwrap();
    assert_eq!(project_of(&slots, "ses_home"), home);
    turn(&slots, &page, "ses_home").await;
    slots.shutdown().await;
    assert_eq!(
        project_of(&slots, "ses_home"),
        slots.host().project_root(),
        "the empty folder"
    );
    let chat = slots.host().store().load("ses_home").unwrap();
    assert_eq!(chat.title.as_deref(), Some("from the terminal"));

    // Loaded into an open chat, the same. One of a project is never taken, also with no parent to
    // refuse it.
    let alone = home_engine(dir.path(), SlotsConfig::default());
    let project = dir.path().join("b");
    save(&alone, "ses_again", Some(&home));
    save(&alone, "ses_b", Some(&project));
    let page = connect(&alone, browser());
    let (chat, mut rx) = open(&alone, &page, new_session()).await;
    for (id, place) in [
        ("ses_again", alone.host().project_root()),
        ("ses_b", project.as_path()),
    ] {
        let load = Op::LoadSession { id: id.into() };
        alone.op(&page.id, &chat.slot, load).await.unwrap();
        let go = Op::UserInput {
            text: "go".into(),
            attachments: Vec::new(),
        };
        alone.op(&page.id, &chat.slot, go).await.unwrap();
        until_finished(&mut rx).await;
        assert_eq!(project_of(&alone, id), place, "{id}");
    }
    alone.shutdown().await;
}

/// The states `session/list` gives at each `host/sessions_changed` queued by now.
fn told(page: &mut Client) -> usize {
    std::iter::from_fn(|| page.control.try_recv().ok())
        .filter(|c| *c == Control::SessionsChanged)
        .count()
}

#[tokio::test]
async fn a_change_of_state_is_told_once() {
    let bash = json!({"command": "echo hi", "description": "say hi"}).to_string();
    // Two asks, then an answer; then a turn that fails.
    let ask = calls(&[("c1", "bash", &bash)]);
    let env = env(vec![ask, calls(&[("c2", "bash", &bash)]), text(&["done"])]);
    let page = connect(&env.slots, browser());
    let mut other = connect(&env.slots, browser());
    let (chat, mut rx) = open(&env.slots, &page, new_session()).await;
    let state = || {
        env.slots
            .list(&SessionListParams::default())
            .unwrap()
            .sessions[0]
            .state
    };
    let send = async |op| env.slots.op(&page.id, &chat.slot, op).await.unwrap();
    let input = || Op::UserInput {
        text: "go".into(),
        attachments: Vec::new(),
    };
    told(&mut other);
    send(input()).await;
    for n in 0..2 {
        let asked = until(&mut rx, |e| {
            matches!(e, AgentEvent::PermissionRequested { .. })
        })
        .await;
        let Some(hae_host::Notice::Event {
            event: AgentEvent::PermissionRequested { request },
            ..
        }) = asked.last()
        else {
            unreachable!()
        };
        // The first time also that it runs.
        assert_eq!(told(&mut other), if n == 0 { 2 } else { 1 }, "ask {n}");
        assert_eq!(state(), Some(ChatState::Waiting));
        send(Op::PermissionReply {
            request_id: request.id.clone(),
            reply: PermissionReply::Reject {
                feedback: Some("not now".into()),
            },
        })
        .await;
        assert_eq!(told(&mut other), 1, "it runs again");
        assert_eq!(state(), Some(ChatState::Running));
    }
    until_finished(&mut rx).await;
    assert_eq!(told(&mut other), 1);
    assert_eq!(state(), None);
    // The script is at its end: this turn fails, and the chat says so until the next one.
    send(input()).await;
    until_finished(&mut rx).await;
    assert_eq!(told(&mut other), 2);
    assert_eq!(state(), Some(ChatState::Failed));
    env.slots.shutdown().await;
}
