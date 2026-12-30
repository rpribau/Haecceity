//! CH7 (docs/design/CHATS-IN-ONTOLOGY.md §9.4): forgetting a chat, defined by a test. A chat
//! with a known id and a different planted phrase and single word in its prompt, its answer, a
//! tool's argument (whose output is long enough to be spilled to a file) and a note, run through
//! the engine on a real `SqliteStore` with a ledger and a state folder; then `/knowledge forget
//! --notes --yes` from another chat; then every byte of every file under the temporary folder
//! (data, state, spill, the store and its log) is searched for the id, each phrase and each
//! word, lower-cased as the search index keeps words. A restored session file is not read back.
//! Every folder is a temporary one; no model, forge or host is contacted.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use hae_core::knowledge::{KnowledgeCore, Options};
use hae_core::{Ledger, SessionStore};
use hae_knowledge::{SqliteStore, Store};
use hae_protocol::{AgentEvent, Op, PermissionMode};
use serde_json::json;

const PROMPT: (&str, &str) = ("Promptphrase of the ledger", "Qzwpromptword");
const ANSWER: (&str, &str) = ("Answerphrase about retries", "Qzwanswerword");
const ARG: (&str, &str) = ("Argphrase for the tool", "Qzwargword");
const NOTE: (&str, &str) = ("Notephrase to keep", "Qzwnoteword");
const KEPT: (&str, &str) = ("Keepphrase of another chat", "Qzwkeepword");

async fn start(
    dir: &Path,
    store: Arc<dyn Store>,
    script: Vec<Reply>,
    person: bool,
) -> (common::Harness, tempfile::TempDir) {
    let holder = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(
        dir,
        provider.clone(),
        hae_tools::ToolRegistry::with_builtins(),
        json!({"tool_output": {"max_lines": 3, "max_bytes": 100000}}),
    );
    deps.knowledge = Some(store);
    deps.trust_screen = person;
    deps.config_write = person;
    deps.trust_state_dir = Some(dir.join("state"));
    deps.ledger = Some(Ledger {
        path: dir.join("state/learn/ledger.jsonl"),
        mode: "tui".into(),
    });
    let mut handle = hae_core::spawn_with_mode(deps, PermissionMode::Yolo, true);
    let session_id = match recv(&mut handle).await {
        AgentEvent::SessionStarted { session_id, .. } => session_id,
        other => panic!("{other:?}"),
    };
    (
        common::Harness {
            handle,
            provider,
            dir: holder,
            session_id,
        },
        // The harness's own folder is unused: everything lives under `dir`.
        tempfile::tempdir().unwrap(),
    )
}

async fn command(
    h: &mut common::Harness,
    name: &str,
    args: &str,
) -> (String, bool, serde_json::Value) {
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

async fn switched(h: &mut common::Harness) -> String {
    h.send(Op::NewSession).await;
    loop {
        if let AgentEvent::SessionStarted { session_id, .. } = recv(&mut h.handle).await {
            return session_id;
        }
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let t = e.file_type().unwrap();
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                out.push(e.path());
            }
        }
    }
    out
}

/// Files under `dir` whose bytes (lower-cased) hold any of `needles` (lower-cased). The project
/// folder is the chat's work, not a record of it: forget does not undo edits.
fn holding(dir: &Path, needles: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for f in files(dir) {
        if f.starts_with(dir.join("project")) {
            continue;
        }
        let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).to_lowercase();
        for n in needles {
            if text.contains(&n.to_lowercase()) {
                found.push(format!(
                    "{} in {}",
                    n,
                    f.strip_prefix(dir).unwrap().display()
                ));
            }
        }
    }
    found
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

