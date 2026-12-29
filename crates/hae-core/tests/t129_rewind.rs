//! T129 (RW8, docs/design/REWIND.md §10): the security round of going back in a chat, through the
//! engine. Each probe is one attack on RW1 to RW5: a write put back where it must not go, the
//! checkpoint store, two windows on one chat, the format mark. Every folder is temporary (one probe
//! uses the HOME of its own the test runner gives, `scripts/test-home.sh`); no model, forge, server
//! or host is contacted. A probe that found a fault is `#[ignore]`d with its bug file and fails
//! without the fix.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use futures::future::BoxFuture;
use hae_core::checkpoints::{Checkpoints, Line, Redo, RedoFile, RedoState};
use hae_core::{EngineDeps, EngineHandle, SessionStore};
use hae_protocol::{AgentEvent, LeftWhy, Op, RewindPlan, RewindWhat, ToolDefinition, WentBack};
use hae_tools::{Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;

const ELSEWHERE: &str = "This chat was taken back in another window. Open it again there \
     (/resume): what this window did since is not saved.";

fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn write(path: &str, content: &str) -> Reply {
    let args = json!({"filePath": path, "content": content}).to_string();
    calls(&[("w", "write", &args)])
}

/// `gate`: says it was entered, then waits until the test opens it.
#[derive(Default, Clone)]
struct Gate {
    entered: Arc<Notify>,
    open: Arc<Notify>,
}

impl Tool for Gate {
    fn name(&self) -> &str {
        "gate"
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "gate".into(),
            description: "test tool gate".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }
    }

    fn execute(&self, _: Value, _: ToolContext) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.entered.notify_one();
            self.open.notified().await;
            Ok(ToolOutput {
                title: "gate".into(),
                output: "open".into(),
                metadata: Value::Null,
            })
        })
    }
}

/// The same inputs, on the chat `id`.
struct Resume<'a>(&'a str);

impl Resume<'_> {
    fn on(&self, mut deps: EngineDeps) -> EngineDeps {
        deps.resume = Some(self.0.to_owned());
        deps
    }
}

/// Inputs on `dir` where nothing asks; `tools` beside the built-in ones.
fn setup(
    dir: &Path,
    script: Vec<Reply>,
    tools: Vec<Arc<dyn Tool>>,
) -> (EngineDeps, Arc<ScriptedProvider>) {
    let provider = ScriptedProvider::new(script);
    let mut registry = ToolRegistry::with_builtins();
    for tool in tools {
        registry.register(tool).unwrap();
    }
    let config = json!({"permission": {"*": "allow"}});
    (deps(dir, provider.clone(), registry, config), provider)
}

/// One engine on a chat; two can hold the same one.
struct Window {
    handle: EngineHandle,
    id: String,
    store: SessionStore,
}

impl Window {
    async fn open(deps: EngineDeps) -> Self {
        let store = deps.store.clone();
        let mut w = Self {
            handle: hae_core::spawn(deps),
            id: String::new(),
            store,
        };
        let (_, _, _, before) = w.command("no-such-command", "").await;
        w.id = (before.iter())
            .find_map(|e| match e {
                AgentEvent::SessionStarted { session_id, .. } => Some(session_id.clone()),
                _ => None,
            })
            .unwrap();
        w
    }

    async fn send(&self, op: Op) {
        self.handle.ops.send(op).await.unwrap();
    }

