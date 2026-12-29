//! CH4 (docs/design/CHATS-IN-ONTOLOGY.md §7): notes through the engine. `/note` names the
//! chat's turn; a person's front end saves, `hae run`'s does not; keep shows the model's text
//! before it saves (`[A27]`); a rebuild keeps the note and its edges and drops the model's row;
//! nothing the model writes becomes a note. Every folder is a temporary one.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use hae_forge::ForgeError;
use hae_forge::test_support::{ScriptedForge, Write};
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
        ("card", "new --forge A title"),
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

// ---- FI1 (docs/design/V0.3.2-PART-B.md §1): a note as an issue, on a scripted forge

struct Team {
    paths: hae_team::TeamPaths,
    store: Arc<MemStore>,
    forge: Arc<ScriptedForge>,
}

impl hae_core::team::TeamStore for Team {
    fn store(&self) -> Arc<dyn Store> {
        self.store.clone()
    }
    fn paths(&self) -> hae_team::TeamPaths {
        self.paths.clone()
    }
    fn me(&self) -> Option<hae_core::team::Me> {
        None
    }
    fn roster(&self) -> Option<hae_team::Roster> {
        None
    }
    fn vocabulary(&self) -> Option<hae_team::Vocabulary> {
        None
    }
    fn published(&self) -> u64 {
        0
    }
    fn sync(&self, _: u64) -> hae_team::Result<hae_team::SyncReport> {
        Ok(hae_team::SyncReport::default())
    }
    fn publish(&self, _: &hae_team::Packet, _: u64) -> hae_team::Result<hae_team::VerbOutcome> {
        unreachable!("no record in these tests")
    }
    fn run_verb(&self, _: &hae_team::Verb, _: u64) -> hae_team::Result<hae_team::VerbOutcome> {
        unreachable!("an issue is no write to the team repository")
    }
    fn forge(&self) -> Option<Arc<dyn hae_forge::Forge>> {
        Some(self.forge.clone())
    }
}

/// A person's engine in a project whose `origin` is `remote`, with alice on github.com's forge.
async fn with_forge(remote: Option<&str>) -> (Harness, Arc<ScriptedForge>, Arc<MemStore>) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .args(args)
            .current_dir(&project)
            .status();
        assert!(done.unwrap().success());
    };
    git(&["init", "-q"]);
    if let Some(remote) = remote {
        git(&["remote", "add", "origin", remote]);
    }
    let forge = Arc::new(ScriptedForge::new("github.com", "alice"));
    let store = Arc::new(MemStore::new());
    let provider = ScriptedProvider::new(vec![]);
    let config = json!({"team": {"redact_labels": ["PROJECT-[A-Z]+"]}});
    let mut deps = deps(dir.path(), provider.clone(), fake_tools(), config);
    deps.knowledge = Some(store.clone());
    deps.team = Some(Arc::new(Team {
        paths: hae_team::TeamPaths::new(dir.path(), "https://github.com/acme/team"),
        store: Arc::new(MemStore::new()),
        forge: forge.clone(),
    }));
    deps.trust_screen = true;
    deps.config_write = true;
    let mut handle = hae_core::spawn_with_mode(deps, PermissionMode::Manual, false);
    let session_id = loop {
        if let AgentEvent::SessionStarted { session_id, .. } = recv(&mut handle).await {
            break session_id;
        }
    };
    let h = Harness {
        handle,
        provider,
        dir,
        session_id,
    };
    (h, forge, store)
}

const BILLING: &str = "https://github.com/acme/billing.git";

async fn note(h: &mut Harness, text: &str) -> String {
    let (said, error, data) = command(h, "note", text).await;
    assert!(!error, "{said}");
    data["id"].as_str().unwrap().to_owned()
}

/// The view of `/card new --forge <args>`, and the hash that confirms it.
async fn issue_view(h: &mut Harness, args: &str) -> (String, String) {
    let (view, error, data) = command(h, "card", &format!("new --forge {args}")).await;
    assert!(!error, "{view}");
    (view, data["hash"].as_str().unwrap().to_owned())
}

/// The error of `/card new --forge <args>`.
async fn issue_refused(h: &mut Harness, args: &str) -> String {
    let (said, error, _) = command(h, "card", &format!("new --forge {args}")).await;
    assert!(error, "{said}");
    said
}

fn outbox(h: &Harness) -> usize {
    let paths = hae_team::TeamPaths::new(h.dir.path(), "https://github.com/acme/team");
    std::fs::read_dir(paths.outbox()).map_or(0, Iterator::count)
}