#[tokio::test]
async fn forget_leaves_no_byte_of_the_chat_anywhere() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("home");
    std::fs::create_dir_all(dir.join("project")).unwrap();
    let store_dir = dir.join("knowledge/project");
    let store: Arc<dyn Store> =
        Arc::new(SqliteStore::open(&store_dir, &dir.join("project"), 1).unwrap());
    // A tool argument whose output passes the 3-line limit, so it is spilled to a file; and a
    // file written, so the chat has a journal with a change.
    let printf = format!("printf '{} {}\\n2\\n3\\n4\\n5\\n6\\n'", ARG.0, ARG.1);
    let written = dir.join("project/out.txt").display().to_string();
    let script = vec![
        calls(&[
            (
                "c1",
                "bash",
                &json!({"command": printf, "description": "print"}).to_string(),
            ),
            (
                "c2",
                "write",
                &json!({"filePath": written, "content": "plain\n"}).to_string(),
            ),
        ]),
        text(&format!("done: the {} {}", ANSWER.0, ANSWER.1)),
        text(&format!("ok, {} {}", KEPT.0, KEPT.1)),
    ];
    let (mut h, _unused) = start(&dir, store.clone(), script, true).await;
    let id = h.session_id.clone();
    h.turn(&format!("please fix the {} {}", PROMPT.0, PROMPT.1))
        .await;
    settle().await;
    let (said, error, _) = command(&mut h, "note", &format!("{} {}", NOTE.0, NOTE.1)).await;
    assert!(!error, "{said}");
    let planted: Vec<&str> = [PROMPT, ANSWER, ARG, NOTE]
        .iter()
        .flat_map(|(p, w)| [*p, *w])
        .chain([id.as_str()])
        .collect();
    // The chat is everywhere first: the session file, the trace, the journal, the store, the
    // spill folder of the tool output, the ledger, the notes file.
    let before = holding(&dir, &planted);
    assert!(
        dir.join(format!("chats/{id}.jsonl")).is_file(),
        "the journal"
    );
    for place in [
        "sessions/",
        "traces/",
        "core.sqlite",
        "spill/",
        "ledger.jsonl",
        "notes/",
    ] {
        assert!(
            before.iter().any(|f| f.contains(place)),
            "{place} not planted: {before:#?}"
        );
    }
    // The open chat is refused.
    let (said, error, _) = command(&mut h, "knowledge", &format!("forget {id} --yes")).await;
    assert!(error && said.contains("open here"), "{said}");
    let other = switched(&mut h).await;
    h.turn(&format!("and also {} {}", KEPT.0, KEPT.1)).await;
    settle().await;
    // The ask says what goes and what cannot be reached, and deletes nothing.
    let (ask, error, data) = command(
        &mut h,
        "knowledge",
        &format!("forget {} --notes", &id[..id.len() - 2]),
    )
    .await;
    assert!(!error, "{ask}");
    assert!(
        ask.contains("Forget the chat") && ask.contains("cannot reach") && ask.contains("--yes"),
        "{ask}"
    );
    assert_eq!(data["forget"]["notes"], 1);
    assert!(dir.join(format!("sessions/{id}.json")).is_file());
    let backup = std::fs::read(dir.join(format!("sessions/{id}.json"))).unwrap();
    // T61-003: a damaged store the product set aside holds the chat too; forget names it.
    let aside = store_dir.join("core.sqlite.corrupt-1");
    std::fs::write(&aside, format!("{} {} {id}", PROMPT.0, PROMPT.1)).unwrap();
    let (ask, _, _) = command(&mut h, "knowledge", &format!("forget {id} --notes")).await;
    assert!(
        ask.contains("core.sqlite.corrupt-1"),
        "the ask names it: {ask}"
    );
    let (done, error, data) =
        command(&mut h, "knowledge", &format!("forget {id} --notes --yes")).await;
    assert!(!error, "{done}");
    assert!(done.starts_with("forgot the chat"), "{done}");
    assert_eq!(data["forgot"]["notes_dropped"], 1, "{data}");
    assert!(
        data["forgot"]["errors"].as_array().unwrap().is_empty(),
        "{data}"
    );
    assert_eq!(
        data["forgot"]["not_reached"],
        json!([aside.display().to_string()]),
        "never an empty list while a copy holds the chat"
    );
    assert!(done.contains("core.sqlite.corrupt-1"), "{done}");
    h.send(Op::Shutdown).await;
    h.handle.task.await.unwrap();
    drop(store);
    let after = holding(&dir, &planted);
    assert!(
        after.iter().all(|f| f.ends_with("core.sqlite.corrupt-1")),
        "left behind: {after:#?}"
    );
    std::fs::remove_file(&aside).unwrap();
    // The other chat is untouched.
    let kept = holding(&dir, &[KEPT.1, &other]);
    assert!(kept.iter().any(|f| f.contains("core.sqlite")), "{kept:#?}");
    assert!(kept.iter().any(|f| f.contains("sessions/")), "{kept:#?}");

    // A session file restored from a backup is not read back in by the next build (the tombstone).
    std::fs::write(dir.join(format!("sessions/{id}.json")), &backup).unwrap();
    let store: Arc<dyn Store> =
        Arc::new(SqliteStore::open(&store_dir, &dir.join("project"), 2).unwrap());
    let (events, _rx) = tokio::sync::mpsc::channel(1024);
    let core = KnowledgeCore::new(
        store.clone(),
        Options {
            config: Default::default(),
            project_root: dir.join("project"),
            data_dir: Some(dir.clone()),
            sessions: Some(SessionStore {
                dir: dir.join("sessions"),
            }),
            secrets: Vec::new(),
        },
        events,
        None,
    );
    core.build(None);
    core.settled().await;
    assert!(store.forgotten(&id).unwrap());
    assert!(store.node(&format!("ses:{id}")).unwrap().is_none());
    drop((core, store));
    let in_store = holding(&store_dir, &planted);
    assert!(in_store.is_empty(), "read back: {in_store:#?}");
}