    /// The reply's text, whether it is an error, its data, and the events before it.
    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value, Vec<AgentEvent>) {
        self.send(Op::Command {
            name: name.into(),
            args: args.into(),
        })
        .await;
        let mut before = Vec::new();
        loop {
            match recv(&mut self.handle).await {
                AgentEvent::CommandReply {
                    name: of,
                    text,
                    is_error,
                    data,
                    ..
                } if of == name => return (text, is_error, data, before),
                event => before.push(event),
            }
        }
    }

    async fn ended(&mut self) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        loop {
            let event = recv(&mut self.handle).await;
            let done = matches!(event, AgentEvent::TurnFinished { .. });
            events.push(event);
            if done {
                return events;
            }
        }
    }

    async fn turn(&mut self, input: &str) -> Vec<AgentEvent> {
        self.send(Op::UserInput {
            text: input.into(),
            attachments: Vec::new(),
        })
        .await;
        self.ended().await
    }

    async fn plan(&mut self, n: u32) -> RewindPlan {
        let (text, error, data, _) = self.command("rewind", &n.to_string()).await;
        assert!(!error, "{text}");
        serde_json::from_value(data).unwrap()
    }

    /// `/rewind <n> --is <its check> <more>`.
    async fn back(&mut self, n: u32, more: &str) -> (String, bool, Value) {
        let is = self.plan(n).await.turn.is;
        let (text, error, data, _) = self
            .command("rewind", &format!("{n} --is {is} {more}"))
            .await;
        (text, error, data)
    }

    async fn close(self) {
        self.send(Op::Shutdown).await;
        let mut handle = self.handle;
        while handle.events.recv().await.is_some() {}
        handle.task.await.unwrap();
    }

    fn checkpoints(&self) -> Checkpoints {
        Checkpoints::beside(&self.store)
    }

    fn format(&self) -> u64 {
        let path = self.store.dir.join(format!("{}.json", self.id));
        let value: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        value["format_version"].as_u64().unwrap()
    }
}

fn went((text, error, data): (String, bool, Value)) -> WentBack {
    assert!(!error, "{text}");
    serde_json::from_value(data["went_back"].clone()).unwrap()
}

/// The index as a command could leave it where the isolation is off: each path as if turn 1 had
/// changed it from `old` to what it holds now (its own content, read here).
fn plant(w: &Window, root: &Path, paths: &[String], old: &str) {
    let store = w.checkpoints();
    let before = store.put(&w.id, old.as_bytes()).unwrap().unwrap();
    let lines: Vec<Line> = (paths.iter().zip(100..))
        .map(|(path, seq)| Line {
            turn: 1,
            seq,
            path: path.clone(),
            existed: true,
            before: Some(before.clone()),
            after: std::fs::read(root.join(path)).ok().map(hash),
            ..Line::default()
        })
        .collect();
    store.set_lines(&w.id, &lines).unwrap();
}

/// Every file under `dir`, with its bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            if meta.is_dir() {
                folders.push(path);
            } else {
                found.push((path.clone(), std::fs::read(&path).unwrap_or_default()));
            }
        }
    }
    found.sort();
    found
}

