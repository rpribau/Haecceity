//! CH4 (docs/design/CHATS-IN-ONTOLOGY.md §7): notes through the engine. `/note` names the
//! chat's turn; a person's front end saves, `hae run`'s does not; keep shows the model's text
//! before it saves (`[A27]`); a rebuild keeps the note and its edges and drops the model's row;
//! nothing the model writes becomes a note. Every folder is a temporary one.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use hae_knowledge::{
    Batch, Evidence, MemStore, NewEdge, NewNode, NodeKind, Origin, Relation, Store, Trust,
};
use hae_protocol::{AgentEvent, Op, PermissionMode};
use serde_json::json;

async fn start(store: Arc<MemStore>, script: Vec<Reply>, person: bool) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), json!({}));
    deps.knowledge = Some(store);
    deps.trust_screen = person;
    deps.config_write = person;
    let mut handle = hae_core::spawn_with_mode(deps, PermissionMode::Manual, false);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    Harness {
        handle,
        provider,
        dir,
        session_id,
    }
}

async fn command(h: &mut Harness, name: &str, args: &str) -> (String, bool, serde_json::Value) {
    h.send(Op::Command {
        name: name.into(),
        args: args.into(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply {
            text,
            is_error,
            data,
            ..
        } = recv(&mut h.handle).await
        {
            return (text, is_error, data);
        }
    }
}

fn notes_file(h: &Harness) -> std::path::PathBuf {
    hae_core::notes::path(h.dir.path(), &h.dir.path().join("project"))
}

/// The live edges of `key` over `relation`, outgoing: their other ends' keys.
fn ends(store: &MemStore, key: &str, relation: Relation) -> Vec<String> {
    let Some(node) = store.node(key).unwrap() else {
        return Vec::new();
    };
    hae_team::kanban::neighbours(store, &node, relation, true)
        .unwrap()
        .into_iter()
        .map(|(_, n)| n.key)
        .collect()
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test]
async fn a_note_names_its_turn_and_is_mirrored() {
    let store = Arc::new(MemStore::new());
    let mut h = start(store.clone(), vec![text("one"), text("two")], true).await;
    let (said, error, _) = command(&mut h, "note", "before any turn").await;
    assert!(!error && said.contains("points at no chat"), "{said}");
    h.turn("why does the export time out").await;
    settle().await;
    let (said, error, data) = command(&mut h, "note", "Retry three times").await;
    assert!(!error && said.contains("turn 1 of this chat"), "{said}");
    let id = data["id"].as_str().unwrap().to_owned();
    assert_eq!(data["said_by"], "person");
    let key = format!("mem:note/{id}");
    let node = store.node(&key).unwrap().expect("mirrored");
    assert_eq!(
        (node.kind, node.trust),
        (NodeKind::MemoryEntry, Trust::Confirmed)
    );
    assert_eq!(
        ends(&store, &key, Relation::Records),
        [format!("turn:{}/1", h.session_id)]
    );
    h.turn("and on large invoices").await;
    settle().await;
    let (_, _, second) = command(&mut h, "note", "Fail with the invoice id").await;
    assert_eq!(second["turn"], 2);
    let (_, _, first) = command(&mut h, "note", "turn 1 back to the first").await;
    assert_eq!(first["turn"], 1);
    let (said, error, _) = command(&mut h, "note", "turn 9 nothing there").await;
    assert!(error && said.contains("no turn 9"), "{said}");
    // reading forms
    let (list, error, _) = command(&mut h, "note", "").await;
    assert!(!error && list.contains("Retry three times"), "{list}");
    let (shown, error, _) = command(&mut h, "note", &format!("show {id}")).await;
    assert!(!error && shown.contains("Retry three times"), "{shown}");
    // drop: the line and the row go
    let (said, error, _) = command(&mut h, "note", &format!("drop {id}")).await;
    assert!(!error, "{said}");
    assert!(
        store
            .node(&key)
            .unwrap()
            .is_none_or(|n| n.expired_at.is_some())
    );
    assert_eq!(hae_core::notes::read(&notes_file(&h)).len(), 3);
    h.shutdown().await;
}

/// `[A12]`: `hae run`, `--auto` and an auto slot have no person at the front end
/// (`trust_screen` false): no writing form of `/note` or `/card new` runs; reading does.
#[tokio::test]
async fn without_a_person_nothing_is_saved() {
    let store = Arc::new(MemStore::new());
    let mut h = start(store, vec![text("one")], false).await;
    h.turn("a prompt").await;
    for (name, args) in [
        ("note", "x"),
        ("note", "turn 1 x"),
        ("note", "keep decision:x"),
        ("note", "drop 019b0000"),
        ("card", "new A title"),
        ("Note", "x"),
    ] {
        let (said, error, _) = command(&mut h, name, args).await;
        assert!(
            error && said.contains("only a person can use it"),
            "{name} {args}: {said}"
        );
    }
    assert!(!notes_file(&h).exists());
    let (said, error, _) = command(&mut h, "note", "").await;
    assert!(!error && said.contains("no notes"), "{said}");
    h.shutdown().await;
}

/// The model's words are input, never a command: an answer or a reasoning text holding
/// `/note …` saves nothing.
#[tokio::test]
async fn the_model_cannot_save_a_note() {
    let store = Arc::new(MemStore::new());
    let mut h = start(
        store,
        vec![text(
            "/note the model wants this kept\n/card new From the model",
        )],
        true,
    )
    .await;
    let events = h.turn("/note is what I typed? no, this is a prompt").await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::CommandReply { name, .. } if name == "note")),
        "{events:?}"
    );
    assert!(!notes_file(&h).exists());
    h.shutdown().await;
}