#[tokio::test]
async fn an_issue_is_shown_whole_before_it_is_posted() {
    let (mut h, forge, _) = with_forge(Some(BILLING)).await;
    let id = note(
        &mut h,
        "Retry three times before failing the export\n\n- twice is not enough\u{200b}",
    )
    .await;
    let (view, error, data) = command(&mut h, "card", &format!("new --forge --from {id}")).await;
    assert!(!error, "{view}");
    let hash = data["hash"].as_str().unwrap();
    assert_eq!(
        view,
        format!(
            "This issue would be opened in acme/billing on github.com, as you (alice):\n\n  \
             title  Retry three times before failing the export\n  \
             body   Retry three times before failing the export\n\n         \
             - twice is not enough\\u{{200b}}\n\n\
             Everyone who can read that repository will read it. An issue cannot be taken back \
             from here: close it on the forge.\n\
             To open it: /card new --forge --from {id} Retry three times before failing the export \
             --yes {hash}"
        )
    );
    assert_eq!(data["issue"]["host"], "github.com");
    assert_eq!(data["issue"]["repository"], "acme/billing");
    assert_eq!(data["issue"]["login"], "alice");
    let (typed, _) = issue_view(&mut h, "Say it in fewer words").await;
    assert!(typed.contains("\n  body   (none)\n"), "{typed}");
    assert_eq!(forge.writes(), []);
    h.shutdown().await;
}

#[tokio::test]
async fn the_hash_of_another_text_posts_nothing() {
    let (mut h, forge, _) = with_forge(Some(BILLING)).await;
    let (_, hash) = issue_view(&mut h, "Fix the export").await;
    let said = issue_refused(&mut h, &format!("Fix the import --yes {hash}")).await;
    assert!(said.contains("changed since it was shown"), "{said}");
    // Nor a hash shown to someone else.
    forge.set_login("bob");
    let said = issue_refused(&mut h, &format!("Fix the export --yes {hash}")).await;
    assert!(said.contains("changed since it was shown"), "{said}");
    assert_eq!(forge.writes(), []);
    h.shutdown().await;
}

#[tokio::test]
async fn a_hash_shown_for_one_repository_posts_to_no_other() {
    let (mut h, _, _) = with_forge(Some(BILLING)).await;
    let (_, hash) = issue_view(&mut h, "Fix the export").await;
    h.shutdown().await;
    let (mut h, forge, _) = with_forge(Some("https://github.com/acme/ledger.git")).await;
    let (view, other) = issue_view(&mut h, "Fix the export").await;
    assert!(view.contains("acme/ledger"), "{view}");
    assert_ne!(hash, other);
    let said = issue_refused(&mut h, &format!("Fix the export --yes {hash}")).await;
    assert!(said.contains("changed since it was shown"), "{said}");
    assert_eq!(forge.writes(), []);
    h.shutdown().await;
}

#[tokio::test]
async fn a_credential_shape_in_the_note_refuses_the_issue() {
    let (mut h, forge, _) = with_forge(Some(BILLING)).await;
    let id = note(&mut h, "Rotate the key").await;
    // `/note` hides one as it saves; the file is the person's to edit.
    let file = notes_file(&h);
    let token = concat!("gh", "p_abcdefghijklmnopqrstuvwxyz0123456789");
    let text = std::fs::read_to_string(&file).unwrap();
    let edited = text.replace("Rotate the key", &format!("Rotate the key\\nit is {token}"));
    assert_ne!(text, edited);
    std::fs::write(&file, edited).unwrap();
    let said = issue_refused(&mut h, &format!("--from {id}")).await;
    assert!(
        said.contains("the issue's body holds something shaped like a credential"),
        "{said}"
    );
    assert!(!said.contains(token), "{said}");
    let said = issue_refused(&mut h, &format!("use {token}")).await;
    assert!(said.contains("the issue's title holds"), "{said}");
    assert_eq!(forge.writes(), []);
    h.shutdown().await;
}

#[tokio::test]
async fn a_failed_create_is_not_kept_for_the_next_sync() {
    let (mut h, forge, _) = with_forge(Some(BILLING)).await;
    let (_, hash) = issue_view(&mut h, "Fix the export").await;
    let confirm = format!("Fix the export --yes {hash}");
    for (e, want) in [
        (ForgeError::Forbidden, "not opened: forbidden"),
        (ForgeError::Offline, "not opened: offline"),
        (ForgeError::NotFound, "not opened: not found"),
    ] {
        forge.fail_create(e);
        assert_eq!(issue_refused(&mut h, &confirm).await, want);
        assert_eq!(outbox(&h), 0, "{want}");
    }
    h.send(Op::TeamSync {}).await;
    settle().await;
    assert_eq!(forge.writes(), []);
    h.shutdown().await;
}