/// What a write could reach: the project's files and the files beside it.
fn reachable(base: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all = files(&base.join("project"));
    for entry in std::fs::read_dir(base).unwrap() {
        let path = entry.unwrap().path();
        if path.symlink_metadata().unwrap().is_file() {
            all.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
    all.sort();
    all
}

/// T129-001. Window B holds the chat and runs a turn; window A goes back meanwhile. B's save is
/// refused (D22), but what its turn did must not be recorded for the chat either: a later
/// going-back of A acts on the checkpoint index, and A's chat never had that turn.
#[tokio::test]
async fn t129_001_a_turn_of_a_window_whose_chat_was_taken_back_records_nothing_for_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (deps, _) = setup(dir.path(), vec![text("said 1"), text("said 2")], vec![]);
    let mut a = Window::open(deps).await;
    a.turn("say 1").await;
    a.turn("say 2").await;
    let gate = Gate::default();
    let script = vec![
        calls(&[("g", "gate", "{}")]),
        write("b.txt", "made in window b\n"),
        text("done in b"),
    ];
    let (mut deps, _) = setup(dir.path(), script, vec![Arc::new(gate.clone())]);
    deps.resume = Some(a.id.clone());
    let mut b = Window::open(deps).await;
    b.send(Op::UserInput {
        text: "say 3 in b".into(),
        attachments: Vec::new(),
    })
    .await;
    gate.entered.notified().await;
    let undone = went({
        let (t, e, d, _) = a.command("undo", "").await;
        (t, e, d)
    });
    assert_eq!(undone.turns, 1);
    gate.open.notify_one();
    b.ended().await;
    // B's agent did write the file, and B saved nothing over A's chat.
    assert!(dir.path().join("project/b.txt").is_file());
    let (said, error, ..) = b.command("undo", "").await;
    assert!(error && said == ELSEWHERE, "{said}");
    assert_eq!(a.store.load(&a.id).unwrap().messages.len(), 2);
    // Nothing of B's turn is the chat's: not in a plan of A's, and not in the index.
    let plan = a.plan(1).await;
    let named: Vec<&str> = (plan.back.iter().chain(&plan.changed))
        .map(|f| f.path.as_str())
        .collect();
    assert!(!named.contains(&"b.txt"), "{plan:?}");
    let lines = a.checkpoints().lines(&a.id).unwrap();
    assert!(lines.iter().all(|l| l.path != "b.txt"), "{lines:?}");
}

/// T129-001, the chat's other records: its trace, its journal (with a knowledge core) and the note
/// for the model take nothing from the stale window's turn either.
#[tokio::test]
async fn t129_001_nor_in_its_trace_or_its_journal() {
    let dir = tempfile::tempdir().unwrap();
    let kc = |deps: &mut EngineDeps| {
        deps.knowledge = Some(Arc::new(hae_knowledge::MemStore::new()));
    };
    let (mut deps, _) = setup(dir.path(), vec![text("said 1"), text("said 2")], vec![]);
    kc(&mut deps);
    let mut a = Window::open(deps).await;
    a.turn("say 1").await;
    a.turn("say 2").await;
    let gate = Gate::default();
    let script = vec![
        calls(&[("g", "gate", "{}")]),
        write("b.txt", "made in window b\n"),
        text("done in b"),
    ];
    let (mut deps, _) = setup(dir.path(), script, vec![Arc::new(gate.clone())]);
    kc(&mut deps);
    deps.resume = Some(a.id.clone());
    let mut b = Window::open(deps).await;
    b.send(Op::UserInput {
        text: "say 3 in b".into(),
        attachments: Vec::new(),
    })
    .await;
    gate.entered.notified().await;
    a.command("undo", "").await;
    let file = |folder: &str| {
        let path = dir.path().join(folder).join(format!("{}.jsonl", a.id));
        std::fs::read_to_string(path).unwrap()
    };
    let journals = || {
        let found = files(dir.path()).into_iter();
        let name = format!("{}.jsonl", a.id);
        found
            .filter(|(p, _)| p.ends_with(&name) && !p.to_string_lossy().contains("traces"))
            .collect::<Vec<_>>()
    };
    let (trace, journal) = (file("traces"), journals());
    assert!(!journal.is_empty());
    gate.open.notify_one();
    b.ended().await;
    b.close().await;
    assert_eq!(file("traces"), trace);
    assert_eq!(journals(), journal);
}

/// T129-003. `/redo` writes the files back before it saves the chat with its turns again. A crash
/// between the two leaves a record that says `done`, a file that holds what the turn that left
/// wrote, and a chat without that turn. The next message must not drop the record: it holds the
/// only copy of what `/redo` overwrote (`[R4]`, in reverse).
#[tokio::test]
async fn t129_003_a_redo_cut_before_its_save_keeps_what_it_overwrote() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("project")).unwrap();
    let file = dir.path().join("project/a.txt");
    std::fs::write(&file, "the person's\n").unwrap();
    let script = vec![write("a.txt", "the agent's\n"), text("done")];
    let (deps, _) = setup(dir.path(), script, vec![]);
    let mut w = Window::open(deps).await;
    w.turn("change it").await;
    let undone = went({
        let (t, e, d, _) = w.command("undo", "").await;
        (t, e, d)
    });
    assert_eq!((undone.back, undone.turns), (1, 1));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "the person's\n");
    let (id, store) = (w.id.clone(), w.checkpoints());
    w.close().await;
    // The crash: `/redo` put the file back as the turn left it, saved its record, and stopped
    // before the chat was saved with the turn again.
    let (number, mut redo) = store.redos(&id).unwrap().pop().unwrap();
    assert_eq!(redo.state, RedoState::Done);
    // What `/redo` records before its first file.
    redo.state = RedoState::Redoing;
    for f in &mut redo.files {
        f.done = false;
    }
    store.set_redo(&id, number, &redo).unwrap();
    std::fs::write(&file, "the agent's\n").unwrap();
    let before = hash("the person's\n");
    assert!(store.object(&id, &before).is_ok());
    let (mut deps, _) = setup(dir.path(), vec![text("answered")], vec![]);
    deps.resume = Some(id.clone());
    let mut w = Window::open(deps).await;
    w.turn("go on").await;
    // Either the chat was held, or the redo was finished: the copy is still there.
    assert!(
        store.object(&id, &before).is_ok(),
        "a.txt holds the agent's edit of a turn the chat no longer has, and the only copy of \
         what it held before is gone"
    );
}