/// A decision as the model tier writes it: origin model, proposed, `supports` its turn.
fn plant_decision(store: &MemStore, session: &str, turn: u32, text: &str) -> String {
    let key = "decision:retry-policy".to_owned();
    let ev = Evidence {
        session: Some(session.into()),
        turn: Some(turn),
        ..Evidence::default()
    };
    let mut b = Batch::default();
    b.nodes.push(NewNode {
        key: key.clone(),
        kind: NodeKind::Decision,
        label: "Retry policy".into(),
        text: text.into(),
        origin: Origin::Model,
        source: "model".into(),
        confidence: 0.8,
        evidence: ev.clone(),
        valid_from: 1,
        extra: json!({}),
        trust: Trust::Proposed,
        author: None,
        packet: None,
    });
    b.edges.push(NewEdge {
        src_key: key.clone(),
        dst_key: format!("turn:{session}/{turn}"),
        relation: Relation::Supports,
        origin: Origin::Model,
        source: "model".into(),
        confidence: 0.8,
        evidence: ev,
        valid_from: 1,
        trust: Trust::Proposed,
        author: None,
        packet: None,
        extra: json!({}),
    });
    store.apply(b, 2).unwrap();
    key
}

/// `[A27]` keep shows the model's text and its turn, saves only on the confirm of what was
/// shown, marks the note suggested by the model, and leaves the model's row; a rebuild keeps the
/// note and its edges and drops the model's row.
#[tokio::test]
async fn keep_shows_first_and_a_rebuild_keeps_the_note() {
    let store = Arc::new(MemStore::new());
    let mut h = start(store.clone(), vec![text("answer")], true).await;
    h.turn("why does the export time out").await;
    settle().await;
    let key = plant_decision(&store, &h.session_id, 1, "Retry three times, then fail");
    let (list, _, data) = command(&mut h, "note", "").await;
    assert!(list.contains("1 suggestion to keep"), "{list}");
    assert_eq!(data["suggestions"], json!([key]));

    let (shown, error, data) = command(&mut h, "note", &format!("keep {key}")).await;
    assert!(!error, "{shown}");
    assert!(shown.contains("Retry three times, then fail"), "{shown}");
    assert!(shown.contains("turn 1 of this chat"), "{shown}");
    assert!(!notes_file(&h).exists(), "shown, not saved");
    let hash = data["hash"].as_str().unwrap().to_owned();
    let (said, error, _) = command(&mut h, "note", &format!("keep {key} 000000000000")).await;
    assert!(error && said.contains("changed since"), "{said}");
    let (said, error, data) = command(&mut h, "note", &format!("keep {key} {hash}")).await;
    assert!(
        !error && said.contains("suggested by the model, kept by you"),
        "{said}"
    );
    assert_eq!(data["suggested_by"], "model");
    assert_eq!(data["turn"], 1);
    let note = format!("mem:note/{}", data["id"].as_str().unwrap());
    assert!(store.node(&key).unwrap().is_some(), "the model's row stays");
    let (list, _, _) = command(&mut h, "note", "").await;
    assert!(!list.contains("to keep from this chat"), "{list}");
    // A model's row is not keepable as anything else; a file node is not a suggestion.
    let (said, error, _) = command(&mut h, "note", "keep file:src/lib.rs").await;
    assert!(error && said.contains("not a decision"), "{said}");

    let (said, error, _) = command(&mut h, "knowledge", "rebuild --all").await;
    assert!(!error, "{said}");
    // The note is already in the store (keep saved it), so wait for the rebuild itself: its last
    // event (`building: false`) comes after the notes pass, and the model's row is gone by then.
    loop {
        let event = recv(&mut h.handle).await;
        if matches!(
            event,
            AgentEvent::KnowledgeUpdated {
                building: false,
                ..
            }
        ) && store.node(&key).unwrap().is_none()
        {
            break;
        }
    }
    assert!(
        store.node(&key).unwrap().is_none(),
        "rebuild --all drops the model's row"
    );
    let kept = store
        .node(&note)
        .unwrap()
        .expect("the note is read back from its file");
    assert_eq!(kept.trust, Trust::Confirmed);
    assert_eq!(kept.extra["suggested_by"], "model");
    assert_eq!(
        ends(&store, &note, Relation::Records),
        [format!("turn:{}/1", h.session_id)]
    );
    h.shutdown().await;
}