/// AT2 (ATTACH-STEER-IMAGES.md §10.2, D17): a picture the chat read goes with it: not its bytes,
/// not its base64, not its hash is left, and forget says the folder it deleted.
#[tokio::test]
async fn forget_leaves_no_byte_of_a_picture_anywhere() {
    use base64::Engine as _;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("home");
    std::fs::create_dir_all(dir.join("project")).unwrap();
    let picture = [
        &b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01"[..],
        b"Qzwpictureword",
    ]
    .concat();
    std::fs::write(dir.join("project/a.png"), &picture).unwrap();
    let store: Arc<dyn Store> = Arc::new(
        SqliteStore::open(&dir.join("knowledge/project"), &dir.join("project"), 1).unwrap(),
    );
    let holder = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![
        calls(&[("r", "read", r#"{"filePath":"a.png"}"#)]),
        text("seen"),
        text("ok"),
    ]);
    let mut deps = deps(
        &dir,
        provider.clone(),
        hae_tools::ToolRegistry::with_builtins(),
        json!({"model": "anthropic/claude-haiku-4-5", "providers": {"anthropic": {}}}),
    );
    // The map of the project hashes its files, this one too: that is the project's, not the chat's.
    deps.config.config.knowledge.exclude = vec!["*.png".into()];
    deps.knowledge = Some(store.clone());
    deps.trust_state_dir = Some(dir.join("state"));
    let mut h = Harness::from_deps(deps, provider, holder).await;
    let id = h.session_id.clone();
    h.turn("look").await;
    settle().await;
    let blob = files(&dir.join("blobs").join(&id)).remove(0);
    let hash = blob.file_name().unwrap().to_str().unwrap().to_owned();
    let base64 = base64::engine::general_purpose::STANDARD.encode(&picture);
    let planted = ["Qzwpictureword", hash.as_str(), base64.as_str()];
    let before = holding(&dir, &planted);
    for place in ["blobs/", "sessions/"] {
        assert!(before.iter().any(|f| f.contains(place)), "{before:#?}");
    }
    assert_eq!(before.len(), 2, "nowhere else, and no base64: {before:#?}");
    let _ = switched(&mut h).await;
    h.turn("another").await;
    settle().await;
    let (done, error, data) = command(&mut h, "knowledge", &format!("forget {id} --yes")).await;
    assert!(!error, "{done}");
    assert_eq!(data["forgot"]["errors"], json!([]), "{data}");
    let gone = data["forgot"]["files"].as_array().unwrap();
    assert!(gone.contains(&json!(format!("blobs/{id}/"))), "{data}");
    h.send(Op::Shutdown).await;
    h.handle.task.await.unwrap();
    drop(store);
    let after = holding(&dir, &planted);
    assert!(after.is_empty(), "left behind: {after:#?}");
    assert!(!files(&dir).contains(&blob) && !dir.join("blobs").join(&id).exists());
}

/// RW1 (REWIND.md §1.17, R6): what a chat's folder of copies holds goes with the chat: a file's
/// earlier content, its hash, and a going-back's record, which has the text of turns that left.
#[tokio::test]
async fn forget_leaves_no_byte_of_a_checkpoint_anywhere() {
    use hae_core::checkpoints::{Checkpoints, Redo, RedoState};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("home");
    std::fs::create_dir_all(dir.join("project")).unwrap();
    std::fs::write(dir.join("project/a.txt"), "Qzwearlierword\n").unwrap();
    let store: Arc<dyn Store> = Arc::new(
        SqliteStore::open(&dir.join("knowledge/project"), &dir.join("project"), 1).unwrap(),
    );
    let write = r#"{"filePath": "a.txt", "content": "later\n"}"#;
    let script = vec![calls(&[("w", "write", write)]), text("done"), text("ok")];
    let (mut h, _unused) = start(&dir, store.clone(), script, true).await;
    let id = h.session_id.clone();
    h.turn("change it").await;
    settle().await;
    let checkpoints = Checkpoints::beside(&SessionStore {
        dir: dir.join("sessions"),
    });
    let line = checkpoints.lines(&id).unwrap().remove(0);
    let hash = line.before.clone().unwrap();
    let redo = Redo {
        state: RedoState::Done,
        what: hae_protocol::RewindWhat::All,
        turn: 2,
        turns: 1,
        cut: 4,
        last: None,
        messages: vec![hae_protocol::Message::user("Qzwtakenword")],
        summaries: Vec::new(),
        summary_index: None,
        todos: Vec::new(),
        journal: Vec::new(),
        lines: vec![line],
        notes: Vec::new(),
        files: Vec::new(),
        again: false,
        told: Default::default(),
    };
    checkpoints.set_redo(&id, 1, &redo).unwrap();
    let planted = ["Qzwtakenword", hash.as_str()];
    let before = holding(&dir, &planted);
    assert!(
        before.iter().any(|f| f.contains("/redo/1.json")) && before.len() > 1,
        "{before:#?}"
    );
    let _ = switched(&mut h).await;
    h.turn("another").await;
    settle().await;
    let (asked, _, _) = command(&mut h, "knowledge", &format!("forget {id}")).await;
    assert!(
        asked.contains("the copies of files kept for going back"),
        "{asked}"
    );
    let (done, error, data) = command(&mut h, "knowledge", &format!("forget {id} --yes")).await;
    assert!(!error, "{done}");
    assert_eq!(data["forgot"]["errors"], json!([]), "{data}");
    let gone = data["forgot"]["files"].as_array().unwrap();
    assert!(
        gone.contains(&json!(format!("checkpoints/{id}/"))),
        "{data}"
    );
    h.send(Op::Shutdown).await;
    h.handle.task.await.unwrap();
    drop(store);
    let after = holding(&dir, &["Qzwtakenword", "Qzwearlierword", hash.as_str()]);
    assert!(after.is_empty(), "left behind: {after:#?}");
    assert!(!dir.join("checkpoints").join(&id).exists());
}

/// `[A12]`: an engine no person drives (`hae run`, `--auto`, an auto slot) forgets nothing; the
/// reading verbs still answer.
#[tokio::test]
async fn without_a_person_nothing_is_forgotten() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("home");
    std::fs::create_dir_all(dir.join("project")).unwrap();
    let store: Arc<dyn Store> = Arc::new(hae_knowledge::MemStore::new());
    let (mut h, _unused) = start(&dir, store, vec![text("one")], false).await;
    let id = h.session_id.clone();
    h.turn("a prompt").await;
    let _ = switched(&mut h).await;
    for args in [
        format!("forget {id} --yes"),
        format!("forget {id}"),
        format!("forget ses:{id} --notes --yes"),
    ] {
        let (said, error, _) = command(&mut h, "knowledge", &args).await;
        assert!(error, "{args}: {said}");
    }
    assert!(dir.join(format!("sessions/{id}.json")).is_file());
    let (said, error, _) = command(&mut h, "knowledge", "chats").await;
    assert!(!error, "{said}");
    h.send(Op::Shutdown).await;
    h.handle.task.await.unwrap();
}

fn saved(sessions: &SessionStore, id: &str, project: &Path, updated_at: u64, words: &str) {
    let s = hae_core::Session {
        id: id.into(),
        agent: "build".into(),
        model: "m".into(),
        project: Some(project.to_path_buf()),
        created_at: updated_at,
        updated_at,
        messages: vec![
            hae_protocol::Message::user(format!("why {words}")),
            hae_protocol::Message::Assistant {
                content: Some(format!("because {words}")),
                reasoning: None,
                tool_calls: Vec::new(),
            },
        ],
        ..hae_core::Session::default()
    };
    sessions.save(&s).unwrap();
}

fn core_with(dir: &Path, store: Arc<dyn Store>, chats: serde_json::Value) -> Arc<KnowledgeCore> {
    let config: hae_config::KnowledgeConfig =
        serde_json::from_value(json!({ "chats": chats })).unwrap();
    let (events, _rx) = tokio::sync::mpsc::channel(1024);
    KnowledgeCore::new(
        store,
        Options {
            config,
            project_root: dir.join("project"),
            data_dir: Some(dir.to_path_buf()),
            sessions: Some(SessionStore {
                dir: dir.join("sessions"),
            }),
            secrets: Vec::new(),
        },
        events,
        None,
    )
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// §9.5: `retain_days` ages the index only. A chat whose last turn is older keeps its session
/// row, its turn and its label; its turn's indexed text is emptied, so its words are no longer
/// found (and not in the file); a recent chat keeps its text. The session file is untouched.
#[tokio::test]
async fn retain_days_empties_the_text_of_older_chats_only() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let sessions = SessionStore {
        dir: dir.path().join("sessions"),
    };
    saved(&sessions, "ses_old", &project, 1_000, "Qzwagedword");
    saved(&sessions, "ses_new", &project, now(), "Qzwfreshword");
    let store_dir = dir.path().join("store");
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open(&store_dir, &project, 1).unwrap());
    let core = core_with(dir.path(), store.clone(), json!({}));
    core.build(None);
    core.settled().await;
    assert!(
        store
            .node("turn:ses_old/1")
            .unwrap()
            .unwrap()
            .text
            .contains("Qzwagedword")
    );
    let core = core_with(dir.path(), store.clone(), json!({"retain_days": 30}));
    core.build(None);
    core.settled().await;
    let old = store
        .node("turn:ses_old/1")
        .unwrap()
        .expect("the turn stays");
    assert_eq!(old.text, "", "its indexed text is emptied");
    assert!(
        old.label.contains("Qzwagedword"),
        "the label stays: {}",
        old.label
    );
    assert!(store.node("ses:ses_old").unwrap().is_some());
    assert_eq!(
        store.session_form("ses_old").unwrap(),
        Some(hae_knowledge::form::AGED)
    );
    assert!(
        store
            .node("turn:ses_new/1")
            .unwrap()
            .unwrap()
            .text
            .contains("because Qzwfreshword")
    );
    // A second build reads nothing again.
    let core = core_with(dir.path(), store.clone(), json!({"retain_days": 30}));
    core.build(None);
    core.settled().await;
    assert_eq!(store.node("turn:ses_old/1").unwrap().unwrap().text, "");
    assert!(
        sessions.load("ses_old").is_ok(),
        "the session file is not touched"
    );
}