/// Puts the data folder and the project back to `state`.
fn restore(dir: &Path, state: &[(PathBuf, Vec<u8>)]) {
    for (path, _) in files(dir) {
        std::fs::remove_file(path).unwrap();
    }
    for (path, bytes) in state {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

/// T129-003, every step of `/redo`: the engine stops after it, and the next one to open the chat
/// finishes the redo. The chat has its turn, the files what the turn left, and the turn can be
/// gone back over again, so no copy was lost.
#[tokio::test]
async fn t129_003_a_redo_cut_at_any_step_is_finished_when_the_chat_is_opened() {
    for files_only in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("a.txt"), "the person's\n").unwrap();
        let script = vec![
            write("a.txt", "the agent's\n"),
            write("n.txt", "new\n"),
            text("done"),
        ];
        let (deps, _) = setup(dir.path(), script, vec![]);
        let mut w = Window::open(deps).await;
        w.turn("change it").await;
        let whole = w.store.load(&w.id).unwrap().messages.len();
        went(w.back(1, if files_only { "--files" } else { "" }).await);
        let (id, store) = (w.id.clone(), w.checkpoints());
        w.close().await;
        let undone = files(dir.path());
        let (number, record) = store.redos(&id).unwrap().pop().unwrap();
        assert_eq!(record.files.len(), 2);
        let (deps, _) = setup(dir.path(), vec![], vec![]);
        let mut w = Window::open(Resume(&id).on(deps)).await;
        went({
            let (t, e, d, _) = w.command("redo", "").await;
            (t, e, d)
        });
        w.close().await;
        let redone = files(dir.path());

        let a = record.files.iter().position(|f| f.path == "a.txt").unwrap();
        let n = 1 - a;
        let steps = [
            "the mark",
            "a write cut",
            "one file",
            "every file",
            "the save",
            "the count",
            "the stores",
        ];
        for (step, name) in steps.iter().enumerate() {
            // A files-only redo saves no chat.
            if files_only && (name == &"the save" || name == &"the count") {
                continue;
            }
            let at = format!("files only {files_only}, after {name}");
            restore(dir.path(), if step < 4 { &undone } else { &redone });
            let mut redo = record.clone();
            redo.state = RedoState::Redoing;
            match step {
                0 => {}
                1 => {
                    redo.files[a].writing = true;
                    std::fs::write(project.join("a.txt"), "the ag").unwrap();
                }
                2 => {
                    redo.files[a].done = false;
                    std::fs::write(project.join("a.txt"), "the agent's\n").unwrap();
                }
                _ => {
                    redo.files[a].done = false;
                    redo.files[n].done = false;
                    std::fs::write(project.join("a.txt"), "the agent's\n").unwrap();
                    std::fs::write(project.join("n.txt"), "new\n").unwrap();
                }
            }
            store.set_redo(&id, number, &redo).unwrap();
            if name == &"the save" {
                // The count for other windows is written after the save.
                let gen_file = dir.path().join("checkpoints").join(&id).join("gen");
                let old = undone.iter().find(|(p, _)| p == &gen_file).unwrap();
                std::fs::write(gen_file, &old.1).unwrap();
            }
            let (deps, _) = setup(dir.path(), vec![text("answered")], vec![]);
            let mut w = Window::open(Resume(&id).on(deps)).await;
            let events = w.turn("go on").await;
            let a_now = std::fs::read_to_string(project.join("a.txt")).unwrap();
            assert_eq!(a_now, "the agent's\n", "{at}: {events:?}");
            assert!(project.join("n.txt").is_file(), "{at}");
            let messages = w.store.load(&id).unwrap().messages.len();
            assert_eq!(messages, whole + 2, "{at}");
            assert!(store.redos(&id).unwrap().is_empty(), "{at}");
            assert_eq!(w.plan(1).await.back.len(), 2, "{at}");
            w.close().await;
        }
    }
}