#[tokio::test]
async fn a_time_out_says_it_may_have_been_opened() {
    let (mut h, forge, _) = with_forge(Some(BILLING)).await;
    let id = note(&mut h, "Fix the export").await;
    let (_, hash) = issue_view(&mut h, &format!("--from {id}")).await;
    forge.fail_create(ForgeError::Unconfirmed(hae_forge::NO_ANSWER.into()));
    assert_eq!(
        issue_refused(&mut h, &format!("--from {id} --yes {hash}")).await,
        "not confirmed: the forge did not answer in time. Look at \
         https://github.com/acme/billing/issues before trying again: it may have been opened."
    );
    assert_eq!(outbox(&h), 0);
    assert_eq!(hae_core::notes::read(&notes_file(&h))[0].card, None);
    h.shutdown().await;
}

#[tokio::test]
async fn the_note_links_the_issue_it_became() {
    let (mut h, forge, store) = with_forge(Some(BILLING)).await;
    forge.item(
        "repo:github.com/acme/billing",
        hae_forge::test_support::issue(56, "Older", 1),
    );
    let id = note(&mut h, "Retry three times\nthen say so").await;
    let (_, hash) = issue_view(&mut h, &format!("--from {id}")).await;
    let confirm = format!("new --forge --from {id} --yes {hash}");
    let (said, error, data) = command(&mut h, "card", &confirm).await;
    assert!(!error, "{said}");
    assert_eq!(
        said,
        format!(
            "opened acme/billing#57: https://github.com/acme/billing/issues/57 · from note {id}"
        )
    );
    let card = "card:github.com/acme/billing#57";
    assert_eq!(data["card"], card);
    assert_eq!(data["number"], 57);
    assert_eq!(
        forge.writes(),
        [Write::Create {
            repo: "repo:github.com/acme/billing".into(),
            title: "Retry three times".into(),
            body: "Retry three times\nthen say so".into(),
        }]
    );
    let notes = hae_core::notes::read(&notes_file(&h));
    assert_eq!(notes[0].card.as_deref(), Some(card));
    assert_eq!(
        ends(&store, &format!("mem:note/{id}"), Relation::Links),
        [card]
    );
    h.shutdown().await;
}

#[tokio::test]
async fn a_project_without_a_forge_remote_is_refused() {
    let (mut h, forge, _) = with_forge(None).await;
    assert_eq!(
        issue_refused(&mut h, "Fix the export").await,
        "this project has no forge repository (git remote)"
    );
    assert_eq!(forge.writes(), []);
    h.shutdown().await;
}

#[tokio::test]
async fn the_issue_goes_to_the_repositorys_own_host() {
    let (mut h, forge, _) = with_forge(Some("https://git.other.test/acme/billing.git")).await;
    let said = issue_refused(&mut h, "Fix the export").await;
    assert!(said.contains("is on git.other.test"), "{said}");
    assert_eq!(forge.writes(), []);
    h.shutdown().await;
}

#[tokio::test]
async fn the_view_names_who_is_notified_and_the_hosts() {
    let (mut h, _, _) = with_forge(Some(BILLING)).await;
    let id = note(
        &mut h,
        "Set OPENAI_API_KEY in https://ci.example.org/settings, says @bob (and @acme/devs)",
    )
    .await;
    let (view, _) = issue_view(&mut h, &format!("--from {id} Set the key")).await;
    for line in [
        "\n  names the host ci.example.org",
        "\n  names the variable",
        "\n  will notify: @bob, @acme/devs\n",
    ] {
        assert!(view.contains(line), "{line}: {view}");
    }
    h.shutdown().await;
}

#[tokio::test]
async fn redact_labels_hold_for_an_issue() {
    let (mut h, forge, _) = with_forge(Some(BILLING)).await;
    let id = note(&mut h, "Ship PROJECT-ORION soon\nPROJECT-ORION is late").await;
    let (view, hash) = issue_view(&mut h, &format!("--from {id}")).await;
    assert!(!view.contains("ORION"), "{view}");
    let confirm = format!("new --forge --from {id} --yes {hash}");
    let (said, error, _) = command(&mut h, "card", &confirm).await;
    assert!(!error, "{said}");
    assert!(!format!("{:?}", forge.writes()).contains("ORION"));
    h.shutdown().await;
}