/// §10.3 (CH2 left it): with `knowledge.chats.enabled: false` the next build deletes the rows of
/// this project's chats (not the session files, and no tombstone); turning chats on reads them
/// again.
#[tokio::test]
async fn chats_off_deletes_their_rows_and_on_reads_them_again() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let sessions = SessionStore {
        dir: dir.path().join("sessions"),
    };
    saved(&sessions, "ses_a", &project, now(), "Qzwoffword");
    let store_dir = dir.path().join("store");
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open(&store_dir, &project, 1).unwrap());
    for (enabled, there) in [(true, true), (false, false), (true, true)] {
        let core = core_with(dir.path(), store.clone(), json!({"enabled": enabled}));
        core.build(None);
        core.settled().await;
        assert_eq!(
            store.node("turn:ses_a/1").unwrap().is_some(),
            there,
            "enabled {enabled}"
        );
        assert_eq!(
            store.node("ses:ses_a").unwrap().is_some(),
            there,
            "enabled {enabled}"
        );
        assert!(!store.forgotten("ses_a").unwrap());
        assert!(sessions.load("ses_a").is_ok());
    }
}

/// §9.4 step 3: without `--notes` the chat's notes stay (the person's words) and lose their
/// pointer, in the file and the map; `made` of a file the chat wrote then says no chat on this
/// machine changed it.
#[tokio::test]
async fn notes_stay_unlinked_and_made_says_unknown() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("home");
    std::fs::create_dir_all(dir.join("project")).unwrap();
    let store = Arc::new(hae_knowledge::MemStore::new());
    let written = dir.join("project/out.txt").display().to_string();
    let script = vec![
        calls(&[(
            "c1",
            "write",
            &json!({"filePath": written, "content": "plain\n"}).to_string(),
        )]),
        text("written"),
    ];
    let (mut h, _unused) = start(&dir, store.clone(), script, true).await;
    let id = h.session_id.clone();
    h.turn("write the file").await;
    settle().await;
    let (said, error, data) = command(&mut h, "note", "Keep the plain format").await;
    assert!(!error, "{said}");
    let note = data["id"].as_str().unwrap().to_owned();
    let (made, _, _) = command(&mut h, "knowledge", "made out.txt").await;
    assert!(made.contains(&id), "{made}");
    let _ = switched(&mut h).await;
    let (done, error, data) = command(&mut h, "knowledge", &format!("forget {id} --yes")).await;
    assert!(!error, "{done}");
    assert_eq!(data["forgot"]["notes_unlinked"], 1, "{data}");
    assert!(done.contains("from a chat you forgot"), "{done}");
    let notes = hae_core::notes::read(&hae_core::notes::path(&dir, &dir.join("project")));
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].session.as_deref(), notes[0].turn), (None, None));
    let row = store
        .node(&format!("mem:note/{note}"))
        .unwrap()
        .expect("the note's row is back");
    assert!(row.live() && row.evidence.session.is_none());
    let notes_file =
        std::fs::read_to_string(hae_core::notes::path(&dir, &dir.join("project"))).unwrap();
    assert!(!notes_file.contains(&id), "{notes_file}");
    let (made, _, _) = command(&mut h, "knowledge", "made out.txt").await;
    assert!(made.contains(hae_knowledge::unknown::NO_CHAT), "{made}");
    h.send(Op::Shutdown).await;
    h.handle.task.await.unwrap();
}

/// T61-005: chats off and `retain_days` leave no text of the chat in the write-ahead log.
#[tokio::test]
async fn chats_off_and_retention_leave_no_text_in_the_log() {
    for (case, then) in [
        ("off", json!({"enabled": false})),
        ("retain", json!({"retain_days": 30})),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let sessions = SessionStore {
            dir: dir.path().join("sessions"),
        };
        let t = if case == "retain" { 1_000 } else { now() };
        let words = format!("{} the answer goes on Qzwbyteword", "pad ".repeat(40));
        saved(&sessions, "ses_a", &project, t, &words);
        let store_dir = dir.path().join("store");
        let store: Arc<dyn Store> = Arc::new(SqliteStore::open(&store_dir, &project, 1).unwrap());
        let core = core_with(dir.path(), store.clone(), json!({}));
        core.build(None);
        core.settled().await;
        assert!(
            !holding(&store_dir, &["Qzwbyteword"]).is_empty(),
            "{case}: planted"
        );
        let core = core_with(dir.path(), store.clone(), then);
        core.build(None);
        core.settled().await;
        drop((core, store));
        assert_eq!(
            holding(&store_dir, &["Qzwbyteword"]),
            Vec::<String>::new(),
            "{case}"
        );
    }
}