/// T129-003: a redo whose save fails keeps its record, the chat takes no message, and `/redo`
/// finishes it.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn t129_003_a_redo_whose_save_fails_holds_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let script = vec![write("a.txt", "the agent's\n"), text("done")];
    std::fs::create_dir_all(dir.path().join("project")).unwrap();
    let (deps, _) = setup(dir.path(), script, vec![]);
    let mut w = Window::open(deps).await;
    w.turn("change it").await;
    went(w.back(1, "").await);
    let sessions = w.store.dir.clone();
    immutable(&sessions, true);
    let (said, error, ..) = w.command("redo", "").await;
    immutable(&sessions, false);
    assert!(error && said.contains("Choose /redo"), "{said}");
    let (said, error, ..) = w.command("undo", "").await;
    assert!(error && said.contains("Choose /redo"), "{said}");
    w.turn("go on").await;
    assert_eq!(w.checkpoints().redos(&w.id).unwrap().len(), 1);
    went({
        let (t, e, d, _) = w.command("redo", "").await;
        (t, e, d)
    });
    assert_eq!(w.store.load(&w.id).unwrap().messages.len(), 4);
}

/// Two windows: every acting form is refused in the one whose chat was taken back, and `/branch`
/// there copies the chat as it is on the disk, never the turns that left.
#[tokio::test]
async fn t129_a_window_whose_chat_was_taken_back_cannot_act_and_its_branch_has_no_turn_that_left() {
    let dir = tempfile::tempdir().unwrap();
    let (deps, _) = setup(dir.path(), vec![text("said 1"), text("said 2")], vec![]);
    let mut a = Window::open(deps).await;
    a.turn("say 1").await;
    a.turn("the secret plan of turn two").await;
    let (mut deps, _) = setup(dir.path(), vec![text("not sent")], vec![]);
    deps.resume = Some(a.id.clone());
    let mut b = Window::open(deps).await;
    let is = b.plan(2).await.turn.is;
    went(a.back(2, "").await);
    for (name, args) in [
        ("undo", String::new()),
        ("redo", String::new()),
        ("retry", "--yes".to_owned()),
        ("rewind", format!("1 --is {is}")),
        ("rewind", format!("2 --is {is} --files")),
    ] {
        let (said, error, data, _) = b.command(name, &args).await;
        assert!(error, "/{name} {args}: {said}");
        assert_eq!(data["refused"], ELSEWHERE, "/{name} {args}");
    }
    let (said, error, data, _) = b.command("branch", "").await;
    assert!(!error, "{said}");
    let copy = data["id"].as_str().unwrap().to_owned();
    let branch = b.store.load(&copy).unwrap();
    let text = serde_json::to_string(&branch.messages).unwrap();
    assert!(!text.contains("secret plan"), "{text}");
    assert_eq!(branch.messages.len(), 2);
}

/// Sets or clears the folder's "no change" flag, which its owner cannot chmod past (macOS
/// `UF_IMMUTABLE`): the record cannot be written there, as on a full disk.
#[cfg(target_os = "macos")]
fn immutable(path: &Path, on: bool) {
    let flag = if on { "uchg" } else { "nouchg" };
    let done = std::process::Command::new("/usr/bin/chflags")
        .arg(flag)
        .arg(path)
        .status()
        .unwrap();
    assert!(done.success());
}

/// T129-002. The first going-back saves the chat as format 3 before anything else (D23). When the
/// next step fails and the person is told that nothing was changed, the chat must still be one a
/// 0.3.1 opens.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn t129_002_nothing_was_changed_leaves_the_chat_in_format_2() {
    let dir = tempfile::tempdir().unwrap();
    let (deps, _) = setup(dir.path(), vec![text("said 1")], vec![]);
    let mut w = Window::open(deps).await;
    w.turn("say 1").await;
    assert_eq!(w.format(), 2);
    // The chat's redo folder takes no record.
    let redo = dir.path().join("checkpoints").join(&w.id).join("redo");
    std::fs::create_dir_all(&redo).unwrap();
    immutable(&redo, true);
    let (said, error, _) = w.back(1, "").await;
    immutable(&redo, false);
    assert!(error, "{said}");
    assert!(said.starts_with("Nothing was changed"), "{said}");
    let saved = w.store.load(&w.id).unwrap();
    assert_eq!(saved.messages.len(), 2);
    assert_eq!(
        (w.format(), saved.went_back),
        (2, 0),
        "told that nothing changed, and 0.3.1 can no longer open the chat"
    );
}

/// A record planted in the chat's redo folder (a command can write it where the isolation is off)
/// is a list of writes `/redo` makes. Each is judged where it lands, as a planted index line is
/// (R2 d): nothing outside the project, under `.git`, in a `.env` or a file that runs later.
#[tokio::test]
async fn t129_a_planted_redo_record_writes_nothing_outside_or_protected() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (deps, _) = setup(dir.path(), vec![text("said 1")], vec![]);
    let mut w = Window::open(deps).await;
    w.turn("say 1").await;
    let project = base.join("project");
    for (path, content) in [
        (".git/hooks/pre-commit", "theirs"),
        (".env", "KEY=theirs"),
        ("hae.jsonc", "{}"),
        (".hae/agents/a.md", "theirs"),
        ("sub/.env.local", "theirs"),
    ] {
        let at = project.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, content).unwrap();
    }
    std::fs::write(base.join("outside.txt"), "theirs").unwrap();
    std::fs::create_dir_all(project.join("sub")).unwrap();
    let store = w.checkpoints();
    let planted = store
        .put(&w.id, b"#!/bin/sh\necho planted\n")
        .unwrap()
        .unwrap();
    let paths = [
        "../outside.txt".to_owned(),
        "../made.txt".to_owned(),
        "sub/../../made-too.txt".to_owned(),
        "no/such/../../../made-three.txt".to_owned(),
        base.join("outside.txt").display().to_string(),
        base.join("absolute.txt").display().to_string(),
        ".git/hooks/pre-commit".to_owned(),
        ".git/hooks/post-checkout".to_owned(),
        ".GIT/hooks/pre-push".to_owned(),
        ".env".to_owned(),
        "sub/.env.local".to_owned(),
        "hae.jsonc".to_owned(),
        ".hae/agents/a.md".to_owned(),
        ".HAE/commands/x.md".to_owned(),
    ];
    let before = reachable(&base);
    for (now, done) in [(None, true), (Some(planted.clone()), true)] {
        let redo = Redo {
            state: RedoState::Done,
            what: RewindWhat::Files,
            turn: 1,
            turns: 0,
            cut: 0,
            last: None,
            messages: Vec::new(),
            summaries: Vec::new(),
            summary_index: None,
            todos: Vec::new(),
            journal: Vec::new(),
            lines: Vec::new(),
            notes: Vec::new(),
            files: (paths.iter())
                .map(|path| RedoFile {
                    path: path.clone(),
                    was: Some(planted.clone()),
                    mode: Some(0o4777),
                    now: now.clone(),
                    done,
                    writing: false,
                })
                .collect(),
            again: false,
            told: Default::default(),
        };
        store.set_redo(&w.id, 1, &redo).unwrap();
        let (said, _, data, _) = w.command("redo", "").await;
        let back = data["went_back"]["back"].as_u64();
        assert_eq!(back, Some(0), "{said}");
        let after = reachable(&base);
        let wrote: Vec<_> = (after.iter())
            .filter(|f| !before.contains(f))
            .map(|f| f.0.display().to_string())
            .collect();
        assert!(wrote.is_empty(), "{wrote:?}\n{said}");
        for made in ["made.txt", "made-too.txt", "made-three.txt", "absolute.txt"] {
            assert!(!base.join(made).exists(), "{made}");
        }
    }
}

/// The project is the home folder, so Haecceity's own folders are inside it. A planted index line
/// for the chat's session file, the knowledge folder, the config or the state is not written, with
/// or without "put these back too" (R2 c, R4). (`~/.ssh` is no protected place of Haecceity's: in
/// such a project it is a file the edit tools reach with an ask, so R2 d holds for it.)
#[tokio::test]
async fn t129_a_project_that_holds_the_data_folder_never_has_it_written() {
    let home = std::env::home_dir().unwrap().canonicalize().unwrap();
    let data = hae_config::data_dir().unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let data = data.canonicalize().unwrap();
    assert!(data.starts_with(&home), "{}", data.display());
    let (mut deps, _) = setup(&data, vec![text("said 1")], vec![]);
    deps.config.project_root = home.clone();
    deps.cwd = home.clone();
    let mut w = Window::open(deps).await;
    w.turn("say 1").await;
    let config = hae_config::config_dir().unwrap();
    let state = hae_config::state_dir().unwrap();
    for (path, content) in [
        (config.join("hae.jsonc"), "{}"),
        (state.join("hae.log"), "theirs"),
        (data.join("knowledge/note.txt"), "theirs"),
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let inside = |p: &Path| {
        let p = p.canonicalize().unwrap();
        p.strip_prefix(&home).unwrap().display().to_string()
    };
    let id = w.id.clone();
    let paths: Vec<String> = [
        data.join(format!("sessions/{id}.json")),
        data.join("knowledge/note.txt"),
        config.join("hae.jsonc"),
        state.join("hae.log"),
    ]
    .iter()
    .map(|p| inside(p))
    .collect();
    let before: Vec<_> = paths
        .iter()
        .map(|p| std::fs::read(home.join(p)).unwrap())
        .collect();
    plant(&w, &home, &paths, "planted\n");
    let plan = w.plan(1).await;
    assert!(plan.back.is_empty(), "{plan:?}");
    let force = match plan.force.is_empty() {
        true => String::new(),
        false => format!("--force {}", plan.force),
    };
    let went = went(w.back(1, &format!("--files {force}")).await);
    assert_eq!(went.back, 0, "{went:?}");
    assert!(
        went.left.iter().all(|f| matches!(
            f.why,
            LeftWhy::Protected | LeftWhy::RunsLater | LeftWhy::Env
        )),
        "{went:?}"
    );
    let after: Vec<_> = paths
        .iter()
        .map(|p| std::fs::read(home.join(p)).unwrap())
        .collect();
    // The session file is the engine's to write; nothing planted went into it.
    for (i, path) in paths.iter().enumerate() {
        assert_ne!(after[i], b"planted\n", "{path}");
        if !path.ends_with(".json") {
            assert_eq!(after[i], before[i], "{path}");
        }
    }
    w.command("redo", "").await;
}

/// R4: the chat's checkpoint folder and all it holds are the person's alone: folders 0700, files
/// 0600, after copies, a going-back with its record, and a redo.
#[tokio::test]
async fn t129_the_checkpoint_folder_is_private_after_every_step() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("project")).unwrap();
    std::fs::write(dir.path().join("project/a.txt"), "one\n").unwrap();
    let script = vec![
        write("a.txt", "two\n"),
        text("done"),
        write("a.txt", "three\n"),
        text("done"),
    ];
    let (deps, _) = setup(dir.path(), script, vec![]);
    let mut w = Window::open(deps).await;
    w.turn("one").await;
    w.turn("two").await;
    let root = dir.path().join("checkpoints");
    let check = |when: &str| {
        let mut folders = vec![root.clone()];
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            let mode = folder.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{when}: {}", folder.display());
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                let meta = path.symlink_metadata().unwrap();
                seen += 1;
                if meta.is_dir() {
                    folders.push(path);
                } else {
                    assert!(meta.is_file(), "{when}: {}", path.display());
                    let mode = meta.permissions().mode() & 0o777;
                    assert_eq!(mode, 0o600, "{when}: {}", path.display());
                }
            }
        }
        assert!(seen > 0, "{when}");
    };
    check("after the edits");
    went({
        let (t, e, d, _) = w.command("undo", "").await;
        (t, e, d)
    });
    check("after going back");
    went({
        let (t, e, d, _) = w.command("redo", "").await;
        (t, e, d)
    });
    check("after redo");
}

/// R1: a steer or a waiting message that reads like one of the four commands is text for the
/// model; nothing goes back.
#[tokio::test]
async fn t129_a_steer_or_a_waiting_message_that_says_undo_goes_back_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Gate::default();
    let script = vec![
        text("said 1"),
        calls(&[("g", "gate", "{}")]),
        text("said 2"),
        text("said 3"),
    ];
    let (deps, provider) = setup(dir.path(), script, vec![Arc::new(gate.clone())]);
    let mut w = Window::open(deps).await;
    w.turn("say 1").await;
    w.send(Op::UserInput {
        text: "say 2".into(),
        attachments: Vec::new(),
    })
    .await;
    gate.entered.notified().await;
    w.send(Op::Steer {
        text: "/undo".into(),
        attachments: Vec::new(),
    })
    .await;
    w.send(Op::UserInput {
        text: "/rewind 1 --files".into(),
        attachments: Vec::new(),
    })
    .await;
    gate.open.notify_one();
    w.ended().await;
    w.ended().await;
    let saved = w.store.load(&w.id).unwrap();
    assert_eq!(saved.went_back, 0);
    assert!(w.checkpoints().redos(&w.id).unwrap().is_empty());
    let said: Vec<String> = (provider.requests().iter())
        .flat_map(|r| r.messages.iter())
        .filter_map(|m| match m {
            hae_protocol::Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect();
    assert!(
        said.iter().any(|m| m.contains("/rewind 1 --files")),
        "{said:?}"
    );
    assert_eq!(w.format(), 2);
}

/// R5: a work record, a piece or a card is never built from the checkpoint folder: no file of the
/// team's code names it.
#[test]
fn t129_no_team_builder_names_the_checkpoint_folder() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut sources: Vec<PathBuf> = files(&crates.join("hae-team/src"))
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    sources.extend(
        (std::fs::read_dir(crates.join("hae-core/src")).unwrap())
            .map(|e| e.unwrap().path())
            .filter(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                name.starts_with("team") && name.ends_with(".rs")
            }),
    );
    assert!(sources.len() > 10, "{sources:?}");
    for source in sources {
        let text = std::fs::read_to_string(&source).unwrap();
        for word in ["checkpoints", "Checkpoints", "redo.gone"] {
            assert!(!text.contains(word), "{} names {word}", source.display());
        }
    }
}
